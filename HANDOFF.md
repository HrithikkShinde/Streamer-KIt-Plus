# HANDOFF — Streamer-KIt-Plus

## Goal
Native, universal Linux port of Streamer Kit (Tauri v2 + Rust + React 18) with PipeWire/PulseAudio support alongside intact Windows `.exe` builds and separate GitHub Releases (`v0.1.*` Windows, `linux-v0.1.*` Linux).

## Architecture / Key Files
- `src-tauri/src/mic/mod.rs` — Direct 48 kHz F32 `libpulse-simple` engine on Linux for BOTH capture and "Hear Myself" monitor (tasks 019, 021); full 3 AI engines + 9-stage broadcast DSP; `cpal`/WASAPI monitor intact on Windows/macOS via `#[cfg(not(target_os = "linux"))]`.
- `src-tauri/src/router/mod.rs` & `router/cable.rs` — `pactl` virtual mic/stream sinks, per-app volume/mute (Flatpak-safe), IEM pad, Dual-Mix VOD split, 3s hotplug/profile watcher.
- `src-tauri/src/settings/mod.rs` — XDG config/autostart, `/proc` Discord/OBS detector, `pactl` 80% hardware mic guard, xdotool Streamer Mode sync; Linux output boost (`linux_output_boost_enabled`/`linux_output_boost_pct`, `clamp_linux_output_boost_pct` 100–130, `apply_linux_output_boost` via `pactl set-sink-volume`, `unlock_linux_hardware_alsa_amp`).
- `src-tauri/src/lib.rs` — Wayland-safe `hide_window_linux_safe`, flock single-instance, Ghost HUD; boost applied on startup/settings-change, auto-reset to 100% on exit, `unlock_linux_hardware_amp` Tauri command.
- `src-tauri/src/media/mod.rs` — MPRIS2 D-Bus Now Playing (Linux); GSMTC (Windows).
- `src-tauri/src/updater/mod.rs` — `linux-v0.1.*` parsing, SHA-256, atomic `.AppImage` swap or `pkexec` install.
- `src/types.ts` / `src/utils/webRuntime.ts` — boost settings (defaults false/115); web sandbox handles `unlock_linux_hardware_amp` with preview message.
- `src/components/SettingsPanel.tsx` — Linux-only FPS-Safe Output Volume Boost toggle + 100–130% slider + Unlock Hardware Amp (0 dB) button with inline `ampMsg` feedback.
- `src-tauri/tauri.conf.json` — deb depends: webkit/appindicator/dbus/pulse + `alsa-utils` (amixer) + `xdotool` (Discord sync).
- `.github/workflows/build-linux-packages.yml` — Linux CI `.deb`/`.AppImage`/`.rpm` under `linux-v0.1.*`; `rm -rf src-tauri/target/release/bundle` before `tauri build` so stale bundles are never uploaded.
- `README.md`, `docs/USER_GUIDE.md` — Dual-platform docs.

