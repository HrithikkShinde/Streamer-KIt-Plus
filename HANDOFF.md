# HANDOFF — Streamer-KIt-Plus

## Goal
Native, universal Linux port of Streamer Kit (Tauri v2 + Rust + React 18) with PipeWire/PulseAudio support alongside intact Windows `.exe` builds and separate GitHub Releases (`v0.1.*` Windows, `linux-v0.1.*` Linux).

## Architecture / Key Files
- `src-tauri/src/mic/mod.rs` — Direct 48 kHz F32 `libpulse-simple` engine on Linux for capture AND monitor; 3 AI engines + 9-stage broadcast DSP; Scream Guard blend (tasks 022/024/027); Chew & Breath onset rejection (task 023, margin tightened in 027); AI-confirmed voice-gate hold (task 025); `cpal`/WASAPI monitor intact on Windows/macOS via `#[cfg(not(target_os = "linux"))]`.
- `src-tauri/src/router/mod.rs` & `router/cable.rs` — `pactl` virtual mic/stream sinks, per-app volume/mute, IEM pad, Dual-Mix VOD split, hotplug/profile watcher. Linux-only additions (task 020) are committed.
- `src-tauri/src/settings/mod.rs` — XDG config/autostart, `/proc` Discord/OBS detector, `pactl` 80% hardware mic guard, xdotool Streamer Mode sync; Linux output boost (100–130%, `pactl set-sink-volume`).
- `src-tauri/src/lib.rs` — Wayland-safe hide, flock single-instance, Ghost HUD; boost applied at startup, auto-reset on exit; Linux PipeWire hotplug signature poll (5 s, task 027).
- `src-tauri/src/media/mod.rs` — MPRIS2 D-Bus (Linux); GSMTC (Windows). `src-tauri/src/updater/mod.rs` — `linux-v0.1.*` parsing, SHA-256, atomic `.AppImage` swap or `pkexec` install.
- `src/types.ts`, `src/utils/webRuntime.ts`, `src/components/SettingsPanel.tsx` — boost settings/UI.
- `src-tauri/tauri.conf.json` — deb depends incl. `alsa-utils` + `xdotool`. `.github/workflows/build-linux-packages.yml` — Linux CI.

## Decisions
- Direct `libpulse-simple` FFI on Linux (capture AND monitor) — no resampling, no echo/underruns.
- Playback buffer floor 2048 frames (~42.6 ms), `prebuf: 0`, 10 ms refill (`minreq`); monitor pops only full `FRAME_SIZE` frames (no zero-pad clicks).
- Platform cfg discipline: cpal imports gated `#[cfg(not(target_os = "linux"))]`; `OutputUnderrunGuard` gated `#[cfg(any(not(target_os = "linux"), test))]`.
- **Scream Guard (tasks 022/024 + 027 vocal-brightness fix):** `update_scream_guard(hysteresis_open, vocal_bright, raw_rms_db, clean_rms_db, post_floor_db, consec_frames, blend)` counts frames ONLY when `hysteresis_open && vocal_bright && raw ≥ -16.0 dBFS && raw ≥ post_floor + 28.0 dB`; arms at **6 consecutive frames (60 ms)**; blends clean→raw up to 0.65 (0.35 attack / 0.15 release coeff) when DFN3 crushes >10 dB. `vocal_bright = hi_rms >= low_rms * 0.25` computed at the call site from the 1.35 kHz crossover split — dull mic taps/doorbells (tiny `hi_rms`, <40 ms decay) NEVER trigger the guard or re-hold the gate after speech.
- **Voice Gate hold (task 025):** `continuing_own_speech` requires hysteresis open + frame ≥ adaptive_start−4 dB AND real AI confirmation (aligned VAD/prim or strong-LSNR fricative). Volume-only loud-vocal path removed — mic taps/doorbells after speech can NEVER reset `speech_hold_frames`. Opening from silence requires AI onset confidence (soft onsets allowed −4 dB only with strong lookahead AI).
- **Chew & Breath Guard (task 023 + 027 margin):** blocks gate OPENING from silence only when `speech_only`: (1) crunch = `hi_rms > low_rms*1.45 && onset_vad < 0.78 && onset_prim < 0.72`; (2) soft breath = `frame_rms_db < adaptive_start_db + 1.0 && onset_vad < 0.70 && onset_prim < 0.62` (was +3.0; +1.0 lets soft whispered word starts open cleanly).
- **Hotplug watcher (task 027):** `pactl list short sources+sinks` signature poll every **5 s** (was 3 s) + startup `run_bundled_driver_provisioner`; emits `audio-devices-changed` on change.
- Mic input unity 1.0x; loudness via DSP chain + −1.0 dBTP limiter. Output boost software-side only, clamped 100–130.
- `.setup()` runs on GTK main thread — use `std::thread::spawn`, never `tokio::spawn_blocking`.
- Separate Windows/Linux release tags; docs honest about Wayland limits. `CARGO_INCREMENTAL=0` on NTFS.

