# HANDOFF — Streamer Kit (`streamer-kit`)

## Goal
Ship one unified **Streamer Kit** codebase natively on **Windows (`.exe`) + Linux (`.AppImage` / `.deb` / `.rpm`)**, keeping 100% of the cross-platform AI Mic DSP (DeepFilterNet3, Hush Vani, RNNoise, 9-stage broadcast chain) and adding a universal Linux backend (PulseAudio/PipeWire protocol, MPRIS D-Bus, XDG standards, Wayland/X11 polish).

## Architecture / Key Files
- **Frontend:** React 18 + TypeScript + Vite 6 + Tailwind (`src/`) · Vitest (26/26 green) + ESLint.
- **Backend:** Rust + Tauri v2 (`src-tauri/src/`):
  - `mic/mod.rs` — 48 kHz AI Mic Filter + 9-stage broadcast DSP + Linux RT `setpriority`.
  - `router/` (`mod.rs`, `cable.rs`, `loopback.rs`) — Dual-Mix Audio Router (Windows WASAPI/VB-Audio; Linux PulseAudio/PipeWire via `pactl`).
  - `media/mod.rs` — Now Playing (Windows WinRT SMTC + Linux MPRIS D-Bus via `dbus`).
  - `settings/mod.rs` — Config (Windows APPDATA + Linux XDG), autostart (Registry + Linux `.desktop`), process detection (Win32 + Linux `/proc`), backup/restore, mic volume guard.
  - `chat/`, `server/`, `updater/`, `tray_icon.rs`, `lib.rs`.
- **Dev Team State:** `.devteam/` (Linux harness at `/run/media/hrithik-linux/Work Linux/Antigravity Projects/dev-harness`).

## Commands (Linux)
- `npm run test` — Vitest (`vitest run`)
- `npm run lint` — ESLint (`eslint src`)
- `npm run build` — `tsc && vite build`
- `~/.cargo/bin/cargo test --offline --manifest-path src-tauri/Cargo.toml` — Rust unit tests

## Done
- **Tasks `001`–`007`:** Windows features, audits, security hardening, Stream Audio hijack fix (`v0.1.36`).
- **Task `008` (Linux Core):** Cross-platform `.cargo/config.toml`, XDG config/autostart + `/proc` Discord/OBS detection (`settings/mod.rs`), MPRIS D-Bus Now Playing (`media/mod.rs`), Linux RT mic thread priority (`mic/mod.rs`).
- **Task `009` (Linux Virtual Mic + Mic Gain Guard):**
  - `router/cable.rs` — pure helpers `sanitize_pulse_node_name`, `parse_pactl_short_names`; Linux `run_bundled_driver_provisioner` (provisions `streamer_kit_mic_sink` + `streamer_kit_stream_mix` sinks and `streamer_kit_mic` remap source at 48 kHz stereo via `module-null-sink` / `module-remap-source`), Linux `ensure_virtual_cable_matched_48k` / `repair_virtual_cable_sync` (48 kHz format sync on our virtual nodes), Linux `open_windows_sound_panel` (opens `pactl`-managed sound settings). All via `Command::new("pactl")` + `LC_ALL=C`, discrete args only, zero `sh -c`, zero `unwrap()` on subprocess output. `#[cfg(not(any(windows, linux)))]` fallbacks preserved.
  - `settings/mod.rs` — pure `parse_pactl_volume_pct` (first `%` token, clamped `0..=150`); Linux `get_or_set_physical_mic_volume(preferred, pct, allow_unmute)` picks a physical (non-monitor, non-virtual) source, clamps target to `0..=100`, sets via `set-source-volume`, reads back. Non-Windows/non-Linux stub returns `None`.
  - Zero `#[cfg(windows)]` lines changed; no new Cargo crates. Verified: **45/45 Rust tests**, **26/26 Vitest**, **ESLint clean**, **Vite build green**.
- **Task `010` (Linux Audio Router):**
  - `router/mod.rs` — Linux `apply_windows_session_volumes` (parses `pactl list sink-inputs`, matches by PID or lowercase binary/app name, sets volume/mute via `set-sink-input-volume` / `set-sink-input-mute`), Linux `read_default_render_endpoint_info` (queries `pactl get-default-sink` + `get-sink-volume`, computes dB from scalar), Linux `set_default_render_endpoint_db` (converts dB to pct via `db_to_pactl_pct`, sets `@DEFAULT_SINK@` volume). Fallback gates changed to `#[cfg(not(any(windows, target_os = "linux")))]`. Added 2 unit tests for `parse_pactl_sink_inputs` and volume/DB conversion edge cases.
  - Verified: **47/47 Rust tests**, **26/26 Vitest**, **ESLint clean**, **Vite build green**.

## Open Questions / Risks
- `src-tauri/Cargo.lock`, `package-lock.json`, `src-tauri/gen/schemas/linux-schema.json` are currently untracked (intentionally left out of the task commit scope).
- Wayland has no `WDA_EXCLUDEFROMCAPTURE` equivalent (handled in Task `011` via OBS Window/Game Capture guidance + OBS Browser Source).
- Task `010` should wire the provisioner into first-run setup UX and re-check PipeWire `pactl` compat (module load arguments differ slightly between PulseAudio and PipeWire-pactl).

## Next Step
- Tasks `001`–`010` complete. Next: wire provisioner into first-run setup UX, re-check PipeWire `pactl` compat (module load arguments differ between PulseAudio and PipeWire-pactl), implement Task `011` (OBS Window/Game Capture guidance + OBS Browser Source for Wayland).
