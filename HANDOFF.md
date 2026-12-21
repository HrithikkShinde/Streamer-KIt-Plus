# HANDOFF — Streamer Kit (`streamer-kit`)

## Overview & Stack
- **App:** Windows 10/11 lightweight (~100 MB RAM) all-in-one streamer audio, chat, and overlay studio.
- **Stack:** Rust + Tauri v2 (`src-tauri/`) · React 18 + TypeScript + Vite 6 + Tailwind CSS (`src/`) · Vitest + ESLint.
- **Core Features:** 48 kHz AI Mic Filter (DeepFilterNet3 / RNNoise, EQ, gate, compressor, hardware mic gain guard), Dual-Mix Audio Router (WASAPI loopback, VOD split, Auto-Duck, Discord IEM Headphone Pad), Smart Ghost Chat HUD (`WDA_EXCLUDEFROMCAPTURE`, Twitch/YouTube/Shorts/Kick), Now Playing overlay, and One-Click Streamer Mode.

## Repo Map
- `src/App.tsx`, `src/types.ts`, `src/main.tsx` — Root shell, shared IPC/state types.
- `src/components/` — `MicPanel.tsx`, `RouterPanel.tsx`, `ChatPanel.tsx`, `ChatOverlayWindow.tsx`, `VolumeMixerWindow.tsx`, `MusicPanel.tsx`, `SettingsPanel.tsx`.
- `src/utils/` — `chatAudio.ts`, `chatEvents.ts`, `emotes.ts`, `webRuntime.ts`, `__tests__/core.test.ts`.
- `src-tauri/src/` — `lib.rs` (Tauri commands, window lifecycle, hotkeys, IPC guards), `mic/`, `router/` (incl. `loopback.rs`), `chat/`, `media/`, `server/` (local OBS/overlay HTTP server), `settings/`, `updater/`, `tray_icon.rs`, `sha256.rs`.
- `src-tauri/capabilities/` — `default.json`, `secondary-windows.json` (generated schemas in `src-tauri/gen/schemas/`).
- `.devteam/` — Harness metadata (`devteam.json`), append-only `lessons.md`, `tasks/`, `logs/`, `judge/`, `out/`.

## Commands
- `npm run dev` — Vite dev server
- `npm run build` — `tsc && vite build`
- `npm run lint` — `eslint src`
- `npm run test` — `vitest run`
- `npm run tauri` — Tauri CLI (Rust build/dev)

## Git State
- **Branch:** `main`
- **HEAD:** `e50d4a4`
- **Working tree:** Clean tracked files; untracked `.devteam/`, `AGENTS.md`, `HANDOFF.md`.

## Recent History (last 10 commits)
- `e50d4a4` — 004c: handle `backup-restored` in `VolumeMixerWindow`.
- `5548727` — 004b: pause `RouterPanel` polling when hidden and guard IEM pad drag.
- `96e15d1` — 004: React tray polling pause, mic/chat bug fixes, 26/26 Vitest tests green.
- `e75c57d` — 003: Rust `MAIN_WINDOW_VISIBLE` sync, privileged IPC window guards, OBS overlay headers (`secondary-windows.json`).
- `fb331c3` — 002: Stream Audio virtual cable auto-retry, virtual-cable output warning, tap cleanup, `core.test.ts` + `emotes.ts` fixes.
- `dc32b2f` — 001: Chat Overlay full transparency, strip Min/Max/Close, Alt+F4 protection.
- `9454bf1` — fix: resolve volume-mixer deadlock, chat alert spoofing, DSP hotspots, security hardening.
- `30f2a7a` — perf(window): lazy-create `volume-mixer` window on first open to reduce startup RAM.
- `4c08da5` — refactor: improve chat parsing, audio handling, streamer mode stability.
- `ab488b7` — perf(mic): optimize voice gate and tray polling latency.

## Key Rules & Lessons (`.devteam/lessons.md`)
- Judge checks raw substrings — never leave forbidden tokens (e.g., `DWMNCRP_DISABLED`) even in comments.
- `tokenizeTextWithEmotes` in `src/utils/emotes.ts` takes an optional 3rd `platform` arg (`kickAllowed` gate); keep compatible with `src/utils/__tests__/core.test.ts`.
- Follow two-role worker rules in `AGENTS.md`: edit project files directly, touch only task-required files, run tests/lint, and rewrite `HANDOFF.md` (<=150 lines, terse bullets, no code dumps) before reporting done.

## Current Status
- Initial `HANDOFF.md` created from repo + `git log -n 10`.
- Ready for next assigned task in `.devteam/tasks/`.
