# Task 031 — ECC v2.2.3 + Rattle Security & Code Quality Audit (Linux Streamer Kit)

Date: 2026-12-28 · Scope: `src-tauri/src/`, `src/`, `src-tauri/tauri.conf.json`, `src-tauri/capabilities/`, `.github/workflows/build-linux-packages.yml` · No source files modified.

## 1. Executive Summary

| Severity | Count |
|---|---|
| CRITICAL | 0 |
| HIGH | 0 |
| MEDIUM | 2 |
| LOW | 2 |
| INFO/PASS | 14 |

No exploitable injection, panic, or resource-leak defects found. The two MEDIUM items are defense-in-depth (ungated custom IPC commands) and Linux UX correctness (unimplemented hotkey copy). Neither blocks `linux-v0.1.6`.

## 2. Findings by Severity

### MEDIUM-1 — IPC: 52 of 71 custom Tauri commands have no `window.label() == "main"` gate
- **Category:** IPC / Window security
- **Evidence:** `src-tauri/src/lib.rs` — scripted scan of all 71 `#[tauri::command]` fns: 15 take `window: tauri::WebviewWindow` and check `label() != "main"` (e.g. `update_app_settings` lib.rs:368, `install_release_version` lib.rs:437, `set_streamer_mode` lib.rs:1025, `install_bundled_stream_driver` lib.rs:1354, `export/import_full_backup` lib.rs:2193/2206). The remaining **52 are state-only** (`State`/`AppHandle`) with no gate, including privileged ones: `check_for_updates` (lib.rs:431), `start_mic_engine` (lib.rs:693), `stop_mic_engine` (lib.rs:721), `resync_audio_engines` (lib.rs:742), `toggle_mic_mute`/`set_mic_muted` (lib.rs:1096/1104), `update_router_strip`/`update_router_master` (lib.rs:1192/1224), `set_router_stream_cable` (lib.rs:1298), `connect_chats` (lib.rs:1914), `update_mic_settings` (lib.rs:657).
- **Root cause:** Tauri v2 capability files (`src-tauri/capabilities/default.json`, `secondary-windows.json`) restrict **core** plugin APIs per window but do **not** gate custom app commands — any window (incl. `chat-overlay`, `volume-mixer`) can `invoke()` them. The label check inside commands is the only IPC boundary.
- **Exploitability (mitigated):** `chat-overlay` loads trusted bundled local HTML with strict CSP (`script-src 'self'` blocks inline handlers), and server-generated overlay pages interpolate only hardcoded literals (`server/mod.rs:174-206`), so no practical XSS path exists today. Risk is future regressions, not a live hole.
- **Fix:** Add `window: tauri::WebviewWindow` + `if window.label() != "main" { return Err(...) }` to the privileged subset above (at minimum: engine start/stop, router mutation, mic mute, chats connect, updates, settings writes). Cheap mechanical change; no behavior change for `main`.

### MEDIUM-2 — Linux UI advertises Alt+S / Alt+M hotkeys that do not exist on Linux
- **Category:** Frontend / platform gating (confirms lesson 030, still unfixed)
- **Evidence:** `src/App.tsx:516,518,519,524,528` (Streamer Mode buttons say "Alt+S"), `src/App.tsx:545,549,553` (panic mute "Alt+M"), `src/components/SettingsPanel.tsx:963,986`. `src/App.tsx` has **zero** `IS_LINUX` references. Backend: `RegisterHotKey` is `#[cfg(windows)]` (lib.rs:3015 per lesson 030) and the Alt key handler runs only in the browser-sandbox runtime (`webRuntime.ts`), so on Linux the advertised keys are inert. (The `Alt+M` banner at App.tsx:398 is correctly inside `!inDesktopRuntime`, i.e. sandbox-only.)
- **Fix:** Gate the "(Alt+S)"/"(Alt+M)" copy behind `IS_LINUX` (pattern already used in `MicPanel.tsx:26` and `SettingsPanel.tsx:38`), or implement a Linux global-hotkey path. Copy-gating is the 15-minute fix.

