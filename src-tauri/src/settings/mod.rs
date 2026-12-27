use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

const MAX_BACKUP_BYTES: usize = 8 * 1024 * 1024;

static ATOMIC_WRITE_SEQ: AtomicU64 = AtomicU64::new(1);

fn default_true() -> bool {
    true
}
fn default_false() -> bool {
    false
}
fn default_80() -> u32 {
    80
}
fn default_115() -> u32 {
    115
}
fn default_discord_hotkey() -> String {
    "Ctrl+Shift+Alt+F9".into()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppGlobalSettings {
    #[serde(default = "default_true")]
    pub close_to_tray: bool,
    #[serde(default = "default_true")]
    pub minimize_to_tray: bool,
    #[serde(default = "default_false")]
    pub always_hide_from_taskbar: bool,
    #[serde(default = "default_false")]
    pub start_minimized_to_tray: bool,
    #[serde(default = "default_false")]
    pub launch_at_startup: bool,
    #[serde(default = "default_true")]
    pub lock_hw_mic_volume: bool,
    #[serde(default = "default_80")]
    pub hw_mic_target_pct: u32,
    #[serde(default = "default_true")]
    pub ultra_low_latency: bool,
    #[serde(default = "default_false")]
    pub auto_recover_audio: bool,
    #[serde(default = "default_true")]
    pub streamer_mode_discord_sync: bool,
    #[serde(default = "default_discord_hotkey")]
    pub streamer_mode_discord_hotkey: String,
    #[serde(default = "default_false")]
    pub streamer_mode_auto_detect_obs_meld: bool,
    #[serde(default = "default_true")]
    pub streamer_mode_ensure_mic: bool,
    #[serde(default)]
    pub auto_backup_folder: String,
    /// Linux-only FPS-safe Clean Output Boost (PipeWire/PulseAudio float gain, 100-130%).
    #[serde(default = "default_false")]
    pub linux_output_boost_enabled: bool,
    #[serde(default = "default_115")]
    pub linux_output_boost_pct: u32,
}

impl Default for AppGlobalSettings {
    fn default() -> Self {
        Self {
            close_to_tray: true,
            minimize_to_tray: true,
            always_hide_from_taskbar: false,
            start_minimized_to_tray: false,
            launch_at_startup: false,
            lock_hw_mic_volume: true,
            hw_mic_target_pct: 80,
            ultra_low_latency: true,
            auto_recover_audio: false,
            streamer_mode_discord_sync: true,
            streamer_mode_discord_hotkey: default_discord_hotkey(),
            streamer_mode_auto_detect_obs_meld: false,
            streamer_mode_ensure_mic: true,
            auto_backup_folder: String::new(),
            linux_output_boost_enabled: false,
            linux_output_boost_pct: 115,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HwMicStatus {
    pub device_name: String,
    pub volume_pct: u32,
    pub is_windows_default: bool,
    pub locked: bool,
    pub target_pct: u32,
}

pub fn resolve_linux_config_dir(
    xdg_config_home: Option<&str>,
    home: Option<&str>,
) -> Option<PathBuf> {
    if let Some(xdg) = xdg_config_home.map(str::trim).filter(|s| !s.is_empty()) {
        return Some(PathBuf::from(xdg).join("streamer-kit"));
    }
    if let Some(h) = home.map(str::trim).filter(|s| !s.is_empty()) {
        return Some(PathBuf::from(h).join(".config").join("streamer-kit"));
    }
    None
}

/// Resolves config file path: uses executable directory in portable mode (if already present
/// or `portable.flag` exists and folder is writable), otherwise uses `%APPDATA%\StreamerKit\`
/// on Windows or `$XDG_CONFIG_HOME/streamer-kit/` (`~/.config/streamer-kit/`) on Linux.
pub fn resolve_config_path(filename: &str) -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let local = dir.join(filename);
            if local.exists() || dir.join("portable.flag").exists() {
                return local;
            }
        }
    }
    #[cfg(target_os = "linux")]
    {
        let xdg = std::env::var("XDG_CONFIG_HOME").ok();
        let home = std::env::var("HOME").ok();
        if let Some(dir) = resolve_linux_config_dir(xdg.as_deref(), home.as_deref()) {
            let _ = std::fs::create_dir_all(&dir);
            return dir.join(filename);
        }
    }
    if let Ok(appdata) = std::env::var("APPDATA") {
        let dir = PathBuf::from(appdata).join("StreamerKit");
        let _ = std::fs::create_dir_all(&dir);
        return dir.join(filename);
    }
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join(filename)))
        .unwrap_or_else(|| PathBuf::from(filename))
}

/// Atomically writes a JSON config file via a sibling `.tmp` file + rename so crashes
/// or rapid edits can never leave a truncated/corrupted settings file on disk.
pub fn atomic_write_json<T: Serialize>(path: &std::path::Path, value: &T) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("Failed to create config dir {}: {e}", parent.display()))?;
        }
    }
    let json = serde_json::to_string_pretty(value)
        .map_err(|e| format!("Failed to serialize config {}: {e}", path.display()))?;
    let seq = ATOMIC_WRITE_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp_name = format!(
        "{}.tmp.{}.{}",
        path.file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("config.json"),
        std::process::id(),
        seq
    );
    let tmp_path = path.with_file_name(tmp_name);
    {
        use std::io::Write;
        let mut f = std::fs::File::create(&tmp_path)
            .map_err(|e| format!("Failed to create temp config {}: {e}", tmp_path.display()))?;
        f.write_all(json.as_bytes())
            .and_then(|_| f.sync_all())
            .map_err(|e| format!("Failed to write temp config {}: {e}", tmp_path.display()))?;
    }
    if let Err(rename_err) = std::fs::rename(&tmp_path, path) {
        // On Windows, `rename` can fail if destination exists and is temporarily locked by AV/indexers.
        // Fall back to removing destination only after the temp file is complete and synced, then retry.
        let _ = std::fs::remove_file(path);
        if let Err(retry_err) = std::fs::rename(&tmp_path, path) {
            let _ = std::fs::remove_file(&tmp_path);
            return Err(format!(
                "Failed to replace config {} ({rename_err}; retry: {retry_err})",
                path.display()
            ));
        }
    }
    Ok(())
}

fn app_settings_path() -> PathBuf {
    resolve_config_path("streamer_kit_app_settings.json")
}

pub struct AppSettingsManager {
    pub inner: Arc<Mutex<AppGlobalSettings>>,
}

impl AppSettingsManager {
    pub fn new() -> Self {
        let loaded: AppGlobalSettings = std::fs::read_to_string(app_settings_path())
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();

        // Only populate startup registry on boot if missing (or remove if disabled) so running
        // a portable StreamerKit.exe from Downloads never overwrites an installed Program Files path.
        if let Err(e) = sync_windows_startup_registry(loaded.launch_at_startup, true) {
            eprintln!("[StreamerKit] Startup registry sync failed on boot: {e}");
        }

        Self {
            inner: Arc::new(Mutex::new(loaded)),
        }
    }

