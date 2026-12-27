# Task 013 — Full Linux Port + v0.1.37 Merge Bug Audit & End-to-End Verification

Scope: `git diff 584c95b..HEAD --stat` (70 files, +18243/−157), HEAD `73e6304`.
Read-only audit: no `src/` or `src-tauri/` files were modified.

---

## 1. Summary & Go/No-Go Verdict

**Verdict: GO.** The Linux port and v0.1.37 merge are structurally sound. Zero Critical and
zero High-severity bugs were found. All five verification gates exit 0 (exact counts in §3).
ECC security review found no shell injection, path traversal, unchecked external input,
hardcoded secrets, or `.unwrap()` on untrusted data in any Linux code path. Rattle invariant
review confirms correct clamping, non-finite float sanitization, and idempotent provisioners.

One **Medium** functional gap exists: the Linux Dual-Mix VOD sink-split helpers are committed
but never wired to production callers (compiler dead-code warnings confirm this). It does not
break any gate, crash, or security property — per-app volume control still works via
`set-sink-input-volume` — so it is a follow-up wiring task, not a release blocker.

Areas audited and found clean (targeted reads of Linux blocks):
- `router/cable.rs` — provisioners at L1104/L1303: discrete `pactl` args, `LC_ALL=C`, no `sh -c`, no `unwrap()` on subprocess output, idempotent sink/source creation.
- `router/mod.rs` — `parse_pactl_sink_inputs` (L2568), `apply_windows_session_volumes` Linux (L2877), `read_default_render_endpoint_info` (L3023), `set_default_render_endpoint_db` (L3116), `scalar_to_pactl_pct` (L2680), `db_to_pactl_pct` (L2690).
- `settings/mod.rs` — `resolve_linux_config_dir` (L85), `parse_pactl_volume_pct` (L351), `get_or_set_physical_mic_volume` (L545), `render_linux_autostart_desktop` (L787), `classify_linux_process_name` (L1013), `detect_streaming_processes` (L1045).
- `media/mod.rs` — `normalize_mpris_timeline_secs` (L519), `load_mpris_art_data_url` (L537), `poll_mpris_once` (L578).
- `updater/mod.rs` — `is_linux_installer_filename` (L172), `is_valid_installer_filename` (L193), `pick_platform_asset_index` (L212), `parse_trusted_release_download_url` (L229), `resolve_update_staging_dir` (L380), `prune_stale_installers` (L412), `download_and_launch_installer` (L551).
- `tauri.conf.json`, `scripts/build-linux.sh`, `.github/workflows/build-linux-packages.yml` — bundle targets deb/appimage/rpm, icon list matches the only real icon file, CI env vars are compile-time `option_env!`.

---

## 2. Findings

### Critical — 0 found

### High — 0 found

### Medium — 1 found

**M-01: Linux Dual-Mix VOD split is inert — `streamer_kit_stream_mix` is provisioned but never routed to.**
- `file:line`: `src-tauri/src/router/mod.rs:2640` (`pick_linux_vod_target_sink`) and `src-tauri/src/router/mod.rs:2656` (`move_linux_sink_input`); sink creation at `src-tauri/src/router/cable.rs:1172-1176`.
- Evidence: `cargo test` emits `warning: function pick_linux_vod_target_sink is never used` and `warning: function move_linux_sink_input is never used`. Grep confirms the only references are `#[cfg(test)]` calls at `router/mod.rs:3388-3412`; no production code path moves any sink-input to `streamer_kit_stream_mix`.
- Impact: On Linux, the Dual-Mix feature (splitting stream-enabled apps onto the Stream Kit stream bus, keeping VOD/default apps on `@DEFAULT_SINK@`) does nothing. Per-app volume and mute still work correctly via `set-sink-input-volume`/`set-sink-input-mute` in `discover_and_sync_windows_apps`/`apply_windows_session_volumes` (`router/mod.rs:2701`/`2877`, strict opt-in), so the user-facing damage is limited to missing per-app stream isolation — no crash, no silent audio loss for non-Dual-Mix users.
- Root cause: commit `73e6304` added the helpers and their unit tests ("VOD sink helpers") but never wired them into the router's sink-input sync loop.
- Exact fix: in the Linux branch of `discover_and_sync_windows_apps` (or the router sync loop that already calls `apply_windows_session_volumes`), for each non-Streamer-Kit sink-input whose app has stream routing enabled: compute `let target = pick_linux_vod_target_sink(stream_enabled, is_vod_app, "streamer_kit_stream_mix", "@DEFAULT_SINK@");` then `let _ = move_linux_sink_input(index, target);` (idempotent — only move when the current sink differs). Alternatively, if Dual-Mix routing is intentionally deferred, delete the two helpers + tests and open a tracking task.

