# HANDOFF — Streamer Kit (`streamer-kit`)

## Goal
Ship one unified **Streamer Kit** codebase natively on **Windows (`.exe`) + Linux (`.AppImage` / `.deb` / `.rpm`)**, keeping 100% of the cross-platform AI Mic DSP (DeepFilterNet3, Hush Vani, RNNoise, 9-stage broadcast chain) and adding a universal Linux backend (PulseAudio/PipeWire protocol, MPRIS D-Bus, XDG standards, Wayland/X11 polish).

## Architecture / Key Files
- **Frontend:** React 18 + TypeScript + Vite 6 + Tailwind (`src/`) · Vitest (26/26 green) + ESLint.
- **Backend:** Rust + Tauri v2 (`src-tauri/src/`):
  - `mic/mod.rs` — 48 kHz AI Mic Filter + 9-stage broadcast DSP + Linux RT `setpriority`.
  - `router/` (`mod.rs`, `cable.rs`, `loopback.rs`) — Dual-Mix Audio Router (Windows WASAPI/VB-Audio; Linux PulseAudio/PipeWire in `009`–`010`).
  - `media/mod.rs` — Now Playing (Windows WinRT SMTC + Linux MPRIS D-Bus via `dbus`).
  - `settings/mod.rs` — Config (Windows APPDATA + Linux XDG), autostart (Registry + Linux `.desktop`), process detection (Win32 + Linux `/proc`), backup/restore.
  - `chat/`, `server/`, `updater/`, `tray_icon.rs`, `lib.rs`.
- **Dev Team State:** `.devteam/` (Linux harness at `/run/media/hrithik-linux/Work Linux/Antigravity Projects/dev-harness`).

## Commands (Linux)
- `npm run test` — Vitest (`vitest run`)
- `npm run lint` — ESLint (`eslint src`)
- `npm run build` — `tsc && vite build`
- `~/.cargo/bin/cargo test --offline --manifest-path src-tauri/Cargo.toml` — Rust unit tests

## Done
- **Tasks `001`–`007`:** Windows features, audits, security hardening, Stream Audio hijack fix (`v0.1.36`).
- **Task `008` (Linux Core):** Cross-platform `.cargo/config.toml`, XDG config/autostart + `/proc` Discord/OBS detection (`settings/mod.rs`), MPRIS D-Bus Now Playing (`media/mod.rs`), Linux RT mic thread priority (`mic/mod.rs`). Verified: **42/42 Rust tests**, **26/26 Vitest**, **ESLint**, **Vite build**.

## Open Questions / Risks
- `src-tauri/Cargo.lock`, `package-lock.json`, `src-tauri/gen/schemas/linux-schema.json` are currently untracked.
- Wayland has no `WDA_EXCLUDEFROMCAPTURE` equivalent (handled in Task `011` via OBS Window/Game Capture guidance + OBS Browser Source).

## Next Step
- Execute **Task `009`** (`.devteam/tasks/009.txt`) via Linux `dev-harness` (`delegate.sh 009`): universal Linux virtual mic (`Streamer Kit Mic` + `Streamer Kit Stream Mix`) and physical mic gain guard via `pactl` (PipeWire + PulseAudio).