## Done (latest: task 027 verified-diagnosis fixes)
- **Task 027:** (1) Scream Guard `vocal_bright` discriminator + 60 ms (6-frame) arming — fixes the CRITICAL "say hello then tap the mic" leak (tap blended 65% of raw and re-held the gate); (2) soft-breath margin +3.0 → +1.0 dB so whispered word starts open; (3) hotplug poll 3 s → 5 s. Committed the verified ALSA-free `router/mod.rs` Linux additions from task 020. Tests updated: dull tap (open gate, `vocal_bright=false`, 8 frames) → inactive, blend 0; 4-frame bright burst → inactive; 8-frame bright scream → active, blend > 0.45; breath test uses −39.5 vs −40.0 plus a new whispered-onset-opens case.
- Task 025: voice-gate AI-confirmed hold. Task 024: scream guard tightening. Task 023: chew & breath guard. Task 022: scream guard. Task 021: 2048-frame playback floor + no zero-pad sidetone clicks. Task 019: direct 48 kHz Linux monitor. Task 017: startup reactor fix. Task 016: pre-DSP gain removal + deb deps. Task 015: output boost. Task 014: docs. Tasks 008–013: Linux port + audit.

## Open Questions / Risks
- Live-verify on real hardware: mic taps/doorbells after speech must no longer trigger Scream Guard or hold the Voice Gate, while real 60+ ms bright screams still blend in.
- Live-verify soft whispered word starts open the gate while breaths/chewing stay blocked (+1.0 dB margin).
- Known residual (task 026 audit, not yet fixed): `df_raw_delay` ring is 2 frames but DFN3 algorithmic latency is larger (raw/clean smear on transients); monitor always targets the default sink; monitor tail truncation ~42.6 ms on stop; capture buffer size server-dependent (`u32::MAX` sentinels); limiter clamp 0.95 ≈ −0.45 dBFS vs documented −1.0 dBTP; RNNoise analysis triple-filter waste; xdotool keybind silently fails on Wayland.
- 2048-frame floor adds ~42.6 ms monitor latency; lower toward 1024+ only if sidetone lag is reported.
- Live-verify `pkexec` self-update once `linux-v0.1.*` is published; first Linux CI packaging run.
- ~30 pre-existing dead-code warnings in the lib remain; clean only as a dedicated task.

## Verification commands
- `CARGO_INCREMENTAL=0 CARGO_BUILD_JOBS=4 cargo test --offline --manifest-path src-tauri/Cargo.toml` → 61 passed, 0 failed (task 027 gate).
- `npm run test` → 27/27 Vitest pass; `npm run lint` → 0 errors; `npm run build` → clean (task 027 gates).
- `bun run tauri build` (platform-native); Linux CI in `.github/workflows/build-linux-packages.yml`.

## Next Step
Live-test mic behavior on real hardware: confirm mic taps/doorbells after speech cannot trigger Scream Guard or hold the Voice Gate, that real horror screams (bright, ≥60 ms) are still protected, and that soft whispered starts open the gate while breaths/chews are blocked. Then consider the task 026 MEDIUM/LOW fixes (delay-ring sizing, monitor device resolution, hotplug `pactl subscribe`).