    pub fn get(&self) -> AppGlobalSettings {
        self.inner.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn try_update(&self, mut next: AppGlobalSettings) -> Result<AppGlobalSettings, String> {
        next.hw_mic_target_pct = next.hw_mic_target_pct.clamp(10, 100);
        next.linux_output_boost_pct =
            clamp_linux_output_boost_pct(next.linux_output_boost_enabled, next.linux_output_boost_pct);
        if parse_discord_hotkey_vks(&next.streamer_mode_discord_hotkey).is_none() {
            next.streamer_mode_discord_hotkey = default_discord_hotkey();
        }
        next.auto_backup_folder = next.auto_backup_folder.trim().to_string();
        if !next.auto_backup_folder.is_empty() {
            let _ = validate_backup_folder_path(&next.auto_backup_folder)?;
        }
        let prev = self.get();
        atomic_write_json(&app_settings_path(), &next)?;
        if next.launch_at_startup != prev.launch_at_startup {
            if let Err(e) = sync_windows_startup_registry(next.launch_at_startup, false) {
                let _ = atomic_write_json(&app_settings_path(), &prev);
                return Err(e);
            }
        }
        if let Ok(mut g) = self.inner.lock() {
            *g = next.clone();
        }
        Ok(next)
    }

    pub fn update(&self, next: AppGlobalSettings) -> AppGlobalSettings {
        match self.try_update(next.clone()) {
            Ok(saved) => saved,
            Err(e) => {
                eprintln!("[StreamerKit] Settings update error: {e}");
                self.get()
            }
        }
    }
}

/// Versioned full-app JSON backup snapshot for Streamer Kit configuration.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FullBackupBundle {
    pub schema_version: u32,
    pub exported_at: String,
    pub app_version: String,
    pub app_settings: AppGlobalSettings,
    pub mic_profile: crate::mic::PersistedMicProfile,
    pub router_config: crate::router::RouterPersistedConfig,
    pub chat_config: crate::chat::ChatConfig,
    pub media_config: crate::media::MediaConfig,
}

pub fn parse_backup_json(raw_json: &str) -> Result<FullBackupBundle, String> {
    if raw_json.len() > MAX_BACKUP_BYTES {
        return Err("Backup file exceeds the 8 MB safety limit.".into());
    }
    let bundle: FullBackupBundle = serde_json::from_str(raw_json)
        .map_err(|e| format!("Invalid Streamer Kit backup JSON: {e}"))?;
    if bundle.schema_version == 0 || bundle.schema_version > 5 {
        return Err(format!(
            "Unsupported backup schema version {}.",
            bundle.schema_version
        ));
    }
    Ok(bundle)
}

/// Strictly validates a local backup directory path, rejecting relative paths, parent-directory
/// traversal (`..`), control characters, and Windows UNC/device paths (`\\server\share`).
pub fn validate_backup_folder_path(folder_path: &str) -> Result<PathBuf, String> {
    let trimmed = folder_path.trim();
    if trimmed.is_empty() {
        return Err(
            "Set a backup folder path first (for example, your Google Drive or OneDrive sync folder)."
                .into(),
        );
    }
    if trimmed.len() > 260 || trimmed.chars().any(|c| c.is_control()) {
        return Err("Backup folder path contains invalid characters or exceeds 260 characters.".into());
    }
    if trimmed.starts_with("\\\\") || trimmed.starts_with("//") {
        return Err(
            "Network UNC paths are not allowed for auto-backup. Choose a local or synced drive folder (e.g. G:\\My Drive\\StreamerKit)."
                .into(),
        );
    }
    if trimmed
        .split(['\\', '/'])
        .any(|segment| segment == "..")
    {
        return Err("Backup folder path cannot contain '..' traversal segments.".into());
    }
    let dir = Path::new(trimmed);
    #[cfg(windows)]
    {
        let has_local_disk_prefix = matches!(
            dir.components().next(),
            Some(std::path::Component::Prefix(p)) if matches!(p.kind(), std::path::Prefix::Disk(_))
        );
        if !has_local_disk_prefix {
            return Err(
                "Network UNC paths are not allowed for auto-backup. Choose a local or synced drive folder (e.g. G:\\My Drive\\StreamerKit)."
                    .into(),
            );
        }
    }
    if !dir.is_absolute()
        || dir
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return Err(
            "Please enter a full local folder path (for example: G:\\My Drive\\StreamerKit)."
                .into(),
        );
    }
    Ok(dir.to_path_buf())
}

/// Atomically writes `streamer-kit-backup.json` into a user-selected local/Google Drive/OneDrive folder.
pub fn write_backup_to_folder(folder_path: &str, bundle: &FullBackupBundle) -> Result<String, String> {
    let dir = validate_backup_folder_path(folder_path)?;
    if dir.exists() && !dir.is_dir() {
        return Err("The chosen path points to a file instead of a folder.".into());
    }
    std::fs::create_dir_all(&dir)
        .map_err(|e| format!("Could not access backup folder '{}': {e}", dir.display()))?;
    let target = dir.join("streamer-kit-backup.json");
    atomic_write_json(&target, bundle)?;
    Ok(target.display().to_string())
}

fn is_virtual_capture_name(name: &str) -> bool {
    let low = name.to_lowercase();
    low.contains("cable")
        || low.contains("vb-audio")
        || low.contains("virtual")
        || low.contains("voicemeeter")
        || low.contains("sonar")
        || low.contains("wave link")
        || low.contains("stereo mix")
        || low.contains("streamer kit")
        || low.contains("stream audio")
        || low.contains("stream mix")
        || low.contains("hi-fi")
        || low.contains("hifi")
}

/// Parses the FIRST volume percentage out of `pactl get-source-volume` stdout,
/// e.g. `Volume: front-left: 52428 /  80% / -5.81 dB,   front-right: 52428 /  80% / -5.81 dB`.
/// Returns `None` when no percentage token exists (garbage, `Mute: yes` only, empty).
/// Clamped to `0..=150`. Pure — no cfg gating, no `unwrap()`, no shell.
pub fn parse_pactl_volume_pct(stdout: &str) -> Option<u32> {
    let mut digits: Option<u64> = None;
    for c in stdout.chars() {
        if c.is_ascii_digit() {
            let d = u64::from(c as u32 - u32::from('0'));
            digits = Some(digits.unwrap_or(0).saturating_mul(10).saturating_add(d));
        } else if c == '%' {
            return Some(digits?.clamp(0, 150) as u32);
        } else {
            digits = None;
        }
    }
    None
}

/// True when a `pactl list short sources` node name is a sink monitor (`*.monitor`)
/// or a virtual cable source (Windows virtual cables AND our own Linux Streamer Kit
/// virtual nodes — the underscored node names never match `is_virtual_capture_name`'s
/// spaced phrases). Physical hardware mics never match. Pure — no subprocess.
#[cfg(target_os = "linux")]
fn is_pulse_virtual_source(name: &str) -> bool {
    name.ends_with(".monitor") || is_virtual_capture_name(name) || name.contains("streamer_kit")
}

