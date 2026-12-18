use chrono::Utc;
use futures_util::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

static MSG_SEQ: AtomicU64 = AtomicU64::new(1);

fn next_fallback_id(prefix: &str) -> String {
    let seq = MSG_SEQ.fetch_add(1, Ordering::Relaxed);
    format!("{prefix}-{}-{seq}", Utc::now().timestamp_millis())
}
use tokio::sync::broadcast;
use tokio::task::JoinHandle;
use tokio_tungstenite::tungstenite::Message;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ChatEmote {
    pub code: String,
    pub url: String,
    #[serde(default, skip_serializing_if = "is_false")]
    pub is_sticker: bool,
}

fn is_false(v: &bool) -> bool {
    !*v
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatMessage {
    pub id: String,
    pub platform: String, // "twitch", "yt-h", "yt-v", "kick"
    pub author: String,
    pub color: String,
    pub text: String,
    pub badges: Vec<String>,
    pub timestamp: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub event_type: Option<String>, // "superchat" | "supersticker" | "membership" | "gift_membership" | "sub" | "gift_sub" | "bits" | "raid" | "announcement"
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub event_label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub event_amount: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub emotes: Vec<ChatEmote>,
}

fn default_true() -> bool {
    true
}
fn default_sound_volume() -> f32 {
    0.45
}
fn default_sound_cooldown_ms() -> u64 {
    2500
}
fn default_sound_style() -> String {
    "soft_pop".into()
}
fn default_opacity() -> f32 {
    0.85
}
fn default_font_size() -> u32 {
    13
}
fn default_auto_fade_secs() -> u32 {
    10
}
fn default_max_messages() -> u32 {
    6
}
fn default_hud_theme() -> String {
    "minimal".into()
}
fn default_sound_mode() -> String {
    "wakeup".into()
}
fn default_tts_mode() -> String {
    "all".into()
}
fn default_tts_volume() -> f32 {
    0.55
}
fn default_tts_rate() -> f32 {
    1.15
}
fn default_tts_max_chars() -> u32 {
    120
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatConfig {
    #[serde(default)]
    pub twitch_channel: String,
    #[serde(default)]
    pub yt_horizontal_url: String,
    #[serde(default)]
    pub yt_vertical_url: String,
    #[serde(default)]
    pub kick_channel: String,
    #[serde(default)]
    pub kick_chatroom_id: String,
    #[serde(default)]
    pub streamer_name: String,

    // #1 Smart Ghost HUD settings
    #[serde(default = "default_true")]
    pub hide_from_capture: bool,
    #[serde(default = "default_auto_fade_secs")]
    pub auto_fade_secs: u32,
    #[serde(default = "default_true")]
    pub mouse_dodge_enabled: bool,
    #[serde(default = "default_hud_theme")]
    pub hud_theme: String, // "glass" | "minimal"
    #[serde(default = "default_opacity")]
    pub opacity: f32,
    #[serde(default = "default_font_size")]
    pub font_size: u32,
    #[serde(default = "default_max_messages")]
    pub max_messages: u32,
    #[serde(default = "default_true")]
    pub hotkeys_enabled: bool,

    // #3 Private Headphone Audio Cues & Whisper TTS
    #[serde(default = "default_true")]
    pub sound_enabled: bool,
    #[serde(default = "default_sound_mode")]
    pub sound_mode: String, // "wakeup" | "mentions" | "all"
    #[serde(default = "default_sound_style")]
    pub sound_style: String, // "soft_pop" | "crystal_tick" | "platform_tone"
    #[serde(default = "default_sound_volume")]
    pub sound_volume: f32,
    #[serde(default = "default_sound_cooldown_ms")]
    pub sound_cooldown_ms: u64,
    #[serde(default)]
    pub tts_enabled: bool,
    #[serde(default = "default_tts_mode")]
    pub tts_mode: String, // "all" | "mentions_subs"
    #[serde(default = "default_tts_volume")]
    pub tts_volume: f32,
    #[serde(default = "default_tts_rate")]
    pub tts_rate: f32,
    #[serde(default = "default_true")]
    pub tts_read_author: bool,
    #[serde(default = "default_tts_max_chars")]
    pub tts_max_chars: u32,

    // Moderation & Anti-Clutter Filters (protects Ghost HUD, OBS Widget & Whisper TTS)
    #[serde(default = "default_true")]
    pub filter_hide_bots: bool,
    #[serde(default)]
    pub filter_hide_commands: bool,
    #[serde(default)]
    pub filter_block_links: bool,
    #[serde(default)]
    pub filter_block_caps: bool,
    #[serde(default)]
    pub filter_blocked_words: String,
    #[serde(default)]
    pub filter_blocked_users: String,

    // Saved Ghost HUD Window Bounds
    #[serde(default)]
    pub overlay_x: Option<i32>,
    #[serde(default)]
    pub overlay_y: Option<i32>,
    #[serde(default)]
    pub overlay_w: Option<u32>,
    #[serde(default)]
    pub overlay_h: Option<u32>,
}

impl Default for ChatConfig {
    fn default() -> Self {
        Self {
            twitch_channel: String::new(),
            yt_horizontal_url: String::new(),
            yt_vertical_url: String::new(),
            kick_channel: String::new(),
            kick_chatroom_id: String::new(),
            streamer_name: String::new(),
            hide_from_capture: true,
            auto_fade_secs: 10,
            mouse_dodge_enabled: true,
            hud_theme: "minimal".into(),
            opacity: 0.85,
            font_size: 13,
            max_messages: 6,
            hotkeys_enabled: true,
            sound_enabled: true,
            sound_mode: "wakeup".into(),
            sound_style: "soft_pop".into(),
            sound_volume: 0.45,
            sound_cooldown_ms: 2500,
            tts_enabled: false,
            tts_mode: "all".into(),
            tts_volume: 0.55,
            tts_rate: 1.15,
            tts_read_author: true,
            tts_max_chars: 120,
            filter_hide_bots: true,
            filter_hide_commands: false,
            filter_block_links: false,
            filter_block_caps: false,
            filter_blocked_words: String::new(),
            filter_blocked_users: String::new(),
            overlay_x: None,
            overlay_y: None,
            overlay_w: None,
            overlay_h: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ChatOverlayState {
    pub visible: bool,
    pub clickthrough: bool,
    pub hide_from_capture: bool,
    pub cursor_hovering: bool,
    pub peeking: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ChatStatus {
    pub twitch_connected: bool,
    pub yt_h_connected: bool,
    pub yt_v_connected: bool,
    pub kick_connected: bool,
    pub blocked_count: u64,
    pub last_error: Option<String>,
}

fn chat_config_path() -> PathBuf {
    crate::settings::resolve_config_path("streamer_kit_chat.json")
}

pub struct ChatAggregator {
    pub tx: broadcast::Sender<ChatMessage>,
    pub config: Arc<Mutex<ChatConfig>>,
    pub status: Arc<Mutex<ChatStatus>>,
    pub overlay_state: Arc<Mutex<ChatOverlayState>>,
    pub recent_messages: Arc<Mutex<VecDeque<ChatMessage>>>,
    tasks: Arc<Mutex<Vec<JoinHandle<()>>>>,
}

impl ChatAggregator {
    pub fn new() -> Self {
        let (tx, _) = broadcast::channel(256);
        let loaded_cfg = fs::read_to_string(chat_config_path())
            .ok()
            .and_then(|s| serde_json::from_str::<ChatConfig>(&s).ok())
            .unwrap_or_default();

        // Start in Clean Click-Through Locked Mode so turning on Ghost HUD NEVER shows a distracting window box!
        let init_overlay = ChatOverlayState {
            visible: false,
            clickthrough: true,
            hide_from_capture: loaded_cfg.hide_from_capture,
            cursor_hovering: false,
            peeking: false,
        };

        Self {
            tx,
            config: Arc::new(Mutex::new(loaded_cfg)),
            status: Arc::new(Mutex::new(ChatStatus::default())),
            overlay_state: Arc::new(Mutex::new(init_overlay)),
            recent_messages: Arc::new(Mutex::new(VecDeque::with_capacity(64))),
            tasks: Arc::new(Mutex::new(Vec::new())),
        }
    }

    pub fn save_config(&self, cfg: ChatConfig) {
        if let Ok(mut c) = self.config.lock() {
            *c = cfg.clone();
        }
        if let Ok(mut ov) = self.overlay_state.lock() {
            ov.hide_from_capture = cfg.hide_from_capture;
        }
        if let Err(e) = crate::settings::atomic_write_json(&chat_config_path(), &cfg) {
            eprintln!("[StreamerKit] {e}");
        }
    }

    pub fn record_recent(&self, msg: ChatMessage) -> bool {
        if let Ok(mut q) = self.recent_messages.lock() {
            if q.iter().any(|existing| existing.id == msg.id) {
                return false;
            }
            q.push_back(msg);
            while q.len() > 60 {
                q.pop_front();
            }
            return true;
        }
        true
    }

    pub fn get_recent(&self) -> Vec<ChatMessage> {
        self.recent_messages
            .lock()
            .map(|q| q.iter().cloned().collect())
            .unwrap_or_default()
    }

    pub fn clear_recent(&self) {
        if let Ok(mut q) = self.recent_messages.lock() {
            q.clear();
        }
    }

    pub fn is_message_blocked(&self, msg: &ChatMessage) -> bool {
        let cfg = self.config.lock().unwrap_or_else(|e| e.into_inner());
        let author_low = msg.author.trim().to_lowercase();
        let is_alert = msg.event_type.is_some();

        if cfg.filter_hide_bots && !is_alert {
            const KNOWN_BOTS: &[&str] = &[
                "nightbot",
                "streamelements",
                "moobot",
                "fossabot",
                "wizebot",
                "botrix",
                "botrixoficial",
                "streamlabs",
                "cloudbot",
                "phantombot",
                "sery_bot",
                "kofistreambot",
                "soundalerts",
            ];
            if KNOWN_BOTS.contains(&author_low.as_str()) {
                return true;
            }
        }

        if cfg.filter_hide_commands && !is_alert && msg.text.trim_start().starts_with('!') {
            return true;
        }

        if !cfg.filter_blocked_users.trim().is_empty() {
            for u in cfg.filter_blocked_users.split([',', '\n']) {
                let u_clean = u.trim().trim_start_matches('@').to_lowercase();
                if !u_clean.is_empty() && author_low == u_clean {
                    return true;
                }
            }
        }

        let text_low = msg.text.to_lowercase();
        if cfg.filter_block_links
            && (text_low.contains("http://")
                || text_low.contains("https://")
                || text_low.contains("www.")
                || text_low.contains(".com/")
                || text_low.contains(".gg/")
                || text_low.contains(".tv/")
                || text_low.contains(".xyz")
                || text_low.contains(".ru/"))
        {
            return true;
        }

        if cfg.filter_block_caps && !is_alert {
            let mut alpha = 0usize;
            let mut upper = 0usize;
            for ch in msg.text.chars() {
                if ch.is_alphabetic() {
                    alpha += 1;
                    if ch.is_uppercase() {
                        upper += 1;
                    }
                }
            }
            if alpha >= 8 && (upper * 100 / alpha) >= 80 {
                return true;
            }
        }

        if !cfg.filter_blocked_words.trim().is_empty() {
            for w in cfg.filter_blocked_words.split([',', '\n']) {
                let w_clean = w.trim().to_lowercase();
                if !w_clean.is_empty() && text_low.contains(&w_clean) {
                    return true;
                }
            }
        }

        false
    }

    pub fn record_blocked(&self) {
        if let Ok(mut st) = self.status.lock() {
            st.blocked_count = st.blocked_count.saturating_add(1);
        }
    }

    pub fn push_message(&self, msg: ChatMessage) {
        let _ = self.tx.send(msg);
    }

    pub fn stop_all(&self) {
        if let Ok(mut list) = self.tasks.lock() {
            for h in list.drain(..) {
                h.abort();
            }
        }
        if let Ok(mut st) = self.status.lock() {
            *st = ChatStatus::default();
        }
    }

    pub fn connect(&self, cfg: ChatConfig) -> ChatStatus {
        self.stop_all();
        self.save_config(cfg.clone());

        let mut handles = Vec::new();

        // 1. Twitch IRC WebSocket
        let twitch = extract_twitch_channel(&cfg.twitch_channel);
        if !twitch.is_empty() {
            let tx = self.tx.clone();
            let status = self.status.clone();
            handles.push(tokio::spawn(async move {
                run_twitch_irc(twitch, tx, status).await;
            }));
        }

        // 2. YouTube Horizontal Live Chat
        let yt_h = cfg.yt_horizontal_url.trim().to_string();
        if !yt_h.is_empty() {
            let tx = self.tx.clone();
            let status = self.status.clone();
            handles.push(tokio::spawn(async move {
                run_youtube_chat(yt_h, "yt-h", tx, status).await;
            }));
        }

        // 3. YouTube Vertical (Shorts) Live Chat
        let yt_v = cfg.yt_vertical_url.trim().to_string();
        if !yt_v.is_empty() {
            let tx = self.tx.clone();
            let status = self.status.clone();
            handles.push(tokio::spawn(async move {
                run_youtube_chat(yt_v, "yt-v", tx, status).await;
            }));
        }

        // 4. Kick Pusher WebSocket
        let kick_ch = extract_kick_channel(&cfg.kick_channel);
        let kick_id = cfg.kick_chatroom_id.trim().to_string();
        if !kick_ch.is_empty() || !kick_id.is_empty() {
            let tx = self.tx.clone();
            let status = self.status.clone();
            handles.push(tokio::spawn(async move {
                run_kick_chat(kick_ch, kick_id, tx, status).await;
            }));
        }

        if let Ok(mut list) = self.tasks.lock() {
            *list = handles;
        }
        self.status.lock().map(|g| g.clone()).unwrap_or_default()
    }
}

fn sanitize_channel_slug(raw: &str, allow_dash: bool) -> String {
    raw.chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || (allow_dash && *c == '-'))
        .collect::<String>()
        .to_lowercase()
}

fn extract_twitch_channel(input: &str) -> String {
    let s = input.trim().trim_end_matches('/').to_ascii_lowercase();
    if s.is_empty() {
        return String::new();
    }
    let candidate = if let Some(pos) = s.find("twitch.tv/") {
        s[pos + 10..].split(['/', '?']).next().unwrap_or("")
    } else {
        s.as_str()
    };
    sanitize_channel_slug(candidate.trim_start_matches('#'), false)
}

fn extract_kick_channel(input: &str) -> String {
    let s = input.trim().trim_end_matches('/').to_ascii_lowercase();
    if s.is_empty() {
        return String::new();
    }
    let candidate = if let Some(pos) = s.find("kick.com/") {
        s[pos + 9..].split(['/', '?']).next().unwrap_or("")
    } else {
        s.as_str()
    };
    sanitize_channel_slug(candidate, true)
}

async fn run_twitch_irc(
    channel: String,
    tx: broadcast::Sender<ChatMessage>,
    status: Arc<Mutex<ChatStatus>>,
) {
    const WS_CONNECT_TIMEOUT_SECS: u64 = 15;
    const IDLE_PING_SECS: u64 = 180;
    const PONG_TIMEOUT_SECS: u64 = 30;
    let url = "wss://irc-ws.chat.twitch.tv:443";
    let mut retry_delay_secs: u64 = 3;

    loop {
        let connect_res = tokio::time::timeout(
            std::time::Duration::from_secs(WS_CONNECT_TIMEOUT_SECS),
            tokio_tungstenite::connect_async(url),
        )
        .await;

        match connect_res {
            Ok(Ok((mut ws, _))) => {
                let anon_suffix = 10000
                    + ((std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|d| d.subsec_nanos() as u64)
                        .unwrap_or(0)
                        ^ (std::process::id() as u64))
                        % 89999);
                let init_ok = ws
                    .send(Message::Text(
                        "CAP REQ :twitch.tv/tags twitch.tv/commands".into(),
                    ))
                    .await
                    .is_ok()
                    && ws.send(Message::Text("PASS SCHMOOPIIE".into())).await.is_ok()
                    && ws
                        .send(Message::Text(format!("NICK justinfan{anon_suffix}")))
                        .await
                        .is_ok()
                    && ws
                        .send(Message::Text(format!("JOIN #{channel}")))
                        .await
                        .is_ok();

                if init_ok {
                    retry_delay_secs = 3;
                    if let Ok(mut st) = status.lock() {
                        st.twitch_connected = true;
                        st.last_error = None;
                    }

                    let mut awaiting_pong = false;
                    'ws: loop {
                        let wait_secs = if awaiting_pong {
                            PONG_TIMEOUT_SECS
                        } else {
                            IDLE_PING_SECS
                        };
                        match tokio::time::timeout(
                            std::time::Duration::from_secs(wait_secs),
                            ws.next(),
                        )
                        .await
                        {
                            Err(_) => {
                                if awaiting_pong {
                                    break 'ws;
                                }
                                awaiting_pong = true;
                                if ws
                                    .send(Message::Text("PING :tmi.twitch.tv".into()))
                                    .await
                                    .is_err()
                                {
                                    break 'ws;
                                }
                            }
                            Ok(None) => break 'ws,
                            Ok(Some(item)) => {
                                awaiting_pong = false;
                                match item {
                                    Ok(Message::Text(raw)) => {
                                        for line in raw.lines() {
                                            if line.starts_with("PING") {
                                                if ws
                                                    .send(Message::Text("PONG :tmi.twitch.tv".into()))
                                                    .await
                                                    .is_err()
                                                {
                                                    break 'ws;
                                                }
                                                continue;
                                            }
                                            if let Some(parsed) = parse_twitch_irc_line(line) {
                                                let _ = tx.send(parsed);
                                            }
                                        }
                                    }
                                    Ok(Message::Ping(p)) => {
                                        if ws.send(Message::Pong(p)).await.is_err() {
                                            break 'ws;
                                        }
                                    }
                                    Ok(Message::Close(_)) | Err(_) => break 'ws,
                                    _ => {}
                                }
                            }
                        }
                    }
                }
            }
            Ok(Err(e)) => {
                if let Ok(mut st) = status.lock() {
                    st.last_error = Some(format!("Twitch connect error: {e}"));
                }
            }
            Err(_) => {
                if let Ok(mut st) = status.lock() {
                    st.last_error = Some("Twitch connect timed out; retrying...".into());
                }
            }
        }
        if let Ok(mut st) = status.lock() {
            st.twitch_connected = false;
        }
        tokio::time::sleep(std::time::Duration::from_secs(retry_delay_secs)).await;
        retry_delay_secs = (retry_delay_secs * 2).min(15);
    }
}

fn is_safe_emote_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

fn unescape_irc_tag_value(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('s') => out.push(' '),
                Some(':') => out.push(';'),
                Some('\\') => out.push('\\'),
                Some('r') => out.push('\r'),
                Some('n') => out.push('\n'),
                Some(other) => out.push(other),
                None => {}
            }
        } else {
            out.push(c);
        }
    }
    out
}

