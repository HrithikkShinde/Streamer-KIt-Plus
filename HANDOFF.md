# HANDOFF — Streamer-KIt-Plus

## Goal
Native, universal Linux port of Streamer Kit (Tauri v2 + Rust + React 18) with PipeWire/PulseAudio support alongside intact Windows `.exe` builds and separate GitHub Releases (`v0.1.*` Windows, `linux-v0.1.*` Linux).

## Architecture / Key Files
- `src-tauri/src/mic/mod.rs` — Direct 48 kHz F32 `libpulse-simple` engine on Linux for capture AND monitor; 3 AI engines + 9-stage broadcast DSP; Scream Guard blend (022/024/027); Chew & Breath + distant-noise onset rejection (023/027/029); AI-confirmed voice-gate hold (025); `resolve_linux_pulse_node` auto-migrates legacy sink selections (028/029); `cpal`/WASAPI monitor intact on Windows/macOS via `#[cfg(not(target_os = "linux"))]`.
- `src-tauri/src/router/mod.rs` & `router/cable.rs` — `pactl` virtual mic/stream sinks, per-app volume/mute, IEM pad, Dual-Mix VOD split, hotplug/profile watcher. `run_bundled_driver_provisioner` creates stereo 48 kHz devices with space-free descriptions and auto-heals stale modules (029). `is_allowed_browser_url` host allowlist gates `open_url_in_browser` (032).
- `src-tauri/src/settings/mod.rs` — XDG config/autostart, `/proc` Discord/OBS detector, `pactl` 80% hardware mic guard, xdotool Streamer Mode sync; Linux output boost (100–130%).
- `src-tauri/src/lib.rs` — Wayland-safe hide, flock single-instance, Ghost HUD; boost applied at startup, auto-reset on exit; Linux PipeWire hotplug signature poll (5 s, 027). Window-label IPC guards on privileged commands (032).
- `src-tauri/src/media/mod.rs` — MPRIS2 D-Bus (Linux); GSMTC (Windows). `src-tauri/src/updater/mod.rs` — `linux-v0.1.*` parsing, SHA-256, atomic `.AppImage` swap or `pkexec` install.
- `src/components/MicPanel.tsx` / `RouterPanel.tsx` — Linux setup copy uses space-free `StreamerKit-Mic` / `StreamerKit-StreamMix` (029); `isDedicatedMicCableName` matches spaced/underscored/hyphenated mic names, excludes stream mix; `isStreamAudioCableName` recognizes `streamerkit-streammix`/`streammix`.
- `src-tauri/tauri.conf.json` — deb depends incl. `alsa-utils` + `xdotool`. `.github/workflows/build-linux-packages.yml` — Linux CI.

