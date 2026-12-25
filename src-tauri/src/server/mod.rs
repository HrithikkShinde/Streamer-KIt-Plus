use crate::chat::ChatAggregator;
use crate::media::MediaMonitor;
use crate::router::AudioRouter;
use axum::{
    extract::{
        ws::{Message, WebSocket, WebSocketUpgrade},
        State,
    },
    http::{header, HeaderMap, HeaderValue, Method, StatusCode},
    response::{Html, IntoResponse},
    routing::get,
    Json, Router,
};
use std::sync::Arc;
use tokio::sync::broadcast::error::RecvError;
use tower_http::cors::{AllowOrigin, CorsLayer};

#[derive(Clone)]
pub struct OverlayServerState {
    pub chat: Arc<ChatAggregator>,
    pub media: Arc<MediaMonitor>,
    pub router: Arc<AudioRouter>,
    pub server_port: u16,
}

fn build_allowed_origins(port: u16) -> Vec<String> {
    let mut origins = vec![
        format!("http://127.0.0.1:{port}"),
        format!("http://localhost:{port}"),
        "tauri://localhost".to_string(),
        "http://tauri.localhost".to_string(),
        "https://tauri.localhost".to_string(),
    ];
    #[cfg(debug_assertions)]
    {
        origins.push("http://127.0.0.1:1420".to_string());
        origins.push("http://localhost:1420".to_string());
    }
    origins
}

fn is_allowed_origin(origin: &str, port: u16) -> bool {
    let o = origin.trim();
    build_allowed_origins(port)
        .iter()
        .any(|a| a.eq_ignore_ascii_case(o))
}

fn check_ws_origin(headers: &HeaderMap, port: u16) -> bool {
    match headers.get(header::ORIGIN) {
        None => true,
        Some(raw) => match raw.to_str() {
            Ok(origin) => is_allowed_origin(origin, port),
            Err(_) => false,
        },
    }
}

pub async fn start_overlay_server(state: OverlayServerState, port: u16) {
    let allowed_origins: Vec<HeaderValue> = build_allowed_origins(port)
        .into_iter()
        .filter_map(|o| HeaderValue::from_str(&o).ok())
        .collect();

    let cors = CorsLayer::new()
        .allow_origin(AllowOrigin::list(allowed_origins))
        .allow_methods([Method::GET]);

    let app = Router::new()
        .route("/overlay/chat", get(chat_overlay_html))
        .route("/overlay/now-playing", get(now_playing_overlay_html))
        .route("/overlay/stream-audio", get(stream_audio_html))
        .route("/overlay/vod-audio", get(vod_audio_html))
        .route("/overlay/music-audio", get(music_audio_html))
        .route("/ws/chat", get(ws_chat_handler))
        .route("/ws/media", get(ws_media_handler))
        .route("/ws/stream-mix", get(ws_stream_mix_handler))
        .route("/ws/vod-mix", get(ws_vod_mix_handler))
        .route("/ws/music-mix", get(ws_music_mix_handler))
        .route("/api/now-playing", get(api_now_playing))
        .layer(cors)
        .with_state(state);

    let addr = format!("127.0.0.1:{port}");
    match tokio::net::TcpListener::bind(&addr).await {
        Ok(listener) => {
            if let Err(e) = axum::serve(listener, app).await {
                eprintln!("[StreamerKit] Overlay server stopped with error on {addr}: {e}");
            }
        }
        Err(e) => {
            eprintln!(
                "[StreamerKit] Failed to bind local OBS overlay server on {addr} (port may be in use): {e}"
            );
        }
    }
}

async fn api_now_playing(State(st): State<OverlayServerState>) -> impl IntoResponse {
    Json(st.media.get_current())
}

async fn ws_stream_mix_handler(
    headers: HeaderMap,
    ws: WebSocketUpgrade,
    State(st): State<OverlayServerState>,
) -> impl IntoResponse {
    if !check_ws_origin(&headers, st.server_port) {
        return StatusCode::FORBIDDEN.into_response();
    }
    ws.on_upgrade(move |socket| handle_pcm_ws(socket, st.router.live_tx.subscribe()))
        .into_response()
}

async fn ws_vod_mix_handler(
    headers: HeaderMap,
    ws: WebSocketUpgrade,
    State(st): State<OverlayServerState>,
) -> impl IntoResponse {
    if !check_ws_origin(&headers, st.server_port) {
        return StatusCode::FORBIDDEN.into_response();
    }
    ws.on_upgrade(move |socket| handle_pcm_ws(socket, st.router.vod_tx.subscribe()))
        .into_response()
}

async fn ws_music_mix_handler(
    headers: HeaderMap,
    ws: WebSocketUpgrade,
    State(st): State<OverlayServerState>,
) -> impl IntoResponse {
    if !check_ws_origin(&headers, st.server_port) {
        return StatusCode::FORBIDDEN.into_response();
    }
    ws.on_upgrade(move |socket| handle_pcm_ws(socket, st.router.music_tx.subscribe()))
        .into_response()
}