### Low — 1 found

**L-01: Seven dead-code warnings in the Linux build.**
- `file:line`: `src/media/mod.rs:216` (`compute_timeline_secs`), `src/mic/mod.rs:1606` (`classify_latency_health`), `src/router/cable.rs:59` (`is_stream_cable_capture_hijack`), `src/router/cable.rs:77` (`pick_restore_capture_target_index`), `src/settings/mod.rs:623` (`format_startup_command`), `src/router/mod.rs:2640`/`2656` (the M-01 VOD helpers).
- Impact: none at runtime (warnings only; all gates exit 0). Signals helpers committed ahead of wiring.
- Root cause: cross-platform helpers landed in the merge before their Linux callers existed.
- Exact fix: wire each helper where intended (M-01 fix covers two), or gate with `#[allow(dead_code)]` + a TODO comment, or remove. Do not silence globally with crate-level lint allows.

### ECC security checklist results (all pass)
- Shell injection: every `pactl` call uses `Command::new("pactl")` with discrete args and `LC_ALL=C`; zero `sh -c`/`bash -c` anywhere in Linux paths (`router/cable.rs`, `router/mod.rs`, `settings/mod.rs`).
- Path traversal: updater staging rejects filenames containing `/`, `\`, `..` (`is_linux_installer_filename`, `updater/mod.rs:172`); MPRIS art loader requires `file://`, absolute path, no `ParentDir` components, ≤2 MB, and PNG/JPEG/WEBP magic-byte validation (`media/mod.rs:537`).
- Unchecked input: autostart `.desktop` render rejects NUL/CR/LF and escapes `\` and `"` (`settings/mod.rs:787`); `move_linux_sink_input` validates sink names against a strict charset (`router/mod.rs:2656`); updater enforces trusted release URL + tag/file match + published SHA-256 cross-check + 250 MB cap (`updater/mod.rs:551`).
- `.unwrap()` on untrusted data: none found in Linux paths; subprocess output handled via `Option`/`Result` with fallbacks.
- Hardcoded secrets: none; repo slug is compile-time `option_env!("STREAMER_KIT_REPO_SLUG")` validated as exactly `owner/repo`.

### Rattle invariant checklist results (all pass)
- Preconditions: provisioners check sink/source existence before loading modules (idempotent re-runs).
- Clamping: `parse_pactl_volume_pct` clamps/saturates to `0..=150` (`settings/mod.rs:351`); `scalar_to_pactl_pct` clamps `0.0–1.5 → 0–150` (`router/mod.rs:2680`); `db_to_pactl_pct` clamps `−60..0 dB → 1..=100` (`router/mod.rs:2690`).
- Finite floats: both converters map non-finite (`NaN`/`Inf`) to a safe default of 100 before clamping.
- Postconditions: `set-sink-input-volume`/`set-sink-input-mute` are re-applied from config on every sync tick, so external drift self-heals.

---

## 3. Verification Gate Results (exact counts)

| Gate | Command | Result |
|---|---|---|
| Shell syntax | `bash -n scripts/build-linux.sh` | exit 0 |
| Rust unit tests | `~/.cargo/bin/cargo test --offline --manifest-path src-tauri/Cargo.toml` | exit 0 — **54 passed, 0 failed, 0 ignored** (plus 7 dead-code warnings, no errors) |
| Frontend tests | `npm run test` (vitest run) | exit 0 — **27 passed (27), 1 test file passed (1)** |
| Lint | `npm run lint` (eslint src) | exit 0, zero warnings/errors |
| Build | `npm run build` (tsc && vite build) | exit 0 — **1591 modules transformed**, `dist/assets/index-BPHdII04.js` 480.88 kB (gzip 132.45 kB), built in 2.10s |

Logs retained at `/tmp/opencode/013-{cargo-test,vitest,lint,build}.log`.

**Done criteria met:** audit file exists with severity-ranked findings (0 Critical / 0 High),
all five gates exit 0. M-01 (wire the VOD split) and L-01 (dead-code cleanup) are the
recommended follow-up tasks.