/// Reads or sets the Windows System Hardware Capture Volume (`IAudioEndpointVolume`) for the
/// physical PnP microphone (never touching virtual cables like `CABLE Output`).
/// Set `allow_unmute = false` in background watchdogs so a physically muted USB mic is never
/// silently unmuted against the user's intent.
#[cfg(windows)]
pub fn get_or_set_physical_mic_volume(
    preferred_input: Option<&str>,
    set_pct: Option<u32>,
    allow_unmute: bool,
) -> Option<(String, u32, bool)> {
    use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
    use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
    use windows::Win32::Media::Audio::{
        eCapture, eConsole, IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator, DEVICE_STATE_ACTIVE,
    };
    use windows::Win32::System::Com::StructuredStorage::PropVariantToStringAlloc;
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL,
        COINIT_MULTITHREADED, STGM_READ,
    };

    struct ComGuard(bool);
    impl Drop for ComGuard {
        fn drop(&mut self) {
            if self.0 {
                unsafe {
                    CoUninitialize();
                }
            }
        }
    }

    unsafe {
        let _com = ComGuard(CoInitializeEx(None, COINIT_MULTITHREADED).is_ok());
        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;

        // Check which endpoint ID is currently the Windows Default Capture Device
        let default_id: String = enumerator
            .GetDefaultAudioEndpoint(eCapture, eConsole)
            .ok()
            .and_then(|dev| {
                let raw = dev.GetId().ok()?;
                let s = raw.to_string().unwrap_or_default();
                CoTaskMemFree(Some(raw.0 as *const _));
                Some(s)
            })
            .unwrap_or_default();

        let collection = enumerator
            .EnumAudioEndpoints(eCapture, DEVICE_STATE_ACTIVE)
            .ok()?;
        let count = collection.GetCount().unwrap_or(0);

        let mut candidates: Vec<(IMMDevice, String, bool)> = Vec::new();

        for i in 0..count {
            let Ok(dev) = collection.Item(i) else { continue };
            let dev_id = dev
                .GetId()
                .ok()
                .map(|raw| {
                    let s = raw.to_string().unwrap_or_default();
                    CoTaskMemFree(Some(raw.0 as *const _));
                    s
                })
                .unwrap_or_default();

            let friendly_name = dev
                .OpenPropertyStore(STGM_READ)
                .ok()
                .and_then(|store| store.GetValue(&PKEY_Device_FriendlyName).ok())
                .and_then(|prop| {
                    let pwstr = PropVariantToStringAlloc(&prop).ok()?;
                    let s = pwstr.to_string().unwrap_or_default();
                    CoTaskMemFree(Some(pwstr.0 as *const _));
                    Some(s)
                })
                .unwrap_or_else(|| format!("Microphone {}", i + 1));

            if is_virtual_capture_name(&friendly_name) {
                continue;
            }

            let is_win_default = !default_id.is_empty() && dev_id == default_id;
            candidates.push((dev, friendly_name, is_win_default));
        }

        if candidates.is_empty() {
            return None;
        }

        let pref_clean = preferred_input
            .map(|s| s.trim())
            .filter(|s| !s.is_empty() && !is_virtual_capture_name(s));

        // Priority 1: Exact match with selected physical mic in StreamerKit (e.g. "Microphone (3- USB PnP Audio Device)")
        let chosen_idx = pref_clean
            .and_then(|pref| {
                candidates
                    .iter()
                    .position(|(_, name, _)| name.eq_ignore_ascii_case(pref))
            })
            // Priority 2: USB PnP mic that is also Windows Default
            .or_else(|| {
                candidates.iter().position(|(_, name, is_def)| {
                    *is_def && name.to_lowercase().contains("pnp")
                })
            })
            // Priority 3: Windows Default physical capture mic
            .or_else(|| candidates.iter().position(|(_, _, is_def)| *is_def))
            // Priority 4: Any USB PnP capture mic
            .or_else(|| {
                candidates
                    .iter()
                    .position(|(_, name, _)| name.to_lowercase().contains("pnp"))
            })
            // Priority 5: First non-virtual physical capture mic
            .unwrap_or(0);

        let (ref dev, ref name, is_def) = candidates[chosen_idx];
        let ep_vol: IAudioEndpointVolume = dev.Activate(CLSCTX_ALL, None).ok()?;

        if let Some(pct) = set_pct {
            let target_scalar = (pct.clamp(10, 100) as f32) / 100.0;
            let cur_scalar = ep_vol.GetMasterVolumeLevelScalar().unwrap_or(target_scalar);
            if (cur_scalar - target_scalar).abs() > 0.005 {
                let _ = ep_vol.SetMasterVolumeLevelScalar(target_scalar, std::ptr::null());
            }
            if allow_unmute && ep_vol.GetMute().map(|b| b.as_bool()).unwrap_or(false) {
                let _ = ep_vol.SetMute(false, std::ptr::null());
            }
        }

        let final_scalar = ep_vol.GetMasterVolumeLevelScalar().unwrap_or(0.80);
        let final_pct = (final_scalar * 100.0).round().clamp(0.0, 100.0) as u32;

        Some((name.clone(), final_pct, is_def))
    }
}