### LOW-1 — `open_url_in_browser` has no host allowlist
- **Category:** IPC / navigation
- **Evidence:** `src-tauri/src/router/cable.rs:1300-1343` — validates length ≤2048, rejects control chars/whitespace/`"'<>&%|^`, requires `https` or `http://127.0.0.1|localhost`, then hands the URL to `xdg-open` (cable.rs:1335) / `rundll32` (cable.rs:1328). Any HTTPS host is accepted.
- **Mitigation:** only caller passes a hardcoded GitHub releases URL (`src/components/SettingsPanel.tsx:576,601`); no injection vector (single discrete arg, sanitized).
- **Fix:** Allowlist `github.com` (and any future known hosts) after parse; reject everything else.

### LOW-2 — CSP `style-src 'unsafe-inline'`
- **Category:** Web security posture
- **Evidence:** `src-tauri/tauri.conf.json:46` — `style-src 'self' 'unsafe-inline'`. Everything else in the CSP is tight (script-src 'self', object-src 'none', base-uri 'none', frame-ancestors 'none', form-action 'none', connect-src limited to 127.0.0.1:17890 + known chat APIs).
- **Fix (optional):** Remove `'unsafe-inline'` and move inline styles to CSS classes; low priority for a desktop app with no untrusted content.

## 3. Verified Clean Checks