async fn handle_pcm_ws(
    mut socket: WebSocket,
    mut rx: tokio::sync::broadcast::Receiver<Arc<Vec<u8>>>,
) {
    loop {
        tokio::select! {
            recv = rx.recv() => match recv {
                Ok(pkt) => {
                    if socket.send(Message::Binary(pkt.as_ref().clone())).await.is_err() {
                        break;
                    }
                }
                Err(RecvError::Lagged(_)) => continue,
                Err(RecvError::Closed) => break,
            },
            incoming = socket.recv() => match incoming {
                Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                Some(Ok(Message::Ping(p))) => {
                    if socket.send(Message::Pong(p)).await.is_err() {
                        break;
                    }
                }
                Some(Ok(_)) => {}
            }
        }
    }
}

async fn stream_audio_html() -> impl IntoResponse {
    (
        [
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            (header::REFERRER_POLICY, "no-referrer"),
            (header::X_FRAME_OPTIONS, "DENY"),
        ],
        Html(build_audio_worklet_receiver_html(
            "StreamerKit — Live Stream Mix (Track 1)",
            "/ws/stream-mix",
        )),
    )
}

async fn vod_audio_html() -> impl IntoResponse {
    (
        [
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            (header::REFERRER_POLICY, "no-referrer"),
            (header::X_FRAME_OPTIONS, "DENY"),
        ],
        Html(build_audio_worklet_receiver_html(
            "StreamerKit — Main VOD-Safe Mix",
            "/ws/vod-mix",
        )),
    )
}

async fn music_audio_html() -> impl IntoResponse {
    (
        [
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            (header::REFERRER_POLICY, "no-referrer"),
            (header::X_FRAME_OPTIONS, "DENY"),
        ],
        Html(build_audio_worklet_receiver_html(
            "StreamerKit — Music Only (VOD-Excluded)",
            "/ws/music-mix",
        )),
    )
}

