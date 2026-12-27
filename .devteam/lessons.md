# Lessons learned

Append-only. Workers may add a line (task ID + rule); nobody deletes or rewrites existing entries.
001: judge checks raw substrings — comments must not contain forbidden tokens like DWMNCRP_DISABLED
002: task 001 left core.test.ts calling tokenizeTextWithEmotes with a 3rd platform arg; tsc build fails until emotes.ts accepts optional platform param (kickAllowed gate)
010: pactl list sink-inputs format uses "application.process.id = \"<pid>\"" and "application.process.binary = \"<path>\"" (not "Application:" / "Binary:"); scalar_to_pactl_pct sanitizes NaN/Inf to 100 (not 0); db_to_pactl_pct returns 1..=100 range (not 0..=150)
011: updater Linux path needs three coordinated pieces — `is_valid_installer_filename` must accept Linux package names (so `parse_trusted_release_download_url` trusts them), `download_and_launch_installer` must keep the original asset filename on Linux (not rename to StreamerKit-Setup-*.exe), and the MZ/PE header check must be `#[cfg(windows)]`-gated or AppImage/.deb/.rpm downloads are always rejected
012: src-tauri/icons/ only contains icon.ico and icon.png — Linux `bundle.icon` must list only icons/icon.png; updater env vars (STREAMER_KIT_REPO_SLUG etc.) are compile-time `option_env!`, so CI must set them as step-level env on `bun run tauri build`, and STREAMER_KIT_REPO_SLUG must be exactly "owner/repo"
013: cargo dead_code warnings expose unwired new-platform helpers — audit Linux ports by grepping production callers of every new helper, not just its tests (pick_linux_vod_target_sink/move_linux_sink_input were test-only)