/// Reads or sets the physical hardware microphone volume on Linux via `pactl`
/// (PipeWire/PulseAudio). Never touches sink monitors (`*.monitor`) or virtual
/// cable sources (including our own `streamer_kit_*` nodes). Never invokes
/// `sh -c`; discrete args only with `LC_ALL=C`; zero `unwrap()` on subprocess
/// output or untrusted device names.
#[cfg(target_os = "linux")]
pub fn get_or_set_physical_mic_volume(
    preferred_input: Option<&str>,
    set_pct: Option<u32>,
    _allow_unmute: bool,
) -> Option<(String, u32, bool)> {
    use std::process::Command;

    fn pactl(args: &[&str]) -> Option<std::process::Output> {
        Command::new("pactl")
            .args(args)
            .env("LC_ALL", "C")
            .output()
            .ok()
    }

    let sources = pactl(&["list", "short", "sources"])?;
    if !sources.status.success() {
        return None;
    }
    // Physical hardware mics only: drop monitors and every virtual/cable source.
    let named_sources: Vec<(String, String)> = pactl(&["list", "sources"])
        .filter(|o| o.status.success())
        .map(|o| {
            crate::router::cable::parse_pactl_named_devices(&String::from_utf8_lossy(&o.stdout))
        })
        .unwrap_or_default()
        .into_iter()
        .filter(|(n, _)| !is_pulse_virtual_source(n))
        .collect();

    let physical: Vec<(String, String)> = if !named_sources.is_empty() {
        named_sources
    } else {
        crate::router::cable::parse_pactl_short_names(&String::from_utf8_lossy(
            &sources.stdout,
        ))
        .into_iter()
        .filter(|n| !is_pulse_virtual_source(n))
        .map(|n| (n.clone(), n))
        .collect()
    };
    if physical.is_empty() {
        return None;
    }

    let default_source = pactl(&["get-default-source"])
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .filter(|s| !s.is_empty() && !is_pulse_virtual_source(s));

    let pref_clean = preferred_input
        .map(str::trim)
        .filter(|s| !s.is_empty() && !is_virtual_capture_name(s));

    // Priority 1: match user-selected physical mic (by friendly Description or node Name).
    // Priority 2: default source when it is a physical (non-monitor, non-virtual) mic.
    // Priority 3: first physical mic.
    let chosen_idx = pref_clean
        .and_then(|pref| {
            physical
                .iter()
                .position(|(n, d)| n.eq_ignore_ascii_case(pref) || d.eq_ignore_ascii_case(pref))
        })
        .or_else(|| {
            default_source
                .as_deref()
                .and_then(|def| physical.iter().position(|(n, _)| n.eq_ignore_ascii_case(def)))
        })
        .unwrap_or(0);

    let (source, friendly_label) = physical[chosen_idx].clone();
    let is_default = match default_source.as_deref() {
        Some(d) => d.eq_ignore_ascii_case(&source),
        None => false,
    };

    if let Some(pct) = set_pct {
        let clamped = pct.clamp(0, 100);
        let _ = pactl(&["set-source-volume", &source, &format!("{clamped}%")]);
    }

    let read_back = pactl(&["get-source-volume", &source])?;
    let current_pct = parse_pactl_volume_pct(&String::from_utf8_lossy(&read_back.stdout))
        .or_else(|| set_pct.map(|p| p.clamp(0, 100)));
    current_pct.map(|pct| (friendly_label, pct, is_default))
}

#[cfg(not(any(windows, target_os = "linux")))]
pub fn get_or_set_physical_mic_volume(
    _preferred_input: Option<&str>,
    _set_pct: Option<u32>,
    _allow_unmute: bool,
) -> Option<(String, u32, bool)> {
    None
}

pub fn extract_startup_exe_path(raw: &str) -> String {
    let trimmed = raw.trim_end_matches('\0').trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if let Some(rest) = trimmed.strip_prefix('"') {
        if let Some(end_quote) = rest.find('"') {
            return rest[..end_quote].trim().to_string();
        }
        return rest.trim().to_string();
    }
    trimmed
        .split_whitespace()
        .next()
        .unwrap_or("")
        .trim()
        .to_string()
}

pub fn format_startup_command(exe_path: &str) -> String {
    format!("\"{}\" --autostart", exe_path.trim().trim_matches('"'))
}

#[cfg(windows)]
fn clear_startup_approved_block() {
    use windows::core::PCWSTR;
    use windows::Win32::System::Registry::{
        RegCloseKey, RegDeleteValueW, RegOpenKeyExW, HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE,
    };

    let subkey: Vec<u16> =
        "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved\\Run"
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
    let val_name: Vec<u16> = "StreamerKit"
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    unsafe {
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            0,
            KEY_SET_VALUE,
            &mut hkey,
        )
        .is_ok()
        {
            let _ = RegDeleteValueW(hkey, PCWSTR(val_name.as_ptr()));
            let _ = RegCloseKey(hkey);
        }
    }
}

#[cfg(windows)]
pub fn sync_windows_startup_registry(
    enable: bool,
    preserve_existing_valid_path: bool,
) -> Result<(), String> {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::ERROR_FILE_NOT_FOUND;
    use windows::Win32::System::Registry::{
        RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, HKEY,
        HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_SZ,
    };

    fn to_wide_null(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    unsafe {
        let subkey = to_wide_null("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
        let val_name = to_wide_null("StreamerKit");
        let mut hkey = HKEY::default();
        let open_res = RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            0,
            KEY_QUERY_VALUE | KEY_SET_VALUE,
            &mut hkey,
        );
        if open_res.is_err() {
            return Err(format!(
                "Could not open Windows Startup registry key (code {}).",
                open_res.0
            ));
        }

        let op_result: Result<(), String> = if enable {
            let mut skip_write = false;
            let mut target_exe_override: Option<String> = None;
            if preserve_existing_valid_path {
                let mut buf = vec![0u8; 1024];
                let mut len = buf.len() as u32;
                if RegQueryValueExW(
                    hkey,
                    PCWSTR(val_name.as_ptr()),
                    None,
                    None,
                    Some(buf.as_mut_ptr()),
                    Some(&mut len),
                )
                .is_ok()
                    && len >= 2
                {
                    let u16_len = (len as usize) / 2;
                    let wide: Vec<u16> = buf[..u16_len * 2]
                        .chunks_exact(2)
                        .map(|c| u16::from_le_bytes([c[0], c[1]]))
                        .collect();
                    let raw_existing = String::from_utf16_lossy(&wide)
                        .trim_end_matches('\0')
                        .trim()
                        .to_string();
                    let existing_exe = extract_startup_exe_path(&raw_existing);
                    if !existing_exe.is_empty() && std::path::Path::new(&existing_exe).exists() {
                        if raw_existing.to_ascii_lowercase().contains("--autostart") {
                            skip_write = true;
                        } else {
                            // Upgrade legacy Run entry in-place to include --autostart without clobbering Program Files path
                            target_exe_override = Some(existing_exe);
                        }
                    }
                }
            }
            if !skip_write {
                let exe_str_res = match target_exe_override {
                    Some(existing) => Ok(existing),
                    None => std::env::current_exe()
                        .map(|p| p.display().to_string())
                        .map_err(|e| format!("Could not locate StreamerKit executable path: {e}")),
                };
                match exe_str_res {
                    Ok(exe_str) => {
                        let cmd = format_startup_command(&exe_str);
                        let wide_val = to_wide_null(&cmd);
                        let byte_slice = std::slice::from_raw_parts(
                            wide_val.as_ptr() as *const u8,
                            wide_val.len() * 2,
                        );
                        let set_res = RegSetValueExW(
                            hkey,
                            PCWSTR(val_name.as_ptr()),
                            0,
                            REG_SZ,
                            Some(byte_slice),
                        );
                        if set_res.is_err() {
                            Err(format!(
                                "Windows blocked writing the Startup registry entry (code {}).",
                                set_res.0
                            ))
                        } else {
                            if !preserve_existing_valid_path {
                                clear_startup_approved_block();
                            }
                            Ok(())
                        }
                    }
                    Err(e) => Err(e),
                }
            } else {
                Ok(())
            }
        } else {
            let del_res = RegDeleteValueW(hkey, PCWSTR(val_name.as_ptr()));
            if del_res.is_err() && del_res != ERROR_FILE_NOT_FOUND {
                Err(format!(
                    "Windows blocked removing the Startup registry entry (code {}).",
                    del_res.0
                ))
            } else {
                Ok(())
            }
        };

        let _ = RegCloseKey(hkey);
        op_result
    }
}

pub fn render_linux_autostart_desktop(exe_path: &str) -> Result<String, String> {
    let trimmed = exe_path.trim();
    if trimmed.is_empty()
        || trimmed.contains('\0')
        || trimmed.contains('\r')
        || trimmed.contains('\n')
    {
        return Err("Invalid executable path for Linux autostart entry.".into());
    }
    let escaped = trimmed.replace('\\', "\\\\").replace('"', "\\\"");
    Ok(format!(
        "[Desktop Entry]\nType=Application\nVersion=1.0\nName=Streamer Kit\nComment=All-in-one streamer audio, chat, and overlay studio\nExec=\"{escaped}\" --autostart\nTerminal=false\nCategories=AudioVideo;Audio;\nX-GNOME-Autostart-enabled=true\n"
    ))
}

#[cfg(target_os = "linux")]
pub fn sync_windows_startup_registry(
    enable: bool,
    preserve_existing_valid_path: bool,
) -> Result<(), String> {
    let autostart_dir = if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME") {
        let t = xdg.trim();
        if !t.is_empty() {
            PathBuf::from(t).join("autostart")
        } else {
            PathBuf::from(std::env::var("HOME").map_err(|_| "HOME is not set".to_string())?)
                .join(".config")
                .join("autostart")
        }
    } else {
        PathBuf::from(std::env::var("HOME").map_err(|_| "HOME is not set".to_string())?)
            .join(".config")
            .join("autostart")
    };
    let desktop_path = autostart_dir.join("streamer-kit.desktop");

    if !enable {
        return match std::fs::remove_file(&desktop_path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(format!("Failed to remove Linux autostart entry: {e}")),
        };
    }

    if preserve_existing_valid_path {
        if let Ok(existing) = std::fs::read_to_string(&desktop_path) {
            if let Some(exec_line) = existing.lines().find_map(|l| l.strip_prefix("Exec=")) {
                let existing_exe = extract_startup_exe_path(exec_line);
                if !existing_exe.is_empty()
                    && Path::new(&existing_exe).exists()
                    && exec_line.to_ascii_lowercase().contains("--autostart")
                {
                    return Ok(());
                }
            }
        }
    }

    let exe_str = std::env::current_exe()
        .map_err(|e| format!("Failed to resolve current executable: {e}"))?
        .to_string_lossy()
        .to_string();
    let content = render_linux_autostart_desktop(&exe_str)?;
    std::fs::create_dir_all(&autostart_dir)
        .map_err(|e| format!("Failed to create autostart directory: {e}"))?;

    let seq = ATOMIC_WRITE_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp_path = autostart_dir.join(format!(
        "streamer-kit.desktop.tmp.{}.{}",
        std::process::id(),
        seq
    ));
    std::fs::write(&tmp_path, content)
        .map_err(|e| format!("Failed to write temporary autostart entry: {e}"))?;
    std::fs::rename(&tmp_path, &desktop_path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp_path);
        format!("Failed to activate Linux autostart entry: {e}")
    })
}

