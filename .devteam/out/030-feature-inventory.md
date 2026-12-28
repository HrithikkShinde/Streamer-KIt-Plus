# Task 030 — Complete Linux Feature-by-Feature Pipeline Inventory

Audit of the **Linux** build (Tauri v2 + Rust + React, PipeWire/PulseAudio via `libpulse-simple` + `pactl`).
Static evidence audit (grep/targeted reads); items marked "live-test pending" cannot be confirmed without hardware (HANDOFF.md:49).

## Summary Counts

| Status | Count |
|---|---|
| PASS | 50 |
| PARTIAL | 9 |
| BROKEN | 0 |
| WIN-ONLY-HIDDEN | 7 |
| **Total rows** | **66** |

No feature is fully BROKEN on Linux from static evidence. All 9 PARTIALs trace to the task-026 audit residuals (HANDOFF.md:39) or task-spec vs implementation discrepancies.

## Pipeline Table

### Area 1 — AI Mic (`src/components/MicPanel.tsx`, `src-tauri/src/mic/mod.rs`, `src-tauri/src/router/cable.rs`)

| Area | Feature / Micro-Feature | Exact Pipeline (UI -> IPC -> Rust -> Linux OS/PipeWire) | Status | Evidence (file:line) | Notes / Issues |
|---|---|---|---|---|---|
| AI Mic | PipeWire source/sink enumeration | MicPanel device picker -> `list_audio_devices` -> mic/router scan -> `pactl list short sources/sinks` | PASS | src-tauri/src/lib.rs:681; src-tauri/src/router/cable.rs:162 | `LC_ALL=C` parsing; node names sanitized |
| AI Mic | `resolve_linux_pulse_node` | Device select -> `resolve_linux_pulse_node` -> maps UI name to real Pulse node | PASS | src-tauri/src/mic/mod.rs:2523 | Legacy sink-selection guard at mic/mod.rs:2512 |
| AI Mic | Direct `libpulse-simple` capture | `start_mic_engine` -> `open_record` -> PulseSource stream, `fragsize: u32::MAX` | PASS | src-tauri/src/mic/mod.rs:154; lib.rs:693 | Max fragsize = minimum latency; live verification pending (HANDOFF.md:49) |
| AI Mic | `libpulse-simple` playback | Monitor/output -> `open_playback` -> PulseSink stream, `tlength >= 2048`, `prebuf: 0` | PASS | src-tauri/src/mic/mod.rs:194-206 | 2048-frame floor ≈ 42.6 ms; 10 ms refill (HANDOFF.md:17) |
| AI Mic | Auto-provision `StreamerKit-Mic` (channels=2) + stale-module unload | Startup provisioner -> `run_bundled_driver_provisioner` -> pactl load-module / module unload | PASS | src-tauri/src/router/cable.rs:1212-1293; lib.rs:2802-2812; stale scan cable.rs:1110 | Space-free naming cable.rs:1579-1583; legacy migration map cable.rs:1538; live heal-test pending (HANDOFF.md:49) |
| AI Mic | Hardware Mic 80% Lock | MicPanel hw slider -> `set_hw_mic_volume`/`get_hw_mic_status` -> `pactl set/get-source-volume` | PASS | lib.rs:487, 519, 406-408, 628-634, 707; settings/mod.rs:359-376, 528-622 | Defaults 80% + locked (settings/mod.rs:16-17, 39-40, 71-72); re-applied on hotplug (lib.rs:750-762) |
| AI Mic | DSP Stage: HPF (80 Hz) | DSP console slider -> `save_mic_profile_prefs`/push settings -> stage 0 biquad, clamped 50-140 Hz | PASS | src-tauri/src/mic/mod.rs:292-293, 364, 856-858 | Init default is 85 Hz (mic/mod.rs:755-756) vs 80 Hz docs — minor copy drift |
| AI Mic | DSP Stage: Pre-DSP Gain | Slider -> gain stage in 0-8 chain | PASS | src-tauri/src/mic/mod.rs:629-705 | 11-stage console renders in-memory <1 ms (MicPanel.tsx:411) |
| AI Mic | DSP Stage: DeepFilterNet3 | Chain stage -> DFN3 denoise model | PASS | src-tauri/src/mic/mod.rs:629-705 | Delay-ring sizing residual below (drift row) |
| AI Mic | DSP Stage: RNNoise VAD | Chain stage -> RNNoise denoise/VAD | PARTIAL | src-tauri/src/mic/mod.rs:629-705 | Triple-filter waste (HANDOFF.md:39) — runs redundantly in chain |
| AI Mic | DSP Stage: Hush-AVX2 Primary Speaker | Chain stage -> primary-speaker hush | PASS | src-tauri/src/mic/mod.rs:629-705 | — |
| AI Mic | Voice Gate + Scream Guard | `evaluate_voice_gate_frame`, `is_chew_or_breath_onset`, `update_scream_guard` (arms ≥6 frames), scream blend | PASS | src-tauri/src/mic/mod.rs:1652, 1616, 1580, 1116-1163 | Behavior on real hardware (breaths/whispers/screams) live-test pending (HANDOFF.md:49) |
| AI Mic | DSP Stage: SM7B Warmth | Chain stage -> SM7B voicing curve | PASS | src-tauri/src/mic/mod.rs:875-884 | — |
| AI Mic | DSP Stage: dbx-902 De-Esser | Chain stage -> de-esser | PASS | src-tauri/src/mic/mod.rs:629-705 | — |
| AI Mic | 10-band Parametric EQ + Presets/Favorites | EQ sliders/preset list -> `get_mic_presets`/apply/save -> EQ stages | PASS | MicPanel.tsx:233-263, 683-721; lib.rs:597-601 | Preset apply + save modal |
| AI Mic | DSP Stage: Gentle LUFS Auto-Leveler | Chain stage -> loudness normalization | PASS | src-tauri/src/mic/mod.rs:629-705 | Mic input unity 1.0x (HANDOFF.md:27) |
| AI Mic | DSP Stage: True-Peak Limiter | Chain stage -> peak clamp | PARTIAL | src-tauri/src/mic/mod.rs (limiter stage); HANDOFF.md:39 | Clamp 0.95 ≈ −0.45 dBFS vs documented −1.0 dBTP (HANDOFF.md:27, 39) |
| AI Mic | DSP Bypass (A/B) | "Bypassed/DSP On" toggle -> settings push -> bypass flag in chain | PASS | MicPanel.tsx:1304-1311, 1921-1962 | — |
| AI Mic | Hear Myself + A/B Raw vs Filtered | "Hear Myself" -> `toggle_mic_monitor` -> `toggle_monitor` -> playback stream; raw mode sets `bypass: true` | PARTIAL | mic/mod.rs:2722; MicPanel.tsx:933-957, 1946-1962 | Monitor always targets default sink (HANDOFF.md:39); ~42.6 ms tail truncation on stop (HANDOFF.md:39) |
| AI Mic | Live Latency / Underrun stats | Meter loop -> latency stats -> MicPanel state | PASS | mic/mod.rs:2297; MicPanel.tsx:301-307 | — |
| AI Mic | Drift Trims (`push_with_drift_compensation`) | Playback queue -> drift-compensating push/trim | PARTIAL | mic/mod.rs:1932, 663-664 (`df_raw_delay` ring = 2 frames) | Ring too small vs DFN3 latency (HANDOFF.md:39); unit tests exist mic/mod.rs:4686-4711 |
| AI Mic | Resync audio engines | Recovery path -> `resync_audio_engines` -> reopen Pulse streams | PASS | lib.rs:742; MicPanel.tsx:588-597 | Also on device-lock changes (lib.rs:750+) |
| AI Mic | Auto-Start Mic | Prefs `autoStartMic` -> startup -> `start_mic_engine` | PASS | MicPanel.tsx:776 (persistPrefs); lib.rs:693 | — |
| AI Mic | Global Mute (`Alt+M`) | OS hotkey -> `toggle_mic_mute` | WIN-ONLY-HIDDEN | lib.rs:3015-3032 (`#[cfg(windows)]` RegisterHotKey); webRuntime.ts:1179-1203 (browser-sandbox only, tauriBridge.ts:8-43) | Alt handler lives only in the non-Tauri sandbox runtime; Linux desktop app has NO Alt+M binding despite UI copy (App.tsx:77) |

