# HANDOFF — Streamer-KIt-Plus

## Goal
Native, universal Linux port of Streamer Kit (Tauri v2 + Rust + React 18) with PipeWire/PulseAudio support alongside intact Windows `.exe` builds and separate GitHub Releases (`v0.1.*` Windows, `linux-v0.1.*` Linux).

## Architecture / Key Files
- `src-tauri/src/mic/mod.rs` — Direct 48 kHz F32 `libpulse-simple` engine on Linux with **unity 1.0x input (task 016: removed the old +6 dB pre-DSP multiplier that clipped/distorted loud mics)**; full 3 AI engines + 9-stage broadcast DSP; `cpal`/WASAPI intact on Windows.
- `src-tauri/src/router/mod.rs` & `router/cable.rs` — `pactl` virtual mic/stream sinks, per-app volume/mute (Flatpak-safe), IEM pad, Dual-Mix VOD split, 3s hotplug/profile watcher.
- `src-tauri/src/settings/mod.rs` — XDG config/autostart, `/proc` Discord/OBS detector, `pactl` 80% hardware mic guard, xdotool Streamer Mode sync; Linux output boost (`linux_output_boost_enabled`/`linux_output_boost_pct`, `clamp_linux_output_boost_pct` 100–130, `apply_linux_output_boost` via `pactl set-sink-volume`, `unlock_linux_hardware_alsa_amp`).
- `src-tauri/src/lib.rs` — Wayland-safe `hide_window_linux_safe`, flock single-instance, Ghost HUD; boost applied on startup/settings-change, auto-reset to 100% on exit, `unlock_linux_hardware_amp` Tauri command.
- `src-tauri/src/media/mod.rs` — MPRIS2 D-Bus Now Playing (Linux); GSMTC (Windows).
- `src-tauri/src/updater/mod.rs` — `linux-v0.1.*` parsing, SHA-256, atomic `.AppImage` swap or `pkexec` install.
- `src/types.ts` / `src/utils/webRuntime.ts` — boost settings (defaults false/115); web sandbox handles `unlock_linux_hardware_amp` with preview message.
- `src/components/SettingsPanel.tsx` — Linux-only FPS-Safe Output Volume Boost toggle + 100–130% slider + Unlock Hardware Amp (0 dB) button with inline `ampMsg` feedback.
- `src-tauri/tauri.conf.json` — deb depends: webkit/appindicator/dbus/pulse + **`alsa-utils` (amixer for Unlock Hardware Amp) + `xdotool` (Discord sync)** (task 016).
- `.github/workflows/build-linux-packages.yml` — Linux CI `.deb`/`.AppImage`/`.rpm` under `linux-v0.1.*`; **now `rm -rf src-tauri/target/release/bundle` before `bun run tauri build` so stale cached bundles are never uploaded (task 016)**.
- `README.md`, `docs/USER_GUIDE.md` — Dual-platform docs (task 014).

## Decisions
- Direct `libpulse-simple` FFI on Linux instead of `cpal` ALSA bridge (no speaker echo/underruns).
- Separate Windows (`v0.1.*`) and Linux (`linux-v0.1.*`) Releases so updaters never cross platforms.
- Docs honest about Wayland limits (global hotkeys, hide-from-taskbar, HUD dodge are Windows/X11-only).
- Mic input is unity 1.0x: hardware gain (~80%) is clean; any loudness is handled by the DSP chain and the -1.0 dBTP output limiter — no pre-DSP trim.
- Output boost is software-side only: PipeWire float gain, clamped 100–130, auto-reset on exit; directional imaging untouched.
- `CARGO_INCREMENTAL=0` recommended on NTFS mounts.

## Done (latest: task 016 mic clipping fix + deb deps + CI bundle clean)
- **Task 016:** removed hardcoded `* 2.0` (+6 dB) pre-DSP gain in the Linux `libpulse-simple` capture loop (unity 1.0x, zero pre-DSP clipping); added `alsa-utils` + `xdotool` to `bundle.linux.deb.depends`; CI deletes `src-tauri/target/release/bundle` before every `tauri build`. Gates: cargo test, `npm run test` 27/27, lint, build all pass.
- Task 015: Linux "FPS-Safe Output Volume Boost" end-to-end (Rust settings+clamp+apply, lib.rs wiring, `unlock_linux_hardware_amp` command, SettingsPanel UI).
- Task 014 docs overhaul (README + USER_GUIDE dual-platform).
- All Linux port tasks (`008`–`013`), full ECC + Rattle audit (`.devteam/out/013-audit.md`, GO), 1-click Linux self-updater.

## Open Questions / Risks
- Monitor first CI run of `Build Linux Packages` for packaging quirks (bundle-clean step is new).
- Live-verify `pkexec` `.deb`/`.AppImage` self-update once `linux-v0.1.*` is published.
- `unlock_linux_hardware_amp` on non-Alsa sinks relies on the ALSA hw card path; preview message covers the browser sandbox.
- Users with very quiet mics (<50% hardware gain) now get less raw input level; raise hardware gain instead of re-adding pre-DSP trim.

## Next Step
Watch GitHub Actions runs finish, download & test the published `linux-v0.1.*` release, sanity-check mic clarity at 80% hardware gain, and verify the new deb installs `alsa-utils`/`xdotool`.