fn push_unique_emote(emotes: &mut Vec<ChatEmote>, emote: ChatEmote) {
    if !emote.code.is_empty() && !emotes.iter().any(|existing| existing.code == emote.code) {
        emotes.push(emote);
    }
}

fn parse_twitch_emotes_tag(tag_val: &str, raw_text: &str) -> Vec<ChatEmote> {
    if tag_val.is_empty() || raw_text.is_empty() {
        return Vec::new();
    }
    let chars: Vec<char> = raw_text.chars().collect();
    let mut emotes = Vec::new();
    for entry in tag_val.split('/') {
        let Some((id, ranges)) = entry.split_once(':') else {
            continue;
        };
        if !is_safe_emote_id(id) {
            continue;
        }
        for range in ranges.split(',') {
            let Some((start_s, end_s)) = range.split_once('-') else {
                continue;
            };
            let (Ok(start), Ok(end)) = (start_s.parse::<usize>(), end_s.parse::<usize>()) else {
                continue;
            };
            if start <= end && end < chars.len() {
                let code: String = chars[start..=end].iter().collect();
                if !code.trim().is_empty() {
                    push_unique_emote(
                        &mut emotes,
                        ChatEmote {
                            code,
                            url: format!(
                                "https://static-cdn.jtvnw.net/emoticons/v2/{id}/default/dark/2.0"
                            ),
                            is_sticker: false,
                        },
                    );
                    break;
                }
            }
        }
    }
    emotes
}