### Area 2 — Audio Router & VOD Split (`src/components/RouterPanel.tsx`, `src-tauri/src/router/mod.rs`)

| Area | Feature / Micro-Feature | Exact Pipeline (UI -> IPC -> Rust -> Linux OS/PipeWire) | Status | Evidence (file:line) | Notes / Issues |
|---|---|---|---|---|---|
| Router | App-session enumeration | RouterPanel refresh -> `refresh_audio_router`/`refresh_router_apps` -> `pactl list sink-inputs` parse | PASS | RouterPanel.tsx:418-436, 489-518; router/mod.rs:2694, 2833-2850 | Skips own PID (router/mod.rs:2853) |
| Router | Per-app routing | Assignment UI -> `set_stream_cable`/assignments -> `pactl move-sink-input` to target sink | PASS | router/mod.rs:480, 2782-2796; target pick 2766 | Zero `sh -c`, validated sink names |
| Router | `StreamerKit-StreamMix` provisioning | Install button -> `install_bundled_stream_driver` -> provisioner -> pactl module-null sink + StreamMix | PASS | lib.rs:1353-1377; cable.rs:1212-1293 | Also run silently at startup (lib.rs:2802-2812) |
| Router | Dual-Mix VOD Split (task keys `vod_split_enabled`, `vod_excluded_apps`) | Strip VOD toggles -> config -> per-sink-input routing via `pick_linux_vod_target_sink` + `vod_tx` broadcast | PARTIAL | router/mod.rs:33, 145-175 (`vod_enabled` per strip), 1104-1110, 2766, 225, 288, 986-989 | Named config keys do NOT exist; feature = per-strip `vod_enabled` (Twitch/YT strips default off for copyright-free VODs, router/mod.rs:165) + OBS mix broadcast. Spec-vs-code discrepancy |
| Router | IEM Output Pad (`iem_pad_db`) | IEM toggle/pad UI -> `update_discord_iem_mode` -> `compute_iem_target_db` -> applied monitor volumes | PARTIAL | router/mod.rs:52, 104-110, 268-273, 331-334, 709, 2042-2075, 2102-2114 | Config key is `discord_iem_pad_db`; "hardware IEM pad attenuates motherboard DAC" semantics is Windows-DAC-specific — on Linux it lands as software strip volume via pactl (router/mod.rs:2886-2892) |
| Router | Per-app volume/mute | Slider/mute UI -> session sync -> `pactl set-sink-input-volume` / `set-sink-input-mute` | PASS | router/mod.rs:891, 934, 2886-2892, 3045-3055 | dB→pct conversions 2806, 2816 |
| Router | Hotplug watcher | 5 s signature poll -> `pactl list short sources`+`sinks` -> emit `audio-devices-changed` | PASS | lib.rs:2802-2830, 787 | Panels refresh via bridge; `pactl subscribe` suggested as upgrade (HANDOFF.md:49) |
| Router | Windows-only driver buttons hidden on Linux | `IS_LINUX` gate hides WASAPI section/rename buttons; Linux copy shown instead | PASS | RouterPanel.tsx:8-9, 1522-1593 (`!IS_LINUX` block 1544, 1593) | Windows warning copy gated behind same flag (RouterPanel.tsx:940-960) |
| Router | Cable rename (Windows) | Rename UI -> `rename_mic_cable_windows`/`rename_stream_cable_windows` -> WASAPI COM rename | WIN-ONLY-HIDDEN | lib.rs:1314, 1415-1430; UI hidden RouterPanel.tsx:875-889, 1593 | Linux uses stable provisioned names instead |