## Decisions
- Direct `libpulse-simple` FFI on Linux (capture AND monitor) — no resampling, no echo/underruns.
- Playback buffer floor 2048 frames (~42.6 ms), `prebuf: 0`, 10 ms refill (`minreq`); monitor pops only full `FRAME_SIZE` frames.
- **Capture `fragsize: u32::MAX` (029):** PipeWire owns the capture ring at its native 1024-sample (21.3 ms) quantum; the old 480-frame (10 ms) fragsize micro-underran continuously → static. Signature of `open_record` unchanged (`let _ = frag_frames;`).
- Platform cfg discipline: cpal imports gated `#[cfg(not(target_os = "linux"))]`; `OutputUnderrunGuard` gated `#[cfg(any(not(target_os = "linux"), test))]`.
- **Linux virtual audio (028 + 029):** sink `streamer_kit_mic_sink` (null-sink, 48 kHz stereo, description `StreamerKit-Mic`), source `streamer_kit_mic` (remap-source of sink monitor, 48 kHz stereo, description `StreamerKit-Mic`), sink `streamer_kit_stream_mix` (description `StreamerKit-StreamMix`). **Space-free descriptions are mandatory**: `pactl load-module` truncates space-containing args at the first space, which produced duplicate literal `"Streamer"` entries (029 bug 1).
- **Stale-module auto-heal (029):** pure `find_stale_streamer_module_ids(modules, sinks, sources)` flags nodes whose description ≠ current name, maps them to numeric module IDs via exact `sink_name=`/`source_name=` token match (no prefix false-positives), dedupes in order; provisioner unloads stale IDs best-effort (`let _ =`) then re-queries sinks so clean modules are created immediately.
- **Legacy migration (029):** `is_legacy_mic_sink_selection` accepts `Streamer_Kit_Mic_Sink`, `Streamer Kit Mic`, `StreamerKit-Mic`, and truncated `Streamer` → all resolve to `streamer_kit_mic_sink`.
- **Scream Guard (022/024 + 027):** counts frames ONLY when `hysteresis_open && vocal_bright && raw ≥ -16.0 dBFS && raw ≥ post_floor + 28.0 dB`; arms at 6 consecutive frames (60 ms); blends clean→raw up to 0.65. `vocal_bright = hi_rms >= low_rms * 0.25`.
- **Voice Gate hold (025):** requires hysteresis open + frame ≥ adaptive_start−4 dB AND real AI confirmation. Opening from silence requires AI onset confidence.
- **Chew & Breath Guard (023 + 027 + 029):** blocks gate OPENING from silence when `speech_only`: (1) crunch `hi_rms > low_rms*1.45 && vad < 0.78 && prim < 0.72`; (2) soft breath `(rms < start+4.5 && vad < 0.72 && prim < 0.62) || (hi ≥ low*0.90 && rms < start+8.0 && vad < 0.78 && prim < 0.65)`; (3) distant room noise `rms < start+8.0 && prim < 0.36 && vad < 0.78`. Already-open gate never suppressed.
- **Hotplug watcher (027):** `pactl list short sources+sinks` signature poll every 5 s + startup `run_bundled_driver_provisioner`; emits `audio-devices-changed`.
- Mic input unity 1.0x; loudness via DSP chain + −1.0 dBTP limiter. Output boost software-side only, clamped 100–130.
- `.setup()` runs on GTK main thread — use `std::thread::spawn`, never `tokio::spawn_blocking`.
- Separate Windows/Linux release tags; docs honest about Wayland limits. `CARGO_INCREMENTAL=0` on NTFS.
- **IPC window guards (032):** Tauri v2 capabilities do NOT gate custom commands — the `window.label()` check inside commands is the only IPC boundary. Privileged commands (`check_for_updates`, `start/stop_mic_engine`, `resync_audio_engines`, `update_mic_settings`, `toggle_mic_mute`, `set_mic_muted`, `connect_chats`) are main-only; router mutations (`update_router_strip`, `update_router_master`, `set_router_stream_cable`) allow `main` + `volume-mixer` so the detached mixer keeps working; `chat-overlay` is blocked everywhere. Return-type flips (`bool`/`T` → `Result<…, String>`) need zero frontend changes (`invoke<T>` is a type assertion; Err rejects the promise; webRuntime sandbox is independent).
- **Browser URL allowlist (032):** pure `is_allowed_browser_url` — sanitization + parse, then `http` loopback-only (`127.0.0.1`/`localhost`) and `https` restricted to `github.com`, `www.github.com`, `objects.githubusercontent.com`, `release-assets.githubusercontent.com` (case-insensitive); everything else (incl. `javascript:`/`file:` schemes, shell metacharacters) rejected before `xdg-open`/`rundll32`.
- **Linux hotkey copy (032):** `RegisterHotKey` is Windows-only and the Alt handler runs only in the browser-sandbox runtime, so `(Alt+S)`/`(Alt+M)` copy is gated behind `IS_LINUX` in `App.tsx` and `SettingsPanel.tsx` (Linux shows clean "Streamer Mode" / "Mic Live" / "MIC MUTED" labels).