## Decisions
- Direct `libpulse-simple` FFI on Linux instead of `cpal` ALSA bridge everywhere (capture AND monitor) — no 44.1 kHz resampling, no speaker echo/underruns.
- **Playback buffer policy (task 021):** `PulseSimpleStream::open_playback` enforces a 2048-frame (~42.6 ms, 2× PipeWire's 1024-sample quantum) target floor via `safe_frames = target_frames.max(2048)`, `prebuf: 0` (never stall/re-trigger prebuffer mid-speech), and `minreq` = FRAME_SIZE samples (10 ms refill requests). Both callers (`toggle_monitor`, `start`) pass `2048`. Sub-quantum targets caused 47 Hz micro-underrun buzz on `Streamer_Kit_Mic_Sink` and `Hear Myself`.
- **Monitor click-free policy (task 021):** the Linux `toggle_monitor` loop pops a frame from `monitor_ring` ONLY when `q.len() >= FRAME_SIZE`; otherwise it sleeps 2 ms and retries. Partial-frame zero-padding was removed entirely (it injected hard clicks into sidetone).
- Linux monitor thread (`toggle_monitor`): opens `PulseSimpleStream::open_playback(None, 48_000, 2, 2048)`, pops the shared `monitor_ring` into a mono buffer, mirrors to stereo F32, `write_f32` per 10 ms frame; stops on `monitor_stop_tx`, gen mismatch, or write error (task 019).
- Platform cfg discipline: cpal monitor body + `StreamTrait`/`SampleFormat` imports gated `#[cfg(not(target_os = "linux"))]`; `OutputUnderrunGuard` gated `#[cfg(any(not(target_os = "linux"), test))]` so Linux tests still use it with zero dead-code warnings.
- Separate Windows (`v0.1.*`) and Linux (`linux-v0.1.*`) Releases so updaters never cross platforms.
- Docs honest about Wayland limits (global hotkeys, hide-from-taskbar, HUD dodge are Windows/X11-only).
- Mic input is unity 1.0x: hardware gain (~80%) is clean; loudness handled by the DSP chain and the -1.0 dBTP output limiter — no pre-DSP trim.
- Output boost is software-side only: PipeWire float gain, clamped 100–130, auto-reset on exit; directional imaging untouched.
- Startup work inside `.setup()` must not use `tokio::task::spawn_blocking` — the setup closure runs on the GTK main thread with no Tokio reactor entered; use `std::thread::spawn` (task 017).
- `CARGO_INCREMENTAL=0` recommended on NTFS mounts.
- Voice gate `sustained_close_vocal` guard requires `hysteresis_open` and frame > adaptive_start +8 dB AND > post_floor +16 dB — never false-opens from silence, drops on quiet tail (task 018).

## Done (latest: task 021 quantum-underrun buzz + sidetone zero-pad clicks)
- **Task 021:** `open_playback` now floors playback buffers at 2048 frames (~42.6 ms), sets `prebuf: 0`, and requests 10 ms (`minreq`) refills — kills the 47 Hz micro-underrun buzz on both virtual-mic output and "Hear Myself". `toggle_monitor` no longer zero-pads partial monitor frames (only full `FRAME_SIZE` pops, 2 ms wait when starved) — kills sidetone clicks. Gate: `cargo test --offline` 59/59 pass, zero new warnings vs baseline (33 warning lines before and after).
- Task 019: `MicEngine::toggle_monitor` Linux path switched from cpal ALSA (44.1 kHz resampling → crackle/static) to direct 48 kHz stereo F32 `pulse_simple::PulseSimpleStream` playback on the default PipeWire/PulseAudio sink; cpal body preserved verbatim under `#[cfg(not(target_os = "linux"))]` so Windows/macOS are untouched.
- Task 018: `evaluate_voice_gate_frame` sustained loud vocal continuation path (screaming/loud vowels stay open).
- Task 017: `lib.rs` startup reactor-panic fix (`std::thread::spawn` instead of `tokio::task::spawn_blocking` in `.setup()`).
- Task 016: removed hardcoded `* 2.0` (+6 dB) pre-DSP gain in the Linux capture loop; added `alsa-utils` + `xdotool` to deb depends; CI deletes stale bundles before build.
- Task 015: Linux "FPS-Safe Output Volume Boost" end-to-end (Rust settings+clamp+apply, lib.rs wiring, `unlock_linux_hardware_amp` command, SettingsPanel UI).
- Task 014: docs overhaul (README + USER_GUIDE dual-platform).
- All Linux port tasks (`008`–`013`), full ECC + Rattle audit (`.devteam/out/013-audit.md`, GO), 1-click Linux self-updater.

## Open Questions / Risks
- Live-verify task 021: no audible buzz during speech on `Streamer_Kit_Mic_Sink`/`Hear Myself`, and no clicks in sidetone, at 80% hardware gain on real PipeWire.
- The 2048-frame floor adds ~42.6 ms of buffer latency to monitor/sink output; if users complain about sidetone lag, lower the floor toward 1024+ (one quantum) but never below PipeWire's quantum.
- `prebuf: 0` relies on PipeWire honoring zero-prebuf; if a sink still stalls at stream start, revisit with `prebuf = tlength/2`.
- Monitor first CI run of `Build Linux Packages` for packaging quirks (bundle-clean step is new).
- Live-verify `pkexec` `.deb`/`.AppImage` self-update once `linux-v0.1.*` is published.
- `unlock_linux_hardware_amp` on non-Alsa sinks relies on the ALSA hw card path; preview message covers the browser sandbox.
- Users with very quiet mics (<50% hardware gain) get less raw input level; raise hardware gain instead of re-adding pre-DSP trim.
- Linux monitor idles with a 2 ms poll when the ring is starved; if users report sidetone lag, consider blocking on the stop channel instead.
- ~31 pre-existing dead-code warnings in the lib (unrelated modules: settings/updater helpers) remain; clean them only as a dedicated task.

## Verification commands
- `CARGO_INCREMENTAL=0 CARGO_BUILD_JOBS=4 cargo test --offline --manifest-path src-tauri/Cargo.toml` → 59 passed, 0 failed (task 021 gate, verified).
- `bun run tauri build` (platform-native) for release builds; Linux CI in `.github/workflows/build-linux-packages.yml`.

## Next Step
Download & test a fresh `linux-v0.1.*` build with task 021: confirm no 47 Hz buzz on `Streamer_Kit_Mic_Sink` and no zero-pad clicks in "Hear Myself" sidetone during speech, mic clarity at 80% hardware gain, new deb installs `alsa-utils`/`xdotool`, and the app starts cleanly with Linux output boost enabled.