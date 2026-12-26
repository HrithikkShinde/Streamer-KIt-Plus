use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};
use tokio::sync::broadcast;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct NowPlayingInfo {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub source_app: String,
    pub platform: String, // "spotify", "ytmusic", "other"
    pub is_playing: bool,
    pub position_secs: f64,
    pub duration_secs: f64,
    pub thumbnail_data_url: Option<String>,
}

impl Default for NowPlayingInfo {
    fn default() -> Self {
        Self {
            title: "Nothing Playing".into(),
            artist: "Play Spotify or YouTube Music".into(),
            album: String::new(),
            source_app: String::new(),
            platform: "other".into(),
            is_playing: false,
            position_secs: 0.0,
            duration_secs: 0.0,
            thumbnail_data_url: None,
        }
    }
}

fn default_filter_mode() -> String {
    "all".into()
}
fn default_theme() -> String {
    "glass".into()
}
fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct MediaConfig {
    #[serde(default = "default_filter_mode")]
    pub filter_mode: String, // "all" | "music_only" | "spotify" | "ytmusic"
    #[serde(default = "default_theme")]
    pub theme: String, // "glass" | "pill" | "vinyl"
    #[serde(default)]
    pub hide_when_paused: bool,
    #[serde(default = "default_true")]
    pub show_progress: bool,
    #[serde(default = "default_true")]
    pub show_platform_badge: bool,
}