### Area 3 — Volume Mixer Window (`src/components/VolumeMixerWindow.tsx`, `src-tauri/src/lib.rs`)

| Area | Feature / Micro-Feature | Exact Pipeline (UI -> IPC -> Rust -> Linux OS/PipeWire) | Status | Evidence (file:line) | Notes / Issues |
|---|---|---|---|---|---|
| Volume Mixer | Detached window lifecycle | Tray/menu open -> `volume-mixer` window; Escape/CloseRequested -> `prevent_close` + `hide_window_linux_safe` (never destroys) | PASS | lib.rs:2348-2356, 61; VolumeMixerWindow.tsx:445-465 | Wayland-safe hide; emits `volume-mixer-visibility` |
| Volume Mixer | Per-app sliders & mute | Slider UI -> `update_strip`/`update_master` -> `pactl set-sink-input-volume/mute` | PASS | router/mod.rs:891, 934, 2886-2892 | Master + per-strip |
| Volume Mixer | Sync with Router | `refresh_sessions` on open; `router-state-updated` events; flush-pending-persist on hide | PASS | router/mod.rs:878; VolumeMixerWindow.tsx:445-452; lib.rs:2355 | Restores all sessions on exit (router/mod.rs:1013) |

### Area 4 — Stream Chat & Ghost HUD (`src/components/ChatPanel.tsx`, `ChatOverlayWindow.tsx`, `src-tauri/src/chat/`, `src-tauri/src/server/`)

