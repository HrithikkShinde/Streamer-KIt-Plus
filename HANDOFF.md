# HANDOFF — Streamer Kit (`streamer-kit`)

## Overview & Stack
- **App:** Windows 10/11 lightweight (~100 MB RAM) all-in-one streamer audio, chat, and overlay studio.
- **Stack:** Rust + Tauri v2 (`src-tauri/`) · React 18 + TypeScript + Vite 6 + Tailwind CSS (`src/`) · Vitest + ESLint.
- **Core Features:** 48 kHz AI Mic Filter (DeepFilterNet3 / RNNoise, EQ, gate, compressor, hardware mic gain guard), Dual-Mix Audio Router (WASAPI loopback, VOD split, Auto-Duck, Discord IEM Headphone Pad), Smart Ghost Chat HUD (`WDA_EXCLUDEFROMCAPTURE`, Twitch/YouTube/Shorts/Kick), Now Playing overlay, and One-Click Streamer Mode.

## Repo Map
- `src/App.tsx`, `src/types.ts`, `src/main.tsx` — Root shell, shared IPC/state types.
- `src/components/` — `MicPanel.tsx`, `RouterPanel.tsx`, `ChatPanel.tsx`, `ChatOverlayWindow.tsx`, `VolumeMixerWindow.tsx`, `MusicPanel.tsx`, `SettingsPanel.tsx`.
- `src/utils/` — `chatAudio.ts`, `chatEvents.ts`, `emotes.ts`, `webRuntime.ts`, `__tests__/core.test.ts`.
- `src-tauri/src/` — `lib.rs` (Tauri commands, window lifecycle, hotkeys, IPC guards), `mic/`, `router/` (incl. `cable.rs`, `loopback.rs`), `chat/`, `media/`, `server/` (local OBS/overlay HTTP server), `settings/`, `updater/`, `tray_icon.rs`, `sha256.rs`.
- `installer/StreamerKit.iss` — Inno Setup installer script.
- `.devteam/` — Harness metadata (`devteam.json`), `ecc-rattle-protocol.md`, append-only `lessons.md`, `tasks/`, `logs/`, `judge/`, `out/`.

## Commands
- `npm.cmd run test` — Vitest (`vitest run`)
- `npm.cmd run lint` — ESLint (`eslint src`)
- `npm.cmd run build` — `tsc && vite build`
- `cargo +stable-x86_64-pc-windows-gnu test --manifest-path src-tauri/Cargo.toml` — Rust unit tests

## Completed in Task 007 (uncommitted, ready for judge/commit)
- `src-tauri/src/router/cable.rs`:
  - Added `pub fn is_stream_cable_capture_hijack(device_name: &str) -> bool` matching Stream Audio / Streamer Kit / Hi-Fi Cable endpoints only (returns `false` for physical mics, `CABLE Output (VB-Audio Virtual Cable)`, and empty strings).
  - Added pure priority selector `pick_restore_capture_target_index` (preferred mic -> physical mic -> non-stream virtual mic like `CABLE Output`, never another stream cable).
  - Wired `IPolicyConfig::set_default_endpoint` in `IPolicyConfigVtbl` plus `get_default_endpoint_wide_id` (freeing `PWSTR` via `CoTaskMemFree`), `get_default_endpoint_name`, `restore_default_endpoint` (roles `0, 1, 2`), and `snapshot_safe_defaults`.
  - Updated `sync_cable_endpoints_48k` (both fast-path and format-sync path) and `rename_endpoints` to snapshot and restore non-stream-cable Default Render & Capture endpoints.
  - Exported `pub fn restore_default_capture_if_hijacked(preferred_mic_name: Option<&str>) -> Option<String>` (no-op on non-Windows; keeps `ComGuard` first so COM interfaces drop before `CoUninitialize`).
  - Added unit tests `stream_cable_capture_hijack_detector_matches_only_stream_cable` and `restore_capture_target_priority_never_picks_stream_cable`.
- `src-tauri/src/lib.rs`:
  - Called `router::cable::restore_default_capture_if_hijacked(pref)` off the main UI thread on app startup (`.setup()`) and on Windows sleep/wake recovery, passing `mic.get_profile().selected_input` when non-empty.

## Verification Status (Task 007)
- `cargo +stable-x86_64-pc-windows-gnu test --manifest-path src-tauri/Cargo.toml`: Not runnable inside this sandbox (`C:\Users\Hrithik\.cargo\bin` is outside connected folder); run via `python D:\dev-harness\judge\judge.py 007` or local terminal before committing.

## Key Rules & Lessons (`.devteam/lessons.md`)
- Judge checks raw substrings — never leave forbidden tokens (e.g., `DWMNCRP_DISABLED`) even in comments.
- `tokenizeTextWithEmotes` in `src/utils/emotes.ts` takes an optional 3rd `platform` arg (`kickAllowed` gate); keep compatible with `src/utils/__tests__/core.test.ts`.
- Follow ECC + Rattle protocol (`.devteam/ecc-rattle-protocol.md`) and two-role worker rules (`AGENTS.md`): touch only task-required files, run checks, and rewrite `HANDOFF.md` (<=150 lines, terse bullets, no code dumps).
