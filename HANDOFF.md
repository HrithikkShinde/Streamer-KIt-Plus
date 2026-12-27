# HANDOFF — Streamer-KIt-Plus

## Goal
Native, universal Linux port of Streamer Kit (Tauri v2 + Rust + React 18) with PipeWire/PulseAudio support alongside intact Windows `.exe` builds and separate GitHub Releases (`v0.1.*` Windows, `linux-v0.1.*` Linux).

## Architecture / Key Files
- `src-tauri/src/mic/mod.rs` — Direct 48 kHz F32 `libpulse-simple` engine on Linux for capture AND monitor; 3 AI engines + 9-stage broadcast DSP; 2-frame raw delay + Scream Guard blend (task 022); Chew & Breath onset rejection guard (task 023); `cpal`/WASAPI monitor intact on Windows/macOS via `#[cfg(not(target_os = "linux"))]`.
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
- **Scream Guard (task 022):** DeepFilterNet3 crushes loud horror screams; a 2-frame (20 ms) delay of `declicked_buf` time-aligns raw audio with `df_out`. `update_scream_guard` flags ≥3 consecutive frames ≥ -22 dBFS and ≥ +24 dB above floor with AI crushing >10 dB; crossfades clean→raw up to 0.85 blend and forces the voice gate open. Keyboard clicks (1–2 frames) never reach 3 consecutive frames.
- **Chew & Breath Guard (task 023):** Pure `is_chew_or_breath_onset` blocks gate OPENING from silence only (`!hysteresis_open`) when `speech_only`: (1) unvoiced crunch = `hi_rms > low_rms*1.45 && onset_vad < 0.78 && onset_prim < 0.72`; (2) soft breath = `frame_rms_db < adaptive_start_db+3 && onset_vad < 0.70 && onset_prim < 0.62`. `low_rms`/`hi_rms` come from the existing 1.35 kHz crossover split in STAGE 0. Never touches an already-open gate, high-confidence speech, or screams (`scream_active` still force-opens).
- Voice gate `sustained_close_vocal` requires hysteresis open + frame > adaptive_start+8 dB and > post_floor+16 dB.
- Mic input unity 1.0x; loudness via DSP chain + -1.0 dBTP limiter. Output boost software-side only, clamped 100–130.
- `.setup()` runs on GTK main thread — use `std::thread::spawn`, never `tokio::spawn_blocking`.
- Separate Windows/Linux release tags; docs honest about Wayland limits. `CARGO_INCREMENTAL=0` on NTFS.

## Done (latest: task 023 chew & breath guard)
- **Task 023:** `is_chew_or_breath_onset` helper above `evaluate_voice_gate_frame` in `mic/mod.rs`; `low_sq`/`hi_sq` accumulation across the 1.35 kHz crossover in `process_frame`; `allow_voice_start = strong_close_voice_start && !reject_chew_breath` gates the open path; unit test `chew_and_breath_guard_blocks_crunches_and_breaths_without_blocking_speech` (crunch blocked, breath blocked, speech opens, open gate never cut). Gate: `cargo test --offline` 61/61 pass, zero new warnings (lib 32 / lib test 6, unchanged from baseline).
- Task 022: scream guard. Task 021: 2048-frame playback floor + no zero-pad sidetone clicks. Task 019: direct 48 kHz Linux monitor. Task 018: sustained-vocal gate path. Task 017: startup reactor fix. Task 016: pre-DSP gain removal + deb deps. Task 015: output boost. Task 014: docs. Tasks 008–013: Linux port + audit.

## Open Questions / Risks
- Live-verify chew/breath guard on a real mic: close-mic chewing must not open the gate, while soft word starts and horror screams open instantly.
- Live-verify scream guard on a real horror-game scream: DeepFilterNet3 must not cut it, and keyboard typing must never trigger the guard.
- Judge for task 023 has no expected checks yet (`.devteam/judge/expected/023*` absent) — verification was the task's own cargo test gate.
- Uncommitted `router/mod.rs` changes exist in the working tree — commit them deliberately or stash before release builds.
- 2048-frame floor adds ~42.6 ms monitor latency; lower toward 1024+ only if sidetone lag is reported.
- Live-verify `pkexec` self-update once `linux-v0.1.*` is published; first Linux CI packaging run.
- ~30 pre-existing dead-code warnings in the lib remain; clean only as a dedicated task.

## Verification commands
- `CARGO_INCREMENTAL=0 CARGO_BUILD_JOBS=4 cargo test --offline --manifest-path src-tauri/Cargo.toml` → 61 passed, 0 failed (task 023 gate, verified).
- `bun run tauri build` (platform-native); Linux CI in `.github/workflows/build-linux-packages.yml`.

## Next Step
Live-test mic behavior: confirm chewing/breathing no longer opens the Voice Gate from silence while speech onsets and screams open instantly; commit or stash the pending `router/mod.rs` changes before the next release build.