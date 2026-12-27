# HANDOFF — Streamer-KIt-Plus

## Goal
Native, universal Linux port of Streamer Kit (Tauri v2 + Rust + React 18) with PipeWire/PulseAudio support alongside intact Windows `.exe` builds and separate GitHub Releases (`v0.1.*` Windows, `linux-v0.1.*` Linux).

## Architecture / Key Files
- `src-tauri/src/mic/mod.rs` — Direct 48 kHz F32 `libpulse-simple` engine on Linux (+6 dB pre-DSP trim, 0 underruns, 0 echo); full 3 AI engines (DeepFilterNet3, Hush Vani, RNNoise) + 9-stage broadcast DSP; `cpal`/WASAPI intact on Windows.
- `src-tauri/src/router/mod.rs` & `src-tauri/src/router/cable.rs` — `pactl` virtual mic/stream sinks (`Streamer_Kit_Mic_Sink`, `Streamer_Kit_Mic`, `Streamer_Kit_Stream_Mix`), per-app volume/mute (Flatpak-safe), IEM pad (`set-sink-volume`), Dual-Mix VOD split (`move-sink-input`), 3s hotplug/profile watcher.
- `src-tauri/src/settings/mod.rs` — XDG config (`~/.config/streamer-kit`), XDG `.desktop` autostart, `/proc` Discord/OBS detector, `pactl` 80% hardware mic guard, `xdotool` Discord Streamer Mode keybind sync.
- `src-tauri/src/media/mod.rs` — MPRIS2 D-Bus Now Playing poller on Linux; GSMTC on Windows.
- `src-tauri/src/lib.rs` — Wayland-safe deferred `hide_window_linux_safe` + `minimize()` fallback, Linux `libc::flock` single-instance lock, Ghost HUD cursor events.
- `src-tauri/src/updater/mod.rs` — `linux-v0.1.*` release parsing, SHA-256 verify, format auto-detect, atomic `.AppImage` swap or `pkexec apt-get`/`dnf` install + relaunch.
- `.github/workflows/build-linux-packages.yml` — Linux CI publishing `.deb`, `.AppImage`, `.rpm` under `linux-v0.1.*` (`make_latest: false`).
- `README.md`, `docs/USER_GUIDE.md` — Full dual-platform (Windows + Linux) user & developer documentation (task 014).

## Decisions
- Direct `libpulse-simple` FFI on Linux instead of `cpal` ALSA bridge (eliminates speaker echo and ALSA underruns).
- Separate Windows (`v0.1.*`) and Linux (`linux-v0.1.*`) GitHub Releases so neither platform's updater interferes with the other.
- Docs must be honest about Wayland limits: global hotkeys, `Always hide from Taskbar`, `WDA_EXCLUDEFROMCAPTURE`, and HUD auto-dodge are Windows/X11-only; fallback = OBS Window/Game Capture or Browser Source `http://127.0.0.1:17890/overlay/chat`.
- `CARGO_INCREMENTAL=0` recommended on NTFS mounts to avoid transient `rustc` incremental cache SIGSEGV.

## Done (latest: task 014 docs overhaul)
- **Task 014:** `README.md` + `docs/USER_GUIDE.md` rewritten for both platforms — Linux install table (AppImage/.deb/.rpm), zero-driver virtual devices, pactl router/VOD/IEM/guard notes, MPRIS2 Now Playing, xdotool Streamer Mode sync, Linux 1-click updater, Wayland honest notes, Linux troubleshooting (Pro Audio volume, xdotool, dual release lines), Linux build prerequisites + `./scripts/build-linux.sh`. Fixed one pre-existing broken TOC anchor in USER_GUIDE. All 7 screenshot refs intact; anchors verified; `npm run test` 27/27.
- All Linux port tasks (`008`–`013`), full ECC + Rattle audit (`.devteam/out/013-audit.md`, GO), live PikaOS KDE Wayland fixes, 1-click Linux self-updater.
- Previously verified: `cargo test` 56/56, `npm run test` 27/27, lint/build clean, local `.deb` installed on PikaOS.

## Open Questions / Risks
- Monitor first CI run of `Build Linux Packages` for Ubuntu 24.04 AppImage/RPM packaging quirks.
- Live-verify `pkexec` `.deb` / `.AppImage` 1-click self-update once `linux-v0.1.*` is published.
- Wayland platform limits remain Windows/X11-only (documented honestly in both docs).

## Next Step
Watch active GitHub Actions runs (`Build Windows Installer`, `Build Linux Packages`) finish, then download & test the published `linux-v0.1.*` release.