fn build_audio_worklet_receiver_html(title: &str, ws_path: &str) -> String {
    format!(
        r#"<!doctype html>
<html>
<head>
<meta charset="utf-8" />
<title>{title}</title>
<style>
  html, body {{ margin: 0; padding: 0; background: transparent; overflow: hidden; }}
</style>
</head>
<body>
<script>
const WS_PATH = "{ws_path}";
const WORKLET_CODE = `
class PcmRingProcessor extends AudioWorkletProcessor {{
  constructor() {{
    super();
    this.cap = 7200; // 150 ms ring @ 48kHz
    this.bufL = new Float32Array(this.cap);
    this.bufR = new Float32Array(this.cap);
    this.readIdx = 0;
    this.writeIdx = 0;
    this.count = 0;
    this.priming = true;
    this.minStart = 960; // 20 ms jitter cushion before playback starts/resumes
    this.maxDepth = 2400; // 50 ms anti-drift ceiling
    this.trimTarget = 1152; // 24 ms steady target
    this.lastL = 0;
    this.lastR = 0;
    this.inUnderrun = false;
    this.fadeStep = 32;
    this.fadeStartL = 0;
    this.fadeStartR = 0;
    this.port.onmessage = (e) => {{
      const [inL, inR] = e.data;
      const n = inL.length;
      if (n <= 0) return;
      // Click-free anti-drift guard: crossfade over 32 samples if latency exceeds 50 ms
      if (this.count + n > this.maxDepth) {{
        const anchorL = this.count > 0 ? this.bufL[this.readIdx] : this.lastL;
        const anchorR = this.count > 0 ? this.bufR[this.readIdx] : this.lastR;
        const drop = (this.count + n) - this.trimTarget;
        if (drop > 0 && drop <= this.count) {{
          this.readIdx = (this.readIdx + drop) % this.cap;
          this.count -= drop;
          const fadeLen = Math.min(32, this.count);
          for (let i = 0; i < fadeLen; i++) {{
            const idx = (this.readIdx + i) % this.cap;
            const t = (i + 1) / (fadeLen + 1);
            this.bufL[idx] = anchorL * (1 - t) + this.bufL[idx] * t;
            this.bufR[idx] = anchorR * (1 - t) + this.bufR[idx] * t;
          }}
        }}
      }}
      for (let i = 0; i < n; i++) {{
        if (this.count < this.cap) {{
          this.bufL[this.writeIdx] = inL[i];
          this.bufR[this.writeIdx] = inR[i];
          this.writeIdx = (this.writeIdx + 1) % this.cap;
          this.count++;
        }}
      }}
      if (this.priming && this.count >= this.minStart) {{
        this.priming = false;
      }}
    }};
  }}
  process(_inputs, outputs) {{
    const out = outputs[0];
    const outL = out[0];
    const outR = out.length > 1 ? out[1] : out[0];
    for (let i = 0; i < outL.length; i++) {{
      if (!this.priming && this.count > 0) {{
        const vL = this.bufL[this.readIdx];
        const vR = this.bufR[this.readIdx];
        this.readIdx = (this.readIdx + 1) % this.cap;
        this.count--;
        if (this.inUnderrun) {{
          this.inUnderrun = false;
          this.fadeStartL = this.lastL;
          this.fadeStartR = this.lastR;
          this.fadeStep = 0;
        }}
        if (this.fadeStep < 32) {{
          this.fadeStep++;
          const t = this.fadeStep / 32;
          this.lastL = this.fadeStartL + (vL - this.fadeStartL) * t;
          this.lastR = this.fadeStartR + (vR - this.fadeStartR) * t;
        }} else {{
          this.lastL = vL;
          this.lastR = vR;
        }}
        outL[i] = this.lastL;
        outR[i] = this.lastR;
      }} else {{
        if (!this.priming && this.count === 0) {{
          this.priming = true;
        }}
        this.inUnderrun = true;
        this.lastL *= 0.965;
        this.lastR *= 0.965;
        outL[i] = this.lastL;
        outR[i] = this.lastR;
      }}
    }}
    return true;
  }}
}}
registerProcessor('pcm-ring-processor', PcmRingProcessor);
`;

let ctx = null;
let node = null;
let audioInitPromise = null;

async function ensureAudio() {{
  if (ctx && node) {{
    if (ctx.state === 'suspended') await ctx.resume().catch(() => {{}});
    return;
  }}
  if (audioInitPromise) {{
    await audioInitPromise;
    return;
  }}
  audioInitPromise = (async () => {{
    let localCtx = null;
    let blobUrl = null;
    try {{
      localCtx = new AudioContext({{ sampleRate: 48000, latencyHint: 'interactive' }});
      blobUrl = URL.createObjectURL(new Blob([WORKLET_CODE], {{ type: 'application/javascript' }}));
      await localCtx.audioWorklet.addModule(blobUrl);
      const localNode = new AudioWorkletNode(localCtx, 'pcm-ring-processor', {{ outputChannelCount: [2] }});
      localNode.connect(localCtx.destination);
      ctx = localCtx;
      node = localNode;
      if (ctx.state === 'suspended') await ctx.resume().catch(() => {{}});
    }} catch (err) {{
      if (localCtx) {{
        await localCtx.close().catch(() => {{}});
      }}
      ctx = null;
      node = null;
      console.error('[StreamerKit] AudioWorklet init failed:', err);
    }} finally {{
      if (blobUrl) URL.revokeObjectURL(blobUrl);
      audioInitPromise = null;
    }}
  }})();
  await audioInitPromise;
}}

let activeWs = null;
let reconnectTimer = null;
let lastAudioRetryAt = 0;

async function connectWs() {{
  if (reconnectTimer !== null) {{
    clearTimeout(reconnectTimer);
    reconnectTimer = null;
  }}
  if (activeWs && (activeWs.readyState === WebSocket.OPEN || activeWs.readyState === WebSocket.CONNECTING)) {{
    return;
  }}
  await ensureAudio();
  const ws = new WebSocket(`ws://${{location.host}}${{WS_PATH}}`);
  activeWs = ws;
  ws.binaryType = 'arraybuffer';
  ws.onmessage = (ev) => {{
    if (!node) {{
      const now = Date.now();
      if (now - lastAudioRetryAt >= 2000) {{
        lastAudioRetryAt = now;
        ensureAudio();
      }}
      return;
    }}
    if (!(ev.data instanceof ArrayBuffer) || ev.data.byteLength < 4) return;
    const usableBytes = ev.data.byteLength & ~3;
    const i16 = new Int16Array(ev.data, 0, usableBytes >> 1);
    const frames = i16.length >> 1;
    const fL = new Float32Array(frames);
    const fR = new Float32Array(frames);
    for (let i = 0; i < frames; i++) {{
      fL[i] = i16[i * 2] / 32768.0;
      fR[i] = i16[i * 2 + 1] / 32768.0;
    }}
    node.port.postMessage([fL, fR], [fL.buffer, fR.buffer]);
  }};
  ws.onerror = () => {{
    try {{ ws.close(); }} catch (_e) {{}}
  }};
  ws.onclose = () => {{
    if (activeWs === ws) activeWs = null;
    if (reconnectTimer === null) {{
      reconnectTimer = setTimeout(connectWs, 1200);
    }}
  }};
}}

window.addEventListener('click', () => ensureAudio());
const resumeTimer = setInterval(() => {{ if (ctx && ctx.state === 'suspended') ctx.resume().catch(() => {{}}); }}, 1500);
window.addEventListener('beforeunload', () => {{
  clearInterval(resumeTimer);
  if (reconnectTimer !== null) clearTimeout(reconnectTimer);
  if (activeWs) {{ try {{ activeWs.close(); }} catch (_e) {{}} }}
  if (ctx) {{ ctx.close().catch(() => {{}}); ctx = null; }}
}});
connectWs();
</script>
</body>
</html>"#
    )
}

