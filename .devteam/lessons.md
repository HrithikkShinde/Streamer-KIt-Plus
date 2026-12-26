# Lessons learned

Append-only. Workers may add a line (task ID + rule); nobody deletes or rewrites existing entries.
001: judge checks raw substrings — comments must not contain forbidden tokens like DWMNCRP_DISABLED
002: task 001 left core.test.ts calling tokenizeTextWithEmotes with a 3rd platform arg; tsc build fails until emotes.ts accepts optional platform param (kickAllowed gate)
010: pactl list sink-inputs format uses "application.process.id = \"<pid>\"" and "application.process.binary = \"<path>\"" (not "Application:" / "Binary:"); scalar_to_pactl_pct sanitizes NaN/Inf to 100 (not 0); db_to_pactl_pct returns 1..=100 range (not 0..=150)
011: updater Linux path needs three coordinated pieces — `is_valid_installer_filename` must accept Linux package names (so `parse_trusted_release_download_url` trusts them), `download_and_launch_installer` must keep the original asset filename on Linux (not rename to StreamerKit-Setup-*.exe), and the MZ/PE header check must be `#[cfg(windows)]`-gated or AppImage/.deb/.rpm downloads are always rejected