#[cfg(not(any(windows, target_os = "linux")))]
pub fn sync_windows_startup_registry(
    _enable: bool,
    _preserve_existing_valid_path: bool,
) -> Result<(), String> {
    Ok(())
}

/// Strictly validates and parses a Discord global keybind string (e.g. `"Ctrl+Shift+Alt+F9"`)
/// into `(modifier_vks, main_key_vk)` using an explicit allowlist.
/// Requires at least one modifier key (`Ctrl`, `Shift`, `Alt`) and exactly one primary key (`F1`–`F24`, `A`–`Z`, `0`–`9`).
pub fn parse_discord_hotkey_vks(combo: &str) -> Option<(Vec<u16>, u16)> {
    let mut modifiers: Vec<u16> = Vec::new();
    let mut main_key: Option<u16> = None;

    for raw_part in combo.split('+') {
        let part = raw_part.trim().to_ascii_uppercase();
        if part.is_empty() {
            return None;
        }
        match part.as_str() {
            "CTRL" | "CONTROL" => {
                if !modifiers.contains(&0x11) {
                    modifiers.push(0x11);
                }
            }
            "SHIFT" => {
                if !modifiers.contains(&0x10) {
                    modifiers.push(0x10);
                }
            }
            "ALT" => {
                if !modifiers.contains(&0x12) {
                    modifiers.push(0x12);
                }
            }
            _ => {
                if main_key.is_some() {
                    return None;
                }
                let vk = if let Some(num_str) = part.strip_prefix('F') {
                    let f_num: u16 = num_str.parse().ok()?;
                    if (1..=24).contains(&f_num) {
                        0x70 + (f_num - 1)
                    } else {
                        return None;
                    }
                } else if part.len() == 1 {
                    let b = part.as_bytes()[0];
                    if b.is_ascii_uppercase() || b.is_ascii_digit() {
                        b as u16
                    } else {
                        return None;
                    }
                } else {
                    return None;
                };
                main_key = Some(vk);
            }
        }
    }

    if modifiers.is_empty() {
        return None;
    }
    Some((modifiers, main_key?))
}

/// Detects whether Discord (`Discord.exe` / PTB / Canary) and/or a streaming studio
/// (`obs64.exe`, `obs32.exe`, `MeldStudio.exe`, `meld.exe`) is currently running on Windows.
#[cfg(windows)]
pub fn detect_streaming_processes() -> (bool, bool) {
    use windows::core::PWSTR;
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::ProcessStatus::EnumProcesses;
    use windows::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_FORMAT,
        PROCESS_QUERY_LIMITED_INFORMATION,
    };

    let mut pids = vec![0u32; 2048];
    let mut bytes_returned = 0u32;
    let ok = unsafe {
        EnumProcesses(
            pids.as_mut_ptr(),
            (pids.len() * std::mem::size_of::<u32>()) as u32,
            &mut bytes_returned,
        )
        .is_ok()
    };
    if !ok {
        return (false, false);
    }

    let count = (bytes_returned as usize / std::mem::size_of::<u32>()).min(pids.len());
    let mut discord_running = false;
    let mut broadcast_running = false;
    let mut name_buf = [0u16; 512];

    for &pid in &pids[..count] {
        if pid == 0 {
            continue;
        }
        unsafe {
            let Ok(handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
                continue;
            };
            let mut len = name_buf.len() as u32;
            let got = QueryFullProcessImageNameW(
                handle,
                PROCESS_NAME_FORMAT(0),
                PWSTR(name_buf.as_mut_ptr()),
                &mut len,
            )
            .is_ok();
            let _ = CloseHandle(handle);

            if !got || len == 0 {
                continue;
            }
            let full = String::from_utf16_lossy(&name_buf[..len as usize]);
            let exe = full
                .rsplit(['\\', '/'])
                .next()
                .unwrap_or("")
                .to_ascii_lowercase();
            if matches!(
                exe.as_str(),
                "discord.exe" | "discordptb.exe" | "discordcanary.exe"
            ) {
                discord_running = true;
            } else if matches!(
                exe.as_str(),
                "obs64.exe" | "obs32.exe" | "meldstudio.exe" | "meld.exe"
            ) {
                broadcast_running = true;
            }
            if discord_running && broadcast_running {
                break;
            }
        }
    }

    (discord_running, broadcast_running)
}