async fn ws_chat_handler(
    headers: HeaderMap,
    ws: WebSocketUpgrade,
    State(st): State<OverlayServerState>,
) -> impl IntoResponse {
    if !check_ws_origin(&headers, st.server_port) {
        return StatusCode::FORBIDDEN.into_response();
    }
    ws.on_upgrade(move |socket| handle_chat_ws(socket, st))
        .into_response()
}

async fn handle_chat_ws(mut socket: WebSocket, st: OverlayServerState) {
    let mut rx = st.chat.tx.subscribe();
    let recent = st.chat.get_recent();
    let start_idx = recent.len().saturating_sub(25);
    for msg in &recent[start_idx..] {
        if st.chat.is_message_blocked(msg) {
            continue;
        }
        if let Ok(json) = serde_json::to_string(msg) {
            if socket.send(Message::Text(json)).await.is_err() {
                return;
            }
        }
    }
    loop {
        tokio::select! {
            recv = rx.recv() => match recv {
                Ok(msg) => {
                    if st.chat.is_message_blocked(&msg) {
                        continue;
                    }
                    if let Ok(json) = serde_json::to_string(&msg) {
                        if socket.send(Message::Text(json)).await.is_err() {
                            break;
                        }
                    }
                }
                Err(RecvError::Lagged(_)) => continue,
                Err(RecvError::Closed) => break,
            },
            incoming = socket.recv() => match incoming {
                Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                Some(Ok(Message::Ping(p))) => {
                    if socket.send(Message::Pong(p)).await.is_err() {
                        break;
                    }
                }
                Some(Ok(_)) => {}
            }
        }
    }
}

async fn ws_media_handler(
    headers: HeaderMap,
    ws: WebSocketUpgrade,
    State(st): State<OverlayServerState>,
) -> impl IntoResponse {
    if !check_ws_origin(&headers, st.server_port) {
        return StatusCode::FORBIDDEN.into_response();
    }
    ws.on_upgrade(move |socket| handle_media_ws(socket, st))
        .into_response()
}

async fn handle_media_ws(mut socket: WebSocket, st: OverlayServerState) {
    let init = st.media.get_overlay_payload();
    if let Ok(json) = serde_json::to_string(&init) {
        if socket.send(Message::Text(json)).await.is_err() {
            return;
        }
    }
    let mut rx = st.media.overlay_tx.subscribe();
    loop {
        tokio::select! {
            recv = rx.recv() => match recv {
                Ok(payload) => {
                    if let Ok(json) = serde_json::to_string(&payload) {
                        if socket.send(Message::Text(json)).await.is_err() {
                            break;
                        }
                    }
                }
                Err(RecvError::Lagged(_)) => continue,
                Err(RecvError::Closed) => break,
            },
            incoming = socket.recv() => match incoming {
                Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                Some(Ok(Message::Ping(p))) => {
                    if socket.send(Message::Pong(p)).await.is_err() {
                        break;
                    }
                }
                Some(Ok(_)) => {}
            }
        }
    }
}