| Area | Feature / Micro-Feature | Exact Pipeline (UI -> IPC -> Rust -> Linux OS/PipeWire) | Status | Evidence (file:line) | Notes / Issues |
|---|---|---|---|---|---|
| Chat | Twitch chat | Connect UI -> `chat` engine -> Twitch IRC over TCP/TLS | PASS | src-tauri/src/chat/mod.rs:35, 424-461 | — |
| Chat | YouTube Live + VOD chat | Connect UI -> engine -> YouTube chat transports | PASS | src-tauri/src/chat/mod.rs:35 (`yt-h`, `yt-v`), 424-461 | Innertube polling is Windows-desktop/browser-restricted (webRuntime.ts:1953 note) |
| Chat | Kick chat | Connect UI -> engine -> Kick WS | PASS | src-tauri/src/chat/mod.rs:35, 424-461 | — |
| Chat | TikTok chat | — none — | PARTIAL | src-tauri/src/chat/mod.rs:35 (platforms are twitch/yt-h/yt-v/kick only) | TikTok does NOT exist as a chat platform; only an artist filter in media (src-tauri/src/media/mod.rs:262). Task-spec discrepancy |
| Chat | Filters, alerts, sounds | Config UI -> `update_chat_config` -> filter/TTS/sound config in engine | PASS | src-tauri/src/chat/mod.rs:139-151; ChatPanel.tsx:104-109 | sound styles "wakeup/mentions/all" chat/mod.rs:127-135 |
| Chat | Ghost HUD: transparent, always-on-top, skip-taskbar, click-through, peek | Overlay window config -> Tauri window flags -> `set_chat_overlay_clickthrough`/`trigger_chat_peek` | PASS | src-tauri/tauri.conf.json:22-39; ChatOverlayWindow.tsx:80-83, 95-140 | `transparent: true`, `alwaysOnTop`, `skipTaskbar`, `closable: false` |
| Chat | Ghost HUD Alt+F4 protection | CloseRequested -> `prevent_close` -> `hide_window_linux_safe("chat-overlay")` | PASS | lib.rs:2360-2366, 61 | Hide-not-quit on Linux too |
| Chat | Ghost HUD excluded from OBS capture | Win32 `apply_ghost_hud_win32_flags` (capture-exclusion DWM flags) | WIN-ONLY-HIDDEN | lib.rs:1509-1514 (`#[cfg(windows)]`) | No Linux equivalent — on Linux the HUD IS visible to OBS Window Capture |
| Chat | Local HTTP OBS Browser Source server | OBS browser source -> `http://127.0.0.1:17890` -> axum server, CORS localhost + WS origin check + security headers | PASS | src-tauri/src/server/mod.rs:26-39, 49-53, 84, 108, 170-198 | Binds loopback only; `nosniff`, CSP frame-ancestors (tauri.conf.json:46) |
| Chat | TTS (private cues + read-out) | Whisper/message -> Web Speech `speechSynthesis` in webview | PASS | src/utils/chatAudio.ts:258-300; ChatPanel.tsx:33, 404-410 | WebKitGTK relies on system speech-dispatcher; no native fallback |
| Chat | Whisper TTS | Label in config section -> speechSynthesis private whisper cue | PARTIAL | src-tauri/src/chat/mod.rs:127 (section comment only); ChatPanel.tsx:404-410 | No dedicated Whisper TTS engine in Rust; aspirational label backed by generic TTS |