fn strip_twitch_action_wrapper(raw: &str) -> &str {
    raw.strip_prefix("\u{0001}ACTION ")
        .and_then(|s| s.strip_suffix('\u{0001}'))
        .unwrap_or(raw)
}

fn parse_irc_badges(tags: &HashMap<&str, &str>) -> Vec<String> {
    let mut badges = Vec::new();
    if let Some(b) = tags.get("badges") {
        for item in b.split(',') {
            if let Some((name, _)) = item.split_once('/') {
                if !name.is_empty() {
                    badges.push(name.to_string());
                }
            }
        }
    }
    badges
}

fn parse_twitch_irc_line(line: &str) -> Option<ChatMessage> {
    let mut tags: HashMap<&str, &str> = HashMap::new();
    let rest = if let Some(stripped) = line.strip_prefix('@') {
        let (tag_str, after) = stripped.split_once(' ')?;
        for pair in tag_str.split(';') {
            if let Some((k, v)) = pair.split_once('=') {
                tags.insert(k, v);
            }
        }
        after
    } else {
        line
    };

    if let Some((prefix, msg_part)) = rest.split_once(" PRIVMSG #") {
        let (_, raw_text) = msg_part.split_once(" :")?;
        let action_unwrapped = strip_twitch_action_wrapper(raw_text);
        let trimmed_text = action_unwrapped.trim();
        if trimmed_text.is_empty() {
            return None;
        }

        let irc_login = prefix
            .trim()
            .strip_prefix(':')
            .and_then(|p| p.split('!').next())
            .filter(|s| !s.is_empty());

        let author = tags
            .get("display-name")
            .copied()
            .filter(|s| !s.is_empty())
            .map(unescape_irc_tag_value)
            .filter(|s| !s.trim().is_empty())
            .or_else(|| irc_login.map(|s| s.to_string()))
            .unwrap_or_else(|| "TwitchUser".to_string());
        let color = sanitize_hex_color(tags.get("color").copied(), "#9146FF");
        let id = tags
            .get("id")
            .copied()
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string())
            .unwrap_or_else(|| next_fallback_id("tw"));
        let mut badges = parse_irc_badges(&tags);
        let emotes = tags
            .get("emotes")
            .copied()
            .map(|v| parse_twitch_emotes_tag(v, action_unwrapped))
            .unwrap_or_default();

        let bits = tags
            .get("bits")
            .and_then(|v| v.parse::<u64>().ok())
            .filter(|&n| n > 0);
        let (event_type, event_label, event_amount) = if let Some(b) = bits {
            badges.push("BITS".into());
            (
                Some("bits".to_string()),
                Some(format!("CHEER • {b} BITS")),
                Some(format!("{b} Bits")),
            )
        } else {
            (None, None, None)
        };

        return Some(ChatMessage {
            id,
            platform: "twitch".into(),
            author,
            color,
            text: trimmed_text.to_string(),
            badges,
            timestamp: Utc::now().to_rfc3339(),
            event_type,
            event_label,
            event_amount,
            emotes,
        });
    }

    if let Some((_, msg_part)) = rest.split_once(" USERNOTICE #") {
        let msg_id = tags.get("msg-id").copied().unwrap_or("");
        if msg_id.is_empty() {
            return None;
        }
        let user_msg_raw = msg_part
            .split_once(" :")
            .map(|(_, t)| strip_twitch_action_wrapper(t))
            .unwrap_or("");
        let user_msg = user_msg_raw.trim();
        let system_msg = tags
            .get("system-msg")
            .copied()
            .map(unescape_irc_tag_value)
            .unwrap_or_default();

        let author = tags
            .get("display-name")
            .copied()
            .filter(|s| !s.is_empty())
            .map(unescape_irc_tag_value)
            .filter(|s| !s.trim().is_empty())
            .or_else(|| {
                tags.get("login")
                    .copied()
                    .filter(|s| !s.is_empty())
                    .map(|s| s.to_string())
            })
            .or_else(|| {
                tags.get("msg-param-displayName")
                    .copied()
                    .filter(|s| !s.is_empty())
                    .map(unescape_irc_tag_value)
                    .filter(|s| !s.trim().is_empty())
            })
            .unwrap_or_else(|| "TwitchUser".to_string());
        let id = tags
            .get("id")
            .copied()
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string())
            .unwrap_or_else(|| next_fallback_id("tw-ev"));
        let mut badges = parse_irc_badges(&tags);
        let emotes = tags
            .get("emotes")
            .copied()
            .map(|v| parse_twitch_emotes_tag(v, user_msg_raw))
            .unwrap_or_default();

        let (event_type, event_label, event_amount, fallback_text, fallback_color) = match msg_id {
            "sub" => {
                badges.push("SUB".into());
                let plan_label = match tags.get("msg-param-sub-plan").copied().unwrap_or("") {
                    "Prime" => "PRIME SUB",
                    "2000" => "TIER 2 SUB",
                    "3000" => "TIER 3 SUB",
                    _ => "NEW SUB",
                };
                (
                    "sub",
                    plan_label.to_string(),
                    Some(plan_label.to_string()),
                    "subscribed to the channel!".to_string(),
                    "#34D399",
                )
            }
            "resub" => {
                badges.push("RESUB".into());
                let months = tags
                    .get("msg-param-cumulative-months")
                    .or_else(|| tags.get("msg-param-months"))
                    .and_then(|v| v.parse::<u64>().ok())
                    .unwrap_or(0);
                let label = if months > 0 {
                    format!("RESUB • {months} MO")
                } else {
                    "RESUB".to_string()
                };
                let amt = if months > 0 {
                    Some(format!("{months} mo"))
                } else {
                    None
                };
                (
                    "sub",
                    label,
                    amt,
                    if months > 0 {
                        format!("resubscribed for {months} months!")
                    } else {
                        "resubscribed to the channel!".to_string()
                    },
                    "#34D399",
                )
            }
            "subgift" | "anonsubgift" => {
                badges.push("GIFT".into());
                let recipient = tags
                    .get("msg-param-recipient-display-name")
                    .copied()
                    .filter(|s| !s.is_empty())
                    .map(unescape_irc_tag_value)
                    .filter(|s| !s.trim().is_empty())
                    .or_else(|| {
                        tags.get("msg-param-recipient-user-name")
                            .copied()
                            .filter(|s| !s.is_empty())
                            .map(|s| s.to_string())
                    })
                    .unwrap_or_else(|| "a viewer".to_string());
                (
                    "gift_sub",
                    "GIFTED SUB".to_string(),
                    Some("1 Sub".to_string()),
                    format!("gifted a subscription to {recipient}!"),
                    "#E879F9",
                )
            }
            "submysterygift" => {
                badges.push("GIFT".into());
                let count = tags
                    .get("msg-param-mass-gift-count")
                    .and_then(|v| v.parse::<u64>().ok())
                    .unwrap_or(1)
                    .max(1);
                let label = if count == 1 {
                    "GIFTED 1 SUB".to_string()
                } else {
                    format!("GIFTED {count} SUBS")
                };
                (
                    "gift_sub",
                    label,
                    Some(format!("{count} Subs")),
                    format!(
                        "is gifting {count} subscription{} to the community!",
                        if count == 1 { "" } else { "s" }
                    ),
                    "#E879F9",
                )
            }
            "raid" => {
                badges.push("RAID".into());
                let viewers = tags
                    .get("msg-param-viewerCount")
                    .and_then(|v| v.parse::<u64>().ok())
                    .unwrap_or(1);
                (
                    "raid",
                    format!("RAID • {viewers} VIEWERS"),
                    Some(format!("{viewers} Viewers")),
                    format!("is raiding with {viewers} viewers!"),
                    "#38BDF8",
                )
            }
            "giftpaidupgrade" | "primepaidupgrade" | "payforward" | "standardpayforward" => {
                badges.push("SUB".into());
                (
                    "sub",
                    "SUB UPGRADE".to_string(),
                    None,
                    "upgraded their subscription!".to_string(),
                    "#34D399",
                )
            }
            "announcement" => {
                badges.push("ANNOUNCEMENT".into());
                (
                    "announcement",
                    "ANNOUNCEMENT".to_string(),
                    None,
                    String::new(),
                    "#818CF8",
                )
            }
            _ => return None,
        };

        let text = if !user_msg.is_empty() {
            user_msg.to_string()
        } else if !system_msg.trim().is_empty() {
            system_msg.trim().to_string()
        } else if !fallback_text.is_empty() {
            fallback_text
        } else {
            return None;
        };

        let color = sanitize_hex_color(tags.get("color").copied(), fallback_color);
        return Some(ChatMessage {
            id,
            platform: "twitch".into(),
            author,
            color,
            text,
            badges,
            timestamp: Utc::now().to_rfc3339(),
            event_type: Some(event_type.into()),
            event_label: Some(event_label),
            event_amount,
            emotes,
        });
    }

    None
}