pub fn classify_linux_process_name(comm: &str, cmdline: &str) -> (bool, bool) {
    let check_name = |raw: &str| -> (bool, bool) {
        let base = raw
            .trim()
            .rsplit('/')
            .next()
            .unwrap_or("")
            .trim_end_matches(".bin")
            .to_ascii_lowercase();
        let is_discord = matches!(
            base.as_str(),
            "discord"
                | "discordptb"
                | "discordcanary"
                | "vesktop"
                | "armcord"
                | "webcord"
        );
        let is_broadcast = matches!(
            base.as_str(),
            "obs" | "obs-studio" | "meld" | "meldstudio"
        );
        (is_discord, is_broadcast)
    };

    let (d1, b1) = check_name(comm);
    let first_arg = cmdline.split('\0').next().unwrap_or("");
    let (d2, b2) = check_name(first_arg);
    (d1 || d2, b1 || b2)
}

#[cfg(target_os = "linux")]
pub fn detect_streaming_processes() -> (bool, bool) {
    let mut discord_running = false;
    let mut broadcast_running = false;

    let Ok(entries) = std::fs::read_dir("/proc") else {
        return (false, false);
    };
    for entry in entries.flatten() {
        let file_name = entry.file_name();
        let Some(name_str) = file_name.to_str() else {
            continue;
        };
        if !name_str.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        let pid_path = entry.path();
        let comm = std::fs::read_to_string(pid_path.join("comm")).unwrap_or_default();
        let cmdline = std::fs::read_to_string(pid_path.join("cmdline")).unwrap_or_default();
        let (d, b) = classify_linux_process_name(&comm, &cmdline);
        discord_running |= d;
        broadcast_running |= b;
        if discord_running && broadcast_running {
            break;
        }
    }

    (discord_running, broadcast_running)
}

#[cfg(not(any(windows, target_os = "linux")))]
pub fn detect_streaming_processes() -> (bool, bool) {
    (false, false)
}

/// Sends the configured global keybind combo via Win32 `SendInput` so Discord's native
/// "Toggle Streamer Mode" global keybind toggles cleanly without foreground focus stealing.
#[cfg(windows)]
pub fn send_discord_streamer_keybind(combo: &str) -> Result<(), String> {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        MapVirtualKeyW, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYBD_EVENT_FLAGS,
        KEYEVENTF_KEYUP, MAPVK_VK_TO_VSC, VIRTUAL_KEY,
    };

    let (modifiers, main_vk) = parse_discord_hotkey_vks(combo)
        .ok_or_else(|| format!("Invalid Discord keybind '{combo}'. Use e.g. Ctrl+Shift+Alt+F9."))?;

    let make_input = |vk: u16, key_up: bool| -> INPUT {
        let scan = unsafe { MapVirtualKeyW(vk as u32, MAPVK_VK_TO_VSC) } as u16;
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VIRTUAL_KEY(vk),
                    wScan: scan,
                    dwFlags: if key_up {
                        KEYEVENTF_KEYUP
                    } else {
                        KEYBD_EVENT_FLAGS(0)
                    },
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        }
    };

    let send_one = |inp: INPUT| -> Result<(), String> {
        let sent = unsafe { SendInput(&[inp], std::mem::size_of::<INPUT>() as i32) };
        if sent == 0 {
            return Err("Windows blocked SendInput (check if Discord is running as Administrator).".into());
        }
        Ok(())
    };

    // Press modifiers down (tracking pressed keys so none can ever stick down on error),
    // hold primary key briefly so Discord's global listener catches it, then release in reverse order.
    let mut pressed_mods: Vec<u16> = Vec::with_capacity(modifiers.len());
    for &vk in &modifiers {
        if let Err(err) = send_one(make_input(vk, false)) {
            for &held_vk in pressed_mods.iter().rev() {
                let _ = send_one(make_input(held_vk, true));
            }
            return Err(err);
        }
        pressed_mods.push(vk);
    }
    std::thread::sleep(std::time::Duration::from_millis(18));
    let main_down_res = send_one(make_input(main_vk, false));
    std::thread::sleep(std::time::Duration::from_millis(32));
    if main_down_res.is_ok() {
        let _ = send_one(make_input(main_vk, true));
    }
    std::thread::sleep(std::time::Duration::from_millis(15));
    for &vk in pressed_mods.iter().rev() {
        let _ = send_one(make_input(vk, true));
    }

    main_down_res
}

/// Converts a Streamer Kit hotkey string (e.g. `Ctrl+Shift+Alt+F9`) into an `xdotool key` chord
/// (e.g. `ctrl+shift+alt+F9`). Pure function — validated via `parse_discord_hotkey_vks`.
pub fn format_xdotool_keybind(combo: &str) -> Option<String> {
    parse_discord_hotkey_vks(combo)?;
    let mut parts: Vec<String> = Vec::new();
    for raw in combo.split('+') {
        let up = raw.trim().to_ascii_uppercase();
        if up.is_empty() {
            return None;
        }
        let mapped = match up.as_str() {
            "CTRL" | "CONTROL" => "ctrl".to_string(),
            "SHIFT" => "shift".to_string(),
            "ALT" => "alt".to_string(),
            k if k.len() == 1 && k.as_bytes()[0].is_ascii_alphanumeric() => {
                k.to_ascii_lowercase()
            }
            k if k.starts_with('F') && k[1..].parse::<u8>().ok().is_some_and(|n| (1..=24).contains(&n)) => {
                k.to_string()
            }
            "PAUSE" => "Pause".to_string(),
            "SCROLL" | "SCROLLLOCK" => "Scroll_Lock".to_string(),
            "INSERT" => "Insert".to_string(),
            "HOME" => "Home".to_string(),
            "END" => "End".to_string(),
            "PGUP" | "PAGEUP" => "Prior".to_string(),
            "PGDN" | "PAGEDOWN" => "Next".to_string(),
            _ => return None,
        };
        parts.push(mapped);
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join("+"))
    }
}