async fn chat_overlay_html() -> impl IntoResponse {
    (
        [
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            (header::REFERRER_POLICY, "no-referrer"),
            (header::X_FRAME_OPTIONS, "DENY"),
        ],
        Html(
        r#"<!doctype html>
<html>
<head>
<meta charset="utf-8" />
<title>Streamer Kit — OBS Chat Overlay</title>
<style>
  * { box-sizing: border-box; margin: 0; padding: 0; }
  body { background: transparent; font-family: 'Inter', 'Segoe UI', sans-serif, 'Segoe UI Emoji', 'Apple Color Emoji', 'Noto Color Emoji'; color: #f4f4f5; overflow: hidden; padding: 12px; }
  #chat { display: flex; flex-direction: column; gap: 8px; justify-content: flex-end; height: calc(100vh - 24px); }
  .msg { background: rgba(12, 14, 20, 0.72); backdrop-filter: blur(8px); border-left: 3px solid #6366f1; padding: 8px 12px; border-radius: 10px; font-size: 15px; line-height: 1.4; animation: slideIn 0.2s ease-out; word-break: break-word; }
  .msg.twitch { border-left-color: #9146ff; }
  .msg.yt-h { border-left-color: #ff4e45; }
  .msg.yt-v { border-left-color: #ff8a00; }
  .msg.kick { border-left-color: #53fc18; }
  .msg.ev-superchat, .msg.ev-supersticker { background: rgba(120, 83, 14, 0.84); border-left-color: #facc15; }
  .msg.ev-bits { background: rgba(88, 28, 135, 0.84); border-left-color: #c084fc; }
  .msg.ev-sub, .msg.ev-membership { background: rgba(6, 95, 70, 0.84); border-left-color: #34d399; }
  .msg.ev-gift_sub, .msg.ev-gift_membership { background: rgba(112, 26, 117, 0.84); border-left-color: #e879f9; }
  .msg.ev-raid { background: rgba(12, 74, 110, 0.84); border-left-color: #38bdf8; }
  .msg.ev-announcement { background: rgba(49, 46, 129, 0.84); border-left-color: #818cf8; }
  .badge { display: inline-block; font-size: 10px; font-weight: 800; padding: 2px 6px; border-radius: 4px; margin-right: 6px; vertical-align: middle; letter-spacing: 0.04em; }
  .b-twitch { background: #9146ff; color: #fff; }
  .b-yt-h { background: #ff0000; color: #fff; }
  .b-yt-v { background: #ff6a00; color: #fff; }
  .b-kick { background: #53fc18; color: #09090b; }
  .ev-pill { display: inline-block; font-size: 10px; font-weight: 800; padding: 2px 7px; border-radius: 4px; margin-right: 6px; vertical-align: middle; letter-spacing: 0.04em; background: #facc15; color: #09090b; }
  .ev-pill.bits { background: #a855f7; color: #fff; }
  .ev-pill.sub, .ev-pill.membership { background: #34d399; color: #052e16; }
  .ev-pill.gift_sub, .ev-pill.gift_membership { background: #e879f9; color: #09090b; }
  .ev-pill.raid { background: #38bdf8; color: #09090b; }
  .ev-pill.announcement { background: #6366f1; color: #fff; }
  .author { font-weight: 700; margin-right: 6px; }
  @keyframes slideIn { from { opacity: 0; transform: translateY(8px); } to { opacity: 1; transform: translateY(0); } }
</style>
</head>
<body>
<div id="chat"></div>
<script>
  const chat = document.getElementById('chat');
  const labels = { twitch: 'TWITCH', 'yt-h': 'YT HORIZ', 'yt-v': 'YT VERT', kick: 'KICK' };
  const ALLOWED_EVENTS = { superchat: 1, supersticker: 1, membership: 1, gift_membership: 1, sub: 1, gift_sub: 1, bits: 1, raid: 1, announcement: 1 };
  const ALLOWED_HOSTS = new Set([
    'static-cdn.jtvnw.net', 'cdn.7tv.app', 'cdn.betterttv.net', 'cdn.frankerfacez.com',
    'files.kick.com', 'yt3.ggpht.com', 'lh3.googleusercontent.com', 'www.youtube.com', 'youtube.com', 'fonts.gstatic.com'
  ]);
  const emoteMap = new Map();
  const safeEmoteId = (id) => typeof id === 'string' && /^[A-Za-z0-9_-]{1,64}$/.test(id);
  function safeEmoteUrl(raw) {
    if (typeof raw !== 'string') return '';
    const s = raw.trim();
    if (!s || s.length > 512 || /[\s"'<>]/.test(s)) return '';
    const norm = s.startsWith('//') ? 'https:' + s : s;
    try {
      const u = new URL(norm);
      if (u.protocol !== 'https:' || u.username || u.password || u.port) return '';
      return ALLOWED_HOSTS.has(u.hostname.toLowerCase()) ? u.toString() : '';
    } catch { return ''; }
  }
  Promise.allSettled([
    fetch('https://7tv.io/v3/emote-sets/global').then(r => r.json()).then(d => {
      for (const e of (d.emotes || [])) {
        if (e && typeof e.name === 'string' && safeEmoteId(e.id)) {
          emoteMap.set(e.name, `https://cdn.7tv.app/emote/${e.id}/1x.webp`);
        }
      }
    }),
    fetch('https://api.betterttv.net/3/cached/emotes/global').then(r => r.json()).then(list => {
      for (const e of (list || [])) {
        if (e && typeof e.code === 'string' && safeEmoteId(e.id) && !emoteMap.has(e.code)) {
          emoteMap.set(e.code, `https://cdn.betterttv.net/emote/${e.id}/1x`);
        }
      }
    }),
    fetch('https://api.frankerfacez.com/v1/set/global').then(r => r.json()).then(d => {
      const sets = d && d.sets ? Object.values(d.sets) : [];
      for (const set of sets) {
        for (const e of (set && set.emoticons ? set.emoticons : [])) {
          if (!e || typeof e.name !== 'string' || emoteMap.has(e.name)) continue;
          const u = safeEmoteUrl(e.urls && (e.urls['2'] || e.urls['1'] || e.urls['4']));
          if (u) emoteMap.set(e.name, u);
        }
      }
    })
  ]).catch(() => {});

  function createEmoteImg(url, alt, isSticker) {
    const safe = safeEmoteUrl(url);
    if (!safe) return document.createTextNode(String(alt || ''));
    const img = document.createElement('img');
    img.src = safe;
    img.alt = alt;
    img.referrerPolicy = 'no-referrer';
    img.style.cssText = isSticker
      ? 'height:2.6em;width:auto;vertical-align:middle;display:inline-block;margin:0 4px;border-radius:4px;'
      : 'height:1.35em;width:auto;vertical-align:middle;display:inline-block;margin:0 2px;';
    return img;
  }

  function appendRichText(parent, rawText, msgEmotes) {
    const localMap = new Map();
    const colonCodes = [];
    if (Array.isArray(msgEmotes)) {
      for (const em of msgEmotes) {
        if (em && typeof em.code === 'string' && em.code) {
          const u = safeEmoteUrl(em.url);
          if (u) {
            localMap.set(em.code, { url: u, isSticker: !!em.is_sticker });
            if (em.code.startsWith(':') && em.code.endsWith(':') && em.code.length >= 3) {
              colonCodes.push(em.code);
            }
          }
        }
      }
    }
    const textStr = String(rawText || '');
    const parts = textStr.split(/(\s+)/);
    for (const part of parts) {
      if (!part) continue;
      const local = localMap.get(part);
      if (local) {
        parent.appendChild(createEmoteImg(local.url, part, local.isSticker));
        continue;
      }
      if (colonCodes.length > 0 && part.includes(':')) {
        let cursor = 0, matched = false;
        while (cursor < part.length) {
          let bestIdx = -1, bestCode = '';
          for (const code of colonCodes) {
            const idx = part.indexOf(code, cursor);
            if (idx !== -1 && (bestIdx === -1 || idx < bestIdx)) { bestIdx = idx; bestCode = code; }
          }
          if (bestIdx === -1) {
            if (cursor < part.length) parent.appendChild(document.createTextNode(part.slice(cursor)));
            break;
          }
          matched = true;
          if (bestIdx > cursor) parent.appendChild(document.createTextNode(part.slice(cursor, bestIdx)));
          const found = localMap.get(bestCode);
          parent.appendChild(createEmoteImg(found.url, bestCode, found.isSticker));
          cursor = bestIdx + bestCode.length;
        }
        if (matched) continue;
      }
      const url = emoteMap.get(part);
      if (url) {
        parent.appendChild(createEmoteImg(url, part, false));
      } else {
        parent.appendChild(document.createTextNode(part));
      }
    }
  }

  function safePlatform(raw) {
    return Object.prototype.hasOwnProperty.call(labels, raw) ? raw : 'other';
  }
  function safeHexColor(raw) {
    return typeof raw === 'string' && /^#[0-9a-fA-F]{3,8}$/.test(raw.trim()) ? raw.trim() : '#ffffff';
  }

  let activeWs = null;
  let reconnectTimer = null;
  let backoffMs = 1000;
  const seenIds = new Set();

  function connect() {
    if (reconnectTimer !== null) {
      clearTimeout(reconnectTimer);
      reconnectTimer = null;
    }
    if (activeWs && (activeWs.readyState === WebSocket.OPEN || activeWs.readyState === WebSocket.CONNECTING)) {
      return;
    }
    const ws = new WebSocket(`ws://${location.host}/ws/chat`);
    activeWs = ws;
    ws.onopen = () => { backoffMs = 1000; };
    ws.onmessage = (ev) => {
      let m;
      try { m = JSON.parse(ev.data); } catch { return; }
      if (m && m.id) {
        if (seenIds.has(m.id)) return;
        seenIds.add(m.id);
        if (seenIds.size > 200) {
          const first = seenIds.values().next().value;
          seenIds.delete(first);
        }
      }
      const plat = safePlatform(m.platform);
      const evType = typeof m.event_type === 'string' && Object.prototype.hasOwnProperty.call(ALLOWED_EVENTS, m.event_type) ? m.event_type : '';
      const el = document.createElement('div');
      el.className = evType ? `msg ${plat} ev-${evType}` : `msg ${plat}`;
      const badge = document.createElement('span');
      badge.className = `badge b-${plat}`;
      badge.textContent = labels[plat] || 'CHAT';
      el.appendChild(badge);
      if (evType) {
        const pill = document.createElement('span');
        pill.className = `ev-pill ${evType}`;
        pill.textContent = String(m.event_label || evType.toUpperCase());
        el.appendChild(pill);
      }
      const author = document.createElement('span');
      author.className = 'author';
      author.style.color = safeHexColor(m.color);
      author.textContent = String(m.author || 'Viewer') + ':';
      const text = document.createElement('span');
      appendRichText(text, m.text, m.emotes);
      el.append(author, text);
      chat.appendChild(el);
      while (chat.children.length > 35) chat.removeChild(chat.firstChild);
    };
    ws.onerror = () => { try { ws.close(); } catch (_e) {} };
    ws.onclose = () => {
      if (activeWs === ws) activeWs = null;
      if (reconnectTimer === null) {
        const delay = backoffMs;
        backoffMs = Math.min(8000, backoffMs * 2);
        reconnectTimer = setTimeout(connect, delay);
      }
    };
  }
  window.addEventListener('beforeunload', () => {
    if (reconnectTimer !== null) clearTimeout(reconnectTimer);
    if (activeWs) { try { activeWs.close(); } catch (_e) {} }
  });
  connect();
</script>
</body>
</html>"#,
        ),
    )
}

async fn now_playing_overlay_html() -> impl IntoResponse {
    (
        [
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            (header::REFERRER_POLICY, "no-referrer"),
            (header::X_FRAME_OPTIONS, "DENY"),
        ],
        Html(
        r#"<!doctype html>
<html>
<head>
<meta charset="utf-8" />
<title>Streamer Kit — Now Playing Overlay</title>
<style>
  * { box-sizing: border-box; margin: 0; padding: 0; }
  body { background: transparent; font-family: 'Inter', 'Segoe UI', sans-serif; color: #fff; padding: 14px; overflow: hidden; }
  .card {
    display: flex; align-items: center; gap: 14px; width: 390px; padding: 12px 14px;
    border-radius: 16px; background: rgba(12, 15, 23, 0.84); backdrop-filter: blur(18px);
    border: 1px solid rgba(255,255,255,0.12); box-shadow: 0 14px 36px rgba(0,0,0,0.48);
    transition: opacity 0.35s ease, transform 0.35s ease, border-radius 0.25s ease, width 0.25s ease;
  }
  .card.theme-pill { border-radius: 999px; padding: 8px 16px 8px 8px; width: 360px; }
  .card.theme-pill .art-wrap { border-radius: 999px; width: 52px; height: 52px; }
  .card.theme-vinyl .art-wrap { border-radius: 999px; border: 2px solid rgba(255,255,255,0.22); }
  .card.theme-vinyl.playing .art-wrap { animation: spin 7s linear infinite; }
  .card.paused { opacity: 0.48; }
  .card.hidden-idle { opacity: 0; transform: translateY(10px) scale(0.97); pointer-events: none; }
  .art-wrap {
    width: 64px; height: 64px; border-radius: 12px; overflow: hidden; background: #1e2433;
    flex-shrink: 0; display: flex; align-items: center; justify-content: center;
    border: 1px solid rgba(255,255,255,0.1);
  }
  .art { width: 100%; height: 100%; object-fit: cover; display: none; }
  .art.visible { display: block; }
  .fallback-disc { width: 28px; height: 28px; color: #818cf8; }
  .meta { flex: 1; min-width: 0; }
  .pill { display: inline-block; font-size: 10px; font-weight: 800; padding: 2px 7px; border-radius: 999px; margin-bottom: 4px; text-transform: uppercase; letter-spacing: 0.06em; }
  .pill.hidden { display: none; }
  .pill.spotify { background: #1db954; color: #052e16; }
  .pill.ytmusic { background: #ff0033; color: #fff; }
  .pill.other { background: #6366f1; color: #fff; }
  .title { font-size: 15px; font-weight: 700; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .artist { font-size: 12px; color: #a1a1aa; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; margin-top: 2px; }
  .progress-wrap { margin-top: 8px; }
  .progress-wrap.hidden { display: none; }
  .bar-bg { height: 4px; background: rgba(255,255,255,0.12); border-radius: 99px; overflow: hidden; }
  .bar-fill { height: 100%; width: 0%; background: linear-gradient(90deg, #6366f1, #22d3ee); transition: width 0.5s linear; }
  .bar-fill.spotify { background: linear-gradient(90deg, #1db954, #34d399); }
  .bar-fill.ytmusic { background: linear-gradient(90deg, #ff0033, #fb7185); }
  .times { display: flex; justify-content: space-between; font-size: 10px; color: #71717a; font-family: ui-monospace, monospace; margin-top: 3px; }
  @keyframes spin { from { transform: rotate(0deg); } to { transform: rotate(360deg); } }
</style>
</head>
<body>
<div id="card" class="card">
  <div class="art-wrap">
    <img id="art" class="art" src="" alt="" referrerpolicy="no-referrer" />
    <svg id="disc" class="fallback-disc" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
      <circle cx="12" cy="12" r="10"/><circle cx="12" cy="12" r="2"/>
    </svg>
  </div>
  <div class="meta">
    <div id="pill" class="pill other">NOW PLAYING</div>
    <div id="title" class="title">Waiting for music...</div>
    <div id="artist" class="artist">Spotify / YouTube Music</div>
    <div id="prog" class="progress-wrap">
      <div class="bar-bg"><div id="bar" class="bar-fill"></div></div>
      <div class="times"><span id="tpos">0:00</span><span id="tdur">0:00</span></div>
    </div>
  </div>
</div>
<script>
  const card = document.getElementById('card');
  const art = document.getElementById('art');
  const disc = document.getElementById('disc');
  const pill = document.getElementById('pill');
  const title = document.getElementById('title');
  const artist = document.getElementById('artist');
  const prog = document.getElementById('prog');
  const bar = document.getElementById('bar');
  const tpos = document.getElementById('tpos');
  const tdur = document.getElementById('tdur');

  let livePos = 0, liveDur = 0, livePlaying = false, lastTick = Date.now();
  function fmt(s) {
    const x = Math.max(0, Math.floor(s));
    return Math.floor(x / 60) + ':' + String(x % 60).padStart(2, '0');
  }
  function renderProgress() {
    if (livePlaying && liveDur > 0) {
      const dt = (Date.now() - lastTick) / 1000;
      livePos = Math.min(liveDur, livePos + dt);
      lastTick = Date.now();
    }
    const pct = liveDur > 0 ? Math.min(100, (livePos / liveDur) * 100) : 0;
    bar.style.width = pct.toFixed(1) + '%';
    tpos.textContent = fmt(livePos);
    tdur.textContent = fmt(liveDur);
  }
  const progressTimer = setInterval(renderProgress, 500);

  const ALLOWED_THEMES = { glass: true, pill: true, vinyl: true };
  const ALLOWED_PLATS = { spotify: true, ytmusic: true, other: true };
  function safeThumbUrl(raw) {
    if (typeof raw !== 'string') return '';
    const s = raw.trim();
    if (/^data:image\/(png|jpeg|jpg|webp|gif|bmp);base64,[A-Za-z0-9+/=]+$/i.test(s)) return s;
    return '';
  }

  let activeWs = null;
  let reconnectTimer = null;
  let backoffMs = 1000;

  function connect() {
    if (reconnectTimer !== null) {
      clearTimeout(reconnectTimer);
      reconnectTimer = null;
    }
    if (activeWs && (activeWs.readyState === WebSocket.OPEN || activeWs.readyState === WebSocket.CONNECTING)) {
      return;
    }
    const ws = new WebSocket(`ws://${location.host}/ws/media`);
    activeWs = ws;
    ws.onopen = () => { backoffMs = 1000; };
    ws.onmessage = (ev) => {
      let data;
      try { data = JSON.parse(ev.data); } catch { return; }
      if (!data || typeof data !== 'object') return;
      const m = data.info || data;
      const cfg = data.config || { theme: 'glass', hide_when_paused: false, show_progress: true, show_platform_badge: true };

      title.textContent = m.title || 'Nothing Playing';
      artist.textContent = m.artist || m.album || '';
      const plat = Object.prototype.hasOwnProperty.call(ALLOWED_PLATS, m.platform) ? m.platform : 'other';
      const theme = Object.prototype.hasOwnProperty.call(ALLOWED_THEMES, cfg.theme) ? cfg.theme : 'glass';

      card.className = `card theme-${theme} ${m.is_playing ? 'playing' : 'paused'} ${cfg.hide_when_paused && !m.is_playing ? 'hidden-idle' : ''}`;
      pill.className = `pill ${plat} ${cfg.show_platform_badge === false ? 'hidden' : ''}`;
      pill.textContent = plat === 'spotify' ? 'SPOTIFY' : plat === 'ytmusic' ? 'YT MUSIC' : 'MEDIA';
      prog.className = `progress-wrap ${cfg.show_progress === false ? 'hidden' : ''}`;
      bar.className = `bar-fill ${plat}`;

      const thumb = safeThumbUrl(m.thumbnail_data_url);
      if (thumb) {
        art.src = thumb;
        art.classList.add('visible');
        disc.style.display = 'none';
      } else {
        art.classList.remove('visible');
        disc.style.display = 'block';
      }

      livePos = Number.isFinite(m.position_secs) ? m.position_secs : 0;
      liveDur = Number.isFinite(m.duration_secs) ? m.duration_secs : 0;
      livePlaying = !!m.is_playing;
      lastTick = Date.now();
      renderProgress();
    };
    ws.onerror = () => { try { ws.close(); } catch (_e) {} };
    ws.onclose = () => {
      if (activeWs === ws) activeWs = null;
      if (reconnectTimer === null) {
        const delay = backoffMs;
        backoffMs = Math.min(8000, backoffMs * 2);
        reconnectTimer = setTimeout(connect, delay);
      }
    };
  }
  window.addEventListener('beforeunload', () => {
    clearInterval(progressTimer);
    if (reconnectTimer !== null) clearTimeout(reconnectTimer);
    if (activeWs) { try { activeWs.close(); } catch (_e) {} }
  });
  connect();
</script>
</body>
</html>"#,
        ),
    )
}