#[cfg(test)]
fn parse_twitch_privmsg(line: &str) -> Option<ChatMessage> {
    parse_twitch_irc_line(line)
}

fn build_youtube_target_url(input: &str) -> String {
    let s = input.trim();
    if s.is_empty() {
        return String::new();
    }
    if s.starts_with("http://") || s.starts_with("https://") {
        let after_scheme = s
            .strip_prefix("https://")
            .or_else(|| s.strip_prefix("http://"))
            .unwrap_or("");
        let (authority, path_and_query) = match after_scheme.find(['/', '?', '#']) {
            Some(idx) => (&after_scheme[..idx], &after_scheme[idx..]),
            None => (after_scheme, ""),
        };
        if authority.is_empty()
            || authority.contains('@')
            || authority.contains(':')
            || authority.chars().any(char::is_whitespace)
        {
            return String::new();
        }
        let host = authority.to_ascii_lowercase();
        let allowed_host = matches!(
            host.as_str(),
            "youtube.com" | "www.youtube.com" | "m.youtube.com" | "youtu.be"
        );
        if !allowed_host {
            return String::new();
        }
        let normalized = format!("https://{host}{path_and_query}");
        let path_only = path_and_query
            .split(['?', '#'])
            .next()
            .unwrap_or("")
            .trim_end_matches('/');
        if host != "youtu.be"
            && path_only.starts_with("/@")
            && !path_only.ends_with("/live")
            && !path_only.contains("/watch")
        {
            return format!("https://{host}{path_only}/live");
        }
        return normalized;
    }
    if s.starts_with('@') {
        let raw_handle = s.split(['/', '?', '#']).next().unwrap_or("");
        let handle: String = raw_handle
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || matches!(*c, '@' | '_' | '-' | '.'))
            .collect();
        if handle.len() <= 1 {
            return String::new();
        }
        return format!("https://www.youtube.com/{handle}/live");
    }
    if let Some(pos) = s.find("youtube.com/@") {
        let raw_handle = s[pos + "youtube.com/".len()..]
            .split(['/', '?', '#'])
            .next()
            .unwrap_or("");
        let rest: String = raw_handle
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || matches!(*c, '@' | '_' | '-' | '.'))
            .collect();
        if rest.len() <= 1 {
            return String::new();
        }
        return format!("https://www.youtube.com/{rest}/live");
    }
    // Extract Video ID if partial path or bare 11-char ID
    let vid = if let Some(pos) = s.find("v=") {
        s[pos + 2..].split(['&', '#', '?', '/']).next().unwrap_or("")
    } else if let Some(pos) = s.find("youtu.be/") {
        s[pos + 9..].split(['?', '#', '/', '&']).next().unwrap_or("")
    } else if let Some(pos) = s.find("/live/") {
        s[pos + 6..].split(['?', '#', '/', '&']).next().unwrap_or("")
    } else if let Some(pos) = s.find("/shorts/") {
        s[pos + 8..].split(['?', '#', '/', '&']).next().unwrap_or("")
    } else {
        s.split(['?', '#', '/', '&']).next().unwrap_or("")
    };
    let clean_vid: String = vid
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .collect();
    if clean_vid.is_empty() {
        return String::new();
    }
    format!("https://www.youtube.com/watch?v={clean_vid}")
}

/// Zero-API-key YouTube Live Chat poller using Innertube `get_live_chat` continuation
/// Automatically retries with capped backoff if the stream is not yet live or temporarily drops.
async fn run_youtube_chat(
    raw_input: String,
    platform_tag: &'static str,
    tx: broadcast::Sender<ChatMessage>,
    status: Arc<Mutex<ChatStatus>>,
) {
    let watch_url = build_youtube_target_url(&raw_input);
    if watch_url.is_empty() {
        let mut st = status.lock().unwrap_or_else(|e| e.into_inner());
        st.last_error = Some(format!("YouTube ({platform_tag}): invalid YouTube URL/ID"));
        return;
    }

    let yt_redirect_policy = reqwest::redirect::Policy::custom(|attempt| {
        if attempt.previous().len() >= 5 {
            return attempt.error("Too many redirects while loading YouTube live stream");
        }
        let u = attempt.url();
        let trusted_host = u
            .host_str()
            .map(|h| {
                let low = h.to_ascii_lowercase();
                low == "youtube.com"
                    || low.ends_with(".youtube.com")
                    || low == "youtu.be"
                    || low == "consent.youtube.com"
                    || low == "google.com"
                    || low.ends_with(".google.com")
            })
            .unwrap_or(false);
        if u.scheme() == "https" && trusted_host {
            attempt.follow()
        } else {
            attempt.error("Blocked redirect outside YouTube")
        }
    });

    let client = reqwest::Client::builder()
        .redirect(yt_redirect_policy)
        .timeout(std::time::Duration::from_secs(10))
        .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36")
        .build()
        .unwrap_or_default();

    let mut retry_delay_secs: u64 = 3;

    loop {
        let html = match client.get(&watch_url).send().await {
            Ok(resp) => resp.text().await.unwrap_or_default(),
            Err(e) => {
                {
                    let mut st = status.lock().unwrap_or_else(|e| e.into_inner());
                    st.last_error = Some(format!("YouTube ({platform_tag}) fetch error: {e}"));
                }
                tokio::time::sleep(std::time::Duration::from_secs(retry_delay_secs)).await;
                retry_delay_secs = (retry_delay_secs * 2).min(15);
                continue;
            }
        };

        let api_key = extract_between(&html, "\"INNERTUBE_API_KEY\":\"", "\"")
            .filter(|k| {
                !k.is_empty()
                    && k.len() <= 128
                    && k.chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
            })
            .unwrap_or_default();
        // Anchor continuation lookup strictly inside liveChatRenderer / liveChatContinuation
        // so non-live pages never pick up comment or recommendation continuation tokens.
        let mut continuation = html
            .find("\"liveChatRenderer\"")
            .and_then(|pos| extract_between(&html[pos..], "\"continuation\":\"", "\""))
            .or_else(|| {
                html.find("\"liveChatContinuation\"")
                    .and_then(|pos| extract_between(&html[pos..], "\"continuation\":\"", "\""))
            })
            .unwrap_or_default();

        if api_key.is_empty() || continuation.is_empty() {
            {
                let mut st = status.lock().unwrap_or_else(|e| e.into_inner());
                if platform_tag == "yt-h" {
                    st.yt_h_connected = false;
                } else {
                    st.yt_v_connected = false;
                }
                st.last_error = Some(format!(
                    "YouTube ({platform_tag}): waiting for active live chat at '{raw_input}'..."
                ));
            }
            tokio::time::sleep(std::time::Duration::from_secs(retry_delay_secs)).await;
            retry_delay_secs = (retry_delay_secs * 2).min(15);
            continue;
        }

        retry_delay_secs = 3;
        {
            let mut st = status.lock().unwrap_or_else(|e| e.into_inner());
            if platform_tag == "yt-h" {
                st.yt_h_connected = true;
            } else {
                st.yt_v_connected = true;
            }
            st.last_error = None;
        }

        let client_version = extract_between(&html, "\"INNERTUBE_CLIENT_VERSION\":\"", "\"")
            .filter(|v| {
                !v.is_empty()
                    && v.len() <= 48
                    && v.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')
            })
            .unwrap_or_else(|| "2.20250101.00.00".to_string());

        let endpoint =
            format!("https://www.youtube.com/youtubei/v1/live_chat/get_live_chat?key={api_key}");
        let mut consecutive_poll_errors: u32 = 0;

        loop {
            let body = serde_json::json!({
                "context": {
                    "client": {
                        "clientName": "WEB",
                        "clientVersion": client_version
                    }
                },
                "continuation": continuation
            });

            let resp = match client.post(&endpoint).json(&body).send().await {
                Ok(r) => r,
                Err(e) => {
                    consecutive_poll_errors += 1;
                    if consecutive_poll_errors >= 5 {
                        let mut st = status.lock().unwrap_or_else(|e| e.into_inner());
                        st.last_error = Some(format!(
                            "YouTube ({platform_tag}) poll network error: {e} — reconnecting..."
                        ));
                        break;
                    }
                    tokio::time::sleep(std::time::Duration::from_secs(3)).await;
                    continue;
                }
            };

            if !resp.status().is_success() {
                let code = resp.status();
                consecutive_poll_errors += 1;
                if consecutive_poll_errors >= 3 || code.as_u16() == 403 || code.as_u16() == 429 {
                    let mut st = status.lock().unwrap_or_else(|e| e.into_inner());
                    st.last_error = Some(format!(
                        "YouTube ({platform_tag}) returned HTTP {code} — refreshing session..."
                    ));
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_secs(3)).await;
                continue;
            }

            let json: serde_json::Value = match resp.json().await {
                Ok(v) => v,
                Err(e) => {
                    consecutive_poll_errors += 1;
                    if consecutive_poll_errors >= 5 {
                        let mut st = status.lock().unwrap_or_else(|e| e.into_inner());
                        st.last_error = Some(format!(
                            "YouTube ({platform_tag}) invalid response ({e}) — refreshing..."
                        ));
                        break;
                    }
                    tokio::time::sleep(std::time::Duration::from_secs(3)).await;
                    continue;
                }
            };

            consecutive_poll_errors = 0;

            let chat_cont = &json["continuationContents"]["liveChatContinuation"];
            if let Some(actions) = chat_cont["actions"].as_array() {
                for act in actions {
                    if let Some(msg) = parse_youtube_chat_action(act, platform_tag) {
                        let _ = tx.send(msg);
                    }
                }
            }

            // Advance continuation token
            let next_cont =
                chat_cont["continuations"][0]["invalidationContinuationData"]["continuation"]
                    .as_str()
                    .or_else(|| {
                        chat_cont["continuations"][0]["timedContinuationData"]["continuation"]
                            .as_str()
                    });
            if let Some(nc) = next_cont {
                continuation = nc.to_string();
            } else {
                // Re-fetch watch page to obtain a fresh continuation token
                break;
            }

            let wait_ms = chat_cont["continuations"][0]["timedContinuationData"]["timeoutMs"]
                .as_u64()
                .or_else(|| {
                    chat_cont["continuations"][0]["invalidationContinuationData"]["timeoutMs"]
                        .as_u64()
                })
                .unwrap_or(2000)
                .clamp(1000, 6000);
            tokio::time::sleep(std::time::Duration::from_millis(wait_ms)).await;
        }

        {
            let mut st = status.lock().unwrap_or_else(|e| e.into_inner());
            if platform_tag == "yt-h" {
                st.yt_h_connected = false;
            } else {
                st.yt_v_connected = false;
            }
        }
        tokio::time::sleep(std::time::Duration::from_secs(retry_delay_secs)).await;
        retry_delay_secs = (retry_delay_secs * 2).min(15);
    }
}

