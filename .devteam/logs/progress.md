001 | 15m | 1 | 7/7 (100%) | Chat Overlay DWM transparency, strip Min/Max/Close, Alt+F4 guard verified
002 | 15m | 1 | 5/5 (100%) | Stream cable auto-retry (1.5s), mono downmix, tap drain, virtual-cable default warning verified
003 | 12m | 1 | 5/5 (100%) | MAIN_WINDOW_VISIBLE sync, privileged IPC window guards, secondary-windows capability, OBS overlay headers verified
004 | 15m | 1 | 3/3 (100%) | React tray polling pause, MicPanel favorites/EQ, chatAudio Unicode mentions & deferred TTS, emotes platform scope, 26/26 Vitest green
005 | 15m | 1 | 4/4 (100%) | Full post-fix audit complete: 26/26 Vitest, ESLint 0, Vite build OK, 36/36 Rust tests, Clippy 0 errors
006 | 6.5m | 1 | 7/7 (100%) | Critical I16 left-channel fix, Noise Gate gate_gain, VolumeMixer discardPendingPersists, ChatOverlay glass platform, security hardening (Gemini Desktop App worker)
007 | 2m | 1 | 4/4 (100%) | Prevent Stream Audio virtual cable from hijacking Windows Default Input/Output + startup/wake guard + 2 new unit tests (Gemini Desktop App worker)

## 2026-12-27 — Task 008 (Linux Core)
- Status: DONE
- Files: `.cargo/config.toml`, `src-tauri/Cargo.toml`, `src-tauri/src/mic/mod.rs`, `src-tauri/src/settings/mod.rs`, `src-tauri/src/media/mod.rs`
- Verification: `cargo test --offline --manifest-path src-tauri/Cargo.toml` (42/42 passed), `npm run test` (26/26 passed), `npm run lint` (0 errors), `npm run build` (clean).

## 2026-12-27 — Task 009 (Universal Linux Virtual Mic & Hardware Mic Gain Guard)
- Status: DONE (commit `15bb3e9`)
- Files: `src-tauri/src/router/cable.rs`, `src-tauri/src/settings/mod.rs`, `HANDOFF.md`
- Verification: `cargo test --offline --manifest-path src-tauri/Cargo.toml` (45/45 passed), `npm run test` (26/26 passed), `npm run lint` (0 errors), `npm run build` (clean).

## 2026-12-27 — Task 010 (Universal Linux Audio Router & IEM Pad)
- Status: DONE (commit `fd6d6c7`, 3m 02s worker runtime)
- Files: `src-tauri/src/router/mod.rs`, `HANDOFF.md`, `.devteam/lessons.md`
- Verification: `cargo test --offline --manifest-path src-tauri/Cargo.toml` (47/47 passed), `npm run test` (26/26 passed), `npm run lint` (0 errors), `npm run build` (clean).

## 2026-12-27 — Task 011 (Linux Updater & Chat Overlay Click-Through)
- Status: DONE (5m 31s worker runtime)
- Files: `src-tauri/src/updater/mod.rs`, `src-tauri/src/lib.rs`, `HANDOFF.md`
- Verification: `cargo test --offline --manifest-path src-tauri/Cargo.toml` (49/49 passed), `npm run test` (26/26 passed), `npm run lint` (0 errors), `npm run build` (clean).

## 2026-12-27 — Task 012 (Linux Packaging, Dual-OS CI & Build Script)
- Status: DONE (commit `3a47b8a`, 2m 03s worker runtime)
- Files: `src-tauri/tauri.conf.json`, `.github/workflows/build-linux-packages.yml`, `scripts/build-linux.sh`, `HANDOFF.md`, `.devteam/lessons.md`
- Verification: `bash -n scripts/build-linux.sh`, `cargo test --offline` (49/49 passed), `npm run test` (26/26 passed), `npm run lint` (0 errors), `npm run build` (clean).