#[cfg(target_os = "linux")]
pub fn send_discord_streamer_keybind(combo: &str) -> Result<(), String> {
    let chord = format_xdotool_keybind(combo)
        .ok_or_else(|| format!("Invalid Discord keybind '{combo}'. Use e.g. Ctrl+Shift+Alt+F9."))?;
    let status = std::process::Command::new("xdotool")
        .args(["key", "--clearmodifiers", &chord])
        .status();
    match status {
        Ok(s) if s.success() => Ok(()),
        Ok(s) => Err(format!(
            "xdotool exited with status {s} while sending '{chord}'. Ensure X11/XWayland is active."
        )),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Err(
            "Install 'xdotool' (sudo apt install xdotool) to sync Discord Streamer Mode keybinds on Linux."
                .into(),
        ),
        Err(e) => Err(format!("Failed to run xdotool: {e}")),
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
pub fn send_discord_streamer_keybind(combo: &str) -> Result<(), String> {
    parse_discord_hotkey_vks(combo)
        .map(|_| ())
        .ok_or_else(|| format!("Invalid Discord keybind '{combo}'."))
}

/// Clamp the Linux output boost percentage into the guaranteed-safe 100-130%
/// band. When boost is disabled we report exactly 100 so UI + backend always
/// agree on "no boost" without a second flag check.
pub fn clamp_linux_output_boost_pct(enabled: bool, pct: u32) -> u32 {
    if !enabled {
        return 100;
    }
    pct.clamp(100, 130)
}

/// Parse ALSA sound-card indices from /proc/asound/cards into valid u32
/// indices. Non-numeric, duplicate, or out-of-range (> 63) tokens are skipped
/// so a weird card name never panics or injects junk into amixer commands.
pub fn parse_alsa_playback_card_indices(proc_cards: &str) -> Vec<u32> {
    let mut out: Vec<u32> = Vec::new();
    for token in proc_cards.split_whitespace() {
        let Ok(value) = token.parse::<u32>() else {
            continue;
        };
        if value > 63 {
            continue;
        }
        if !out.contains(&value) {
            out.push(value);
        }
    }
    out
}

/// Linux-only FPS-safe Clean Output Boost: apply clean float volume to the
/// default sink via `pactl` (PipeWire/PulseAudio) so even 130% stays
/// distortion-free with 0 ms latency and untouched L/R directional imaging.
/// Never shells out, never unwraps, Windows untouched.
#[cfg(target_os = "linux")]
pub fn apply_linux_output_boost(enabled: bool, pct: u32) -> Result<u32, String> {
    let target = clamp_linux_output_boost_pct(enabled, pct);
    let volume = format!("{}%", target);
    let out = std::process::Command::new("pactl")
        .env("LC_ALL", "C")
        .args(["set-sink-volume", "@DEFAULT_SINK@", &volume])
        .output()
        .map_err(|e| format!("pactl unavailable - boost skipped ({e})"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(format!("pactl rejected {volume}: {err}"));
    }
    Ok(target)
}

/// Linux hardware amp unlock (0 dB): best-effort `amixer -c <idx> sset <ctrl>
/// 100% unmute` across detected playback cards 0..=7 for the common
/// Master/Headphone/Front/PCM controls. Controls missing on a card are
/// ignored silently; only a missing `amixer` binary is a real error.
/// Zero `sh -c`, zero `unwrap()`.
#[cfg(target_os = "linux")]
pub fn unlock_linux_hardware_alsa_amp() -> Result<String, String> {
    // Probe first so a missing alsa-utils produces a clear error, not silence.
    std::process::Command::new("amixer")
        .arg("--version")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .map_err(|e| format!("amixer not available - install alsa-utils ({e})"))?;
    let cards_raw = std::fs::read_to_string("/proc/asound/cards").unwrap_or_default();
    let indices = parse_alsa_playback_card_indices(&cards_raw);
    const CONTROLS: [&str; 4] = ["Master", "Headphone", "Front", "PCM"];
    let mut unlocked = 0usize;
    for card in indices.iter().copied().filter(|c| *c <= 7) {
        let card_s = card.to_string();
        for ctrl in CONTROLS {
            let out = std::process::Command::new("amixer")
                .args(["-c", &card_s, "sset", ctrl, "100%", "unmute"])
                .output();
            // Ignore controls that don't exist on this card (non-zero exit).
            if let Ok(o) = out {
                if o.status.success() {
                    unlocked += 1;
                }
            }
        }
    }
    Ok(format!(
        "Hardware ALSA amp unlocked to 100% (0 dB) on {} control(s).",
        unlocked
    ))
}

/// Non-Linux builds: no-op so the Windows code path is completely untouched.
#[cfg(not(target_os = "linux"))]
pub fn apply_linux_output_boost(_enabled: bool, _pct: u32) -> Result<u32, String> {
    Ok(100)
}

/// Non-Linux builds: no-op hardware amp unlock.
#[cfg(not(target_os = "linux"))]
pub fn unlock_linux_hardware_alsa_amp() -> Result<String, String> {
    Ok("Only needed on Linux.".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discord_hotkey_parser_enforces_safe_combos() {
        let (mods, key) = parse_discord_hotkey_vks("Ctrl+Shift+Alt+F9").expect("valid default");
        assert_eq!(mods, vec![0x11, 0x10, 0x12]);
        assert_eq!(key, 0x78); // VK_F9

        let (mods2, key2) = parse_discord_hotkey_vks("ctrl + alt + s").expect("case-insensitive");
        assert_eq!(mods2, vec![0x11, 0x12]);
        assert_eq!(key2, b'S' as u16);

        assert!(parse_discord_hotkey_vks("F9").is_none(), "must require a modifier");
        assert!(parse_discord_hotkey_vks("Ctrl+Shift").is_none(), "must require a primary key");
        assert!(parse_discord_hotkey_vks("Ctrl+F25").is_none(), "out of range F-key");
        assert!(parse_discord_hotkey_vks("Ctrl+A+B").is_none(), "reject multiple primary keys");
    }

    #[test]
    fn backup_folder_validator_rejects_unc_and_traversal() {
        assert!(validate_backup_folder_path("").is_err());
        assert!(validate_backup_folder_path("relative/folder").is_err());
        assert!(validate_backup_folder_path("\\\\attacker\\share\\kit").is_err());
        assert!(validate_backup_folder_path("//attacker/share/kit").is_err());
        assert!(validate_backup_folder_path("/tmp/streamerkit/../etc").is_err());
        assert!(validate_backup_folder_path("/tmp/streamerkit\0bad").is_err());
        #[cfg(windows)]
        {
            assert!(validate_backup_folder_path(r"\/attacker\share").is_err());
            assert!(validate_backup_folder_path(r"C:\Users\Streamer\..\Windows").is_err());
            assert!(validate_backup_folder_path(r"C:\Users\Streamer\StreamerKit").is_ok());
            assert!(validate_backup_folder_path(r"G:\My Drive\StreamerKit").is_ok());
        }
        #[cfg(not(windows))]
        {
            assert!(validate_backup_folder_path("/tmp/streamerkit").is_ok());
        }
    }

    #[test]
    fn parse_backup_json_rejects_invalid_and_unsupported_versions() {
        assert!(parse_backup_json("not json").is_err());
        assert!(parse_backup_json(r#"{"schema_version":99}"#).is_err());
    }

    #[test]
    fn startup_command_parser_handles_quoted_and_autostart_args() {
        assert_eq!(
            extract_startup_exe_path(r#""C:\Program Files\Streamer Kit\StreamerKit.exe" --autostart"#),
            r"C:\Program Files\Streamer Kit\StreamerKit.exe"
        );
        assert_eq!(
            extract_startup_exe_path(r#""C:\Program Files\Streamer Kit\StreamerKit.exe""#),
            r"C:\Program Files\Streamer Kit\StreamerKit.exe"
        );
        assert_eq!(
            extract_startup_exe_path(r"C:\StreamerKit\StreamerKit.exe --autostart"),
            r"C:\StreamerKit\StreamerKit.exe"
        );
        assert_eq!(extract_startup_exe_path("   "), "");
        assert_eq!(
            format_startup_command(r"C:\Program Files\Streamer Kit\StreamerKit.exe"),
            r#""C:\Program Files\Streamer Kit\StreamerKit.exe" --autostart"#
        );
    }

    #[test]
    fn parse_pactl_volume_pct_parses_clamps_and_rejects_garbage() {
        // Stereo `pactl get-source-volume`: first percentage wins.
        assert_eq!(
            parse_pactl_volume_pct(
                "Volume: front-left: 52428 /  80% / -5.81 dB,   front-right: 52428 /  80% / -5.81 dB"
            ),
            Some(80)
        );
        // Mono output.
        assert_eq!(
            parse_pactl_volume_pct("Volume: front-left: 39321 /  60% / -11.06 dB"),
            Some(60)
        );
        // Clamped to 0..=150 (PulseAudio allows >100% boosts).
        assert_eq!(
            parse_pactl_volume_pct("Volume: front-left: 98304 / 150% /  3.52 dB"),
            Some(150)
        );
        assert_eq!(
            parse_pactl_volume_pct("Volume: front-left: 131072 / 200% /  6.02 dB"),
            Some(150)
        );
        assert_eq!(
            parse_pactl_volume_pct("Volume: front-left: 0 /   0% / -inf dB"),
            Some(0)
        );
        // Garbage / no percentage token -> None (never panics, never unwraps).
        assert_eq!(parse_pactl_volume_pct(""), None);
        assert_eq!(parse_pactl_volume_pct("Mute: yes"), None);
        assert_eq!(parse_pactl_volume_pct("52428 / -5.81 dB"), None);
        assert_eq!(parse_pactl_volume_pct("not-json; rm -rf /\n`id`"), None);
    }

    #[test]
    fn linux_config_dir_prefers_xdg_then_home() {
        assert_eq!(
            resolve_linux_config_dir(Some("/custom/xdg"), Some("/home/u")),
            Some(PathBuf::from("/custom/xdg/streamer-kit"))
        );
        assert_eq!(
            resolve_linux_config_dir(Some("   "), Some("/home/u")),
            Some(PathBuf::from("/home/u/.config/streamer-kit"))
        );
        assert_eq!(
            resolve_linux_config_dir(None, Some("/home/u")),
            Some(PathBuf::from("/home/u/.config/streamer-kit"))
        );
        assert_eq!(resolve_linux_config_dir(None, None), None);
    }

    #[test]
    fn linux_autostart_desktop_validates_and_renders() {
        let desktop =
            render_linux_autostart_desktop("/usr/bin/streamer-kit").expect("valid path");
        assert!(desktop.contains("Exec=\"/usr/bin/streamer-kit\" --autostart"));
        assert!(desktop.contains("X-GNOME-Autostart-enabled=true"));
        assert!(render_linux_autostart_desktop("").is_err());
        assert!(render_linux_autostart_desktop("/usr/bin/app\nExec=evil").is_err());
        assert!(render_linux_autostart_desktop("/usr/bin/app\0bad").is_err());
    }

    #[test]
    fn linux_process_classifier_avoids_false_positives() {
        assert_eq!(classify_linux_process_name("Discord", ""), (true, false));
        assert_eq!(
            classify_linux_process_name("electron", "/usr/bin/vesktop\0--flag"),
            (true, false)
        );
        assert_eq!(classify_linux_process_name("obs", "/usr/bin/obs"), (false, true));
        assert_eq!(
            classify_linux_process_name("obs-studio", ""),
            (false, true)
        );
        assert_eq!(classify_linux_process_name("jobs", "/usr/bin/jobs"), (false, false));
        assert_eq!(classify_linux_process_name("obsessive", ""), (false, false));
        assert_eq!(classify_linux_process_name("", ""), (false, false));
    }

    #[test]
    fn linux_xdotool_keybind_formats_valid_and_rejects_invalid() {
        assert_eq!(
            format_xdotool_keybind("Ctrl+Shift+Alt+F9").as_deref(),
            Some("ctrl+shift+alt+F9")
        );
        assert_eq!(
            format_xdotool_keybind("Alt+S").as_deref(),
            Some("alt+s")
        );
        assert_eq!(format_xdotool_keybind("Ctrl+Shift+F12").as_deref(),
                   Some("ctrl+shift+F12"));
        assert_eq!(format_xdotool_keybind(""), None);
        assert_eq!(format_xdotool_keybind("Ctrl+Shift"), None);
        assert_eq!(format_xdotool_keybind("Ctrl+;rm -rf /"), None);
    }

    #[test]
    fn linux_output_boost_clamps_safely_and_resets_when_disabled() {
        assert_eq!(clamp_linux_output_boost_pct(false, 130), 100);
        assert_eq!(clamp_linux_output_boost_pct(false, 999), 100);
        assert_eq!(clamp_linux_output_boost_pct(true, 0), 100);
        assert_eq!(clamp_linux_output_boost_pct(true, 50), 100);
        assert_eq!(clamp_linux_output_boost_pct(true, 100), 100);
        assert_eq!(clamp_linux_output_boost_pct(true, 115), 115);
        assert_eq!(clamp_linux_output_boost_pct(true, 130), 130);
        assert_eq!(clamp_linux_output_boost_pct(true, 999), 130);
        assert_eq!(default_115(), 115);
        // Defaults are safe: boost off, mid-band percentage.
        let defaults = AppGlobalSettings::default();
        assert!(!defaults.linux_output_boost_enabled);
        assert_eq!(
            clamp_linux_output_boost_pct(
                defaults.linux_output_boost_enabled,
                defaults.linux_output_boost_pct
            ),
            100
        );
    }

    #[test]
    fn parse_alsa_card_indices_extracts_valid_cards_safely() {
        assert_eq!(parse_alsa_playback_card_indices("     0 [HDA]"), vec![0]);
        assert_eq!(parse_alsa_playback_card_indices("  0 [PCH ]\n  1 [HDMI]"), vec![0, 1]);
        // Junk, duplicates and out-of-range indices are skipped, never panic.
        assert_eq!(parse_alsa_playback_card_indices("abc 2 2 -5 64 3"), vec![2, 3]);
        assert!(parse_alsa_playback_card_indices("").is_empty());
        assert!(parse_alsa_playback_card_indices("no cards here").is_empty());
        assert_eq!(
            parse_alsa_playback_card_indices("0 1 2 3 4 5 6 7 8 9 10"),
            (0..=10).collect::<Vec<u32>>()
        );
    }
}