fn sanitize_emote_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.len() > 512
        || trimmed
            .chars()
            .any(|c| c.is_whitespace() || matches!(c, '"' | '\'' | '<' | '>') || c.is_control())
    {
        return None;
    }
    let normalized = if let Some(rest) = trimmed.strip_prefix("//") {
        format!("https://{rest}")
    } else if trimmed.starts_with("https://") {
        trimmed.to_string()
    } else {
        return None;
    };
    let after_scheme = normalized.strip_prefix("https://")?;
    let authority = after_scheme.split(['/', '?', '#']).next().unwrap_or("");
    if authority.is_empty() || authority.contains('@') || authority.contains(':') {
        return None;
    }
    let host = authority.to_ascii_lowercase();
    let allowed = matches!(
        host.as_str(),
        "yt3.ggpht.com"
            | "lh3.googleusercontent.com"
            | "www.youtube.com"
            | "youtube.com"
            | "fonts.gstatic.com"
            | "static-cdn.jtvnw.net"
            | "cdn.7tv.app"
            | "cdn.betterttv.net"
            | "cdn.frankerfacez.com"
            | "files.kick.com"
    );
    if allowed {
        Some(normalized)
    } else {
        None
    }
}

fn is_youtube_unicode_emoji_id(emoji_id: &str) -> bool {
    !emoji_id.is_empty()
        && !emoji_id.starts_with(':')
        && !emoji_id.starts_with("UC")
        && !emoji_id.contains('/')
        && emoji_id.chars().any(|c| !c.is_ascii())
}

fn parse_youtube_runs(val: &serde_json::Value) -> (String, Vec<ChatEmote>) {
    let mut text = String::new();
    let mut emotes = Vec::new();
    if let Some(simple) = val["simpleText"].as_str() {
        text.push_str(simple);
        return (text, emotes);
    }
    if let Some(runs) = val["runs"].as_array() {
        for r in runs {
            if let Some(t) = r["text"].as_str() {
                text.push_str(t);
            } else if r["emoji"].is_object() {
                let em = &r["emoji"];
                let is_custom = em["isCustomEmoji"].as_bool().unwrap_or(false);
                let emoji_id = em["emojiId"].as_str().unwrap_or("");
                let shortcut = em["shortcuts"][0].as_str().unwrap_or("");
                let thumb_url = em["image"]["thumbnails"]
                    .as_array()
                    .and_then(|arr| arr.last())
                    .and_then(|t| t["url"].as_str())
                    .and_then(sanitize_emote_url);

                if !is_custom && is_youtube_unicode_emoji_id(emoji_id) {
                    text.push_str(emoji_id);
                } else if let Some(url) = thumb_url {
                    let code = if !shortcut.is_empty() {
                        shortcut.to_string()
                    } else if !emoji_id.is_empty() {
                        format!(":{emoji_id}:")
                    } else {
                        ":yt_emote:".to_string()
                    };
                    text.push_str(&code);
                    push_unique_emote(
                        &mut emotes,
                        ChatEmote {
                            code,
                            url,
                            is_sticker: false,
                        },
                    );
                } else if !shortcut.is_empty() {
                    text.push_str(shortcut);
                } else if !emoji_id.is_empty() {
                    text.push_str(emoji_id);
                }
            }
        }
    }
    (text, emotes)
}

fn extract_youtube_author_badges(renderer: &serde_json::Value, platform_tag: &str) -> Vec<String> {
    let mut badges = vec![platform_tag.to_uppercase()];
    if let Some(arr) = renderer["authorBadges"].as_array() {
        for b in arr {
            let br = &b["liveChatAuthorBadgeRenderer"];
            if let Some(icon_type) = br["icon"]["iconType"].as_str() {
                match icon_type {
                    "OWNER" => badges.push("broadcaster".into()),
                    "MODERATOR" => badges.push("moderator".into()),
                    _ => {}
                }
            } else if br["customThumbnail"].is_object() {
                badges.push("member".into());
            }
        }
    }
    badges
}