## 2026-12-27 — Task 013 (Full Linux + v0.1.37 Merge Bug Audit & Verification)
- Status: DONE — Verdict **GO** (0 Critical, 0 High, 1 Medium `M-01`, 1 Low `L-01`)
- Report: `.devteam/out/013-audit.md` (commit `47f8de5`)
- Verification: `bash -n scripts/build-linux.sh`, `cargo test --offline` (54/54 passed), `npm run test` (27/27 passed), `npm run lint` (0 errors), `npm run build` (clean 2.10s), live PikaOS PipeWire/MPRIS probe passed.
- **2026-12-27 | Task 014 (Qwen4-128K)** — `DONE` (`ae1724e`). Updated `README.md` (+87/-28), `docs/USER_GUIDE.md` (+82/-28), and `HANDOFF.md` for Windows + Linux (PipeWire/PulseAudio, `.deb`/`.AppImage`/`.rpm`, 1-click self-updater, Wayland notes, Linux troubleshooting); fixed pre-existing TOC anchor; `npm run test` 27/27 passed.
- **2026-12-27 | Task 015 (Qwen4-128K)** — `DONE` (`70888be`). Added Linux FPS-Safe Output Volume Boost (`100–130%` PipeWire float gain + auto-restore on OFF/exit + yields to IEM Pad), 1-click Unlock Hardware ALSA Amp (`0 dB`), and guaranteed unconditional `win.minimize()` before `win.hide()` on Wayland; 58/58 Rust + 27/27 Vitest + lint + build green.
- **2026-12-27 | Task 016 (Qwen4-128K)** — `DONE` (`de2ece2`). Removed Linux `+6 dB` (`* 2.0`) mic pre-DSP boost (fixes clipping + mid-sentence gate cutoffs), added `alsa-utils` + `xdotool` to `tauri.conf.json` `deb.depends`, cleaned stale CI bundle dir; 58/58 Rust + 27/27 Vitest + lint + build green.
- **2026-12-27 | Task 017 (Qwen4-128K)** — `DONE`. Fixed startup Tokio reactor panic at `src-tauri/src/lib.rs:2497` (`std::thread::spawn` instead of bare `tokio::task::spawn_blocking` inside `.setup()`).
- **2026-12-27 | Task 018 (Qwen4-128K)** — `DONE` (`a96feba`). Added `sustained_close_vocal` continuation guard in `evaluate_voice_gate_frame` + unit test (59/59 Rust tests passing).
- **2026-12-27 | Task 019 (Qwen4-128K)** — `DONE`. Switched Linux `Hear Myself` (`toggle_monitor`) from `cpal` ALSA bridge to direct 48 kHz F32 `libpulse-simple` + gated unused Linux `cpal` imports; 59/59 Rust tests green, zero new warnings.
- **2026-12-27 | Task 020 (Qwen4-128K)** — `DONE`. Removed all 4 remaining `cpal::default_host()`/ALSA calls in `src-tauri/src/router/mod.rs` on Linux; 100% pure PipeWire/PulseAudio across the entire Linux app; 59/59 Rust tests green.
- **2026-12-27 | Task 021 (Qwen4-128K)** — `DONE`. Fixed PipeWire quantum micro-underrun buzz (`tlength >= 2048`, `prebuf: 0`, `minreq = 10ms`) and removed `Hear Myself` partial-frame zero-padding clicks in `src-tauri/src/mic/mod.rs`.
- **2026-12-27 | Task 022 (Qwen4-128K)** — `DONE` (`d2dff2e`). Implemented Horror-Game Scream Guard (`update_scream_guard` + 2-frame raw delay alignment + click-free crossfade + Voice Gate hold + unit test) in `src-tauri/src/mic/mod.rs`; 60/60 Rust tests green, zero new warnings.
- **2026-12-27 | Task 023 (Qwen4-128K)** — `DONE`. Added Chew & Breath Onset Rejection Guard (`is_chew_or_breath_onset` + `1.35 kHz` low/hi RMS ratio + unit test) in `src-tauri/src/mic/mod.rs`.
- **2026-12-27 | Task 024 (Qwen4-128K)** — `DONE`. Tightened Scream Guard (`hysteresis_open` required, `-16 dBFS` / `+28 dB` above floor, max blend `0.65`, never opens gate from silence on mic taps/doorbells) + updated unit test in `src-tauri/src/mic/mod.rs`.
- **2026-12-27 | Task 025 (Qwen4-128K)** — `DONE`. Removed volume-only `sustained_close_vocal` from `evaluate_voice_gate_frame` so mic taps/doorbells right after speech cannot reset the gate hold timer + updated regression test.
- **2026-12-27 | Task 026 (Qwen4-128K)** — `DONE` (`.devteam/out/026-audit.md`). Full read-only DSP (Stages 0–8 + PipeWire I/O) & Linux feature diagnosis completed; isolated CRITICAL mic-tap-after-speech bug in `update_scream_guard` (30 ms / no vocal-brightness check) + soft-whisper breath-guard margin.
- **2026-12-27 | Task 027 (Qwen4-128K)** — `DONE`. Applied all 3 verified audit fixes (`vocal_bright` + 60 ms Scream Guard, `+1.0 dB` soft-whisper breath margin, 5s PipeWire hotplug poll) + committed ALSA-free `router/mod.rs` (Task 020).
- **2026-12-28 | Task 028 (Qwen4-128K)** — `DONE`. Switched Linux `streamer_kit_mic` to `channels=2`, unified friendly names to `Streamer Kit Mic` / `Streamer Kit Stream Mix`, added legacy `Streamer_Kit_Mic_Sink` auto-migration in `resolve_linux_pulse_node` + unit test.
- **029** (`b4c911f`): Fixed duplicate `Out: Streamer` (`StreamerKit-Mic` / `StreamerKit-StreamMix` + stale module auto-unload), `open_record` `fragsize: u32::MAX` capture static, tightened nose-breathing (`+4.5 dB` / airy `+8 dB`) & distant kitchen rejection (`onset_prim < 0.36`). Verified: 65/65 Rust, 27/27 Vitest, lint 0, build clean.
- **030** (read-only): Completed full Linux feature-by-feature pipeline inventory in `.devteam/out/030-feature-inventory.md` (66 rows: 50 PASS, 9 PARTIAL, 0 BROKEN, 7 WIN-ONLY-HIDDEN).
- **031** (read-only): Completed full ECC v2.2.3 + Rattle security/quality audit in `.devteam/out/031-ecc-audit.md` (0 CRITICAL, 0 HIGH, 2 MEDIUM, 2 LOW, 24 verified clean checks).
- **032** (`119edf0`): Applied ECC audit fixes — privileged IPC `main`/`volume-mixer` window guards (`lib.rs`), gated Windows-only `Alt+S`/`Alt+M` copy on Linux (`App.tsx`, `SettingsPanel.tsx`), and HTTPS host allowlist in `open_url_in_browser` (`cable.rs`). Verified: 66/66 Rust, 27/27 Vitest, lint 0, build clean, release binary built.
- **033** (`0381a93`): Fixed PipeWire capture `QUANT=0` stall in `PulseSimpleStream::open_record` (`linux_record_frag_bytes` floor = 1024 frames / 21.3 ms). Verified: 67/67 Rust, 27/27 Vitest, lint 0, build clean, release binary rebuilt.
- **034** (`30808a5`): Blocked low-frequency desk thuds/bottle knocks (`is_dull_impact`), non-speech knocks (`is_non_speech_knock`), and louder distant room noise (`+12 dB` / `onset_prim < 0.40`), and tightened `continuing_own_speech` primary hold (`aligned_prim > 0.45` or `> 0.28 && aligned_vad > 0.10`) to eliminate 3–4 s post-knock leaks. Verified: 67/67 Rust, 27/27 Vitest, lint 0, build clean, release binary rebuilt.
- **035** (`58cb691`): Added zero-blanking PipeWire clock-drift compensation in `src-tauri/src/mic/mod.rs` (`pa_simple_get_latency` + `pa_simple_flush`, silence-only 10 ms trim during pauses, 1-sample micro-resampling while speaking, 2400-frame / 50 ms playback cushion floor). Verified: 69/69 Rust, 27/27 Vitest, lint 0, build clean, release binary rebuilt.
- **036** (`28e2b1b`): Fixed Linux `tao-0.38.0` hidden-window `set_ignore_cursor_events(true)` crash (`set_ignore_cursor_events_safe`) and added `win.set_skip_taskbar(true)` in `hide_window_linux_safe` so hidden app lives only in right-side System Tray. Verified: 70/70 Rust, 27/27 Vitest, lint 0, build clean, pushed `30808a5..28e2b1b` to `origin/main` (`linux-v0.1.7`).
- **037** (`963f6db`): Fixed 0.8 s PipeWire delay — `decide_linux_drift_action` treats `<= 0.5 ms` unreported PipeWire latency as `Normal` (no fake silence padding) and `open_playback` caps `maxlength` to `4800` frames (100 ms). Verified: 70/70 Rust, 27/27 Vitest, lint 0, build clean, local release binary rebuilt (not pushed yet).
- **038** (`554111a`): Eliminated 0.8 s Linux startup capture backlog — initialized `MicDspProcessor::new()` + warmup BEFORE opening `pa_in`/`pa_out`, capped `open_record` `maxlength` to `42.6 ms` (`linux_record_max_bytes`), and flushed `pa_in` before entering the loop. Verified: 71/71 Rust, 27/27 Vitest, lint 0, build clean, local release binary rebuilt (not pushed yet).
- **039** (`2e0bf11`): Fixed Windows CI compile error (`&normalized` in `src-tauri/src/router/cable.rs:1362`). Verified: 71/71 Rust, 27/27 Vitest, lint 0, build clean, pushed `554111a..2e0bf11` to `origin/main`.
- **040** (`a59e5fa`): Fixed Linux boot-time static — serialized PipeWire virtual mic provisioning strictly before `mic_auto.start`, added `linux_startup_settle_ms` (`3 s` boot settle + `500 ms` link settle + silent `4 s` post-boot resync on `--autostart`; instant `0 ms` + `300 ms` link settle on manual launch), gated standalone block `0` behind `#[cfg(not(target_os = "linux"))]`. Verified: 72/72 Rust, 27/27 Vitest, lint 0, build clean, local release binary rebuilt (not pushed yet).
- **041** (`e299ca3`): Fixed Linux Update & Restart auto-relaunch — detached `setsid()` relaunch with `--relaunch` in `updater/mod.rs` (removed premature 350/400 ms `exit(0)`), plus 8-second `flock` retry on `--relaunch` in `lib.rs`. Verified: 73/73 Rust, 27/27 Vitest, lint 0, build clean.
- **042** (`f8fe562`): Added native Linux Global Hotkeys (`Alt+M`, `Alt+S`, `Alt+G`, `Alt+L`, `Alt+C`) via XDG `org.freedesktop.portal.GlobalShortcuts` (`dbus 0.9`) in `lib.rs` + Linux in-window `Alt+M`/`Alt+S` fallback and labels in `App.tsx` & `SettingsPanel.tsx`. Verified: 74/74 Rust, 27/27 Vitest, lint 0, build clean, local release binary rebuilt (not pushed yet).
- **043** (`a7b84fb`): Added Studio Mid-Speech De-Breather (`update_mid_speech_breath_duck`) in `src-tauri/src/mic/mod.rs` — ducks sustained >=50 ms unvoiced breaths by -20 dB and stops extending `speech_hold_frames`, leaving <50 ms consonants, speech, and screams untouched. Verified: 75/75 Rust, 27/27 Vitest, lint 0, build clean, local release binary rebuilt (not pushed yet).
- **044** (`767afe2`, built by Glimmer-low): Permanent Linux Global Mic protection — sets `PULSE_PROP=node.dont-move=true`, prevents `resolve_linux_pulse_node`/`resolve_linux_physical_mic_node` from binding to virtual/monitor nodes, and runs `enforce_linux_global_mic_guards` every 2 s to fix any WirePlumber self-loop or virtual-sink Default Output hijack. Verified: 78/78 Rust, 27/27 Vitest, lint 0, build clean, local release binary rebuilt (not pushed yet).
- **045** (`d63b476`, built by Glimmer-low): Fixed Linux Ghost HUD overlapping/ghosting (`WEBKIT_DISABLE_DMABUF_RENDERER=1`), immediate lock-fade refresh (`nowTick` on `locked`/`isPeeking` change in `ChatOverlayWindow.tsx`), and minimized `Alt+M`/`Alt+L` global shortcuts (`org.freedesktop.host.portal.Registry.Register("Streamer Kit")` + pre-computed `xdg_portal_request_path` before `CreateSession` + 3 boot retries). Verified: 80/80 Rust, 27/27 Vitest, lint 0, build clean, local release binary rebuilt (not pushed yet).
