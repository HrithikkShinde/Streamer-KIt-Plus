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
  - `updater/mod.rs` — GitHub Releases updater: filename/URL validation, SHA-256 digest enforcement, Windows Inno Setup silent launch, Linux XDG staging + AppImage chmod.
  - `chat/`, `server/`, `tray_icon.rs`, `lib.rs`.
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
  - `router/cable.rs` — pure helpers `sanitize_pulse_node_name`, `parse_pactl_short_names`; Linux `run_bundled_driver_provisioner` (provisions `streamer_kit_mic_sink` + `streamer_kit_stream_mix` sinks and `streamer_kit_mic` remap source at 48 kHz stereo via `module-null-sink` / `module-remap-source`), Linux `ensure_virtual_cable_matched_48k` / `repair_virtual_cable_sync`, Linux `open_windows_sound_panel`. All via `Command::new("pactl")` + `LC_ALL=C`, discrete args only, zero `sh -c`, zero `unwrap()` on subprocess output.
  - `settings/mod.rs` — pure `parse_pactl_volume_pct`; Linux `get_or_set_physical_mic_volume` (clamped `0..=100`, `set-source-volume`, read-back).
- **Task `010` (Linux Audio Router):**
  - `router/mod.rs` — Linux `apply_windows_session_volumes` (PID/binary match via `pactl list sink-inputs`), `read_default_render_endpoint_info`, `set_default_render_endpoint_db` (`db_to_pactl_pct` → `@DEFAULT_SINK@`). Fallback gates `#[cfg(not(any(windows, target_os = "linux")))]`.
- **Task `011` (Linux Updater + Chat Overlay Click-Through):**
  - `updater/mod.rs` — new pure helpers `is_linux_installer_filename` (trims, `12..=140` chars, rejects `/ \ ..`, ASCII-alnum + `-_.` only, prefix `streamer-kit`/`streamerkit`, suffix `.appimage`/`.deb`/`.rpm`) and `pick_platform_asset_index` (Linux: `.AppImage` > `.deb` > `.rpm`; Windows: first valid `.exe`, ignoring Linux packages). `is_valid_installer_filename` now accepts Linux packages (Windows check untouched), so `parse_trusted_release_download_url` trusts Linux release URLs. `check_github_releases` selects assets via `pick_platform_asset_index(names, cfg!(target_os = "linux"))` after the trusted-URL filter. `resolve_update_staging_dir` prefers `$XDG_CACHE_HOME/streamer-kit/updates` → `$HOME/.cache/streamer-kit/updates` → temp fallback. `prune_stale_installers` also removes stale `streamer-kit*`/`streamerkit*` `.appimage`/`.deb`/`.rpm`/`.part` files. `download_and_launch_installer` keeps the original asset filename on Linux, gates the MZ/PE header check to `#[cfg(windows)]`, and on Linux chmods `.appimage` downloads `0o755` (best-effort, `PermissionsExt`) with a launch/install instruction message; `#[cfg(not(any(windows, target_os = "linux")))]` fallback kept. 2 new unit tests (`validates_linux_installer_filenames_and_rejects_scripts`, `picks_platform_specific_release_asset`).
  - `lib.rs` — all three chat-overlay click-through sites now call `win.set_ignore_cursor_events(clickthrough)` under `#[cfg(target_os = "linux")]` (`let _ = hide;` kept where `hide` is unused on Wayland/X11); `#[cfg(not(any(windows, target_os = "linux")))]` no-op fallback kept. Zero `#[cfg(windows)]` lines changed; zero new Cargo crates.
  - Verified: **49/49 Rust tests**, **26/26 Vitest**, **ESLint clean**, `tsc && vite build` green (combined command exit 0).
- **Task `012` (Linux Packaging + Dual-OS CI):**
  - `src-tauri/tauri.conf.json` — `bundle` section enabled: `targets: [deb, appimage, rpm]`, `category: AudioVideo`, `shortDescription`, `icon: ["icons/icon.png"]` (only real file in `src-tauri/icons/` besides `icon.ico`), `linux.deb.depends: [libwebkit2gtk-4.1-0, libayatana-appindicator3-1, libdbus-1-3, pulseaudio-utils]`. `app`, `build`, `security` untouched.
  - `.github/workflows/build-linux-packages.yml` — new `ubuntu-24.04` workflow (push to main/master + `workflow_dispatch`): checkout@v4, setup-node@v4 (Node 22), setup-bun@v2, dtolnay/rust-toolchain@stable, cache@v4; installs `libwebkit2gtk-4.1-dev` etc.; runs `bun install --frozen-lockfile`, `bun x tsc --noEmit`, lint, test, `cargo test --lib`; builds `bun run tauri build -- --bundles deb,appimage,rpm` with `STREAMER_KIT_APP_VERSION=0.1.0`, `STREAMER_KIT_BUILD_TAG=v0.1.0-build.<run_number>`, `STREAMER_KIT_REPO_SLUG=${{ github.repository }}` (updater `option_env!` compile-time injection); uploads `.deb`/`.AppImage`/`.rpm` via upload-artifact@v4. Windows workflow untouched.
  - `scripts/build-linux.sh` (executable) — `set -euo pipefail`; checks `node`/`npm`/`cargo`/`pkg-config` (+ `~/.cargo/bin` fallback) and pkg-config libs (`gtk+-3.0`, `glib-2.0`, `webkit2gtk-4.1`) with apt hint; runs `npm run build` + `npx tauri build --bundles "$@"` (default `deb,appimage`); prints output paths under `src-tauri/target/release/bundle/`.
  - Verified: `bash -n` OK, JSON + YAML parse OK, **49/49 Rust tests** (`cargo test --offline`), **26/26 Vitest**, **ESLint clean**, `tsc && vite build` green (combined exit 0).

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
- `src-tauri/Cargo.lock`, `package-lock.json`, `src-tauri/gen/schemas/linux-schema.json` are currently untracked (intentionally left out of the task commit scope).
- Wayland has no `WDA_EXCLUDEFROMCAPTURE` equivalent (Task `011` covers click-through only; OBS Window/Game Capture guidance + OBS Browser Source still pending).
- Linux `.deb`/`.rpm` downloads are staged and SHA-verified but not auto-installed (message instructs the user to install the package); a future task could invoke `apt`/`dnf` or `pkexec`.
- Task `010` should wire the provisioner into first-run setup UX and re-check PipeWire `pactl` compat (module load arguments differ slightly between PulseAudio and PipeWire-pactl).
- `scripts/build-linux.sh` and the CI workflow have not yet been run end-to-end on a machine with `libwebkit2gtk-4.1-dev` installed (compile-only gates verified).

## Next Step
- Tasks `001`–`012` complete. Next: run `scripts/build-linux.sh` end-to-end on an Ubuntu 24.04 box; OBS Window/Game Capture guidance + OBS Browser Source for Wayland capture; wire virtual-mic provisioner into first-run setup UX; re-check PipeWire `pactl` compat.