fn parse_youtube_chat_action(
    act: &serde_json::Value,
    platform_tag: &'static str,
) -> Option<ChatMessage> {
    let item = &act["addChatItemAction"]["item"];
    let base_color = if platform_tag == "yt-h" {
        "#FF4E45"
    } else {
        "#FF8A00"
    };

    if item["liveChatTextMessageRenderer"].is_object() {
        let renderer = &item["liveChatTextMessageRenderer"];
        let author = renderer["authorName"]["simpleText"]
            .as_str()
            .unwrap_or("YouTubeUser")
            .to_string();
        let id = renderer["id"]
            .as_str()
            .map(|s| s.to_string())
            .unwrap_or_else(|| next_fallback_id(platform_tag));
        let (raw_text, emotes) = parse_youtube_runs(&renderer["message"]);
        let text = raw_text.trim().to_string();
        if text.is_empty() {
            return None;
        }
        let badges = extract_youtube_author_badges(renderer, platform_tag);
        return Some(ChatMessage {
            id,
            platform: platform_tag.into(),
            author,
            color: base_color.into(),
            text,
            badges,
            timestamp: Utc::now().to_rfc3339(),
            event_type: None,
            event_label: None,
            event_amount: None,
            emotes,
        });
    }

    if item["liveChatPaidMessageRenderer"].is_object() {
        let renderer = &item["liveChatPaidMessageRenderer"];
        let author = renderer["authorName"]["simpleText"]
            .as_str()
            .unwrap_or("YouTubeUser")
            .to_string();
        let id = renderer["id"]
            .as_str()
            .map(|s| s.to_string())
            .unwrap_or_else(|| next_fallback_id(platform_tag));
        let amount = renderer["purchaseAmountText"]["simpleText"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string());
        let (msg_text, emotes) = parse_youtube_runs(&renderer["message"]);
        let text = if msg_text.trim().is_empty() {
            match &amount {
                Some(a) => format!("Sent a {a} Super Chat!"),
                None => "Sent a Super Chat!".to_string(),
            }
        } else {
            msg_text.trim().to_string()
        };
        let mut badges = extract_youtube_author_badges(renderer, platform_tag);
        badges.push("SUPERCHAT".into());
        let label = match &amount {
            Some(a) => format!("SUPER CHAT • {a}"),
            None => "SUPER CHAT".to_string(),
        };
        return Some(ChatMessage {
            id,
            platform: platform_tag.into(),
            author,
            color: "#FACC15".into(),
            text,
            badges,
            timestamp: Utc::now().to_rfc3339(),
            event_type: Some("superchat".into()),
            event_label: Some(label),
            event_amount: amount,
            emotes,
        });
    }

    if item["liveChatPaidStickerRenderer"].is_object() {
        let renderer = &item["liveChatPaidStickerRenderer"];
        let author = renderer["authorName"]["simpleText"]
            .as_str()
            .unwrap_or("YouTubeUser")
            .to_string();
        let id = renderer["id"]
            .as_str()
            .map(|s| s.to_string())
            .unwrap_or_else(|| next_fallback_id(platform_tag));
        let amount = renderer["purchaseAmountText"]["simpleText"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string());
        let sticker_url = renderer["sticker"]["thumbnails"]
            .as_array()
            .and_then(|arr| arr.last())
            .and_then(|t| t["url"].as_str())
            .and_then(sanitize_emote_url);
        let mut emotes = Vec::new();
        let text = if let Some(url) = sticker_url {
            let code = ":super_sticker:".to_string();
            emotes.push(ChatEmote {
                code: code.clone(),
                url,
                is_sticker: true,
            });
            code
        } else {
            renderer["sticker"]["accessibility"]["accessibilityData"]["label"]
                .as_str()
                .filter(|s| !s.trim().is_empty())
                .map(|s| format!("Sent a Super Sticker ({s})"))
                .unwrap_or_else(|| "Sent a Super Sticker!".to_string())
        };
        let mut badges = extract_youtube_author_badges(renderer, platform_tag);
        badges.push("SUPERSTICKER".into());
        let label = match &amount {
            Some(a) => format!("SUPER STICKER • {a}"),
            None => "SUPER STICKER".to_string(),
        };
        return Some(ChatMessage {
            id,
            platform: platform_tag.into(),
            author,
            color: "#FACC15".into(),
            text,
            badges,
            timestamp: Utc::now().to_rfc3339(),
            event_type: Some("supersticker".into()),
            event_label: Some(label),
            event_amount: amount,
            emotes,
        });
    }

    if item["liveChatMembershipItemRenderer"].is_object() {
        let renderer = &item["liveChatMembershipItemRenderer"];
        let author = renderer["authorName"]["simpleText"]
            .as_str()
            .unwrap_or("YouTubeUser")
            .to_string();
        let id = renderer["id"]
            .as_str()
            .map(|s| s.to_string())
            .unwrap_or_else(|| next_fallback_id(platform_tag));
        let (header_primary, _) = parse_youtube_runs(&renderer["headerPrimaryText"]);
        let (header_sub, _) = parse_youtube_runs(&renderer["headerSubtext"]);
        let (msg_text, emotes) = parse_youtube_runs(&renderer["message"]);

        let label = if !header_primary.trim().is_empty() {
            header_primary.trim().to_uppercase()
        } else {
            "NEW MEMBER".to_string()
        };
        let text = if !msg_text.trim().is_empty() {
            msg_text.trim().to_string()
        } else if !header_sub.trim().is_empty() {
            header_sub.trim().to_string()
        } else if !header_primary.trim().is_empty() {
            header_primary.trim().to_string()
        } else {
            "Joined channel memberships!".to_string()
        };
        let mut badges = extract_youtube_author_badges(renderer, platform_tag);
        badges.push("MEMBER".into());
        return Some(ChatMessage {
            id,
            platform: platform_tag.into(),
            author,
            color: "#34D399".into(),
            text,
            badges,
            timestamp: Utc::now().to_rfc3339(),
            event_type: Some("membership".into()),
            event_label: Some(label),
            event_amount: None,
            emotes,
        });
    }

    if item["liveChatSponsorshipsGiftPurchaseAnnouncementRenderer"].is_object() {
        let renderer = &item["liveChatSponsorshipsGiftPurchaseAnnouncementRenderer"];
        let header = &renderer["header"]["liveChatSponsorshipsHeaderRenderer"];
        let author = header["authorName"]["simpleText"]
            .as_str()
            .unwrap_or("YouTubeUser")
            .to_string();
        let id = renderer["id"]
            .as_str()
            .map(|s| s.to_string())
            .unwrap_or_else(|| next_fallback_id(platform_tag));
        let (primary_text, emotes) = parse_youtube_runs(&header["primaryText"]);
        let text = if !primary_text.trim().is_empty() {
            primary_text.trim().to_string()
        } else {
            "Gifted channel memberships!".to_string()
        };
        let mut badges = extract_youtube_author_badges(header, platform_tag);
        badges.push("GIFT".into());
        return Some(ChatMessage {
            id,
            platform: platform_tag.into(),
            author,
            color: "#E879F9".into(),
            text,
            badges,
            timestamp: Utc::now().to_rfc3339(),
            event_type: Some("gift_membership".into()),
            event_label: Some("GIFTED MEMBERSHIPS".into()),
            event_amount: None,
            emotes,
        });
    }

    None
}

fn extract_between(haystack: &str, start: &str, end: &str) -> Option<String> {
    let s = haystack.find(start)? + start.len();
    let e = haystack[s..].find(end)?;
    Some(haystack[s..s + e].to_string())
}

async fn run_kick_chat(
    channel: String,
    explicit_chatroom_id: String,
    tx: broadcast::Sender<ChatMessage>,
    status: Arc<Mutex<ChatStatus>>,
) {
    const WS_CONNECT_TIMEOUT_SECS: u64 = 15;
    const IDLE_PING_SECS: u64 = 60;
    const PONG_TIMEOUT_SECS: u64 = 30;
    let ws_url =
        "wss://ws-us2.pusher.com/app/32cbd69e4b950bf97679?protocol=7&client=js&version=8.4.0&flash=false";

    let kick_redirect_policy = reqwest::redirect::Policy::custom(|attempt| {
        if attempt.previous().len() >= 3 {
            return attempt.error("Too many redirects from Kick API");
        }
        let url = attempt.url();
        let is_https = url.scheme() == "https";
        let host_ok = url.host_str().map(is_allowed_kick_host).unwrap_or(false);
        if is_https && host_ok {
            attempt.follow()
        } else {
            attempt.error("Blocked Kick redirect to untrusted host")
        }
    });

    let client = reqwest::Client::builder()
        .redirect(kick_redirect_policy)
        .timeout(std::time::Duration::from_secs(10))
        .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64)")
        .build()
        .unwrap_or_default();

    let mut resolved_chatroom_id: String = explicit_chatroom_id
        .chars()
        .filter(|c| c.is_ascii_digit())
        .collect();
    let mut retry_delay_secs: u64 = 3;

    loop {
        if resolved_chatroom_id.is_empty() {
            if channel.is_empty() {
                if let Ok(mut st) = status.lock() {
                    st.kick_connected = false;
                    st.last_error = Some(
                        "Kick: enter a valid Kick channel name or numeric Chatroom ID.".into(),
                    );
                }
                return;
            }
            let url = format!("https://kick.com/api/v2/channels/{channel}");
            let mut resolve_err: Option<String> = None;
            match client.get(&url).send().await {
                Ok(resp) => {
                    let status_code = resp.status();
                    if !status_code.is_success() {
                        resolve_err = Some(format!("HTTP {status_code}"));
                    } else {
                        match resp.json::<serde_json::Value>().await {
                            Ok(v) => {
                                if let Some(id) = v["chatroom"]["id"].as_u64() {
                                    resolved_chatroom_id = id.to_string();
                                } else {
                                    resolve_err = Some("missing chatroom ID in API response".into());
                                }
                            }
                            Err(e) => {
                                resolve_err = Some(format!("invalid API JSON ({e})"));
                            }
                        }
                    }
                }
                Err(e) => {
                    resolve_err = Some(e.to_string());
                }
            }

            if resolved_chatroom_id.is_empty() {
                let detail = resolve_err
                    .map(|r| format!(" ({r})"))
                    .unwrap_or_default();
                if let Ok(mut st) = status.lock() {
                    st.kick_connected = false;
                    st.last_error = Some(format!(
                        "Kick: could not auto-resolve chatroom ID for '{channel}'{detail} — retrying. Enter Kick Chatroom ID directly if blocked."
                    ));
                }
                tokio::time::sleep(std::time::Duration::from_secs(retry_delay_secs)).await;
                retry_delay_secs = (retry_delay_secs * 2).min(15);
                continue;
            }
        }

        let connect_res = tokio::time::timeout(
            std::time::Duration::from_secs(WS_CONNECT_TIMEOUT_SECS),
            tokio_tungstenite::connect_async(ws_url),
        )
        .await;

        match connect_res {
            Ok(Ok((mut ws, _))) => {
                let sub = serde_json::json!({
                    "event": "pusher:subscribe",
                    "data": {
                        "auth": "",
                        "channel": format!("chatrooms.{resolved_chatroom_id}.v2")
                    }
                });
                if ws.send(Message::Text(sub.to_string())).await.is_ok() {
                    retry_delay_secs = 3;
                    if let Ok(mut st) = status.lock() {
                        st.kick_connected = true;
                        st.last_error = None;
                    }

                    let mut awaiting_pong = false;
                    loop {
                        let wait_secs = if awaiting_pong {
                            PONG_TIMEOUT_SECS
                        } else {
                            IDLE_PING_SECS
                        };
                        match tokio::time::timeout(
                            std::time::Duration::from_secs(wait_secs),
                            ws.next(),
                        )
                        .await
                        {
                            Err(_) => {
                                if awaiting_pong {
                                    break;
                                }
                                awaiting_pong = true;
                                if ws
                                    .send(Message::Text(
                                        r#"{"event":"pusher:ping","data":{}}"#.into(),
                                    ))
                                    .await
                                    .is_err()
                                {
                                    break;
                                }
                            }
                            Ok(None) => break,
                            Ok(Some(item)) => {
                                awaiting_pong = false;
                                match item {
                                    Ok(Message::Text(raw)) => {
                                        if let Ok(ev) = serde_json::from_str::<serde_json::Value>(&raw) {
                                            let ev_name = ev["event"].as_str().unwrap_or("");
                                            if ev_name == "pusher:ping" {
                                                if ws
                                                    .send(Message::Text(
                                                        r#"{"event":"pusher:pong","data":{}}"#.into(),
                                                    ))
                                                    .await
                                                    .is_err()
                                                {
                                                    break;
                                                }
                                                continue;
                                            }
                                            if let Some(msg) = parse_kick_pusher_event(&ev) {
                                                let _ = tx.send(msg);
                                            }
                                        }
                                    }
                                    Ok(Message::Ping(p)) => {
                                        if ws.send(Message::Pong(p)).await.is_err() {
                                            break;
                                        }
                                    }
                                    Ok(Message::Close(_)) | Err(_) => break,
                                    _ => {}
                                }
                            }
                        }
                    }
                }
            }
            Ok(Err(e)) => {
                if let Ok(mut st) = status.lock() {
                    st.last_error = Some(format!("Kick WS error: {e}"));
                }
            }
            Err(_) => {
                if let Ok(mut st) = status.lock() {
                    st.last_error = Some("Kick WS connect timed out; retrying...".into());
                }
            }
        }

        if let Ok(mut st) = status.lock() {
            st.kick_connected = false;
        }
        tokio::time::sleep(std::time::Duration::from_secs(retry_delay_secs)).await;
        retry_delay_secs = (retry_delay_secs * 2).min(15);
    }
}