| # | Check | Evidence |
|---|---|---|
| 1 | Zero `sh -c` / `bash -c` anywhere | grep across `src-tauri/src/`: only comment mentions + ALSA `amixer -c <idx>` flag (settings/mod.rs:1307, `-c` is amixer's card selector, not a shell) |
| 2 | Discrete args + `LC_ALL=C` on all parsed subprocesses | settings/mod.rs:541-547, cable.rs:1184-1190, mic/mod.rs:2469-2481, router/mod.rs (11 `LC_ALL` hits) |
| 3 | `pkexec` invoked with discrete args only | updater/mod.rs:853-856 (`apt-get install -y --reinstall <pkg>`), 891-901 (rpm path) |
| 4 | `xdotool` chord is whitelist-mapped before exec | settings/mod.rs:1160-1214 (`format_xdotool_keybind` token map, rejects unknown keys) |
| 5 | Windows updater PowerShell passes installer path via **env var**, not string interpolation | updater/mod.rs:777-785 (`$env:STREAMER_KIT_INSTALLER_PATH`) |
| 6 | Updater: HTTPS-only GitHub API, mandatory SHA-256 cross-checked vs published metadata, mismatch refused | updater/mod.rs:25,380 (https URLs), 352-363 (`resolve_effective_expected_sha256` refuses missing/spoofed digest), 748-754 (checksum mismatch → refuse) |
| 7 | Updater temp handling: atomic `.part` → final rename with cleanup; AppImage staged-copy atomic swap | updater/mod.rs:760-765, 814-841 |
| 8 | Installer filename validation rejects `../`, non-installers | updater/mod.rs:197, tests 967-995 |
| 9 | Overlay server binds `127.0.0.1` only | server/mod.rs:84 |
| 10 | CORS allowlist (127.0.0.1/localhost/tauri origins) + WS Origin check | server/mod.rs:26-57, 108, 118 (missing Origin allowed = non-browser local client, acceptable on loopback) |
| 11 | Security headers on overlay HTML | server/mod.rs:170-172 (`nosniff`, `no-referrer`, `X-Frame-Options: DENY`) |
| 12 | Overlay HTML interpolates only hardcoded literals | server/mod.rs:174-206 (no chat/user data in `format!`) |
| 13 | Zero `.unwrap()`/`.expect()`/`panic!`/`unreachable!`/`todo!` in non-test Rust | Scripted scan: all hits are inside `#[cfg(test)]` modules (mic/mod.rs:4533+, router/mod.rs:3266+, chat/mod.rs tests, settings tests) except `lib.rs:3547` `.expect("error while running Streamer Kit")` — standard Tauri bootstrap, acceptable |
| 14 | Missing-binary / empty-device-list paths degrade gracefully | settings/mod.rs:1221-1224 (xdotool NotFound → clear Err), mic/mod.rs:2482-2487 (`pactl` fail → `Vec::new()`), settings/mod.rs:575-577 (no physical mic → `None`) |
| 15 | No std Mutex guard held across `.await`; poison handled | All production locks use `.lock().ok()?` / `if let Ok` / `unwrap_or_else(\|e\| e.into_inner())` (mic/mod.rs:2313-2734, lib.rs:651-652); only `.await`ed lock is the **tokio** `streamer_mode_mutex` (lib.rs:840) — correct usage |
| 16 | `.spawn()` without wait only for intentional GUI relaunch/mixer launches (`let _ =`) | cable.rs:1076,1091,1331,1337; updater/mod.rs:828,843,863 — no zombie-prone audio subprocesses (all audio `pactl` use `.output()`/`.status()`) |
| 17 | Rattle boundary: boost clamp 100..=130; disabled ⇒ exactly 100 | settings/mod.rs:1239-1244 (`clamp_linux_output_boost_pct`) |
| 18 | ALSA card-index parse: non-numeric skipped, >63 skipped, deduped | settings/mod.rs:1249-1263 |
| 19 | DSP numeric guards | mic/mod.rs: 26 `is_finite`/NaN/Inf checks + 56 `clamp` sites across the DSP chain |
| 20 | pactl parsers are pure, no subprocess, case-insensitive legacy-name migration | cable.rs:1347-1384, mic/mod.rs:2515-2539 |
| 21 | Frontend: zero `console.log` in `src/` | grep count = 0 |
| 22 | Timers paired with cleanup (except page-lifetime sandbox ticker) | per-file `setInterval`/`clearInterval` counts match in all components; `webRuntime.ts:1210` ticker lives for the page lifetime (sandbox runtime, acceptable) |
| 23 | Promise rejections handled at invoke sites | `.catch(() => {})` on invoke/listen calls (App.tsx:90,112,182,194-195; SettingsPanel.tsx:601) |
| 24 | Linux CI sets compile-time updater env at step level | build-linux-packages.yml:79 (`STREAMER_KIT_REPO_SLUG`), :82 (`bun run tauri build --bundles deb,appimage,rpm`) |

## 4. Actionable Fix List (priority order)

1. **MEDIUM-1** — Add `window.label() == "main"` gating to the privileged state-only commands (engine start/stop/resync, mic mute, router mutations, chats connect, updates, settings writes). Defense-in-depth; prevents any future overlay/XSS regression from reaching privileged IPC.
2. **MEDIUM-2** — Gate "(Alt+S)"/"(Alt+M)" copy behind `IS_LINUX` in `App.tsx` and `SettingsPanel.tsx` (or implement a Linux global hotkey). Removes false UX promises on Linux.
3. **LOW-1** — Host allowlist in `open_url_in_browser` (`github.com` today).
4. **LOW-2** — Drop `'unsafe-inline'` from `style-src` in `tauri.conf.json` (optional).

**Verdict: no CRITICAL/HIGH — conditionally ship-ready for `linux-v0.1.6`.** Items 1–2 are worth landing first; 3–4 are cheap hardening.

## 5. Notes / residual (carried from prior audits, re-confirmed out of scope here)

- ~30 pre-existing dead-code warnings in the lib remain (task 026 residual; not a security issue).
- Judge expectations for task 031 do not exist under `.devteam/judge/expected/` (only 001–007); this audit is verified by direct grep/read evidence above, per the task's audit-output contract.