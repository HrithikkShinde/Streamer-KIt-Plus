# HANDOFF — Streamer-KIt-Plus

## Goal
Native, universal Linux port of Streamer Kit (Tauri v2 + Rust + React 18) with PipeWire/PulseAudio support alongside intact Windows `.exe` builds and separate GitHub Releases (`v0.1.*` Windows, `linux-v0.1.*` Linux).

## Architecture / Key Files
- `src-tauri/src/mic/mod.rs` — Direct 48 kHz F32 `libpulse-simple` engine on Linux for capture AND monitor; 3 AI engines + 9-stage broadcast DSP; 2-frame raw delay + Scream Guard blend (tasks 022/024); Chew & Breath onset rejection guard (task 023); `cpal`/WASAPI monitor intact on Windows/macOS via `#[cfg(not(target_os = "linux"))]`.
- `src-tauri/src/router/mod.rs` & `router/cable.rs` — `pactl` virtual mic/stream sinks, per-app volume/mute, IEM pad, Dual-Mix VOD split, hotplug/profile watcher.
- `src-tauri/src/settings/mod.rs` — XDG config/autostart, `/proc` Discord/OBS detector, `pactl` 80% hardware mic guard, xdotool Streamer Mode sync; Linux output boost (100–130%, `pactl set-sink-volume`).
- `src-tauri/src/lib.rs` — Wayland-safe hide, flock single-instance, Ghost HUD; boost applied at startup, auto-reset on exit.
- `src-tauri/src/media/mod.rs` — MPRIS2 D-Bus (Linux); GSMTC (Windows). `src-tauri/src/updater/mod.rs` — `linux-v0.1.*` parsing, SHA-256, atomic `.AppImage` swap or `pkexec` install.
- `src/types.ts`, `src/utils/webRuntime.ts`, `src/components/SettingsPanel.tsx` — boost settings/UI.
- `src-tauri/tauri.conf.json` — deb depends incl. `alsa-utils` + `xdotool`. `.github/workflows/build-linux-packages.yml` — Linux CI.

## Decisions
- Direct `libpulse-simple` FFI on Linux (capture AND monitor) — no resampling, no echo/underruns.
- Playback buffer floor 2048 frames (~42.6 ms), `prebuf: 0`, 10 ms refill (`minreq`); monitor pops only full `FRAME_SIZE` frames (no zero-pad clicks).
- Platform cfg discipline: cpal imports gated `#[cfg(not(target_os = "linux"))]`; `OutputUnderrunGuard` gated `#[cfg(any(not(target_os = "linux"), test))]`.
- **Scream Guard (tasks 022 + 024 tightening):** DeepFilterNet3 crushes loud horror screams; a 2-frame (20 ms) delay of `declicked_buf` time-aligns raw audio with `df_out`. `update_scream_guard(hysteresis_open, raw_rms_db, clean_rms_db, post_floor_db, consec_frames, blend)` counts frames ONLY when `hysteresis_open` AND raw ≥ -16.0 dBFS AND raw ≥ post_floor + 28.0 dB, with AI crushing >10 dB; crossfades clean→raw up to 0.65 blend (0.35 attack / 0.15 release coeff). Voice gate opens on `allow_voice_start || continuing_own_speech || (hysteresis_open && scream_active)` — `scream_active` can ONLY hold an already-open gate and NEVER open it from silence. 30–60 ms mic-capsule taps and doorbells from silence (5 frames @ -10 dBFS) never trigger the guard; 1–2 frame keyboard clicks never reach 3 consecutive frames.
- **Chew & Breath Guard (task 023):** Pure `is_chew_or_breath_onset` blocks gate OPENING from silence only (`!hysteresis_open`) when `speech_only`: (1) unvoiced crunch = `hi_rms > low_rms*1.45 && onset_vad < 0.78 && onset_prim < 0.72`; (2) soft breath = `frame_rms_db < adaptive_start_db+3 && onset_vad < 0.70 && onset_prim < 0.62`. `low_rms`/`hi_rms` come from the existing 1.35 kHz crossover split in STAGE 0. Never touches an already-open gate or high-confidence speech.
- Voice gate `sustained_close_vocal` requires hysteresis open + frame > adaptive_start+8 dB and > post_floor+16 dB.
- Mic input unity 1.0x; loudness via DSP chain + -1.0 dBTP limiter. Output boost software-side only, clamped 100–130.
- `.setup()` runs on GTK main thread — use `std::thread::spawn`, never `tokio::spawn_blocking`.
- Separate Windows/Linux release tags; docs honest about Wayland limits. `CARGO_INCREMENTAL=0` on NTFS.

## Done (latest: task 024 scream guard tightening)
- **Task 024:** `update_scream_guard` takes `hysteresis_open` first param; thresholds -22.0→-16.0 dBFS and +24.0→+28.0 dB above floor; blend target 0.85→0.65, release coeff 0.12→0.15, clamp 0.65; call site passes `self.hysteresis_open`; voice-gate condition now `(self.hysteresis_open && scream_active)`. Test `scream_guard_protects_horror_screams_and_ignores_short_clicks`: 5-frame -10 dBFS doorbell with gate closed → never active, blend 0.0; 1–2 frame clicks with gate open → never active; 5-frame -12 dBFS scream (clean -42) → active, blend > 0.45; decay to < 0.001 after shouting stops. Gate: `cargo test --offline` 61/61 pass, zero new warnings (lib 32 / lib test 6, unchanged from baseline). No judge fixture for 024 yet.
- Task 023: chew & breath guard. Task 022: scream guard. Task 021: 2048-frame playback floor + no zero-pad sidetone clicks. Task 019: direct 48 kHz Linux monitor. Task 018: sustained-vocal gate path. Task 017: startup reactor fix. Task 016: pre-DSP gain removal + deb deps. Task 015: output boost. Task 014: docs. Tasks 008–013: Linux port + audit.

## Open Questions / Risks
- Live-verify tightened scream guard on a real horror-game scream with the gate already open: DeepFilterNet3 must not cut it. Note the guard now requires an open gate — a scream that would itself open the gate must first pass `allow_voice_start` (sustained-close-vocal path) before `scream_active` can hold it.
- Live-verify chew/breath guard on a real mic: close-mic chewing must not open the gate, while soft word starts and screams open instantly.
- Keyboard typing / mic taps / doorbells from silence must never trigger the guard — live-verify.
- Uncommitted `router/mod.rs` changes exist in the working tree — commit them deliberately or stash before release builds.
- 2048-frame floor adds ~42.6 ms monitor latency; lower toward 1024+ only if sidetone lag is reported.
- Live-verify `pkexec` self-update once `linux-v0.1.*` is published; first Linux CI packaging run.
- ~30 pre-existing dead-code warnings in the lib remain; clean only as a dedicated task.

## Verification commands
- `CARGO_INCREMENTAL=0 CARGO_BUILD_JOBS=4 cargo test --offline --manifest-path src-tauri/Cargo.toml` → 61 passed, 0 failed (task 024 gate, verified).
- `bun run tauri build` (platform-native); Linux CI in `.github/workflows/build-linux-packages.yml`.

## Next Step
Live-test mic behavior: confirm mic taps/doorbells from silence never trigger the Scream Guard, screaming with an open gate is protected from DeepFilterNet3 crushing, and chewing/breathing no longer opens the Voice Gate from silence; commit or stash the pending `router/mod.rs` changes before the next release build.