fn parse_kick_content_emotes(raw: &str) -> (String, Vec<ChatEmote>) {
    let mut out = String::with_capacity(raw.len());
    let mut emotes = Vec::new();
    let mut cursor = raw;

    while let Some(start) = cursor.find("[emote:") {
        out.push_str(&cursor[..start]);
        let after_prefix = &cursor[start + 7..];
        let Some(end_rel) = after_prefix.find(']') else {
            out.push_str(&cursor[start..]);
            cursor = "";
            break;
        };
        let inner = &after_prefix[..end_rel];
        if let Some((id, name)) = inner.split_once(':') {
            let valid_id = !id.is_empty()
                && id.len() <= 16
                && id.bytes().all(|b| b.is_ascii_digit());
            let valid_name = !name.is_empty()
                && name.len() <= 64
                && !name.chars().any(|c| c.is_whitespace() || c == '[' || c == ']');
            if valid_id && valid_name {
                if out.chars().last().map(|c| !c.is_whitespace()).unwrap_or(false) {
                    out.push(' ');
                }
                out.push_str(name);
                let next_rest = &after_prefix[end_rel + 1..];
                if next_rest
                    .chars()
                    .next()
                    .map(|c| !c.is_whitespace())
                    .unwrap_or(false)
                {
                    out.push(' ');
                }
                push_unique_emote(
                    &mut emotes,
                    ChatEmote {
                        code: name.to_string(),
                        url: format!("https://files.kick.com/emotes/{id}/fullsize"),
                        is_sticker: false,
                    },
                );
                cursor = next_rest;
                continue;
            }
        }
        out.push_str(&cursor[start..start + 7 + end_rel + 1]);
        cursor = &after_prefix[end_rel + 1..];
    }
    out.push_str(cursor);
    (out.trim().to_string(), emotes)
}

