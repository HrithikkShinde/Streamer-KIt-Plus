# HANDOFF — Streamer Kit (`streamer-kit`)

## Goal
Ship one unified **Streamer Kit** codebase natively on **Windows (`.exe`) + Linux (`.AppImage` / `.deb` / `.rpm`)**, keeping 100% of the cross-platform AI Mic DSP (DeepFilterNet3, Hush Vani, RNNoise, 9-stage broadcast chain) and adding a universal Linux backend (PulseAudio/PipeWire protocol, MPRIS D-Bus, XDG standards, Wayland/X11 polish).

## Architecture / Key Files
- **Frontend:** React 18 + TypeScript + Vite 6 + Tailwind (`src/`) · Vitest (27/27 green) + ESLint.
- **Backend:** Rust + Tauri v2 (`src-tauri/src/`):
  - `mic/mod.rs` — 48 kHz AI Mic Filter + 9-stage broadcast DSP + Linux RT `setpriority`.
  - `router/` (`mod.rs`, `cable.rs`, `loopback.rs`) — Dual-Mix Audio Router (Windows WASAPI/VB-Audio; Linux PulseAudio/PipeWire via `pactl`).
  - `media/mod.rs` — Now Playing (Windows WinRT SMTC + Linux MPRIS D-Bus via `dbus`).
  - `settings/mod.rs` — Config (Windows APPDATA + Linux XDG), autostart (Registry + Linux `.desktop`), process detection (Win32 + Linux `/proc`), backup/restore, mic volume guard.
  - `updater/mod.rs` — GitHub Releases updater: filename/URL validation, SHA-256 digest enforcement, Windows Inno Setup silent launch, Linux XDG staging + AppImage chmod.
  - `chat/`, `server/`, `tray_icon.rs`, `lib.rs`.
- **Dev Team State:** `.devteam/` (Linux harness at `/run/media/hrithik-linux/Work Linux/Antigravity Projects/dev-harness`).

## Commands (Linux)
- `npm run test` — Vitest (`vitest run`)
- `npm run lint` — ESLint (`eslint src`)
- `npm run build` — `tsc && vite build`
- `~/.cargo/bin/cargo test --offline --manifest-path src-tauri/Cargo.toml` — Rust unit tests
- `bash -n scripts/build-linux.sh` — packaging script syntax gate

## Done
- **Tasks `001`–`007`:** Windows features, audits, security hardening, Stream Audio hijack fix (`v0.1.36`).
- **Task `008` (Linux Core):** Cross-platform `.cargo/config.toml`, XDG config/autostart + `/proc` Discord/OBS detection, MPRIS D-Bus Now Playing, Linux RT mic thread priority.
- **Task `009` (Linux Virtual Mic + Mic Gain Guard):** `router/cable.rs` provisioner (`streamer_kit_mic_sink` + `streamer_kit_stream_mix` sinks, `streamer_kit_mic` remap source @48 kHz stereo via `module-null-sink`/`module-remap-source`); `settings/mod.rs` `parse_pactl_volume_pct` + `get_or_set_physical_mic_volume`. All `pactl` via discrete args, `LC_ALL=C`, zero `sh -c`, zero `unwrap()` on subprocess output.
- **Task `010` (Linux Audio Router):** `router/mod.rs` Linux `apply_windows_session_volumes` (PID/binary match via `pactl list sink-inputs`), `read_default_render_endpoint_info`, `set_default_render_endpoint_db`.
- **Task `011` (Linux Updater + Chat Overlay Click-Through):** Linux installer filename/asset selection, trusted-URL + SHA-256 enforcement, XDG staging, AppImage `0o755` chmod (no auto-launch on Linux); overlay click-through via `set_ignore_cursor_events` on Linux.
- **Task `012` (Linux Packaging + Dual-OS CI):** `tauri.conf.json` bundle (deb/appimage/rpm, `icons/icon.png`), `build-linux-packages.yml` (ubuntu-24.04, compile-time `STREAMER_KIT_*` env injection), `scripts/build-linux.sh`.
- **Task `013` (Full Linux Port + v0.1.37 Merge Audit):** Read-only audit of `584c95b..HEAD` (73e6304). **Verdict: GO — 0 Critical / 0 High bugs.** All gates green: `bash -n` exit 0, **cargo 54/54**, **vitest 27/27**, ESLint clean, `tsc && vite build` green (1591 modules). ECC + Rattle checklists pass (no injection/traversal/unwrap-on-untrusted; clamping + non-finite sanitization + idempotent provisioners verified). Findings: **M-01** (Medium) Linux Dual-Mix VOD split inert — `pick_linux_vod_target_sink` (`router/mod.rs:2640`) / `move_linux_sink_input` (`:2656`) have no production callers; `streamer_kit_stream_mix` created but never routed to; per-app volume still works via `set-sink-input-volume`. **L-01** (Low) 7 dead-code warnings (`compute_timeline_secs`, `classify_latency_health`, `is_stream_cable_capture_hijack`, `pick_restore_capture_target_index`, `format_startup_command`, + 2 VOD helpers). Full report: `.devteam/out/013-audit.md`.

## Build on Linux
```bash
# Dev
npm install
npm run dev                        # Vite dev server (http://localhost:1420)
scripts/build-linux.sh             # deb + AppImage into src-tauri/target/release/bundle/
scripts/build-linux.sh deb rpm     # custom bundle list

# Gates
npm run test && npm run lint && npm run build
~/.cargo/bin/cargo test --offline --manifest-path src-tauri/Cargo.toml
```

## Open Questions / Risks
- **M-01 (Medium):** Linux VOD split helpers are dead code — next task should wire `pick_linux_vod_target_sink`/`move_linux_sink_input` into the sink-input sync loop (or remove them + track the gap). Per-app volume/mute is unaffected.
- **L-01 (Low):** 7 dead-code warnings in the Linux build; wire or gate helpers, no crate-level lint allows.
- `src-tauri/Cargo.lock`, `package-lock.json`, `src-tauri/gen/schemas/linux-schema.json` untracked (intentionally outside task commit scope).
- Wayland has no `WDA_EXCLUDEFROMCAPTURE` equivalent; OBS Window/Game Capture guidance + OBS Browser Source still pending.
- Linux `.deb`/`.rpm` downloads are staged and SHA-verified but not auto-installed (user instruction message); future task could invoke `apt`/`dnf` or `pkexec`.
- `scripts/build-linux.sh` + CI workflow not yet run end-to-end on a box with `libwebkit2gtk-4.1-dev` (compile-only gates verified).
- PipeWire `pactl` compat re-check pending (module load args differ slightly from PulseAudio).

## Next Step
- Wire the Linux VOD split into the router sync loop (M-01), clean dead-code warnings (L-01), run `scripts/build-linux.sh` end-to-end on Ubuntu 24.04, add OBS/Wayland capture guidance, wire virtual-mic provisioner into first-run setup UX.