impl Default for MediaConfig {
    fn default() -> Self {
        Self {
            filter_mode: "all".into(),
            theme: "glass".into(),
            hide_when_paused: false,
            show_progress: true,
            show_platform_badge: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MediaOverlayPayload {
    pub info: NowPlayingInfo,
    pub config: MediaConfig,
}

fn media_config_path() -> PathBuf {
    crate::settings::resolve_config_path("streamer_kit_media.json")
}

pub fn sanitize_media_config(cfg: &mut MediaConfig) {
    cfg.filter_mode = match cfg.filter_mode.trim().to_ascii_lowercase().as_str() {
        "music_only" => "music_only".into(),
        "spotify" => "spotify".into(),
        "ytmusic" => "ytmusic".into(),
        _ => "all".into(),
    };
    cfg.theme = match cfg.theme.trim().to_ascii_lowercase().as_str() {
        "pill" => "pill".into(),
        "vinyl" => "vinyl".into(),
        _ => "glass".into(),
    };
}

fn matches_filter_mode(platform: &str, filter_mode: &str) -> bool {
    match filter_mode {
        "spotify" => platform == "spotify",
        "ytmusic" => platform == "ytmusic",
        "music_only" => platform == "spotify" || platform == "ytmusic",
        _ => true,
    }
}

pub struct MediaMonitor {
    pub current: Arc<Mutex<NowPlayingInfo>>,
    pub tx: broadcast::Sender<NowPlayingInfo>,
    pub overlay_tx: broadcast::Sender<MediaOverlayPayload>,
    pub config: Arc<Mutex<MediaConfig>>,
    shutdown: Arc<AtomicBool>,
    polling_started: Arc<AtomicBool>,
}

impl MediaMonitor {
    pub fn new() -> Self {
        let (tx, _) = broadcast::channel(32);
        let (overlay_tx, _) = broadcast::channel(32);
        let mut loaded_cfg = fs::read_to_string(media_config_path())
            .ok()
            .and_then(|s| serde_json::from_str::<MediaConfig>(&s).ok())
            .unwrap_or_default();
        sanitize_media_config(&mut loaded_cfg);

        Self {
            current: Arc::new(Mutex::new(NowPlayingInfo::default())),
            tx,
            overlay_tx,
            config: Arc::new(Mutex::new(loaded_cfg)),
            shutdown: Arc::new(AtomicBool::new(false)),
            polling_started: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn get_config(&self) -> MediaConfig {
        self.config.lock().map(|g| g.clone()).unwrap_or_default()
    }

    pub fn update_config(&self, mut next: MediaConfig) -> MediaConfig {
        sanitize_media_config(&mut next);
        if let Ok(mut g) = self.config.lock() {
            *g = next.clone();
        }
        if let Err(e) = crate::settings::atomic_write_json(&media_config_path(), &next) {
            eprintln!("[StreamerKit] {e}");
        }
        let info = {
            let mut cur = self.current.lock().unwrap_or_else(|e| e.into_inner());
            if !matches_filter_mode(&cur.platform, &next.filter_mode) {
                *cur = NowPlayingInfo::default();
            }
            cur.clone()
        };
        let _ = self.tx.send(info.clone());
        let _ = self.overlay_tx.send(MediaOverlayPayload {
            info,
            config: next.clone(),
        });
        next
    }

    pub fn set_filter_mode(&self, mode: String) {
        let mut cfg = self.get_config();
        cfg.filter_mode = mode;
        self.update_config(cfg);
    }

    pub fn get_current(&self) -> NowPlayingInfo {
        self.current.lock().map(|g| g.clone()).unwrap_or_default()
    }

    pub fn get_overlay_payload(&self) -> MediaOverlayPayload {
        MediaOverlayPayload {
            info: self.get_current(),
            config: self.get_config(),
        }
    }

    pub fn start_polling(&self) {
        if self
            .polling_started
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return;
        }
        self.shutdown.store(false, Ordering::SeqCst);
        let current = self.current.clone();
        let tx = self.tx.clone();
        let overlay_tx = self.overlay_tx.clone();
        let config = self.config.clone();
        let shutdown = self.shutdown.clone();
        let polling_started = self.polling_started.clone();

        std::thread::spawn(move || {
            struct PollingGuard(Arc<AtomicBool>);
            impl Drop for PollingGuard {
                fn drop(&mut self) {
                    self.0.store(false, Ordering::SeqCst);
                }
            }
            let _guard = PollingGuard(polling_started);
            run_media_poll_loop(current, tx, overlay_tx, config, shutdown);
        });
    }

    pub fn stop_polling(&self) {
        self.shutdown.store(true, Ordering::SeqCst);
    }
}

/// Computes normalized `(position_secs, duration_secs)` from Windows GSMTC 100ns ticks,
/// properly subtracting non-zero `StartTime` offsets used by browser/live streams.
pub fn compute_timeline_secs(start_100ns: i64, pos_100ns: i64, end_100ns: i64) -> (f64, f64) {
    let start = start_100ns.max(0) as f64 / 10_000_000.0;
    let end = end_100ns.max(0) as f64 / 10_000_000.0;
    let pos = pos_100ns.max(0) as f64 / 10_000_000.0;
    let duration = (end - start).max(0.0);
    let relative_pos = (pos - start).max(0.0);
    let clamped_pos = if duration > 0.0 {
        relative_pos.min(duration)
    } else {
        relative_pos
    };
    (clamped_pos, duration)
}

fn classify_platform(app_id: &str, title: &str, artist: &str, album: &str) -> String {
    let lower_app = app_id.to_lowercase();
    if lower_app.contains("spotify") {
        return "spotify".into();
    }
    if lower_app.contains("music.youtube")
        || lower_app.contains("ytmusic")
        || lower_app.contains("youtube music")
        || lower_app.contains("th-ch.youtube-music")
    {
        return "ytmusic".into();
    }

    let is_browser = lower_app.contains("chrome")
        || lower_app.contains("msedge")
        || lower_app.contains("brave")
        || lower_app.contains("firefox")
        || lower_app.contains("opera")
        || lower_app.contains("vivaldi");

    if is_browser {
        let lower_title = title.to_lowercase();
        let lower_artist = artist.to_lowercase();
        let lower_album = album.to_lowercase();
        let non_music_video = lower_artist.contains("twitch")
            || lower_title.contains("twitch")
            || lower_artist.contains("netflix")
            || lower_title.contains("netflix")
            || lower_artist.contains("kick")
            || lower_artist.contains("disney+")
            || lower_artist.contains("prime video")
            || lower_artist.contains("crunchyroll")
            || lower_artist.contains("tiktok")
            || lower_artist.contains("vimeo")
            || lower_album.contains("podcast")
            || lower_album.contains("youtube.com");

        let explicit_yt_music = lower_artist.contains("youtube music")
            || lower_title.contains("youtube music")
            || lower_album.contains("youtube music")
            || lower_artist.ends_with(" - topic");

        // YouTube Music sets a real album title alongside an artist name (without raw URLs/domain names)
        let likely_music_album = !lower_album.trim().is_empty()
            && !lower_artist.trim().is_empty()
            && !lower_album.contains("http://")
            && !lower_album.contains("https://")
            && !lower_album.contains(".com");

        if !non_music_video && (explicit_yt_music || likely_music_album) {
            return "ytmusic".into();
        }
    }

    "other".into()
}

#[cfg(windows)]
fn run_media_poll_loop(
    current: Arc<Mutex<NowPlayingInfo>>,
    tx: broadcast::Sender<NowPlayingInfo>,
    overlay_tx: broadcast::Sender<MediaOverlayPayload>,
    config: Arc<Mutex<MediaConfig>>,
    shutdown: Arc<AtomicBool>,
) {
    use windows::Media::Control::GlobalSystemMediaTransportControlsSessionManager;
    use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};

    struct ComGuard(bool);
    impl Drop for ComGuard {
        fn drop(&mut self) {
            if self.0 {
                unsafe {
                    CoUninitialize();
                }
            }
        }
    }

    let _com = unsafe { ComGuard(CoInitializeEx(None, COINIT_MULTITHREADED).is_ok()) };
    let mut cached_manager: Option<GlobalSystemMediaTransportControlsSessionManager> = None;
    let mut last_key = String::new();
    let mut cached_thumb: Option<String> = None;

    let mut last_broadcast_pos_secs: f64 = 0.0;
    let mut last_broadcast_at = std::time::Instant::now();

    while !shutdown.load(Ordering::Relaxed) {
        let cfg = config
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();

        if cached_manager.is_none() {
            cached_manager = GlobalSystemMediaTransportControlsSessionManager::RequestAsync()
                .ok()
                .and_then(|op| op.get().ok());
        }

        if let Some(ref manager) = cached_manager {
            match poll_gsmtc(manager, &cfg.filter_mode, &last_key, &cached_thumb) {
                Some(mut info) => {
                    let key = format!("{}|{}|{}", info.source_app, info.title, info.artist);
                    if key != last_key {
                        last_key = key;
                        cached_thumb = info.thumbnail_data_url.clone();
                    } else if info.thumbnail_data_url.is_none() {
                        info.thumbnail_data_url = cached_thumb.clone();
                    }

                    let should_broadcast = {
                        let mut cur = current.lock().unwrap_or_else(|e| e.into_inner());
                        let meta_changed = cur.title != info.title
                            || cur.artist != info.artist
                            || cur.album != info.album
                            || cur.source_app != info.source_app
                            || cur.platform != info.platform
                            || cur.is_playing != info.is_playing
                            || (cur.duration_secs - info.duration_secs).abs() > 0.5
                            || cur.thumbnail_data_url != info.thumbnail_data_url;

                        // Client UI & OBS overlay already tick progress smoothly every 1s while playing.
                        // Only re-broadcast the full payload (including album art) when metadata/state
                        // changes or the user scrubs/seeks by >2.5s, instead of every 800ms!
                        let elapsed = last_broadcast_at.elapsed().as_secs_f64();
                        let expected_pos = if info.is_playing {
                            last_broadcast_pos_secs + elapsed
                        } else {
                            last_broadcast_pos_secs
                        };
                        let seeked = (info.position_secs - expected_pos).abs() > 2.5;
                        let periodic_resync = info.is_playing && elapsed >= 15.0;

                        *cur = info.clone();
                        meta_changed || seeked || periodic_resync
                    };
                    if should_broadcast {
                        last_broadcast_pos_secs = info.position_secs;
                        last_broadcast_at = std::time::Instant::now();
                        let _ = tx.send(info.clone());
                        let _ = overlay_tx.send(MediaOverlayPayload {
                            info,
                            config: cfg,
                        });
                    }
                }
                None => {
                    // Re-acquire manager on next tick if WinRT session manager became stale
                    cached_manager = None;
                }
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(800));
    }
}

#[cfg(windows)]
fn poll_gsmtc(
    manager: &windows::Media::Control::GlobalSystemMediaTransportControlsSessionManager,
    filter_mode: &str,
    last_key: &str,
    cached_thumb: &Option<String>,
) -> Option<NowPlayingInfo> {
    use base64::Engine;
    use windows::Media::Control::GlobalSystemMediaTransportControlsSessionPlaybackStatus;
    use windows::Storage::Streams::DataReader;

    let sessions = manager.GetSessions().ok()?;
    let mut chosen = None;

    for i in 0..sessions.Size().ok()? {
        let Ok(s) = sessions.GetAt(i) else { continue };
        let app_id = s
            .SourceAppUserModelId()
            .map(|h| h.to_string())
            .unwrap_or_default();

        let Ok(props) = s.TryGetMediaPropertiesAsync().and_then(|op| op.get()) else {
            continue;
        };
        let title = props.Title().map(|h| h.to_string()).unwrap_or_default();
        let artist = props.Artist().map(|h| h.to_string()).unwrap_or_default();
        let album = props.AlbumTitle().map(|h| h.to_string()).unwrap_or_default();

        let platform = classify_platform(&app_id, &title, &artist, &album);

        let matches_filter = match filter_mode {
            "spotify" => platform == "spotify",
            "ytmusic" => platform == "ytmusic",
            "music_only" => platform == "spotify" || platform == "ytmusic",
            _ => true,
        };
        if !matches_filter {
            continue;
        }

        let is_playing = s
            .GetPlaybackInfo()
            .and_then(|pi| pi.PlaybackStatus())
            .map(|st| st == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing)
            .unwrap_or(false);

        if is_playing {
            chosen = Some((s, props, app_id, platform, title, artist, album, true));
            break;
        }
        if chosen.is_none() {
            chosen = Some((s, props, app_id, platform, title, artist, album, false));
        }
    }

    let (session, props, app_id, platform, title, artist, album, is_playing) = match chosen {
        Some(c) => c,
        None => return Some(NowPlayingInfo::default()),
    };

    let (position_secs, duration_secs) = session
        .GetTimelineProperties()
        .map(|tl| {
            let start = tl.StartTime().map(|d| d.Duration).unwrap_or(0);
            let pos = tl.Position().map(|d| d.Duration).unwrap_or(0);
            let end = tl.EndTime().map(|d| d.Duration).unwrap_or(0);
            compute_timeline_secs(start, pos, end)
        })
        .unwrap_or((0.0, 0.0));

    let display_title = if title.is_empty() {
        "Unknown Track".to_string()
    } else {
        title
    };
    let key = format!("{app_id}|{display_title}|{artist}");
    let thumbnail_data_url = if key == last_key && cached_thumb.is_some() {
        cached_thumb.clone()
    } else if let Ok(thumb_ref) = props.Thumbnail() {
        thumb_ref
            .OpenReadAsync()
            .ok()
            .and_then(|op| op.get().ok())
            .and_then(|stream| {
                let size_u64 = stream.Size().ok()?;
                if size_u64 == 0 || size_u64 > 5_000_000 {
                    return None;
                }
                let size = size_u64 as u32;
                let raw_ct = stream
                    .ContentType()
                    .map(|h| h.to_string())
                    .unwrap_or_default();
                let base_ct = raw_ct
                    .split(';')
                    .next()
                    .unwrap_or("")
                    .trim()
                    .to_ascii_lowercase();
                let content_type = match base_ct.as_str() {
                    "image/png" | "image/jpeg" | "image/webp" | "image/gif" | "image/bmp" => {
                        base_ct.as_str()
                    }
                    "image/jpg" => "image/jpeg",
                    _ => "image/png",
                };
                let reader = DataReader::CreateDataReader(&stream).ok()?;
                let loaded = reader.LoadAsync(size).ok()?.get().ok()?;
                if loaded == 0 || loaded > size {
                    return None;
                }
                let mut bytes = vec![0u8; loaded as usize];
                reader.ReadBytes(&mut bytes).ok()?;
                let b64 = base64::engine::general_purpose::STANDARD.encode(&bytes);
                Some(format!("data:{content_type};base64,{b64}"))
            })
    } else {
        None
    };

    Some(NowPlayingInfo {
        title: display_title,
        artist,
        album,
        source_app: app_id,
        platform,
        is_playing,
        position_secs,
        duration_secs,
        thumbnail_data_url,
    })
}

pub fn normalize_mpris_timeline_secs(pos_us: i64, len_us: i64) -> (f64, f64) {
    let duration_secs = if len_us > 0 {
        (len_us as f64 / 1_000_000.0).max(0.0)
    } else {
        0.0
    };
    let mut position_secs = if pos_us > 0 {
        pos_us as f64 / 1_000_000.0
    } else {
        0.0
    };
    if duration_secs > 0.0 {
        position_secs = position_secs.clamp(0.0, duration_secs);
    }
    (position_secs, duration_secs)
}

#[cfg(target_os = "linux")]
fn load_mpris_art_data_url(art_url: &str) -> Option<String> {
    use base64::Engine as _;
    const MAX_ART_BYTES: usize = 2 * 1024 * 1024;

    let trimmed = art_url.trim();
    let raw_path = trimmed.strip_prefix("file://")?;
    if raw_path.is_empty() || raw_path.contains('\0') {
        return None;
    }
    // Simple percent-decoding for spaces (%20) in local cover art paths
    let decoded = raw_path.replace("%20", " ");
    let path = std::path::Path::new(&decoded);
    if !path.is_absolute()
        || path
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return None;
    }
    let meta = fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() == 0 || meta.len() as usize > MAX_ART_BYTES {
        return None;
    }
    let bytes = fs::read(path).ok()?;
    if bytes.is_empty() || bytes.len() > MAX_ART_BYTES {
        return None;
    }
    let content_type = if bytes.starts_with(&[0x89, 0x50, 0x4E, 0x47]) {
        "image/png"
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        "image/jpeg"
    } else if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        "image/webp"
    } else {
        return None;
    };
    let b64 = base64::engine::general_purpose::STANDARD.encode(&bytes);
    Some(format!("data:{content_type};base64,{b64}"))
}

#[cfg(target_os = "linux")]
fn poll_mpris_once(
    conn: &dbus::blocking::Connection,
    filter_mode: &str,
    last_key: &str,
    cached_thumb: &Option<String>,
) -> Option<NowPlayingInfo> {
    use dbus::arg::{PropMap, RefArg};
    use dbus::blocking::stdintf::org_freedesktop_dbus::Properties;
    use std::time::Duration;

    let timeout = Duration::from_millis(400);
    let dbus_proxy = conn.with_proxy("org.freedesktop.DBus", "/org/freedesktop/DBus", timeout);
    let (names,): (Vec<String>,) = dbus_proxy
        .method_call("org.freedesktop.DBus", "ListNames", ())
        .ok()?;

    let mut best_paused: Option<NowPlayingInfo> = None;

    for bus_name in names
        .into_iter()
        .filter(|n| n.starts_with("org.mpris.MediaPlayer2."))
    {
        let proxy = conn.with_proxy(&bus_name, "/org/mpris/MediaPlayer2", timeout);
        let status: String = proxy
            .get("org.mpris.MediaPlayer2.Player", "PlaybackStatus")
            .unwrap_or_default();
        let is_playing = status.eq_ignore_ascii_case("playing");
        if !is_playing && !status.eq_ignore_ascii_case("paused") {
            continue;
        }

        let metadata: PropMap = match proxy.get("org.mpris.MediaPlayer2.Player", "Metadata") {
            Ok(m) => m,
            Err(_) => continue,
        };

        let title = metadata
            .get("xesam:title")
            .and_then(|v| v.0.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        if title.is_empty() {
            continue;
        }

        let artist = metadata
            .get("xesam:artist")
            .and_then(|v| {
                if let Some(s) = v.0.as_str() {
                    Some(s.trim().to_string())
                } else {
                    v.0.as_iter().map(|it| {
                        it.filter_map(|item| item.as_str().map(str::trim))
                            .filter(|s| !s.is_empty())
                            .collect::<Vec<_>>()
                            .join(", ")
                    })
                }
            })
            .unwrap_or_default();

        let album = metadata
            .get("xesam:album")
            .and_then(|v| v.0.as_str())
            .unwrap_or("")
            .trim()
            .to_string();

        let len_us: i64 = metadata
            .get("mpris:length")
            .and_then(|v| v.0.as_i64().or_else(|| v.0.as_u64().map(|u| u as i64)))
            .unwrap_or(0);
        let pos_us: i64 = proxy
            .get("org.mpris.MediaPlayer2.Player", "Position")
            .unwrap_or(0i64);
        let (position_secs, duration_secs) = normalize_mpris_timeline_secs(pos_us, len_us);

        let app_id = bus_name
            .trim_start_matches("org.mpris.MediaPlayer2.")
            .to_string();
        let platform = classify_platform(&app_id, &title, &artist, &album);
        if !matches_filter_mode(&platform, filter_mode) {
            continue;
        }

        let key = format!("{app_id}|{title}|{artist}");
        let thumbnail_data_url = if key == last_key && cached_thumb.is_some() {
            cached_thumb.clone()
        } else {
            metadata
                .get("mpris:artUrl")
                .and_then(|v| v.0.as_str())
                .and_then(load_mpris_art_data_url)
        };

        let info = NowPlayingInfo {
            title,
            artist,
            album,
            source_app: app_id,
            platform,
            is_playing,
            position_secs,
            duration_secs,
            thumbnail_data_url,
        };
        if is_playing {
            return Some(info);
        }
        if best_paused.is_none() {
            best_paused = Some(info);
        }
    }

    best_paused
}

#[cfg(target_os = "linux")]
fn run_media_poll_loop(
    current: Arc<Mutex<NowPlayingInfo>>,
    tx: broadcast::Sender<NowPlayingInfo>,
    overlay_tx: broadcast::Sender<MediaOverlayPayload>,
    config: Arc<Mutex<MediaConfig>>,
    shutdown: Arc<AtomicBool>,
) {
    let mut cached_conn: Option<dbus::blocking::Connection> = None;
    let mut last_key = String::new();
    let mut cached_thumb: Option<String> = None;
    let mut last_broadcast_pos_secs: f64 = 0.0;
    let mut last_broadcast_at = std::time::Instant::now();

    while !shutdown.load(Ordering::Relaxed) {
        let cfg = config.lock().unwrap_or_else(|e| e.into_inner()).clone();

        if cached_conn.is_none() {
            cached_conn = dbus::blocking::Connection::new_session().ok();
        }

        if let Some(ref conn) = cached_conn {
            let info = poll_mpris_once(conn, &cfg.filter_mode, &last_key, &cached_thumb)
                .unwrap_or_default();
            let key = format!("{}|{}|{}", info.source_app, info.title, info.artist);
            if key != last_key {
                last_key = key;
                cached_thumb = info.thumbnail_data_url.clone();
            }

            let should_broadcast = {
                let mut cur = current.lock().unwrap_or_else(|e| e.into_inner());
                let meta_changed = cur.title != info.title
                    || cur.artist != info.artist
                    || cur.album != info.album
                    || cur.source_app != info.source_app
                    || cur.platform != info.platform
                    || cur.is_playing != info.is_playing
                    || (cur.duration_secs - info.duration_secs).abs() > 0.5
                    || cur.thumbnail_data_url != info.thumbnail_data_url;

                let elapsed = last_broadcast_at.elapsed().as_secs_f64();
                let expected_pos = if info.is_playing {
                    last_broadcast_pos_secs + elapsed
                } else {
                    last_broadcast_pos_secs
                };
                let seeked = (info.position_secs - expected_pos).abs() > 2.5;
                let periodic_resync = info.is_playing && elapsed >= 15.0;

                *cur = info.clone();
                meta_changed || seeked || periodic_resync
            };

            if should_broadcast {
                last_broadcast_pos_secs = info.position_secs;
                last_broadcast_at = std::time::Instant::now();
                let _ = tx.send(info.clone());
                let _ = overlay_tx.send(MediaOverlayPayload { info, config: cfg });
            }
        }

        // Sleep 800 ms in 100 ms slices so shutdown exits promptly
        for _ in 0..8 {
            if shutdown.load(Ordering::Relaxed) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
fn run_media_poll_loop(
    _current: Arc<Mutex<NowPlayingInfo>>,
    _tx: broadcast::Sender<NowPlayingInfo>,
    _overlay_tx: broadcast::Sender<MediaOverlayPayload>,
    _config: Arc<Mutex<MediaConfig>>,
    _shutdown: Arc<AtomicBool>,
) {
}

#[cfg(test)]
mod tests {
    use super::{
        compute_timeline_secs, normalize_mpris_timeline_secs, sanitize_media_config, MediaConfig,
    };

    #[test]
    fn sanitizes_untrusted_media_config_enums() {
        let mut bad = MediaConfig {
            filter_mode: "invalid_mode".into(),
            theme: "<script>".into(),
            ..MediaConfig::default()
        };
        sanitize_media_config(&mut bad);
        assert_eq!(bad.filter_mode, "all");
        assert_eq!(bad.theme, "glass");

        let mut valid = MediaConfig {
            filter_mode: "  Spotify ".into(),
            theme: " VINYL ".into(),
            ..MediaConfig::default()
        };
        sanitize_media_config(&mut valid);
        assert_eq!(valid.filter_mode, "spotify");
        assert_eq!(valid.theme, "vinyl");
    }

    #[test]
    fn normalizes_timeline_with_nonzero_start_offset() {
        let tick = 10_000_000i64;
        // Standard track starting at 0s, pos 42s, end 180s
        let (pos, dur) = compute_timeline_secs(0, 42 * tick, 180 * tick);
        assert!((pos - 42.0).abs() < 1e-6);
        assert!((dur - 180.0).abs() < 1e-6);

        // Browser stream starting at 100s, pos 145s, end 340s -> 45s / 240s
        let (pos2, dur2) = compute_timeline_secs(100 * tick, 145 * tick, 340 * tick);
        assert!((pos2 - 45.0).abs() < 1e-6);
        assert!((dur2 - 240.0).abs() < 1e-6);

        // Overshoot clamps cleanly to duration; underflow clamps to 0
        let (pos3, dur3) = compute_timeline_secs(10 * tick, 999 * tick, 110 * tick);
        assert!((pos3 - 100.0).abs() < 1e-6);
        assert!((dur3 - 100.0).abs() < 1e-6);

        let (pos4, dur4) = compute_timeline_secs(50 * tick, 10 * tick, 200 * tick);
        assert!((pos4 - 0.0).abs() < 1e-6);
        assert!((dur4 - 150.0).abs() < 1e-6);
    }

    #[test]
    fn normalizes_mpris_microsecond_timeline_safely() {
        let (p1, d1) = normalize_mpris_timeline_secs(42_500_000, 180_000_000);
        assert!((p1 - 42.5).abs() < 1e-6);
        assert!((d1 - 180.0).abs() < 1e-6);

        let (p2, d2) = normalize_mpris_timeline_secs(-5_000_000, -100);
        assert!((p2 - 0.0).abs() < 1e-6);
        assert!((d2 - 0.0).abs() < 1e-6);

        let (p3, d3) = normalize_mpris_timeline_secs(999_000_000, 120_000_000);
        assert!((p3 - 120.0).abs() < 1e-6);
        assert!((d3 - 120.0).abs() < 1e-6);
    }
}
