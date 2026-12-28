# HANDOFF — Streamer-KIt-Plus

## Goal
Native, universal Linux port of Streamer Kit (Tauri v2 + Rust + React 18) with PipeWire/PulseAudio support alongside intact Windows `.exe` builds and separate GitHub Releases (`v0.1.*` Windows, `linux-v0.1.*` Linux).

## Architecture / Key Files
- `src-tauri/src/mic/mod.rs` — Direct 48 kHz F32 `libpulse-simple` engine on Linux for capture AND monitor; 3 AI engines + 9-stage broadcast DSP; Scream Guard blend (022/024/027); Chew & Breath onset rejection (023/027); AI-confirmed voice-gate hold (025); `resolve_linux_pulse_node` auto-migrates legacy sink selections (028); `cpal`/WASAPI monitor intact on Windows/macOS via `#[cfg(not(target_os = "linux"))]`.
- `src-tauri/src/router/mod.rs` & `router/cable.rs` — `pactl` virtual mic/stream sinks, per-app volume/mute, IEM pad, Dual-Mix VOD split, hotplug/profile watcher. `run_bundled_driver_provisioner` creates stereo 48 kHz devices with clean descriptions (028).
- `src-tauri/src/settings/mod.rs` — XDG config/autostart, `/proc` Discord/OBS detector, `pactl` 80% hardware mic guard, xdotool Streamer Mode sync; Linux output boost (100–130%).
- `src-tauri/src/lib.rs` — Wayland-safe hide, flock single-instance, Ghost HUD; boost applied at startup, auto-reset on exit; Linux PipeWire hotplug signature poll (5 s, 027).
- `src-tauri/src/media/mod.rs` — MPRIS2 D-Bus (Linux); GSMTC (Windows). `src-tauri/src/updater/mod.rs` — `linux-v0.1.*` parsing, SHA-256, atomic `.AppImage` swap or `pkexec` install.
- `src/components/MicPanel.tsx` / `RouterPanel.tsx` — Linux setup text uses friendly names `Streamer Kit Mic` / `Streamer Kit Stream Mix`; `isDedicatedMicCableName` matches both spaced and underscored mic names, excludes stream mix (028).
- `src-tauri/tauri.conf.json` — deb depends incl. `alsa-utils` + `xdotool`. `.github/workflows/build-linux-packages.yml` — Linux CI.

## Decisions
- Direct `libpulse-simple` FFI on Linux (capture AND monitor) — no resampling, no echo/underruns.
- Playback buffer floor 2048 frames (~42.6 ms), `prebuf: 0`, 10 ms refill (`minreq`); monitor pops only full `FRAME_SIZE` frames.
- Platform cfg discipline: cpal imports gated `#[cfg(not(target_os = "linux"))]`; `OutputUnderrunGuard` gated `#[cfg(any(not(target_os = "linux"), test))]`.
- **Linux virtual audio (task 028):** sink `streamer_kit_mic_sink` (null-sink, 48 kHz stereo, description `Streamer Kit Mic`), source `streamer_kit_mic` (remap-source of sink monitor, **48 kHz stereo** — matches sink so PipeWire 1.6 wires FL/FR cleanly, fixing silent Discord/OBS input, description `Streamer Kit Mic`), sink `streamer_kit_stream_mix` (48 kHz stereo, description `Streamer Kit Stream Mix`). Clean names in every dropdown; `is_mic_virtual_cable_name` / `isDedicatedMicCableName` accept spaced + underscored mic names, never stream mix. Saved `Streamer_Kit_Mic_Sink` / `Streamer Kit Mic` selections auto-resolve to `streamer_kit_mic_sink` via `resolve_linux_pulse_node`.
- **Scream Guard (022/024 + 027):** `update_scream_guard` counts frames ONLY when `hysteresis_open && vocal_bright && raw ≥ -16.0 dBFS && raw ≥ post_floor + 28.0 dB`; arms at 6 consecutive frames (60 ms); blends clean→raw up to 0.65. `vocal_bright = hi_rms >= low_rms * 0.25` at call site (1.35 kHz crossover) — dull taps/doorbells never trigger.
- **Voice Gate hold (025):** requires hysteresis open + frame ≥ adaptive_start−4 dB AND real AI confirmation. Opening from silence requires AI onset confidence.
- **Chew & Breath Guard (023 + 027):** blocks gate OPENING from silence when `speech_only`: crunch (`hi_rms > low_rms*1.45 && onset_vad < 0.78 && onset_prim < 0.72`) or soft breath (`frame_rms_db < adaptive_start_db + 1.0 && onset_vad < 0.70 && onset_prim < 0.62`).
- **Hotplug watcher (027):** `pactl list short sources+sinks` signature poll every 5 s + startup `run_bundled_driver_provisioner`; emits `audio-devices-changed`.
- Mic input unity 1.0x; loudness via DSP chain + −1.0 dBTP limiter. Output boost software-side only, clamped 100–130.
- `.setup()` runs on GTK main thread — use `std::thread::spawn`, never `tokio::spawn_blocking`.
- Separate Windows/Linux release tags; docs honest about Wayland limits. `CARGO_INCREMENTAL=0` on NTFS.