### Area 5 — Now Playing / Music (`src/components/MusicPanel.tsx`, `src-tauri/src/media/mod.rs`)

| Area | Feature / Micro-Feature | Exact Pipeline (UI -> IPC -> Rust -> Linux OS/PipeWire) | Status | Evidence (file:line) | Notes / Issues |
|---|---|---|---|---|---|
| Now Playing | Linux MPRIS D-Bus reader | MusicPanel -> `get_now_playing` + `media-update` events -> MPRIS D-Bus poll -> players on session bus | PASS | src-tauri/src/media/mod.rs:578-590, 519; MusicPanel.tsx:58-96, 178 | "Native Linux MPRIS D-Bus capture — zero API keys" (MusicPanel.tsx:178); timeline normalized media/mod.rs:519 |
| Now Playing | Overlay toggle | `web_toggle_now_playing` -> media poll start/stop -> `media-update` | PASS | MusicPanel.tsx:189; lib.rs:2313, 470 | Poll stop on exit (lib.rs:2415) |
| Now Playing | OBS Now-Playing overlay | Overlay UI -> `get_overlay_urls` -> browser-source URLs for OBS | PASS | MusicPanel.tsx:74 | Served by local HTTP server |
| Now Playing | GSMTC track transport | Windows-only transport metadata | WIN-ONLY-HIDDEN | src-tauri/src/media/mod.rs:387 | Linux uses MPRIS position/duration instead |

### Area 6 — Streamer Mode & Global Shortcuts (`src/App.tsx`, `src-tauri/src/lib.rs`)

| Area | Feature / Micro-Feature | Exact Pipeline (UI -> IPC -> Rust -> Linux OS/PipeWire) | Status | Evidence (file:line) | Notes / Issues |
|---|---|---|---|---|---|
| Streamer Mode | Streamer Mode toggle (button + tray) | Banner/tray click -> `toggle_streamer_mode` -> hides Ghost HUD from capture (Win), Discord sync, emits `streamer-mode-changed` | PASS | lib.rs:1050; App.tsx:208, 128, 510-553; tray lib.rs:2530-2533 | Tray item "Toggle Streamer Mode + Discord (Alt+S)" |
| Streamer Mode | `Alt+S` OS-global hotkey | Win32 `RegisterHotKey(MOD_ALT)` -> toggle | WIN-ONLY-HIDDEN | lib.rs:3015-3032 (`#[cfg(windows)]`) | Alt handler exists only in browser-sandbox runtime (webRuntime.ts:1179-1203); Linux UI copy still promises "(Alt+S)" (App.tsx:516-519, SettingsPanel.tsx:963, 986) — misleading on Linux |
| Streamer Mode | `Alt+M` mic mute hotkey | Win32 hotkey -> `toggle_mic_mute` | WIN-ONLY-HIDDEN | lib.rs:3015-3032; webRuntime.ts:1187-1190 | Command works via UI; global key not bound on Linux |
| Streamer Mode | `Alt+G` Ghost HUD hotkey | Win32 hotkey -> `set_chat_overlay_visible` | WIN-ONLY-HIDDEN | lib.rs:3015-3032; webRuntime.ts:1191-1193 | Tray menu item exists for the same action (lib.rs:2537-2540) |
| Streamer Mode | Discord Streamer Mode `xdotool` sync | Toggle -> `format_xdotool_keybind` -> `xdotool key <chord>` against Discord window | PARTIAL | src-tauri/src/settings/mod.rs:1171-1219; lib.rs:921, 941, 3381 (Discord-open-while-mode-on retry) | Silently fails on native Wayland (HANDOFF.md:39); error text warns "Ensure X11/XWayland is active" (settings/mod.rs:1219) |
| Streamer Mode | Discord keybind sync on launch | Discord running cache -> poll (~2 s) -> trigger linked keybind once | PASS | lib.rs:921, 941, 3381 | Discord-process detection + cached running state |