fn parse_kick_pusher_event(ev: &serde_json::Value) -> Option<ChatMessage> {
    let ev_name = ev["event"].as_str().unwrap_or("");
    let data_str = ev["data"].as_str()?;
    let data: serde_json::Value = serde_json::from_str(data_str).ok()?;

    match ev_name {
        "App\\Events\\ChatMessageEvent" => {
            let author = data["sender"]["username"]
                .as_str()
                .unwrap_or("KickUser")
                .to_string();
            let color =
                sanitize_hex_color(data["sender"]["identity"]["color"].as_str(), "#53FC18");
            let raw_content = data["content"].as_str().unwrap_or("");
            let (text, emotes) = parse_kick_content_emotes(raw_content);
            if text.is_empty() {
                return None;
            }
            let id = data["id"]
                .as_str()
                .map(|s| s.to_string())
                .unwrap_or_else(|| next_fallback_id("kick"));
            let mut badges = vec!["KICK".into()];
            if let Some(arr) = data["sender"]["identity"]["badges"].as_array() {
                for b in arr {
                    if let Some(t) = b["type"].as_str() {
                        match t {
                            "broadcaster" => badges.push("broadcaster".into()),
                            "moderator" => badges.push("moderator".into()),
                            "vip" => badges.push("vip".into()),
                            "subscriber" => badges.push("subscriber".into()),
                            _ => {}
                        }
                    }
                }
            }
            Some(ChatMessage {
                id,
                platform: "kick".into(),
                author,
                color,
                text,
                badges,
                timestamp: Utc::now().to_rfc3339(),
                event_type: None,
                event_label: None,
                event_amount: None,
                emotes,
            })
        }
        "App\\Events\\SubscriptionEvent" => {
            let author = data["username"]
                .as_str()
                .filter(|s| !s.is_empty())
                .unwrap_or("KickUser")
                .to_string();
            let months = data["months"].as_u64().unwrap_or(1).max(1);
            let label = if months > 1 {
                format!("KICK RESUB • {months} MO")
            } else {
                "KICK SUB".to_string()
            };
            let text = if months > 1 {
                format!("subscribed for {months} months!")
            } else {
                "just subscribed to the channel!".to_string()
            };
            Some(ChatMessage {
                id: next_fallback_id("kick-sub"),
                platform: "kick".into(),
                author,
                color: "#34D399".into(),
                text,
                badges: vec!["KICK".into(), "SUB".into()],
                timestamp: Utc::now().to_rfc3339(),
                event_type: Some("sub".into()),
                event_label: Some(label),
                event_amount: Some(format!("{months} mo")),
                emotes: Vec::new(),
            })
        }
        "App\\Events\\GiftedSubscriptionsEvent" => {
            let author = data["gifter_username"]
                .as_str()
                .filter(|s| !s.is_empty())
                .unwrap_or("KickUser")
                .to_string();
            let count = data["gifted_usernames"]
                .as_array()
                .map(|a| a.len())
                .unwrap_or(1)
                .max(1);
            let label = if count == 1 {
                "GIFTED 1 SUB".to_string()
            } else {
                format!("GIFTED {count} SUBS")
            };
            let text = format!(
                "gifted {count} subscription{} to the channel!",
                if count == 1 { "" } else { "s" }
            );
            Some(ChatMessage {
                id: next_fallback_id("kick-gift"),
                platform: "kick".into(),
                author,
                color: "#E879F9".into(),
                text,
                badges: vec!["KICK".into(), "GIFT".into()],
                timestamp: Utc::now().to_rfc3339(),
                event_type: Some("gift_sub".into()),
                event_label: Some(label),
                event_amount: Some(format!("{count} Subs")),
                emotes: Vec::new(),
            })
        }
        "App\\Events\\StreamHostEvent" | "App\\Events\\ChatroomHostEvent" => {
            let author = data["host_username"]
                .as_str()
                .filter(|s| !s.is_empty())
                .unwrap_or("KickStreamer")
                .to_string();
            let viewers = data["number_viewers"].as_u64().unwrap_or(1);
            let optional_msg = data["optional_message"]
                .as_str()
                .map(str::trim)
                .unwrap_or("");
            let text = if !optional_msg.is_empty() {
                optional_msg.to_string()
            } else {
                format!("hosted the stream with {viewers} viewers!")
            };
            Some(ChatMessage {
                id: next_fallback_id("kick-host"),
                platform: "kick".into(),
                author,
                color: "#38BDF8".into(),
                text,
                badges: vec!["KICK".into(), "RAID".into()],
                timestamp: Utc::now().to_rfc3339(),
                event_type: Some("raid".into()),
                event_label: Some(format!("HOST • {viewers} VIEWERS")),
                event_amount: Some(format!("{viewers} Viewers")),
                emotes: Vec::new(),
            })
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn youtube_url_validator_rejects_spoofed_hosts() {
        assert_eq!(
            build_youtube_target_url("https://evil.example/youtube.com/watch?v=abc12345678"),
            ""
        );
        assert_eq!(
            build_youtube_target_url("http://127.0.0.1:8080/youtube.com/live"),
            ""
        );
        assert_eq!(
            build_youtube_target_url("https://youtube.com@evil.example/live"),
            ""
        );
        assert_eq!(
            build_youtube_target_url("https://www.youtube.com/@MyChannel"),
            "https://www.youtube.com/@MyChannel/live"
        );
        assert_eq!(
            build_youtube_target_url("https://www.youtube.com/@MyChannel?si=share123"),
            "https://www.youtube.com/@MyChannel/live"
        );
        assert_eq!(
            build_youtube_target_url("http://youtu.be/dQw4w9WgXcQ"),
            "https://youtu.be/dQw4w9WgXcQ"
        );
        assert_eq!(
            build_youtube_target_url("dQw4w9WgXcQ"),
            "https://www.youtube.com/watch?v=dQw4w9WgXcQ"
        );
    }

    #[test]
    fn twitch_parser_falls_back_to_irc_login_when_display_name_blank() {
        let line = "@badge-info=;badges=moderator/1;color=#00FF7F;display-name=;id=msg-1 :coolviewer!coolviewer@coolviewer.tmi.twitch.tv PRIVMSG #streamer :gg wp!";
        let parsed = parse_twitch_privmsg(line).expect("should parse valid PRIVMSG");
        assert_eq!(parsed.author, "coolviewer");
        assert_eq!(parsed.text, "gg wp!");
        assert_eq!(parsed.badges, vec!["moderator".to_string()]);

        let blank_line = "@badge-info=;badges=;color=#FFFFFF;display-name=User;id=msg-2 :user!user@user.tmi.twitch.tv PRIVMSG #streamer :   ";
        assert!(parse_twitch_privmsg(blank_line).is_none());
    }

    #[test]
    fn twitch_parser_extracts_emotes_bits_and_usernotice_alerts() {
        let bits_line = "@badges=subscriber/6;bits=500;color=#FF00FF;display-name=Ace;emotes=25:10-14;id=b1 :ace!ace@ace.tmi.twitch.tv PRIVMSG #demo :Cheer500 🔥Kappa";
        let bits_msg = parse_twitch_irc_line(bits_line).expect("bits msg");
        assert_eq!(bits_msg.event_type.as_deref(), Some("bits"));
        assert_eq!(bits_msg.event_label.as_deref(), Some("CHEER • 500 BITS"));
        assert_eq!(bits_msg.emotes.len(), 1);
        assert_eq!(bits_msg.emotes[0].code, "Kappa");
        assert!(bits_msg.emotes[0].url.contains("static-cdn.jtvnw.net/emoticons/v2/25/"));

        let resub_line = "@badges=subscriber/12;color=#00FF00;display-name=LoyalFan;id=r1;msg-id=resub;msg-param-cumulative-months=12;system-msg=LoyalFan\\ssubscribed\\sfor\\s12\\smonths! :tmi.twitch.tv USERNOTICE #demo :Love the stream!";
        let resub = parse_twitch_irc_line(resub_line).expect("resub msg");
        assert_eq!(resub.event_type.as_deref(), Some("sub"));
        assert_eq!(resub.event_label.as_deref(), Some("RESUB • 12 MO"));
        assert_eq!(resub.text, "Love the stream!");

        let raid_line = "@display-name=RaiderPro;id=raid1;msg-id=raid;msg-param-viewerCount=42;system-msg=42\\sraiders\\sfrom\\sRaiderPro\\shave\\sjoined! :tmi.twitch.tv USERNOTICE #demo";
        let raid = parse_twitch_irc_line(raid_line).expect("raid msg");
        assert_eq!(raid.event_type.as_deref(), Some("raid"));
        assert_eq!(raid.event_label.as_deref(), Some("RAID • 42 VIEWERS"));
        assert_eq!(raid.text, "42 raiders from RaiderPro have joined!");
    }

    #[test]
    fn youtube_parser_handles_unicode_custom_emojis_stickers_and_memberships() {
        let chat_act = serde_json::json!({
            "addChatItemAction": {
                "item": {
                    "liveChatTextMessageRenderer": {
                        "id": "yt-1",
                        "authorName": { "simpleText": "Maya" },
                        "message": {
                            "runs": [
                                { "text": "Hype " },
                                { "emoji": { "emojiId": "🔥", "shortcuts": [":fire:"], "isCustomEmoji": false } },
                                { "text": " " },
                                {
                                    "emoji": {
                                        "emojiId": "UC123/em1",
                                        "shortcuts": [":gg_wave:"],
                                        "isCustomEmoji": true,
                                        "image": { "thumbnails": [{ "url": "https://yt3.ggpht.com/abc=w48-h48" }] }
                                    }
                                }
                            ]
                        }
                    }
                }
            }
        });
        let msg = parse_youtube_chat_action(&chat_act, "yt-h").expect("yt msg");
        assert_eq!(msg.text, "Hype 🔥 :gg_wave:");
        assert_eq!(msg.emotes.len(), 1);
        assert_eq!(msg.emotes[0].code, ":gg_wave:");
        assert_eq!(msg.emotes[0].url, "https://yt3.ggpht.com/abc=w48-h48");

        let sticker_act = serde_json::json!({
            "addChatItemAction": {
                "item": {
                    "liveChatPaidStickerRenderer": {
                        "id": "yt-st-1",
                        "authorName": { "simpleText": "Supporter" },
                        "purchaseAmountText": { "simpleText": "$4.99" },
                        "sticker": { "thumbnails": [{ "url": "//lh3.googleusercontent.com/sticker1" }] }
                    }
                }
            }
        });
        let st_msg = parse_youtube_chat_action(&sticker_act, "yt-h").expect("sticker msg");
        assert_eq!(st_msg.event_type.as_deref(), Some("supersticker"));
        assert_eq!(st_msg.event_label.as_deref(), Some("SUPER STICKER • $4.99"));
        assert_eq!(st_msg.emotes.len(), 1);
        assert!(st_msg.emotes[0].is_sticker);
        assert_eq!(st_msg.emotes[0].url, "https://lh3.googleusercontent.com/sticker1");

        let gift_act = serde_json::json!({
            "addChatItemAction": {
                "item": {
                    "liveChatSponsorshipsGiftPurchaseAnnouncementRenderer": {
                        "id": "yt-gift-1",
                        "header": {
                            "liveChatSponsorshipsHeaderRenderer": {
                                "authorName": { "simpleText": "GenerousViewer" },
                                "primaryText": { "runs": [{ "text": "Gifted 5 Channel memberships" }] }
                            }
                        }
                    }
                }
            }
        });
        let g_msg = parse_youtube_chat_action(&gift_act, "yt-v").expect("gift msg");
        assert_eq!(g_msg.event_type.as_deref(), Some("gift_membership"));
        assert_eq!(g_msg.text, "Gifted 5 Channel memberships");
    }

    #[test]
    fn kick_parser_extracts_emotes_and_subscription_events() {
        let chat_ev = serde_json::json!({
            "event": "App\\Events\\ChatMessageEvent",
            "data": "{\"id\":\"k1\",\"content\":\"yo [emote:37226:KEKW][emote:37226:KEKW]\",\"sender\":{\"username\":\"KickFan\",\"identity\":{\"color\":\"#53FC18\",\"badges\":[{\"type\":\"moderator\"}]}}}"
        });
        let msg = parse_kick_pusher_event(&chat_ev).expect("kick chat");
        assert_eq!(msg.text, "yo KEKW KEKW");
        assert_eq!(msg.emotes.len(), 1);
        assert_eq!(msg.emotes[0].url, "https://files.kick.com/emotes/37226/fullsize");
        assert!(msg.badges.contains(&"moderator".to_string()));

        let gift_ev = serde_json::json!({
            "event": "App\\Events\\GiftedSubscriptionsEvent",
            "data": "{\"gifter_username\":\"BigGifter\",\"gifted_usernames\":[\"a\",\"b\",\"c\"]}"
        });
        let g_msg = parse_kick_pusher_event(&gift_ev).expect("kick gift");
        assert_eq!(g_msg.event_type.as_deref(), Some("gift_sub"));
        assert_eq!(g_msg.event_label.as_deref(), Some("GIFTED 3 SUBS"));
    }

    #[test]
    fn sanitizes_untrusted_chat_colors_emote_urls_and_kick_redirect_hosts() {
        let injected = "@badge-info=;badges=;color=red;background:url(https://evil.example);display-name=Mallory;id=msg-3 :m!m@m.tmi.twitch.tv PRIVMSG #streamer :hi";
        let parsed = parse_twitch_privmsg(injected).expect("should parse message");
        assert_eq!(parsed.color, "#9146FF");

        assert_eq!(sanitize_hex_color(Some("#00FF7F"), "#9146FF"), "#00FF7F");
        assert_eq!(sanitize_hex_color(Some("#abc"), "#9146FF"), "#abc");
        assert_eq!(sanitize_hex_color(Some("javascript:alert(1)"), "#53FC18"), "#53FC18");
        assert_eq!(sanitize_hex_color(Some("#12345678"), "#53FC18"), "#53FC18");

        assert!(sanitize_emote_url("https://yt3.ggpht.com/emote.png").is_some());
        assert!(sanitize_emote_url("javascript:alert(1)").is_none());
        assert!(sanitize_emote_url("https://evil.example/emote.png").is_none());

        assert!(is_allowed_kick_host("kick.com"));
        assert!(is_allowed_kick_host("www.kick.com"));
        assert!(!is_allowed_kick_host("kick.com.evil.example"));
        assert!(!is_allowed_kick_host("127.0.0.1"));
    }

    #[test]
    fn youtube_url_builder_strips_query_and_fragment_from_schemeless_inputs() {
        assert_eq!(
            build_youtube_target_url("youtube.com/@MyChannel/live?si=abc123#top"),
            "https://www.youtube.com/@MyChannel/live"
        );
        assert_eq!(
            build_youtube_target_url("@MyChannel/live?si=abc123"),
            "https://www.youtube.com/@MyChannel/live"
        );
        assert_eq!(
            build_youtube_target_url("youtube.com/watch?v=dQw4w9WgXcQ#t=10"),
            "https://www.youtube.com/watch?v=dQw4w9WgXcQ"
        );
    }

    #[test]
    fn twitch_parser_unescapes_ircv3_display_names_and_deduplicates_recent_messages() {
        let priv_line = "@display-name=Cool\\sViewer\\:1;id=esc-1 :cool!cool@cool.tmi.twitch.tv PRIVMSG #demo :hello!";
        let parsed = parse_twitch_irc_line(priv_line).expect("escaped display name");
        assert_eq!(parsed.author, "Cool Viewer;1");

        let gift_line = "@display-name=Gift\\sBoss;id=esc-2;msg-id=subgift;msg-param-recipient-display-name=Lucky\\sFan :tmi.twitch.tv USERNOTICE #demo";
        let gift = parse_twitch_irc_line(gift_line).expect("gift alert");
        assert_eq!(gift.author, "Gift Boss");
        assert_eq!(gift.text, "gifted a subscription to Lucky Fan!");

        let agg = ChatAggregator::new();
        assert!(agg.record_recent(parsed.clone()));
        assert!(!agg.record_recent(parsed));
    }
}

fn sanitize_hex_color(raw: Option<&str>, fallback: &str) -> String {
    if let Some(s) = raw.map(str::trim) {
        let bytes = s.as_bytes();
        if (bytes.len() == 4 || bytes.len() == 7)
            && bytes[0] == b'#'
            && bytes[1..].iter().all(|b| b.is_ascii_hexdigit())
        {
            return s.to_string();
        }
    }
    fallback.to_string()
}

fn is_allowed_kick_host(host: &str) -> bool {
    let h = host.to_ascii_lowercase();
    h == "kick.com" || h.ends_with(".kick.com")
}