## Done (latest: task 028 universal Linux virtual mic)
- **Task 028:** (1) `streamer_kit_mic` remap-source `channels=1` → **2** (PipeWire 1.6 FL/FR clean wiring — fixes silent Discord/OBS input); (2) all device descriptions now friendly with spaces: `Streamer Kit Mic` (sink + virtual mic), `Streamer Kit Stream Mix` (stream bus) — no more `_Sink`/underscore names in dropdowns; (3) auto-migration of saved `Streamer_Kit_Mic_Sink` / `Streamer_Kit_Mic` output selections to `streamer_kit_mic_sink` in `resolve_linux_pulse_node`; (4) `is_mic_virtual_cable_name` + `isDedicatedMicCableName` recognize `Streamer Kit Mic` (spaced/underscored), exclude `Streamer Kit Stream Mix`; (5) provisioner + UI setup texts updated. New tests: friendly-name detector + legacy sink alias matcher. Rust 63 passed / 0 failed.
- Task 027: Scream Guard vocal-brightness + 60 ms arming; soft-breath margin +1.0 dB; hotplug poll 5 s. Task 025: AI-confirmed voice-gate hold. Tasks 022–024: scream/chew guards. Task 021: 2048-frame floor. Task 019: direct 48 kHz Linux monitor. Tasks 008–017: Linux port + audits.

## Open Questions / Risks
- Live-verify on real PipeWire 1.6: `streamer_kit_mic` stereo source appears as `Streamer Kit Mic` in Discord/OBS with clean FL/FR (no silence); existing users' saved old names resolve without manual re-pick.
- Live-verify mic taps/doorbells after speech cannot trigger Scream Guard or hold the gate; real 60+ ms bright screams still blend; whispered starts open while breaths/chews blocked.
- Known residual (task 026 audit, unfixed): `df_raw_delay` ring 2 frames vs larger DFN3 latency; monitor always targets default sink; monitor tail truncation ~42.6 ms on stop; capture buffer `u32::MAX` sentinels; limiter clamp 0.95 ≈ −0.45 dBFS vs documented −1.0 dBTP; RNNoise triple-filter waste; xdotool keybind silently fails on Wayland.
- Live-verify `pkexec` self-update once `linux-v0.1.*` is published; first Linux CI packaging run.
- ~30 pre-existing dead-code warnings in the lib remain; clean only as a dedicated task.

## Verification commands
- `CARGO_INCREMENTAL=0 CARGO_BUILD_JOBS=4 cargo test --offline --manifest-path src-tauri/Cargo.toml` → 63 passed, 0 failed (task 028 gate).
- `npm run test` → 27/27 Vitest pass; `npm run lint` → 0 errors; `npm run build` → clean (task 028 gates).
- `bun run tauri build` (platform-native); Linux CI in `.github/workflows/build-linux-packages.yml`.

## Next Step
Live-test on real hardware: confirm the stereo `Streamer Kit Mic` virtual mic works in Discord/OBS (no silence), that old underscored saved output selections migrate seamlessly, and that mic behavior (taps, screams, whispers, breaths) matches the DSP guards. Then consider task 026 MEDIUM/LOW fixes (delay-ring sizing, monitor device resolution, hotplug `pactl subscribe`).