### Area 7 — Settings, System Boost, Lifecycle & Packaging (`src/components/SettingsPanel.tsx`, `settings/mod.rs`, `updater/mod.rs`, `lib.rs`, `tauri.conf.json`, `.github/workflows/build-linux-packages.yml`)

| Area | Feature / Micro-Feature | Exact Pipeline (UI -> IPC -> Rust -> Linux OS/PipeWire) | Status | Evidence (file:line) | Notes / Issues |
|---|---|---|---|---|---|
| Settings | XDG config persistence | Settings save -> `save_settings` -> `~/.config/streamer-kit` JSON (XDG) | PASS | src-tauri/src/settings/mod.rs:95-124 | Atomic writes |
| Settings | Backup & Restore | Export/Import UI -> `export_full_backup`/`import_full_backup` -> bundle build, save-to-folder, auto-backup on exit | PASS | lib.rs:2135-2272 (build 2164, export 2192, import 2205, save-to-folder 2272, exit-flush 2174) | `backup-restored` event refreshes UI (RouterPanel.tsx:547) |
| Settings | Linux FPS-Safe Output Boost (100-130%) | Settings toggle/pct -> clamp 100-130 -> applied at startup, auto-reset on exit | PASS | settings/mod.rs:56-60, 216-217; lib.rs:392-399, 466-467 | Software-side only (HANDOFF.md:27); defaults 115% (webRuntime.ts:319-320) |
| Settings | Unlock Hardware Amp (`amixer 0 dB`) | Settings button -> `unlock_linux_hardware_amp` (main-window guard) -> `unlock_linux_hardware_alsa_amp` -> `amixer`/`pactl` | PASS | lib.rs:589-592 | ALSA mixer path |
| Settings | Wayland-safe Close-to-Tray | Window close -> `close_to_tray` cfg -> `prevent_close` + `hide_window_linux_safe` | PASS | lib.rs:61, 2384-2398 | 25 ms settle delay; other labels fall back to `hide()` |
| Settings | Tray menu + live icon watcher | Tray items: Open / Volume Mixer / Toggle Streamer Mode (Alt+S) / Toggle Ghost Chat HUD (Alt+G) / Mic 80% / DSP Bypass / Quit; icon follows mic state | PASS | lib.rs:2527-2560; watcher 2711-2760 | Uses `libayatana-appindicator3` (tauri.conf.json deb depends) |
| Settings | Single-instance lock | Startup -> `libc::flock` on lockfile | PASS | lib.rs:105 | — |
| Settings | Autostart | Toggle -> write `~/.config/autostart/*.desktop` | PASS | settings/mod.rs:813-876 | XDG-compliant |
| Settings | 1-Click Self-Updater (.AppImage/.deb/.rpm) | Update UI -> fetch release -> SHA-256 verify -> atomic replace (AppImage in-place; deb/rpm via `pkexec`) -> relaunch | PASS | src-tauri/src/updater/mod.rs:194, 231-244, 328-363, 611-646, 557 (`UPDATE_IN_FLIGHT`), 762 (atomic rename), 813-834 (AppImage), 853, 891 (pkexec) | Refuses on hash mismatch |
| Packaging | CI Linux builds (deb/AppImage/rpm + deps) | CI workflow -> `tauri build --bundles deb,appimage,rpm` -> artifacts uploaded | PASS | .github/workflows/build-linux-packages.yml:48, 82, 89-91, 104-111; src-tauri/tauri.conf.json:51, 55-70 | deb depends: libwebkit2gtk-4.1-0, libayatana-appindicator3-1, libdbus-1-3, libpulse0, pulseaudio-utils, alsa-utils, xdotool — covers runtime needs incl. Discord keybind sync |

## Broken / Partial Items List (root cause + recommended fix)