## Done (latest: task 032 — ECC audit fixes: IPC window guards, Linux hotkey copy gating, browser URL allowlist)
- **Task 032:** (1) MEDIUM-1 — added `window: tauri::WebviewWindow` + label guards to 8 privileged main-only commands and 3 router commands (main + volume-mixer); `update_mic_settings`/`toggle_mic_mute`/`set_mic_muted` now return `Result<…, String>`. (2) MEDIUM-2 — `IS_LINUX` gating of Alt+S/Alt+M copy in `App.tsx` (Streamer Mode + Panic Mute buttons/tooltips) and `SettingsPanel.tsx` (card header + Discord-sync hint). (3) LOW-1 — `is_allowed_browser_url` pure helper + host allowlist wired into `open_url_in_browser`, with test `allowed_browser_url_enforces_host_allowlist` (accepts GitHub releases + loopback overlay URLs incl. case variants and release CDNs; rejects `evil.example.com`, `http://github.com/`, `javascript:`, `file://`, metacharacters). Gates: Rust 66 passed / 0 failed; Vitest 27/27; lint 0 errors; tsc+vite build clean.
- **Task 029:** space-free `StreamerKit-Mic`/`StreamerKit-StreamMix` descriptions + stale-module auto-heal + capture `fragsize: u32::MAX` (kills continuous micro-underrun static) + widened breath/distant-noise guards + legacy selection migration. Task 028: stereo remap-source + friendly names + auto-migration. Task 027: Scream Guard vocal-brightness + 60 ms arming; hotplug poll 5 s. Task 025: AI-confirmed voice-gate hold. Tasks 022–024: scream/chew guards. Task 021: 2048-frame floor. Task 019: direct 48 kHz Linux monitor. Tasks 008–017: Linux port + audits.

## Open Questions / Risks
- Live-verify on real PipeWire 1.6: stale `Streamer` modules are auto-unloaded on next launch and `StreamerKit-Mic` / `StreamerKit-StreamMix` appear once, cleanly, in Discord/OBS/Meld dropdowns.
- Live-verify capture static is gone with `fragsize: u32::MAX` (no regressions in latency/underrun under burst load).
- Live-verify mic behavior: nose breathing, airy exhales, and distant kitchen noise stay closed from silence; real speech, whispers with AI confidence, and open-gate speech unaffected.
- Live-verify the 032 IPC guards in the real app: Volume Mixer window router edits still work; chat-overlay blocked from privileged commands (no UI regression expected — overlay only invokes read-only state commands).
- Known residual (task 026 audit, unfixed): `df_raw_delay` ring 2 frames vs larger DFN3 latency; monitor always targets default sink; monitor tail truncation ~42.6 ms on stop; limiter clamp 0.95 ≈ −0.45 dBFS vs documented −1.0 dBTP; RNNoise triple-filter waste; xdotool keybind silently fails on Wayland.
- Remaining defense-in-depth (031 audit, out of 032 scope): ~41 other state-only commands still ungated; LOW-2 `style-src 'unsafe-inline'` in CSP still present.
- Live-verify `pkexec` self-update once `linux-v0.1.*` is published; first Linux CI packaging run.
- ~30 pre-existing dead-code warnings in the lib remain; clean only as a dedicated task.

## Verification commands
- `CARGO_INCREMENTAL=0 CARGO_BUILD_JOBS=4 cargo test --offline --manifest-path src-tauri/Cargo.toml` → 66 passed, 0 failed (task 032 gate; 65 baseline + 1 new allowlist test).
- `npm run test` → 27/27 Vitest pass; `npm run lint` → 0 errors; `npm run build` → clean tsc + vite (task 032 gates).
- `bun run tauri build` (platform-native); Linux CI in `.github/workflows/build-linux-packages.yml`.

## Next Step
Live-test on real hardware: confirm old `Streamer` duplicates heal on launch, the virtual mic works in Discord/OBS with no capture static, voice-gate behavior matches the DSP guards, and the detached Volume Mixer still updates router state while chat-overlay is IPC-blocked. Then consider task 026 MEDIUM/LOW fixes (delay-ring sizing, monitor device resolution, hotplug `pactl subscribe`) and extending window guards to the remaining state-only commands.