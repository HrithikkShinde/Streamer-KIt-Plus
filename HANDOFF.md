# HANDOFF — Streamer-KIt-Plus

## Goal
Native, universal Linux port of Streamer Kit (Tauri v2 + Rust + React 18) with PipeWire/PulseAudio support alongside intact Windows `.exe` builds and separate GitHub Releases (`v0.1.*` Windows, `linux-v0.1.*` Linux).

## Architecture / Key Files
- `src-tauri/src/mic/mod.rs` — Direct 48 kHz F32 `libpulse-simple` engine on Linux for capture AND monitor; 3 AI engines + 9-stage broadcast DSP; 2-frame raw delay + Scream Guard blend (tasks 022/024); Chew & Breath onset rejection guard (task 023); AI-confirmed voice-gate hold (task 025); `cpal`/WASAPI monitor intact on Windows/macOS via `#[cfg(not(target_os = "linux"))]`.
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
- **Scream Guard (tasks 022 + 024 tightening):** DeepFilterNet3 crushes loud horror screams; a 2-frame (20 ms) delay of `declicked_buf` time-aligns raw audio with `df_out`. `update_scream_guard(hysteresis_open, raw_rms_db, clean_rms_db, post_floor_db, consec_frames, blend)` counts frames ONLY when `hysteresis_open` AND raw ≥ -16.0 dBFS AND raw ≥ post_floor + 28.0 dB, with AI crushing >10 dB; crossfades clean→raw up to 0.65 blend (0.35 attack / 0.15 release coeff). Voice gate opens on `allow_voice_start || continuing_own_speech || (hysteresis_open && scream_active)` — `scream_active` can ONLY hold an already-open gate and NEVER open it from silence. 30–60 ms mic-capsule taps and doorbells from silence never trigger the guard; 1–2 frame keyboard clicks never reach 3 consecutive frames.
- **Voice Gate hold (task 025):** `continuing_own_speech` requires hysteresis open + frame ≥ adaptive_start−4 dB AND real AI confirmation (`aligned_vad > 0.25 || aligned_prim > 0.28 || loud_close_fricative`, where fricative = frame ≥ adaptive_start+4 dB && df_lsnr > 6.0 dB). The volume-only loud-vocal path was REMOVED — loud mic taps/doorbells after speech can NEVER reset `speech_hold_frames`. Opening from silence still requires AI onset confidence (soft onsets allowed −4 dB only with strong lookahead AI).
- **Chew & Breath Guard (task 023):** Pure `is_chew_or_breath_onset` blocks gate OPENING from silence only (`!hysteresis_open`) when `speech_only`: (1) unvoiced crunch = `hi_rms > low_rms*1.45 && onset_vad < 0.78 && onset_prim < 0.72`; (2) soft breath = `frame_rms_db < adaptive_start_db+3 && onset_vad < 0.70 && onset_prim < 0.62`. `low_rms`/`hi_rms` come from the existing 1.35 kHz crossover split in STAGE 0. Never touches an already-open gate or high-confidence speech.
- Mic input unity 1.0x; loudness via DSP chain + -1.0 dBTP limiter. Output boost software-side only, clamped 100–130.
- `.setup()` runs on GTK main thread — use `std::thread::spawn`, never `tokio::spawn_blocking`.
- Separate Windows/Linux release tags; docs honest about Wayland limits. `CARGO_INCREMENTAL=0` on NTFS.

## Done (latest: task 025 voice-gate AI-confirmed hold)
- **Task 025:** Removed the volume-only loud-vocal hold path from `evaluate_voice_gate_frame` so `continuing_own_speech` requires AI confirmation (aligned VAD/prim or strong-LSNR fricative); mic taps/doorbells after "hello" can no longer hold the gate open. Test renamed `voice_gate_rejects_post_speech_mic_taps_and_doorbells`: loud tap with open gate → `(false, false)`; real speech via vad 0.40 / prim 0.35 / lsnr 8.0 → holds; closed-gate silence → `(false, false)`. Real screams remain protected by `update_scream_guard` (≥3 consecutive frames ≥ -16 dBFS).
- Task 024: scream guard tightening. Task 023: chew & breath guard. Task 022: scream guard. Task 021: 2048-frame playback floor + no zero-pad sidetone clicks. Task 019: direct 48 kHz Linux monitor. Task 018: sustained-vocal gate path (REMOVED by 025). Task 017: startup reactor fix. Task 016: pre-DSP gain removal + deb deps. Task 015: output boost. Task 014: docs. Tasks 008–013: Linux port + audit.

## Open Questions / Risks
- Live-verify on real hardware: mic taps/doorbells after speech must no longer hold the Voice Gate open, while real screams still open/hold it. Note: opening a gate from silence now always needs AI onset confidence — a scream must be seen by the AI before `scream_active` can hold it.
- Live-verify tightened scream guard on a real horror-game scream with the gate already open: DeepFilterNet3 must not cut it.
- Live-verify chew/breath guard on a real mic: close-mic chewing must not open the gate, while soft word starts and screams open instantly.
- Keyboard typing / mic taps / doorbells from silence must never trigger the guard — live-verify.
- Uncommitted `router/mod.rs` changes exist in the working tree — commit them deliberately or stash before release builds.
- 2048-frame floor adds ~42.6 ms monitor latency; lower toward 1024+ only if sidetone lag is reported.
- Live-verify `pkexec` self-update once `linux-v0.1.*` is published; first Linux CI packaging run.
- ~30 pre-existing dead-code warnings in the lib remain; clean only as a dedicated task.

## Verification commands
- `CARGO_INCREMENTAL=0 CARGO_BUILD_JOBS=4 cargo test --offline --manifest-path src-tauri/Cargo.toml` → 61 passed, 0 failed (task 025 gate).
- `bun run tauri build` (platform-native); Linux CI in `.github/workflows/build-linux-packages.yml`.

## Next Step
Live-test mic behavior on real hardware: confirm mic taps/doorbells after speech cannot hold the Voice Gate open, screaming with an open gate is protected from DeepFilterNet3 crushing, and chewing/breathing no longer opens the Voice Gate from silence; commit or stash the pending `router/mod.rs` changes before the next release build.