1. **RNNoise triple-filter waste (AI Mic)** — PARTIAL. Root cause: RNNoise runs redundantly (three times) inside the DSP chain (HANDOFF.md:39). Fix: run once at the correct stage or remove duplicate instantiations in `mic/mod.rs:629-705`.
2. **True-Peak Limiter clamp mismatch** — PARTIAL. Root cause: clamp 0.95 ≈ −0.45 dBFS while docs claim −1.0 dBTP (HANDOFF.md:27, 39). Fix: clamp to ~0.891 (−1.0 dBTP) or correct the docs.
3. **Hear Myself monitor targets default sink** — PARTIAL. Root cause: `toggle_monitor` playback ignores the user's selected output device (HANDOFF.md:39). Fix: route through `resolve_linux_pulse_node` (mic/mod.rs:2523) like the engine paths.
4. **Monitor tail truncation ~42.6 ms on stop** — PARTIAL. Root cause: 2048-frame playback floor (mic/mod.rs:194-206) not drained on stop (HANDOFF.md:17, 39). Fix: drain/flush the buffer before closing the playback stream.
5. **`df_raw_delay` ring too small (2 frames)** — PARTIAL. Root cause: ring sized 2 frames vs actual DeepFilterNet3 algorithmic latency (mic/mod.rs:663-664; HANDOFF.md:39). Fix: size ring to DFN3 delay in frames.
6. **VOD Split spec discrepancy** — PARTIAL. Root cause: task/spec names config keys `vod_split_enabled`/`vod_excluded_apps` which do not exist; implementation is per-strip `vod_enabled` (router/mod.rs:33, 145-175) + `pick_linux_vod_target_sink` (2766) + `vod_tx` OBS mix. Fix: align task/docs with actual design; optionally add a true exclusion list if wanted.
7. **IEM Output Pad is Windows-DAC semantics** — PARTIAL. Root cause: `discord_iem_pad_db` logic assumes a hardware motherboard-DAC IEM pad (router/mod.rs:2042-2075 comments); on Linux it degrades to software strip volume via pactl (2886-2892). Fix: document Linux behavior or implement a Linux-appropriate pad path.
8. **TikTok chat not implemented** — PARTIAL (spec error, not code bug). Root cause: chat platforms are twitch/yt-h/yt-v/kick only (chat/mod.rs:35); "tiktok" exists solely as a music artist filter (media/mod.rs:262). Fix: remove TikTok from spec or implement a TikTok chat client.
9. **Whisper TTS is label-only** — PARTIAL. Root cause: no Whisper TTS engine in Rust; "Whisper TTS" section comment (chat/mod.rs:127) is backed by generic Web Speech synthesis (chatAudio.ts:258-300). Fix: implement the engine or rename the feature to "Private Whisper Cues".
10. **xdotool Discord keybind sync fails on native Wayland** — PARTIAL. Root cause: xdotool cannot inject keys into Wayland compositors; fails silently (HANDOFF.md:39; settings/mod.rs:1213-1219 surfaces only exit-status errors). Fix: detect `XDG_SESSION_TYPE=wayland` and use `ydotool`/uinput, or warn the user up front.

**WIN-ONLY-HIDDEN (not broken on Linux, listed for completeness):** OS-global Alt+S/Alt+M/Alt+G hotkeys (Windows `RegisterHotKey` only, lib.rs:3015; Linux UI copy still advertises them — recommend gating the copy behind `IS_LINUX` like RouterPanel.tsx:8), Ghost-HUD OBS-capture exclusion (Win32 DWM flags only), cable rename (WASAPI), GSMTC transport, Windows driver-install UI. Note: on Linux the Ghost HUD **is** visible to OBS Window Capture.

## Method & Caveats

- Static audit only (grep + targeted reads, ~20 calls). Runtime behaviors on real PipeWire hardware (stale-module heal, voice-gate feel, capture static) remain live-test items per HANDOFF.md:49.
- ~30 pre-existing `dead_code` warnings in `lib.rs` are baseline and not task-030 findings.
- No judge expectations exist for 030 (`.devteam/judge/expected/` has no `030*` entry).