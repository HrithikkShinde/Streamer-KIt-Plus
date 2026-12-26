mod bot;
mod chat;
mod media;
mod mic;
mod router;
mod server;
mod settings;
mod sha256;
mod updater;

use bot::{
    load_obs_ws_password, parse_backup_json, save_obs_ws_password,
    twitch::{
        TwitchAuthStatus, TwitchCategoryOption, TwitchChannelInfo, TwitchCustomReward,
        TwitchDeviceAuthStart,
    },
    write_backup_to_folder,
    youtube::{YouTubeAuthStatus, YouTubeBroadcastInfo},
    BotActionRequest, BotActivityEvent, BotConfig, BotEngine, BotProcessResult, BotSnapshot,
    BotSoundEvent, BotTtsEvent, FullBackupBundle, ViewerBalance,
};
use chat::{ChatAggregator, ChatConfig, ChatMessage, ChatOverlayState, ChatStatus};
use chrono::Utc;
use media::{skip_next_track, MediaConfig, MediaMonitor, NowPlayingInfo};
use mic::{
    AudioDeviceInfo, MicDspSettings, MicEngine, MicMeterSnapshot, PersistedMicProfile,
    SonarMicPreset,
};
use router::{
    cable::{
        open_url_in_browser, open_windows_sound_panel, rename_virtual_cable_endpoints,
        repair_virtual_cable_sync, run_bundled_driver_provisioner,
    },
    obs::{auto_configure_obs, switch_obs_scene},
    AudioRouter, RouterMeterSnapshot, RouterState, StripConfig,
};
use server::{start_overlay_server, OverlayServerState};
use settings::{
    detect_streaming_processes, get_or_set_physical_mic_volume, send_discord_streamer_keybind,
    AppGlobalSettings, AppSettingsManager, HwMicStatus,
};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use updater::{
    check_github_releases, current_version_info, download_and_launch_installer, AppVersionInfo,
    UpdateCheckResult,
};
use tauri::{
    image::Image,
    menu::{Menu, MenuItem, PredefinedMenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    AppHandle, Emitter, Manager, State, WindowEvent,
};

static EVENTSUB_LOOP_ACTIVE: AtomicBool = AtomicBool::new(false);

pub struct AppState {
    pub mic: Arc<MicEngine>,
    pub router: Arc<AudioRouter>,
    pub chat: Arc<ChatAggregator>,
    pub media: Arc<MediaMonitor>,
    pub bot: Arc<BotEngine>,
    pub app_settings: Arc<AppSettingsManager>,
    pub streamer_mode_active: Arc<AtomicBool>,
    pub discord_toggled_by_us: Arc<AtomicBool>,
    pub discord_running_cached: Arc<AtomicBool>,
    pub broadcast_app_running_cached: Arc<AtomicBool>,
    pub server_port: u16,
}

fn restore_main_window(app: &AppHandle, always_hide_taskbar: bool) {
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.set_skip_taskbar(always_hide_taskbar);
        let _ = win.unminimize();
        let _ = win.show();
        #[cfg(windows)]
        if let Ok(raw) = win.hwnd() {
            use windows::Win32::Foundation::HWND;
            use windows::Win32::UI::WindowsAndMessaging::{
                SetForegroundWindow, ShowWindow, SW_RESTORE,
            };
            let hwnd = HWND(raw.0 as *mut core::ffi::c_void);
            unsafe {
                let _ = ShowWindow(hwnd, SW_RESTORE);
                let _ = SetForegroundWindow(hwnd);
            }
        }
        let _ = win.set_focus();
    }
}

/// The Bot & Rewards panel is hidden for now. The engine is kept intact but
/// dormant so nothing replies to chat, runs timers, accrues loyalty points, or
/// handles Twitch redemptions behind a UI the user cannot see or stop.
/// Flip this to `true` to bring the panel back.
const BOT_ENGINE_ACTIVE: bool = false;

#[cfg(windows)]
struct SingleInstanceGuard {
    mutex_handle: isize,
    wake_event_handle: isize,
    shutdown: Arc<AtomicBool>,
}

#[cfg(windows)]
impl SingleInstanceGuard {
    fn wake_event_raw(&self) -> isize {
        self.wake_event_handle
    }

    fn shutdown_flag(&self) -> Arc<AtomicBool> {
        self.shutdown.clone()
    }

    fn signal_shutdown(&self) {
        self.shutdown.store(true, Ordering::SeqCst);
        if self.wake_event_handle != 0 {
            use windows::Win32::Foundation::HANDLE;
            use windows::Win32::System::Threading::SetEvent;
            unsafe {
                let _ = SetEvent(HANDLE(self.wake_event_handle as *mut core::ffi::c_void));
            }
        }
    }
}

#[cfg(windows)]
impl Drop for SingleInstanceGuard {
    fn drop(&mut self) {
        use windows::Win32::Foundation::{CloseHandle, HANDLE};
        self.signal_shutdown();
        unsafe {
            if self.wake_event_handle != 0 {
                let _ = CloseHandle(HANDLE(self.wake_event_handle as *mut core::ffi::c_void));
                self.wake_event_handle = 0;
            }
            if self.mutex_handle != 0 {
                let _ = CloseHandle(HANDLE(self.mutex_handle as *mut core::ffi::c_void));
                self.mutex_handle = 0;
            }
        }
    }
}

/// Ensures only ONE Streamer Kit process & tray icon can ever exist.
/// If a second instance is launched (e.g. clicking pinned Taskbar icon or Desktop shortcut while
/// hidden in the System Tray), signals the existing instance to restore its window and returns `None`.
#[cfg(windows)]
fn acquire_single_instance_or_focus_existing() -> Option<SingleInstanceGuard> {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS};
    use windows::Win32::System::Threading::{
        CreateEventW, CreateMutexW, OpenEventW, SetEvent, EVENT_MODIFY_STATE,
    };
    use windows::Win32::UI::WindowsAndMessaging::{AllowSetForegroundWindow, ASFW_ANY};

    let mutex_name: Vec<u16> = "Local\\StreamerKit_SingleInstance_Mutex_v1\0"
        .encode_utf16()
        .collect();
    let event_name: Vec<u16> = "Local\\StreamerKit_ShowMainWindow_Event_v1\0"
        .encode_utf16()
        .collect();

    unsafe {
        let mutex_res = CreateMutexW(None, false, PCWSTR(mutex_name.as_ptr()));
        let last_err = GetLastError();
        let already_exists = match &mutex_res {
            Ok(_) => last_err == ERROR_ALREADY_EXISTS,
            Err(e) => e.code() == ERROR_ALREADY_EXISTS.to_hresult(),
        };

        if already_exists {
            if let Ok(h) = mutex_res {
                let _ = CloseHandle(h);
            }
            let _ = AllowSetForegroundWindow(ASFW_ANY);
            if let Ok(ev) = OpenEventW(EVENT_MODIFY_STATE, false, PCWSTR(event_name.as_ptr())) {
                let _ = SetEvent(ev);
                let _ = CloseHandle(ev);
            }
            return None;
        }

        let mutex_handle = mutex_res.map(|h| h.0 as isize).unwrap_or(0);
        let wake_event_handle = CreateEventW(None, false, false, PCWSTR(event_name.as_ptr()))
            .map(|h| h.0 as isize)
            .unwrap_or(0);

        Some(SingleInstanceGuard {
            mutex_handle,
            wake_event_handle,
            shutdown: Arc::new(AtomicBool::new(false)),
        })
    }
}

// --- Global App Settings & Hardware Mic Volume Commands ---

#[tauri::command]
fn get_app_settings(state: State<'_, AppState>) -> AppGlobalSettings {
    state.app_settings.get()
}

#[tauri::command]
fn update_app_settings(
    app: AppHandle,
    state: State<'_, AppState>,
    settings: AppGlobalSettings,
) -> Result<AppGlobalSettings, String> {
    let saved = state.app_settings.try_update(settings)?;
    state.mic.set_ultra_low_latency(saved.ultra_low_latency);

    if let Some(win) = app.get_webview_window("main") {
        if win.is_visible().unwrap_or(true) {
            let _ = win.set_skip_taskbar(saved.always_hide_from_taskbar);
        }
    }

    if saved.lock_hw_mic_volume {
        let pref_input = state.mic.get_profile().selected_input;
        let pref_ref = if pref_input.is_empty() {
            None
        } else {
            Some(pref_input.as_str())
        };
        let _ = get_or_set_physical_mic_volume(pref_ref, Some(saved.hw_mic_target_pct), false);
    }

    Ok(saved)
}

#[tauri::command]
fn get_app_version_info() -> AppVersionInfo {
    current_version_info()
}

#[tauri::command]
async fn check_for_updates() -> Result<UpdateCheckResult, String> {
    check_github_releases().await
}

#[tauri::command]
async fn install_release_version(
    app: AppHandle,
    state: State<'_, AppState>,
    asset_url: String,
    asset_name: String,
    tag_name: String,
    expected_sha256: Option<String>,
) -> Result<String, String> {
    let msg = download_and_launch_installer(
        &asset_url,
        &asset_name,
        &tag_name,
        expected_sha256.as_deref(),
    )
    .await?;
    // Cleanly stop bot/chat/mic/media and restore Windows per-app session volumes before Inno Setup replaces StreamerKit.exe
    state.bot.stop_all();
    state.media.stop_polling();
    state.chat.stop_all();
    state.mic.set_user_stopped();
    let router_exit = state.router.clone();
    let _ = tokio::task::spawn_blocking(move || {
        router_exit.restore_all_sessions_on_exit();
    })
    .await;
    let app_handle = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(650));
        app_handle.exit(0);
    });
    Ok(msg)
}

#[tauri::command]
async fn get_hw_mic_status(state: State<'_, AppState>) -> Result<HwMicStatus, String> {
    let cfg = state.app_settings.get();
    let pref_input = state.mic.get_profile().selected_input;
    tokio::task::spawn_blocking(move || {
        let pref_ref = if pref_input.is_empty() {
            None
        } else {
            Some(pref_input.as_str())
        };
        if let Some((name, pct, is_def)) = get_or_set_physical_mic_volume(pref_ref, None, false) {
            HwMicStatus {
                device_name: name,
                volume_pct: pct,
                is_windows_default: is_def,
                locked: cfg.lock_hw_mic_volume,
                target_pct: cfg.hw_mic_target_pct,
            }
        } else {
            HwMicStatus {
                device_name: "No physical microphone detected".into(),
                volume_pct: cfg.hw_mic_target_pct,
                is_windows_default: false,
                locked: cfg.lock_hw_mic_volume,
                target_pct: cfg.hw_mic_target_pct,
            }
        }
    })
    .await
    .map_err(|e| format!("Failed to read hardware mic status: {e}"))
}

#[tauri::command]
async fn set_hw_mic_volume(
    state: State<'_, AppState>,
    volume_pct: u32,
    lock_volume: Option<bool>,
) -> Result<HwMicStatus, String> {
    let clamped = volume_pct.clamp(10, 100);
    let mut cfg = state.app_settings.get();
    cfg.hw_mic_target_pct = clamped;
    if let Some(lock_v) = lock_volume {
        cfg.lock_hw_mic_volume = lock_v;
    }
    let saved = state.app_settings.update(cfg);
    let pref_input = state.mic.get_profile().selected_input;

    tokio::task::spawn_blocking(move || {
        let pref_ref = if pref_input.is_empty() {
            None
        } else {
            Some(pref_input.as_str())
        };
        if let Some((name, pct, is_def)) =
            get_or_set_physical_mic_volume(pref_ref, Some(clamped), true)
        {
            HwMicStatus {
                device_name: name,
                volume_pct: pct,
                is_windows_default: is_def,
                locked: saved.lock_hw_mic_volume,
                target_pct: saved.hw_mic_target_pct,
            }
        } else {
            HwMicStatus {
                device_name: "No physical microphone detected".into(),
                volume_pct: clamped,
                is_windows_default: false,
                locked: saved.lock_hw_mic_volume,
                target_pct: saved.hw_mic_target_pct,
            }
        }
    })
    .await
    .map_err(|e| format!("Failed to update hardware mic volume: {e}"))
}

#[tauri::command]
fn hide_main_to_tray(app: AppHandle) {
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.set_skip_taskbar(true);
        let _ = win.hide();
    }
}

// --- Mic Commands ---

#[tauri::command]
fn get_mic_presets(state: State<'_, AppState>) -> Vec<SonarMicPreset> {
    state.mic.all_presets()
}

#[tauri::command]
fn get_mic_profile(state: State<'_, AppState>) -> PersistedMicProfile {
    state.mic.get_profile()
}

#[tauri::command]
fn save_mic_profile_prefs(
    state: State<'_, AppState>,
    selected_input: String,
    selected_output: String,
    auto_start_mic: bool,
    favorites: Vec<String>,
) {
    state.router.release_if_conflicting_with_mic(&selected_output);
    state.mic.update_profile_prefs(
        selected_input.clone(),
        selected_output,
        auto_start_mic,
        favorites,
    );
    let cfg = state.app_settings.get();
    if cfg.lock_hw_mic_volume {
        let pref_ref = if selected_input.is_empty() {
            None
        } else {
            Some(selected_input.as_str())
        };
        let _ = get_or_set_physical_mic_volume(pref_ref, Some(cfg.hw_mic_target_pct), false);
    }
}

#[tauri::command]
fn save_custom_mic_preset(state: State<'_, AppState>, name: String) -> Vec<SonarMicPreset> {
    state.mic.save_custom_preset(name)
}

#[tauri::command]
fn get_mic_settings(state: State<'_, AppState>) -> MicDspSettings {
    state
        .mic
        .settings
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
}

#[tauri::command]
fn update_mic_settings(
    state: State<'_, AppState>,
    settings: MicDspSettings,
    persist: Option<bool>,
) -> MicDspSettings {
    state
        .mic
        .update_settings_with_persist(settings, persist.unwrap_or(true))
}

#[tauri::command]
fn apply_mic_preset(state: State<'_, AppState>, preset_id: String) -> Option<MicDspSettings> {
    state.mic.apply_preset(&preset_id)
}

#[tauri::command]
fn start_mic_test_record(state: State<'_, AppState>) -> Result<(), String> {
    state.mic.start_test_record()
}

#[tauri::command]
fn stop_mic_test_record(state: State<'_, AppState>) {
    state.mic.stop_test_record();
}

#[tauri::command]
fn toggle_mic_test_playback(state: State<'_, AppState>) -> Result<bool, String> {
    state.mic.toggle_test_playback()
}

#[tauri::command]
async fn list_audio_devices() -> Result<(Vec<AudioDeviceInfo>, Vec<AudioDeviceInfo>), String> {
    tokio::task::spawn_blocking(|| {
        (
            MicEngine::list_input_devices(),
            MicEngine::list_output_devices(),
        )
    })
    .await
    .map_err(|e| format!("Failed to enumerate audio devices: {e}"))
}

#[tauri::command]
fn start_mic_engine(
    state: State<'_, AppState>,
    input_device: Option<String>,
    output_device: Option<String>,
) -> Result<(), String> {
    if let Some(ref out_dev) = output_device {
        state.router.release_if_conflicting_with_mic(out_dev);
    }
    let cfg = state.app_settings.get();
    state.mic.set_ultra_low_latency(cfg.ultra_low_latency);
    if cfg.lock_hw_mic_volume {
        let _ = get_or_set_physical_mic_volume(
            input_device.as_deref(),
            Some(cfg.hw_mic_target_pct),
            false,
        );
    }
    state.mic.start(input_device, output_device)
}

#[tauri::command]
fn stop_mic_engine(state: State<'_, AppState>) {
    state.mic.set_user_stopped();
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct AudioRecoveryEvent {
    pub kind: String, // "recovering" | "recovered" | "failed"
    pub message: String,
    pub timestamp: String,
    pub recovery_count: u32,
}

#[tauri::command]
fn reset_mic_latency_stats(state: State<'_, AppState>) {
    state.mic.reset_health_counters();
}

#[tauri::command]
async fn resync_audio_engines(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<String, String> {
    let mic = state.mic.clone();
    let router = state.router.clone();
    let app_settings = state.app_settings.clone();

    let result_msg = tokio::task::spawn_blocking(move || -> Result<String, String> {
        mic.reset_health_counters();
        router.force_reconnect_outputs();

        let cfg = app_settings.get();
        if cfg.lock_hw_mic_volume {
            let sel_in = mic.get_profile().selected_input;
            let pref = if sel_in.is_empty() {
                None
            } else {
                Some(sel_in.as_str())
            };
            let _ = get_or_set_physical_mic_volume(pref, Some(cfg.hw_mic_target_pct), false);
        }

        if mic.wants_running() || mic.is_running() {
            let (_, req_out) = mic.requested_devices();
            if let Some(ref out_dev) = req_out {
                router.release_if_conflicting_with_mic(out_dev);
            }
            mic.attempt_auto_recovery("manual resync")
        } else {
            Ok("Audio Router outputs resynced cleanly.".into())
        }
    })
    .await
    .map_err(|e| format!("Resync task failed: {e}"))??;

    let _ = app.emit(
        "audio-recovery-event",
        AudioRecoveryEvent {
            kind: "recovered".into(),
            message: result_msg.clone(),
            timestamp: Utc::now().to_rfc3339(),
            recovery_count: state.mic.recovery_count(),
        },
    );
    let _ = app.emit("audio-devices-changed", ());
    Ok(result_msg)
}

#[derive(serde::Serialize)]
pub struct FlightCheckStatus {
    pub mic_running: bool,
    pub mic_muted: bool,
    pub hw_mic_locked: bool,
    pub hw_mic_pct: u32,
    pub stream_cable_active: bool,
    pub ghost_hud_capture_hidden: bool,
    pub connected_chats: u32,
    pub latency_total_ms: f32,
    pub latency_health: String,
    pub mic_recovering: bool,
    pub recovery_count: u32,
    pub streamer_mode_active: bool,
    pub discord_running: bool,
    pub broadcast_app_running: bool,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct StreamerModeStatus {
    pub active: bool,
    pub discord_running: bool,
    pub broadcast_app_running: bool,
    pub discord_sync_enabled: bool,
    pub discord_synced: bool,
    pub discord_hotkey: String,
    pub message: String,
}

async fn apply_streamer_mode_internal(
    app: AppHandle,
    mic: Arc<MicEngine>,
    router: Arc<AudioRouter>,
    chat: Arc<ChatAggregator>,
    app_settings: Arc<AppSettingsManager>,
    streamer_mode_active: Arc<AtomicBool>,
    discord_toggled_by_us: Arc<AtomicBool>,
    discord_running_cached: Arc<AtomicBool>,
    broadcast_app_running_cached: Arc<AtomicBool>,
    enabled: bool,
    reason: &str,
) -> StreamerModeStatus {
    let cfg = app_settings.get();
    streamer_mode_active.store(enabled, Ordering::SeqCst);

    // 1. When enabling Streamer Mode, guarantee Ghost HUD is hidden from OBS/Meld capture
    if enabled {
        let mut updated_cfg: Option<ChatConfig> = None;
        if let Ok(mut c) = chat.config.lock() {
            if !c.hide_from_capture {
                c.hide_from_capture = true;
                updated_cfg = Some(c.clone());
            }
        }
        if let Some(saved_chat_cfg) = updated_cfg {
            chat.save_config(saved_chat_cfg.clone());
            let _ = app.emit("chat-config-updated", &saved_chat_cfg);
        }
        let clickthrough = if let Ok(mut ov) = chat.overlay_state.lock() {
            ov.hide_from_capture = true;
            ov.clickthrough
        } else {
            true
        };
        let app_hud = app.clone();
        let _ = app.run_on_main_thread(move || {
            #[cfg(windows)]
            if let Some(win) = app_hud.get_webview_window("chat-overlay") {
                apply_ghost_hud_win32_flags(&win, true, clickthrough);
            }
            #[cfg(not(windows))]
            let _ = (&app_hud, clickthrough);
        });
        let _ = sync_and_emit_overlay_state(&app, &chat);
    }

    // 2. Detect Discord / OBS / Meld, optionally ensure AI Mic is live, and sync Discord keybind off the UI thread
    let reason_owned = reason.to_string();
    let cfg_bg = cfg.clone();
    let mic_bg = mic.clone();
    let router_bg = router.clone();
    let toggled_bg = discord_toggled_by_us.clone();
    let disc_cache_bg = discord_running_cached.clone();
    let bcast_cache_bg = broadcast_app_running_cached.clone();

    let (discord_running, broadcast_running, discord_synced, message) =
        tokio::task::spawn_blocking(move || {
            let (disc_run, bcast_run) = detect_streaming_processes();
            disc_cache_bg.store(disc_run, Ordering::Relaxed);
            bcast_cache_bg.store(bcast_run, Ordering::Relaxed);

            let mut notes: Vec<String> = Vec::new();

            if enabled && cfg_bg.streamer_mode_ensure_mic && !mic_bg.is_running() {
                let prof = mic_bg.get_profile();
                let in_dev = if prof.selected_input.is_empty() {
                    None
                } else {
                    Some(prof.selected_input)
                };
                let out_dev = if prof.selected_output.is_empty() {
                    None
                } else {
                    Some(prof.selected_output)
                };
                if let Some(ref od) = out_dev {
                    router_bg.release_if_conflicting_with_mic(od);
                }
                if mic_bg.start(in_dev, out_dev).is_ok() {
                    notes.push("AI Mic started".into());
                }
            }

            if cfg_bg.streamer_mode_discord_sync {
                if enabled {
                    if disc_run {
                        if !toggled_bg.load(Ordering::SeqCst) {
                            match send_discord_streamer_keybind(&cfg_bg.streamer_mode_discord_hotkey) {
                                Ok(()) => {
                                    toggled_bg.store(true, Ordering::SeqCst);
                                    notes.push(format!(
                                        "Discord Streamer Mode triggered ({})",
                                        cfg_bg.streamer_mode_discord_hotkey
                                    ));
                                }
                                Err(e) => notes.push(format!("Discord keybind failed: {e}")),
                            }
                        } else {
                            notes.push("Discord already synced".into());
                        }
                    } else {
                        toggled_bg.store(false, Ordering::SeqCst);
                        notes.push("Discord not running yet (will auto-sync if opened)".into());
                    }
                } else {
                    let was_toggled = toggled_bg.swap(false, Ordering::SeqCst);
                    if disc_run && was_toggled {
                        match send_discord_streamer_keybind(&cfg_bg.streamer_mode_discord_hotkey) {
                            Ok(()) => notes.push(format!(
                                "Discord Streamer Mode turned off ({})",
                                cfg_bg.streamer_mode_discord_hotkey
                            )),
                            Err(e) => notes.push(format!("Discord keybind failed: {e}")),
                        }
                    }
                }
            }

            let prefix = if enabled {
                format!("Streamer Mode ON ({reason_owned})")
            } else {
                format!("Streamer Mode OFF ({reason_owned})")
            };
            let msg = if notes.is_empty() {
                prefix
            } else {
                format!("{prefix} — {}", notes.join(" • "))
            };
            (disc_run, bcast_run, toggled_bg.load(Ordering::SeqCst), msg)
        })
        .await
        .unwrap_or_else(|_| {
            (
                discord_running_cached.load(Ordering::Relaxed),
                broadcast_app_running_cached.load(Ordering::Relaxed),
                discord_toggled_by_us.load(Ordering::SeqCst),
                if enabled {
                    "Streamer Mode ON".into()
                } else {
                    "Streamer Mode OFF".into()
                },
            )
        });

    let status = StreamerModeStatus {
        active: enabled,
        discord_running,
        broadcast_app_running: broadcast_running,
        discord_sync_enabled: cfg.streamer_mode_discord_sync,
        discord_synced,
        discord_hotkey: cfg.streamer_mode_discord_hotkey,
        message,
    };
    let _ = app.emit("streamer-mode-changed", &status);
    status
}

#[tauri::command]
async fn get_streamer_mode_status(state: State<'_, AppState>) -> Result<StreamerModeStatus, String> {
    let cfg = state.app_settings.get();
    let active = state.streamer_mode_active.load(Ordering::SeqCst);
    let synced = state.discord_toggled_by_us.load(Ordering::SeqCst);
    let disc_cache = state.discord_running_cached.clone();
    let bcast_cache = state.broadcast_app_running_cached.clone();
    let (discord_running, broadcast_app_running) =
        tokio::task::spawn_blocking(move || {
            let res = detect_streaming_processes();
            disc_cache.store(res.0, Ordering::Relaxed);
            bcast_cache.store(res.1, Ordering::Relaxed);
            res
        })
        .await
        .map_err(|e| e.to_string())?;

    Ok(StreamerModeStatus {
        active,
        discord_running,
        broadcast_app_running,
        discord_sync_enabled: cfg.streamer_mode_discord_sync,
        discord_synced: synced,
        discord_hotkey: cfg.streamer_mode_discord_hotkey,
        message: if active {
            "Streamer Mode active".into()
        } else {
            "Streamer Mode inactive".into()
        },
    })
}

#[tauri::command]
async fn set_streamer_mode(
    app: AppHandle,
    state: State<'_, AppState>,
    enabled: bool,
) -> Result<StreamerModeStatus, String> {
    Ok(apply_streamer_mode_internal(
        app,
        state.mic.clone(),
        state.router.clone(),
        state.chat.clone(),
        state.app_settings.clone(),
        state.streamer_mode_active.clone(),
        state.discord_toggled_by_us.clone(),
        state.discord_running_cached.clone(),
        state.broadcast_app_running_cached.clone(),
        enabled,
        "manual",
    )
    .await)
}

#[tauri::command]
async fn toggle_streamer_mode(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<StreamerModeStatus, String> {
    let next = !state.streamer_mode_active.load(Ordering::SeqCst);
    Ok(apply_streamer_mode_internal(
        app,
        state.mic.clone(),
        state.router.clone(),
        state.chat.clone(),
        state.app_settings.clone(),
        state.streamer_mode_active.clone(),
        state.discord_toggled_by_us.clone(),
        state.discord_running_cached.clone(),
        state.broadcast_app_running_cached.clone(),
        next,
        "manual",
    )
    .await)
}

#[tauri::command]
async fn send_discord_keybind_after_delay(
    state: State<'_, AppState>,
    delay_secs: u64,
) -> Result<String, String> {
    let combo = state.app_settings.get().streamer_mode_discord_hotkey;
    let wait = delay_secs.clamp(0, 5);
    if wait > 0 {
        tokio::time::sleep(std::time::Duration::from_secs(wait)).await;
    }
    let combo_bg = combo.clone();
    tokio::task::spawn_blocking(move || send_discord_streamer_keybind(&combo_bg))
        .await
        .map_err(|e| e.to_string())??;
    Ok(format!("Sent {combo} successfully."))
}

#[tauri::command]
fn toggle_mic_mute(app: AppHandle, state: State<'_, AppState>) -> bool {
    let next = !state.mic.is_muted();
    state.mic.set_muted(next);
    let _ = app.emit("mic-mute-changed", next);
    next
}

#[tauri::command]
fn set_mic_muted(app: AppHandle, state: State<'_, AppState>, muted: bool) -> bool {
    state.mic.set_muted(muted);
    let _ = app.emit("mic-mute-changed", muted);
    muted
}

#[tauri::command]
fn get_flight_check(state: State<'_, AppState>) -> FlightCheckStatus {
    let app_cfg = state.app_settings.get();
    let mic_m = state.mic.get_meters();
    let router_m = state.router.get_meters();
    let chat_cfg = state.chat.config.lock().map(|g| g.clone()).unwrap_or_default();
    let chat_st = state.chat.status.lock().map(|g| g.clone()).unwrap_or_default();
    let connected_chats = u32::from(chat_st.twitch_connected)
        + u32::from(chat_st.yt_h_connected)
        + u32::from(chat_st.yt_v_connected)
        + u32::from(chat_st.kick_connected);

    FlightCheckStatus {
        mic_running: mic_m.running,
        mic_muted: mic_m.muted,
        hw_mic_locked: app_cfg.lock_hw_mic_volume,
        hw_mic_pct: app_cfg.hw_mic_target_pct,
        stream_cable_active: router_m.stream_cable_active,
        ghost_hud_capture_hidden: chat_cfg.hide_from_capture,
        connected_chats,
        latency_total_ms: mic_m.latency_total_ms,
        latency_health: mic_m.latency_health,
        mic_recovering: mic_m.recovering,
        recovery_count: mic_m.recovery_count,
        streamer_mode_active: state.streamer_mode_active.load(Ordering::Relaxed),
        discord_running: state.discord_running_cached.load(Ordering::Relaxed),
        broadcast_app_running: state.broadcast_app_running_cached.load(Ordering::Relaxed),
    }
}

#[tauri::command]
fn get_mic_meters(state: State<'_, AppState>) -> MicMeterSnapshot {
    state.mic.get_meters()
}

// --- Router Commands ---

#[tauri::command]
fn get_router_state_instant(state: State<'_, AppState>) -> RouterState {
    state.router.get_state_instant()
}

#[tauri::command]
async fn refresh_audio_router(state: State<'_, AppState>) -> Result<RouterState, String> {
    let router = state.router.clone();
    tokio::task::spawn_blocking(move || router.refresh_sessions())
        .await
        .map_err(|e| format!("Failed to refresh audio router: {e}"))
}

#[tauri::command]
fn get_router_meters(state: State<'_, AppState>) -> RouterMeterSnapshot {
    state.router.get_meters()
}

#[tauri::command]
fn update_router_strip(
    state: State<'_, AppState>,
    strip: StripConfig,
    persist: Option<bool>,
) -> RouterState {
    state.router.update_strip(strip, persist.unwrap_or(true))
}

#[tauri::command]
async fn assign_router_app(
    state: State<'_, AppState>,
    app_key: String,
    strip_id: Option<String>,
) -> Result<RouterState, String> {
    let router = state.router.clone();
    tokio::task::spawn_blocking(move || router.set_app_assignment(app_key, strip_id))
        .await
        .map_err(|e| format!("Failed to assign app strip: {e}"))
}

#[tauri::command]
fn update_router_master(
    state: State<'_, AppState>,
    monitor_master_volume: f32,
    stream_master_volume: f32,
    monitor_master_muted: bool,
    stream_privacy_shield: bool,
    preview_stream_in_headphones: bool,
    auto_duck_enabled: bool,
    persist: Option<bool>,
) -> RouterState {
    state.router.update_master(
        monitor_master_volume,
        stream_master_volume,
        monitor_master_muted,
        stream_privacy_shield,
        preview_stream_in_headphones,
        auto_duck_enabled,
        persist.unwrap_or(true),
    )
}

#[tauri::command]
async fn auto_setup_obs_audio(
    state: State<'_, AppState>,
    obs_port: Option<u16>,
    password: Option<String>,
) -> Result<String, String> {
    let port = obs_port.unwrap_or(4455);
    auto_configure_obs(port, password, state.server_port).await
}

#[tauri::command]
fn get_router_audio_urls(state: State<'_, AppState>) -> (String, String, String) {
    (
        format!("http://127.0.0.1:{}/overlay/stream-audio", state.server_port),
        format!("http://127.0.0.1:{}/overlay/vod-audio", state.server_port),
        format!("http://127.0.0.1:{}/overlay/music-audio", state.server_port),
    )
}

#[tauri::command]
async fn set_router_stream_cable(
    state: State<'_, AppState>,
    device_name: String,
    custom_label: Option<String>,
) -> Result<RouterState, String> {
    let router = state.router.clone();
    tokio::task::spawn_blocking(move || router.set_stream_cable(device_name, custom_label))
        .await
        .map_err(|e| format!("Failed to update stream cable: {e}"))
}

#[tauri::command]
async fn rename_stream_cable_windows(
    state: State<'_, AppState>,
    selected_device_name: String,
    new_custom_name: String,
) -> Result<String, String> {
    let sel_for_task = selected_device_name.clone();
    let new_for_task = new_custom_name.clone();
    let res = tokio::task::spawn_blocking(move || {
        rename_virtual_cable_endpoints(&sel_for_task, &new_for_task)
    })
    .await
    .map_err(|e| e.to_string())??;
    let trimmed_new = new_custom_name.trim().to_string();
    let low_new = trimmed_new.to_lowercase();
    let resolved_name = state
        .router
        .list_cable_options("")
        .into_iter()
        .find(|opt| !opt.is_mic_cable && opt.cpal_name.to_lowercase().contains(&low_new))
        .map(|opt| opt.cpal_name)
        .unwrap_or(selected_device_name);
    let _ = state
        .router
        .set_stream_cable(resolved_name, Some(trimmed_new));
    Ok(res)
}

#[tauri::command]
async fn install_bundled_stream_driver(
    state: State<'_, AppState>,
    custom_name: Option<String>,
) -> Result<RouterState, String> {
    let target_label = custom_name
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Stream Audio".into());

    tokio::task::spawn_blocking(move || run_bundled_driver_provisioner(&target_label))
        .await
        .map_err(|e| e.to_string())??;

    Ok(state.router.refresh_sessions())
}

#[tauri::command]
async fn repair_virtual_cable_audio(
    state: State<'_, AppState>,
    device_name: Option<String>,
) -> Result<String, String> {
    let target = device_name
        .map(|s| s.trim().to_string())
        .unwrap_or_default();
    let msg = tokio::task::spawn_blocking(move || repair_virtual_cable_sync(&target))
        .await
        .map_err(|e| e.to_string())??;
    let _ = state.router.refresh_sessions();
    Ok(msg)
}

#[tauri::command]
fn open_sound_control_panel() {
    open_windows_sound_panel();
}

#[tauri::command]
fn open_external_link(url: String) {
    open_url_in_browser(&url);
}

// --- Win32 Ghost HUD Helpers (Capture Exclusion, No-Focus-Steal, Cursor Dodge & OS Hotkeys) ---

#[cfg(windows)]
fn apply_ghost_hud_win32_flags(
    win: &tauri::WebviewWindow,
    hide_from_capture: bool,
    no_activate: bool,
) {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Dwm::{
        DwmSetWindowAttribute, DWMWA_BORDER_COLOR, DWMWA_NCRENDERING_POLICY,
        DWMWA_WINDOW_CORNER_PREFERENCE,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        GetWindowLongPtrW, SetWindowDisplayAffinity, SetWindowLongPtrW, SetWindowPos, GWL_EXSTYLE,
        GWL_STYLE, HWND_TOPMOST, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
        WDA_EXCLUDEFROMCAPTURE, WDA_NONE, WS_BORDER, WS_CAPTION, WS_DLGFRAME, WS_EX_NOACTIVATE,
        WS_THICKFRAME,
    };

    let _ = win.set_shadow(false);
    let _ = win.set_resizable(!no_activate);

    if let Ok(raw) = win.hwnd() {
        let hwnd = HWND(raw.0 as *mut core::ffi::c_void);
        unsafe {
            // 1. Kill Windows 11 DWM 1px border, rounded-corner halo, and non-client frame completely!
            let border_none: u32 = 0xFFFFFFFE; // DWMWA_COLOR_NONE
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_BORDER_COLOR,
                &border_none as *const u32 as *const core::ffi::c_void,
                core::mem::size_of::<u32>() as u32,
            );
            let corner_square: i32 = 1; // DWMWCP_DONOTROUND (prevents Win11 DWM corner border outline)
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                &corner_square as *const i32 as *const core::ffi::c_void,
                core::mem::size_of::<i32>() as u32,
            );
            let ncrp_disabled: i32 = 1; // DWMNCRP_DISABLED
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_NCRENDERING_POLICY,
                &ncrp_disabled as *const i32 as *const core::ffi::c_void,
                core::mem::size_of::<i32>() as u32,
            );

            // 2. Capture-exclusion (invisible to Meld Studio, OBS Display Capture & Discord)
            let affinity = if hide_from_capture {
                WDA_EXCLUDEFROMCAPTURE
            } else {
                WDA_NONE
            };
            let _ = SetWindowDisplayAffinity(hwnd, affinity);

            // 3. Strip WS_THICKFRAME / WS_BORDER / WS_CAPTION when Locked so ZERO sizing border exists on screen!
            let style = GetWindowLongPtrW(hwnd, GWL_STYLE);
            let frame_bits =
                (WS_BORDER.0 | WS_DLGFRAME.0 | WS_CAPTION.0 | WS_THICKFRAME.0) as isize;
            let new_win_style = if no_activate {
                style & !frame_bits
            } else {
                (style & !((WS_CAPTION.0 | WS_BORDER.0 | WS_DLGFRAME.0) as isize))
                    | (WS_THICKFRAME.0 as isize)
            };
            if new_win_style != style {
                let _ = SetWindowLongPtrW(hwnd, GWL_STYLE, new_win_style);
            }

            let ex_style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            let new_ex_style = if no_activate {
                ex_style | (WS_EX_NOACTIVATE.0 as isize)
            } else {
                ex_style & !(WS_EX_NOACTIVATE.0 as isize)
            };
            if new_ex_style != ex_style {
                let _ = SetWindowLongPtrW(hwnd, GWL_EXSTYLE, new_ex_style);
            }

            let _ = SetWindowPos(
                hwnd,
                HWND_TOPMOST,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_FRAMECHANGED,
            );
        }
    }
}

#[cfg(windows)]
fn show_ghost_hud_no_focus_steal(win: &tauri::WebviewWindow) {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{
        SetWindowPos, ShowWindow, HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
        SW_SHOWNOACTIVATE,
    };
    if let Ok(raw) = win.hwnd() {
        let hwnd = HWND(raw.0 as *mut core::ffi::c_void);
        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            let _ = SetWindowPos(
                hwnd,
                HWND_TOPMOST,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
        }
    } else {
        let _ = win.show();
    }
}

fn sync_and_emit_overlay_state(app: &AppHandle, chat: &Arc<ChatAggregator>) -> ChatOverlayState {
    let st = chat
        .overlay_state
        .lock()
        .map(|g| g.clone())
        .unwrap_or_default();
    let _ = app.emit("chat-overlay-state", &st);
    st
}

fn apply_overlay_visibility_internal(
    app: &AppHandle,
    chat: &Arc<ChatAggregator>,
    visible: bool,
) -> Result<ChatOverlayState, String> {
    let (clickthrough, hide_cap) = {
        let mut ov = chat.overlay_state.lock().map_err(|e| e.to_string())?;
        ov.visible = visible;
        if !visible {
            ov.cursor_hovering = false;
            ov.peeking = false;
        }
        (ov.clickthrough, ov.hide_from_capture)
    };

    if let Some(win) = app.get_webview_window("chat-overlay") {
        if visible {
            #[cfg(windows)]
            {
                apply_ghost_hud_win32_flags(&win, hide_cap, clickthrough);
                if clickthrough {
                    show_ghost_hud_no_focus_steal(&win);
                } else {
                    win.show().map_err(|e| e.to_string())?;
                    let _ = win.set_always_on_top(true);
                }
            }
            #[cfg(not(windows))]
            {
                win.show().map_err(|e| e.to_string())?;
                win.set_always_on_top(true).map_err(|e| e.to_string())?;
            }
            let _ = win.set_ignore_cursor_events(clickthrough);
        } else {
            win.hide().map_err(|e| e.to_string())?;
        }
    }

    Ok(sync_and_emit_overlay_state(app, chat))
}

fn apply_overlay_clickthrough_internal(
    app: &AppHandle,
    chat: &Arc<ChatAggregator>,
    clickthrough: bool,
) -> Result<ChatOverlayState, String> {
    let hide_cap = {
        let mut ov = chat.overlay_state.lock().map_err(|e| e.to_string())?;
        ov.clickthrough = clickthrough;
        if !clickthrough {
            ov.cursor_hovering = false;
        }
        ov.hide_from_capture
    };

    if let Some(win) = app.get_webview_window("chat-overlay") {
        // Save new bounds whenever user finishes moving/resizing and locks the HUD!
        if clickthrough {
            if let (Ok(pos), Ok(size)) = (win.outer_position(), win.outer_size()) {
                let mut cfg = chat.config.lock().map(|g| g.clone()).unwrap_or_default();
                cfg.overlay_x = Some(pos.x);
                cfg.overlay_y = Some(pos.y);
                cfg.overlay_w = Some(size.width.max(220));
                cfg.overlay_h = Some(size.height.max(180));
                chat.save_config(cfg);
            }
        }
        win.set_ignore_cursor_events(clickthrough)
            .map_err(|e| e.to_string())?;
        #[cfg(windows)]
        apply_ghost_hud_win32_flags(&win, hide_cap, clickthrough);
        let _ = win.emit("overlay-lock-changed", clickthrough);
    }

    Ok(sync_and_emit_overlay_state(app, chat))
}

static PEEK_GENERATION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn trigger_peek_internal(app: &AppHandle, chat: &Arc<ChatAggregator>) -> ChatOverlayState {
    let gen = PEEK_GENERATION.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
    let need_show = {
        let mut ov = chat.overlay_state.lock().unwrap_or_else(|e| e.into_inner());
        let next_peek = !ov.peeking;
        ov.peeking = next_peek;
        if next_peek && !ov.visible {
            ov.visible = true;
            true
        } else {
            false
        }
    };

    if need_show {
        let _ = apply_overlay_visibility_internal(app, chat, true);
    }

    let st = sync_and_emit_overlay_state(app, chat);
    if st.peeking {
        let app_clone = app.clone();
        let chat_clone = chat.clone();
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_secs(10)).await;
            if PEEK_GENERATION.load(std::sync::atomic::Ordering::SeqCst) != gen {
                return;
            }
            let changed = if let Ok(mut ov) = chat_clone.overlay_state.lock() {
                if ov.peeking {
                    ov.peeking = false;
                    true
                } else {
                    false
                }
            } else {
                false
            };
            if changed {
                sync_and_emit_overlay_state(&app_clone, &chat_clone);
            }
        });
    }
    st
}

// --- Chat & Overlay Commands ---

#[tauri::command]
fn get_chat_config(state: State<'_, AppState>) -> ChatConfig {
    state.chat.config.lock().map(|g| g.clone()).unwrap_or_default()
}

#[tauri::command]
fn update_chat_config(
    app: AppHandle,
    state: State<'_, AppState>,
    config: ChatConfig,
) -> ChatConfig {
    state.chat.save_config(config.clone());
    if let Some(win) = app.get_webview_window("chat-overlay") {
        let clickthrough = state
            .chat
            .overlay_state
            .lock()
            .map(|o| o.clickthrough)
            .unwrap_or(false);
        #[cfg(windows)]
        apply_ghost_hud_win32_flags(&win, config.hide_from_capture, clickthrough);
    }
    let _ = app.emit("chat-config-updated", &config);
    sync_and_emit_overlay_state(&app, &state.chat);
    config
}

#[tauri::command]
fn get_chat_status(state: State<'_, AppState>) -> ChatStatus {
    state
        .chat
        .status
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
}

#[tauri::command]
fn get_chat_overlay_state(state: State<'_, AppState>) -> ChatOverlayState {
    state
        .chat
        .overlay_state
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
}

#[tauri::command]
fn get_recent_chat_messages(state: State<'_, AppState>) -> Vec<ChatMessage> {
    state.chat.get_recent()
}

#[tauri::command]
fn clear_chat_messages(app: AppHandle, state: State<'_, AppState>) {
    state.chat.clear_recent();
    let _ = app.emit("chat-cleared", ());
}

#[tauri::command]
async fn connect_chats(
    app: AppHandle,
    state: State<'_, AppState>,
    config: ChatConfig,
) -> Result<ChatStatus, String> {
    let st = state.chat.connect(config.clone());
    let _ = app.emit("chat-config-updated", &config);
    Ok(st)
}

#[tauri::command]
fn disconnect_chats(state: State<'_, AppState>) -> ChatStatus {
    state.chat.stop_all();
    state
        .chat
        .status
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
}

#[tauri::command]
fn send_test_chat_messages(state: State<'_, AppState>) {
    let streamer_tag = {
        let name = state
            .chat
            .config
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .streamer_name
            .trim()
            .to_string();
        if name.is_empty() {
            "@streamer".to_string()
        } else {
            format!("@{}", name.trim_start_matches('@'))
        }
    };
    let samples = vec![
        ("twitch", "NightOwlTV", "#9146FF", format!("Yo {streamer_tag} that clutch was insane!")),
        ("yt-h", "TechGamerHD", "#FF4E45", "Watching on horizontal 1440p, audio mix is super clean!".to_string()),
        ("yt-v", "ShortsViewer99", "#FF8A00", "Found your stream from the YouTube Shorts vertical feed!".to_string()),
        ("kick", "GreenWave", "#53FC18", "W Ghost HUD — zero screen clutter while gaming!".to_string()),
    ];
    for (i, (plat, author, color, text)) in samples.into_iter().enumerate() {
        state.chat.push_message(ChatMessage {
            id: format!("test-{}-{}", Utc::now().timestamp_millis(), i),
            platform: plat.into(),
            author: author.into(),
            color: color.into(),
            text,
            badges: vec![plat.to_uppercase()],
            timestamp: Utc::now().to_rfc3339(),
        });
    }
}

#[tauri::command]
fn set_chat_overlay_visible(
    app: AppHandle,
    state: State<'_, AppState>,
    visible: bool,
) -> Result<ChatOverlayState, String> {
    apply_overlay_visibility_internal(&app, &state.chat, visible)
}

#[tauri::command]
fn set_chat_overlay_clickthrough(
    app: AppHandle,
    state: State<'_, AppState>,
    clickthrough: bool,
) -> Result<ChatOverlayState, String> {
    apply_overlay_clickthrough_internal(&app, &state.chat, clickthrough)
}

#[tauri::command]
fn trigger_chat_peek(app: AppHandle, state: State<'_, AppState>) -> ChatOverlayState {
    trigger_peek_internal(&app, &state.chat)
}

// --- Media (Spotify / YT Music) Commands ---

#[tauri::command]
fn get_now_playing(state: State<'_, AppState>) -> NowPlayingInfo {
    state.media.get_current()
}

#[tauri::command]
fn get_media_config(state: State<'_, AppState>) -> MediaConfig {
    state.media.get_config()
}

#[tauri::command]
fn update_media_config(
    app: AppHandle,
    state: State<'_, AppState>,
    config: MediaConfig,
) -> MediaConfig {
    let saved = state.media.update_config(config);
    let _ = app.emit("media-config-updated", &saved);
    saved
}

#[tauri::command]
fn set_media_filter(app: AppHandle, state: State<'_, AppState>, mode: String) -> MediaConfig {
    state.media.set_filter_mode(mode);
    let saved = state.media.get_config();
    let _ = app.emit("media-config-updated", &saved);
    saved
}

#[tauri::command]
fn get_overlay_urls(state: State<'_, AppState>) -> (String, String) {
    (
        format!("http://127.0.0.1:{}/overlay/chat", state.server_port),
        format!("http://127.0.0.1:{}/overlay/now-playing", state.server_port),
    )
}

// --- Unified Bot, Rewards, Stream Control & Full Backup Commands ---

async fn execute_bot_action(
    app: AppHandle,
    mic: Arc<MicEngine>,
    bot: Arc<BotEngine>,
    action: BotActionRequest,
) -> Result<(), String> {
    match action.action_type.as_str() {
        "mute_mic" => {
            let secs = action.duration_secs.clamp(1, 300);
            let was_muted = mic.is_muted();
            mic.set_muted(true);
            let _ = app.emit("mic-mute-changed", true);
            if !was_muted {
                let mic_unmute = mic.clone();
                let app_unmute = app.clone();
                tauri::async_runtime::spawn(async move {
                    tokio::time::sleep(std::time::Duration::from_secs(secs)).await;
                    mic_unmute.set_muted(false);
                    let _ = app_unmute.emit("mic-mute-changed", false);
                });
            }
            Ok(())
        }
        "tts_alert" => {
            let text = if action.tts_text.trim().is_empty() {
                format!("{} redeemed {}", action.user, action.reward_title)
            } else {
                action.tts_text
            };
            let _ = app.emit(
                "bot-tts-event",
                BotTtsEvent {
                    user: action.user,
                    text,
                    reward_title: action.reward_title,
                    timestamp: Utc::now().to_rfc3339(),
                },
            );
            Ok(())
        }
        "obs_scene" => {
            let scene = action.target.trim().to_string();
            if scene.is_empty() {
                return Err("OBS scene target is empty.".into());
            }
            let obs_port = bot.get_config().obs_ws_port;
            let obs_pw = load_obs_ws_password();
            let prev_scene = switch_obs_scene(obs_port, obs_pw.clone(), &scene).await?;
            let secs = action.duration_secs.min(300);
            if secs > 0 && !prev_scene.is_empty() && prev_scene != scene {
                tauri::async_runtime::spawn(async move {
                    tokio::time::sleep(std::time::Duration::from_secs(secs)).await;
                    let _ = switch_obs_scene(obs_port, obs_pw, &prev_scene).await;
                });
            }
            Ok(())
        }
        "skip_song" => {
            tokio::task::spawn_blocking(skip_next_track)
                .await
                .map_err(|e| format!("Skip song worker failed: {e}"))??;
            Ok(())
        }
        "sound_alert" => {
            let sound = if action.target.trim().is_empty() {
                "chime".to_string()
            } else {
                action.target.trim().to_lowercase()
            };
            let _ = app.emit(
                "bot-sound-event",
                BotSoundEvent {
                    sound,
                    user: action.user,
                    reward_title: action.reward_title,
                    timestamp: Utc::now().to_rfc3339(),
                },
            );
            Ok(())
        }
        _ => Ok(()),
    }
}

fn ensure_twitch_eventsub_running(
    app: AppHandle,
    bot: Arc<BotEngine>,
    mic: Arc<MicEngine>,
    media: Arc<MediaMonitor>,
) {
    if !bot.twitch.is_connected() {
        return;
    }
    if EVENTSUB_LOOP_ACTIVE
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return;
    }

    tauri::async_runtime::spawn(async move {
        struct ResetFlag;
        impl Drop for ResetFlag {
            fn drop(&mut self) {
                EVENTSUB_LOOP_ACTIVE.store(false, Ordering::SeqCst);
            }
        }
        let _guard = ResetFlag;

        let twitch_client = bot.twitch.clone();
        let app_ev = app.clone();
        let bot_ev = bot.clone();
        let mic_ev = mic.clone();
        let media_ev = media.clone();

        twitch_client
            .run_eventsub_loop(move |ev| {
                let app_h = app_ev.clone();
                let bot_h = bot_ev.clone();
                let mic_h = mic_ev.clone();
                let media_h = media_ev.clone();
                tauri::async_runtime::spawn(async move {
                    let np = media_h
                        .current
                        .lock()
                        .map(|g| g.clone())
                        .unwrap_or_default();
                    let res = bot_h.handle_twitch_redemption(&ev, &np);
                    let log_id = res.redemption_entry.as_ref().map(|e| e.id.clone());
                    let mut fulfilled = true;

                    if let Some(action) = res.action {
                        if let Err(err) =
                            execute_bot_action(app_h.clone(), mic_h.clone(), bot_h.clone(), action)
                                .await
                        {
                            fulfilled = false;
                            if let Some(ref lid) = log_id {
                                bot_h.update_redemption_log_status(
                                    lid,
                                    "refunded",
                                    &format!("Auto-refunded: {err}"),
                                );
                            }
                            let _ = app_h.emit(
                                "bot-activity-event",
                                BotActivityEvent {
                                    kind: "error".into(),
                                    text: format!(
                                        "Reward '{}' failed ({err}) — auto-refunded to {}",
                                        ev.reward_title, ev.user_name
                                    ),
                                    platform: "twitch".into(),
                                    timestamp: Utc::now().to_rfc3339(),
                                },
                            );
                        }
                    }

                    if !ev.reward_id.is_empty() && !ev.redemption_id.is_empty() && res.matched {
                        let _ = bot_h
                            .twitch
                            .update_redemption_status(&ev.reward_id, &ev.redemption_id, fulfilled)
                            .await;
                    }

                    if fulfilled {
                        if let Some(reply) = res.reply {
                            let _ = app_h.emit(
                                "bot-activity-event",
                                BotActivityEvent {
                                    kind: "redemption".into(),
                                    text: reply.clone(),
                                    platform: "twitch".into(),
                                    timestamp: Utc::now().to_rfc3339(),
                                },
                            );
                            if bot_h.get_config().auto_reply_twitch && bot_h.twitch.is_connected() {
                                let _ = bot_h.twitch.send_chat_message(&reply).await;
                            }
                        }
                    }
                    let _ = app_h.emit("bot-updated", ());
                });
            })
            .await;
    });
}

#[tauri::command]
fn get_bot_snapshot(state: State<'_, AppState>) -> BotSnapshot {
    state.bot.snapshot()
}

#[tauri::command]
fn update_bot_config(
    app: AppHandle,
    state: State<'_, AppState>,
    config: BotConfig,
) -> Result<BotSnapshot, String> {
    let _ = state.bot.update_config(config)?;
    let snap = state.bot.snapshot();
    let _ = app.emit("bot-updated", ());
    Ok(snap)
}

#[tauri::command]
fn save_bot_obs_password(password: String) -> Result<String, String> {
    save_obs_ws_password(&password)?;
    if password.trim().is_empty() {
        Ok("OBS WebSocket password cleared.".into())
    } else {
        Ok("OBS WebSocket password encrypted locally via Windows DPAPI.".into())
    }
}

#[tauri::command]
async fn simulate_bot_chat(
    app: AppHandle,
    state: State<'_, AppState>,
    author: String,
    text: String,
    role: String,
    platform: Option<String>,
) -> Result<BotProcessResult, String> {
    let badges = match role.trim().to_lowercase().as_str() {
        "broadcaster" => vec!["broadcaster".into()],
        "mod" => vec!["mod".into()],
        "vip" => vec!["vip".into()],
        "sub" => vec!["subscriber".into()],
        _ => vec![],
    };
    let msg = ChatMessage {
        id: format!("sim-{}", Utc::now().timestamp_millis()),
        platform: platform.unwrap_or_else(|| "twitch".into()),
        author: if author.trim().is_empty() {
            "TestViewer".into()
        } else {
            author.trim().to_string()
        },
        color: "#818cf8".into(),
        text,
        badges,
        timestamp: Utc::now().to_rfc3339(),
    };
    let np = state
        .media
        .current
        .lock()
        .map(|g| g.clone())
        .unwrap_or_default();
    let streamer_name = state
        .chat
        .config
        .lock()
        .map(|c| c.streamer_name.clone())
        .unwrap_or_default();
    let res = state.bot.handle_chat_message(&msg, &np, &streamer_name);
    if let Some(ref action) = res.action {
        let _ = execute_bot_action(
            app.clone(),
            state.mic.clone(),
            state.bot.clone(),
            action.clone(),
        )
        .await;
    }
    if res.config_changed || res.redemption_entry.is_some() {
        let _ = app.emit("bot-updated", ());
    }
    Ok(res)
}

#[tauri::command]
async fn trigger_bot_reward_test(
    app: AppHandle,
    state: State<'_, AppState>,
    reward_id: String,
    test_user: Option<String>,
    test_input: Option<String>,
) -> Result<BotProcessResult, String> {
    let np = state
        .media
        .current
        .lock()
        .map(|g| g.clone())
        .unwrap_or_default();
    let res = state.bot.trigger_reward_test(
        &reward_id,
        test_user.as_deref().unwrap_or("TestViewer"),
        test_input.as_deref().unwrap_or("Hello from Streamer Kit!"),
        &np,
    )?;
    if let Some(ref action) = res.action {
        execute_bot_action(
            app.clone(),
            state.mic.clone(),
            state.bot.clone(),
            action.clone(),
        )
        .await?;
    }
    let _ = app.emit("bot-updated", ());
    Ok(res)
}

#[tauri::command]
fn adjust_viewer_points(
    app: AppHandle,
    state: State<'_, AppState>,
    username: String,
    delta: i64,
    platform: Option<String>,
) -> Result<ViewerBalance, String> {
    let updated =
        state
            .bot
            .adjust_viewer_points(&username, delta, platform.as_deref().unwrap_or("twitch"))?;
    let _ = app.emit("bot-updated", ());
    Ok(updated)
}

#[tauri::command]
fn reset_bot_counters(app: AppHandle, state: State<'_, AppState>) -> Result<BotSnapshot, String> {
    let _ = state.bot.reset_counters()?;
    let _ = app.emit("bot-updated", ());
    Ok(state.bot.snapshot())
}

#[tauri::command]
fn get_twitch_auth_status(state: State<'_, AppState>) -> TwitchAuthStatus {
    state.bot.twitch.status()
}

#[tauri::command]
async fn twitch_start_device_auth(
    state: State<'_, AppState>,
    client_id: String,
) -> Result<TwitchDeviceAuthStart, String> {
    state.bot.twitch.start_device_auth(&client_id).await
}

#[tauri::command]
async fn twitch_poll_device_auth(
    app: AppHandle,
    state: State<'_, AppState>,
    client_id: String,
    device_code: String,
) -> Result<Option<TwitchAuthStatus>, String> {
    let res = state
        .bot
        .twitch
        .poll_device_auth(&client_id, &device_code)
        .await?;
    if res.is_some() {
        ensure_twitch_eventsub_running(
            app.clone(),
            state.bot.clone(),
            state.mic.clone(),
            state.media.clone(),
        );
        let _ = app.emit("bot-updated", ());
    }
    Ok(res)
}

#[tauri::command]
fn twitch_disconnect(app: AppHandle, state: State<'_, AppState>) -> TwitchAuthStatus {
    state.bot.twitch.disconnect();
    let _ = app.emit("bot-updated", ());
    state.bot.twitch.status()
}

#[tauri::command]
async fn twitch_get_channel_info(state: State<'_, AppState>) -> Result<TwitchChannelInfo, String> {
    state.bot.twitch.get_channel_info().await
}

#[tauri::command]
async fn twitch_search_categories(
    state: State<'_, AppState>,
    query: String,
) -> Result<Vec<TwitchCategoryOption>, String> {
    state.bot.twitch.search_categories(&query).await
}

#[tauri::command]
async fn twitch_update_channel_info(
    state: State<'_, AppState>,
    title: Option<String>,
    game_id: Option<String>,
) -> Result<(), String> {
    state
        .bot
        .twitch
        .update_channel_info(title.as_deref(), game_id.as_deref())
        .await
}

#[tauri::command]
async fn twitch_list_custom_rewards(
    state: State<'_, AppState>,
) -> Result<Vec<TwitchCustomReward>, String> {
    state.bot.twitch.list_custom_rewards().await
}

#[tauri::command]
async fn twitch_sync_reward(
    app: AppHandle,
    state: State<'_, AppState>,
    reward_id: String,
) -> Result<TwitchCustomReward, String> {
    let cfg = state.bot.get_config();
    let rew = cfg
        .rewards
        .into_iter()
        .find(|r| r.id == reward_id)
        .ok_or("Reward not found.")?;
    let synced = state
        .bot
        .twitch
        .create_or_update_custom_reward(
            rew.twitch_reward_id.as_deref(),
            &rew.title,
            rew.cost,
            &rew.prompt,
            rew.enabled,
            rew.is_paused,
            rew.require_input,
            rew.cooldown_secs,
            rew.max_per_stream,
            rew.max_per_user_per_stream,
            &rew.background_color,
        )
        .await?;
    state
        .bot
        .link_twitch_reward_id(&reward_id, Some(synced.id.clone()));
    let _ = app.emit("bot-updated", ());
    Ok(synced)
}

#[tauri::command]
async fn twitch_import_rewards(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<BotSnapshot, String> {
    let remote = state.bot.twitch.list_custom_rewards().await?;
    let _count = state.bot.import_twitch_rewards(remote);
    let _ = app.emit("bot-updated", ());
    Ok(state.bot.snapshot())
}

#[tauri::command]
async fn twitch_delete_reward(
    app: AppHandle,
    state: State<'_, AppState>,
    reward_id: String,
    twitch_reward_id: String,
) -> Result<(), String> {
    state.bot.twitch.delete_custom_reward(&twitch_reward_id).await?;
    state.bot.link_twitch_reward_id(&reward_id, None);
    let _ = app.emit("bot-updated", ());
    Ok(())
}

#[tauri::command]
async fn twitch_send_test_message(
    state: State<'_, AppState>,
    message: String,
) -> Result<(), String> {
    state.bot.twitch.send_chat_message(&message).await
}

#[tauri::command]
fn get_youtube_auth_status(state: State<'_, AppState>) -> YouTubeAuthStatus {
    state.bot.youtube.status()
}

#[tauri::command]
async fn youtube_connect_oauth(
    app: AppHandle,
    state: State<'_, AppState>,
    client_id: String,
    client_secret: Option<String>,
) -> Result<YouTubeAuthStatus, String> {
    let status = state
        .bot
        .youtube
        .connect_loopback_pkce(&client_id, client_secret.as_deref(), |url| {
            open_url_in_browser(url);
        })
        .await?;
    let _ = app.emit("bot-updated", ());
    Ok(status)
}

#[tauri::command]
fn youtube_disconnect(app: AppHandle, state: State<'_, AppState>) -> YouTubeAuthStatus {
    state.bot.youtube.disconnect();
    let _ = app.emit("bot-updated", ());
    state.bot.youtube.status()
}

#[tauri::command]
async fn youtube_list_broadcasts(
    state: State<'_, AppState>,
) -> Result<Vec<YouTubeBroadcastInfo>, String> {
    state.bot.youtube.list_active_broadcasts().await
}

#[tauri::command]
async fn youtube_update_broadcast(
    app: AppHandle,
    state: State<'_, AppState>,
    broadcast_id: String,
    title: String,
    description: Option<String>,
) -> Result<(), String> {
    state
        .bot
        .youtube
        .update_broadcast_info(&broadcast_id, &title, description.as_deref())
        .await?;
    let _ = app.emit("bot-updated", ());
    Ok(())
}

#[tauri::command]
async fn youtube_send_test_message(
    state: State<'_, AppState>,
    platform_tag: String,
    message: String,
) -> Result<(), String> {
    let tag = if platform_tag == "yt-v" { "yt-v" } else { "yt-h" };
    let url = state
        .chat
        .config
        .lock()
        .map(|c| {
            if tag == "yt-v" {
                c.yt_vertical_url.clone()
            } else {
                c.yt_horizontal_url.clone()
            }
        })
        .unwrap_or_default();
    state
        .bot
        .youtube
        .send_chat_message(tag, &url, &message)
        .await
}

fn build_backup_bundle_from_parts(
    app_settings: &AppSettingsManager,
    mic: &MicEngine,
    router: &AudioRouter,
    chat: &ChatAggregator,
    media: &MediaMonitor,
    bot: &BotEngine,
) -> FullBackupBundle {
    let router_config = router
        .config
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    let chat_config = chat
        .config
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    FullBackupBundle {
        schema_version: 1,
        exported_at: Utc::now().to_rfc3339(),
        app_version: env!("CARGO_PKG_VERSION").to_string(),
        app_settings: app_settings.get(),
        mic_profile: mic.get_profile(),
        router_config,
        chat_config,
        media_config: media.get_config(),
        bot_config: bot.get_config(),
        loyalty_balances: bot.export_loyalty_map(),
    }
}

fn build_backup_bundle(state: &AppState) -> FullBackupBundle {
    build_backup_bundle_from_parts(
        &state.app_settings,
        &state.mic,
        &state.router,
        &state.chat,
        &state.media,
        &state.bot,
    )
}

fn flush_auto_backup_on_exit(
    app_settings: &AppSettingsManager,
    mic: &MicEngine,
    router: &AudioRouter,
    chat: &ChatAggregator,
    media: &MediaMonitor,
    bot: &BotEngine,
) {
    let folder = bot.get_config().auto_backup_folder;
    if folder.trim().is_empty() {
        return;
    }
    let bundle = build_backup_bundle_from_parts(app_settings, mic, router, chat, media, bot);
    if let Err(e) = write_backup_to_folder(&folder, &bundle) {
        eprintln!("[StreamerKit] Auto-backup on exit skipped: {e}");
    }
}

#[tauri::command]
fn export_full_backup(state: State<'_, AppState>) -> Result<String, String> {
    let bundle = build_backup_bundle(&state);
    serde_json::to_string_pretty(&bundle)
        .map_err(|e| format!("Failed to serialize backup JSON: {e}"))
}

#[tauri::command]
fn import_full_backup(
    app: AppHandle,
    state: State<'_, AppState>,
    backup_json: String,
) -> Result<String, String> {
    let bundle = parse_backup_json(&backup_json)?;
    let _ = state.app_settings.try_update(bundle.app_settings)?;
    state.mic.import_profile(bundle.mic_profile);
    let _ = state.router.import_persisted_config(bundle.router_config);
    let chat_cfg = bundle.chat_config;
    state.chat.save_config(chat_cfg.clone());
    let media_cfg = state.media.update_config(bundle.media_config);
    let _ = state.bot.update_config(bundle.bot_config)?;
    state.bot.import_loyalty_map(bundle.loyalty_balances);
    let _ = app.emit("app-settings-updated", ());
    let _ = app.emit("chat-config-updated", &chat_cfg);
    let _ = app.emit("media-config-updated", &media_cfg);
    let _ = app.emit("bot-updated", ());
    Ok(format!(
        "Restored Streamer Kit backup (exported {}). Your OAuth tokens remain safely on this PC.",
        bundle.exported_at
    ))
}

#[tauri::command]
fn save_backup_to_folder(
    state: State<'_, AppState>,
    folder_path: Option<String>,
) -> Result<String, String> {
    let target_folder = folder_path
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| state.bot.get_config().auto_backup_folder);
    let bundle = build_backup_bundle(&state);
    write_backup_to_folder(&target_folder, &bundle)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    #[cfg(windows)]
    let Some(single_instance_guard) = acquire_single_instance_or_focus_existing() else {
        return;
    };
    #[cfg(windows)]
    let wake_event_raw = single_instance_guard.wake_event_raw();
    #[cfg(windows)]
    let wake_shutdown = single_instance_guard.shutdown_flag();

    let app_settings = Arc::new(AppSettingsManager::new());
    let init_cfg = app_settings.get();

    let mic = Arc::new(MicEngine::new_with_latency(init_cfg.ultra_low_latency));

    let router = AudioRouter::new(mic.clone());
    let chat = Arc::new(ChatAggregator::new());
    let media = Arc::new(MediaMonitor::new());
    let bot = BotEngine::new();
    let server_port = 17890_u16;

    media.start_polling();

    let streamer_mode_active = Arc::new(AtomicBool::new(false));
    let discord_toggled_by_us = Arc::new(AtomicBool::new(false));
    let discord_running_cached = Arc::new(AtomicBool::new(false));
    let broadcast_app_running_cached = Arc::new(AtomicBool::new(false));

    let state = AppState {
        mic: mic.clone(),
        router: router.clone(),
        chat: chat.clone(),
        media: media.clone(),
        bot: bot.clone(),
        app_settings: app_settings.clone(),
        streamer_mode_active: streamer_mode_active.clone(),
        discord_toggled_by_us: discord_toggled_by_us.clone(),
        discord_running_cached: discord_running_cached.clone(),
        broadcast_app_running_cached: broadcast_app_running_cached.clone(),
        server_port,
    };

    let app_settings_win_evt = app_settings.clone();
    let app_settings_setup = app_settings.clone();
    let mic_win_evt = mic.clone();
    let chat_win_evt = chat.clone();
    let media_win_evt = media.clone();
    let bot_win_evt = bot.clone();
    let bot_setup = bot.clone();
    let mic_setup = mic.clone();
    let router_win_evt = router.clone();
    let router_setup = router.clone();
    let sm_active_setup = streamer_mode_active.clone();
    let disc_toggled_setup = discord_toggled_by_us.clone();
    let disc_running_setup = discord_running_cached.clone();
    let bcast_running_setup = broadcast_app_running_cached.clone();

    tauri::Builder::default()
        .manage(state)
        .on_window_event(move |window, event| {
            if window.label() != "main" {
                return;
            }
            match event {
                WindowEvent::CloseRequested { api, .. } => {
                    let cfg = app_settings_win_evt.get();
                    if cfg.close_to_tray {
                        api.prevent_close();
                        let _ = window.set_skip_taskbar(true);
                        let _ = window.hide();
                    } else {
                        flush_auto_backup_on_exit(
                            &app_settings_win_evt,
                            &mic_win_evt,
                            &router_win_evt,
                            &chat_win_evt,
                            &media_win_evt,
                            &bot_win_evt,
                        );
                        bot_win_evt.stop_all();
                        media_win_evt.stop_polling();
                        chat_win_evt.stop_all();
                        mic_win_evt.set_user_stopped();
                        router_win_evt.restore_all_sessions_on_exit();
                        window.app_handle().exit(0);
                    }
                }
                WindowEvent::Resized(_) => {
                    let cfg = app_settings_win_evt.get();
                    if cfg.minimize_to_tray && window.is_minimized().unwrap_or(false) {
                        let _ = window.set_skip_taskbar(true);
                        let _ = window.hide();
                    }
                }
                _ => {}
            }
        })
        .setup(move |app| {
            let handle = app.handle().clone();

            // Apply startup tray/taskbar visibility rules
            let start_cfg = app_settings_setup.get();
            if let Some(main_win) = app.get_webview_window("main") {
                if start_cfg.start_minimized_to_tray {
                    let _ = main_win.set_skip_taskbar(true);
                    let _ = main_win.hide();
                } else if start_cfg.always_hide_from_taskbar {
                    let _ = main_win.set_skip_taskbar(true);
                }
            }

            // Listen for second-instance launch signals (e.g. clicking pinned Taskbar icon while in Tray)
            #[cfg(windows)]
            if wake_event_raw != 0 {
                let handle_wake = handle.clone();
                let cfg_wake = app_settings_setup.clone();
                let shutdown_wake = wake_shutdown.clone();
                std::thread::spawn(move || {
                    use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0};
                    use windows::Win32::System::Threading::{WaitForSingleObject, INFINITE};
                    let ev = HANDLE(wake_event_raw as *mut core::ffi::c_void);
                    loop {
                        let res = unsafe { WaitForSingleObject(ev, INFINITE) };
                        if shutdown_wake.load(Ordering::SeqCst) || res != WAIT_OBJECT_0 {
                            break;
                        }
                        let h = handle_wake.clone();
                        let always_hide = cfg_wake.get().always_hide_from_taskbar;
                        let _ = handle_wake.run_on_main_thread(move || {
                            restore_main_window(&h, always_hide);
                        });
                    }
                });
            }

            // Apply initial Ghost HUD stream-capture exclusion, saved bounds & DWM borderless flags
            if let Some(overlay_win) = app.get_webview_window("chat-overlay") {
                let init_chat_cfg = chat.config.lock().map(|c| c.clone()).unwrap_or_default();
                if let (Some(w), Some(h)) = (init_chat_cfg.overlay_w, init_chat_cfg.overlay_h) {
                    let _ = overlay_win
                        .set_size(tauri::Size::Physical(tauri::PhysicalSize::new(w, h)));
                }
                if let (Some(x), Some(y)) = (init_chat_cfg.overlay_x, init_chat_cfg.overlay_y) {
                    let _ = overlay_win
                        .set_position(tauri::Position::Physical(tauri::PhysicalPosition::new(x, y)));
                }
                let _ = overlay_win.set_ignore_cursor_events(true);
                #[cfg(windows)]
                apply_ghost_hud_win32_flags(&overlay_win, init_chat_cfg.hide_from_capture, true);
            }

            // Build Windows System Tray Icon + Context Menu
            let open_item = MenuItem::with_id(app, "open", "Open Streamer Kit", true, None::<&str>)?;
            let streamer_mode_item = MenuItem::with_id(
                app,
                "toggle_streamer_mode",
                "Toggle Streamer Mode + Discord (Alt+S)",
                true,
                None::<&str>,
            )?;
            let ghost_hud_item = MenuItem::with_id(
                app,
                "toggle_ghost_hud",
                "Toggle Ghost Chat HUD (Alt+G)",
                true,
                None::<&str>,
            )?;
            let mic80_item = MenuItem::with_id(
                app,
                "mic80",
                "Set Physical Mic Volume to 80%",
                true,
                None::<&str>,
            )?;
            let bypass_item = MenuItem::with_id(
                app,
                "toggle_bypass",
                "Toggle AI Mic Filter Bypass",
                true,
                None::<&str>,
            )?;
            let sep = PredefinedMenuItem::separator(app)?;
            let quit_item = MenuItem::with_id(app, "quit", "Quit Completely", true, None::<&str>)?;

            let tray_menu = Menu::with_items(
                app,
                &[
                    &open_item,
                    &streamer_mode_item,
                    &ghost_hud_item,
                    &mic80_item,
                    &bypass_item,
                    &sep,
                    &quit_item,
                ],
            )?;

            let tray_img = app
                .default_window_icon()
                .cloned()
                .or_else(|| Image::from_bytes(include_bytes!("../icons/icon.png")).ok());

            let cfg_for_menu = app_settings_setup.clone();
            let mic_for_menu = mic_setup.clone();
            let router_for_menu = router_setup.clone();
            let chat_for_menu = chat.clone();
            let media_for_menu = media.clone();
            let bot_for_menu = bot_setup.clone();
            let sm_for_menu = sm_active_setup.clone();
            let dt_for_menu = disc_toggled_setup.clone();
            let dr_for_menu = disc_running_setup.clone();
            let br_for_menu = bcast_running_setup.clone();
            let cfg_for_click = app_settings_setup.clone();

            let mut tray_builder = TrayIconBuilder::with_id("main-tray")
                .menu(&tray_menu)
                .tooltip("Streamer Kit — AI Mic, Router & Ghost Chat")
                .show_menu_on_left_click(false)
                .on_menu_event(move |app_handle, event| match event.id.as_ref() {
                    "open" => {
                        let c = cfg_for_menu.get();
                        restore_main_window(app_handle, c.always_hide_from_taskbar);
                    }
                    "toggle_streamer_mode" => {
                        let h = app_handle.clone();
                        let m = mic_for_menu.clone();
                        let r = router_for_menu.clone();
                        let c = chat_for_menu.clone();
                        let s = cfg_for_menu.clone();
                        let sm = sm_for_menu.clone();
                        let dt = dt_for_menu.clone();
                        let dr = dr_for_menu.clone();
                        let br = br_for_menu.clone();
                        let next = !sm.load(Ordering::SeqCst);
                        tauri::async_runtime::spawn(async move {
                            let _ = apply_streamer_mode_internal(
                                h, m, r, c, s, sm, dt, dr, br, next, "tray",
                            )
                            .await;
                        });
                    }
                    "toggle_ghost_hud" => {
                        let cur_vis = chat_for_menu
                            .overlay_state
                            .lock()
                            .map(|o| o.visible)
                            .unwrap_or(false);
                        let _ = apply_overlay_visibility_internal(app_handle, &chat_for_menu, !cur_vis);
                    }
                    "mic80" => {
                        let mut c = cfg_for_menu.get();
                        c.hw_mic_target_pct = 80;
                        c.lock_hw_mic_volume = true;
                        let _ = cfg_for_menu.update(c);
                        let sel_in = mic_for_menu.get_profile().selected_input;
                        let pref = if sel_in.is_empty() {
                            None
                        } else {
                            Some(sel_in.as_str())
                        };
                        let _ = get_or_set_physical_mic_volume(pref, Some(80), true);
                        let _ = app_handle.emit("app-settings-updated", ());
                    }
                    "toggle_bypass" => {
                        let mut s = mic_for_menu
                            .settings
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .clone();
                        s.bypass = !s.bypass;
                        let updated = mic_for_menu.update_settings(s);
                        let _ = app_handle.emit("mic-settings-updated", &updated);
                    }
                    "quit" => {
                        flush_auto_backup_on_exit(
                            &cfg_for_menu,
                            &mic_for_menu,
                            &router_for_menu,
                            &chat_for_menu,
                            &media_for_menu,
                            &bot_for_menu,
                        );
                        bot_for_menu.stop_all();
                        media_for_menu.stop_polling();
                        chat_for_menu.stop_all();
                        mic_for_menu.set_user_stopped();
                        router_for_menu.restore_all_sessions_on_exit();
                        app_handle.exit(0);
                    }
                    _ => {}
                })
                .on_tray_icon_event(move |tray, event| {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = event
                    {
                        let c = cfg_for_click.get();
                        restore_main_window(tray.app_handle(), c.always_hide_from_taskbar);
                    }
                });

            if let Some(icon) = tray_img {
                tray_builder = tray_builder.icon(icon);
            }
            let _tray = tray_builder.build(app)?;

            // 0. Deferred AI Mic auto-start (off the main thread, strictly after AudioRouter exists)
            if let Some((auto_in, auto_out)) = mic_setup.auto_start_devices() {
                let mic_auto = mic_setup.clone();
                let router_auto = router_setup.clone();
                let cfg_auto = app_settings_setup.clone();
                tauri::async_runtime::spawn(async move {
                    let _ = tokio::task::spawn_blocking(move || {
                        if let Some(ref out_dev) = auto_out {
                            router_auto.release_if_conflicting_with_mic(out_dev);
                        }
                        let c = cfg_auto.get();
                        if c.lock_hw_mic_volume {
                            let _ = get_or_set_physical_mic_volume(
                                auto_in.as_deref(),
                                Some(c.hw_mic_target_pct),
                                false,
                            );
                        }
                        if let Err(e) = mic_auto.start(auto_in, auto_out) {
                            eprintln!("[StreamerKit] Deferred AI Mic auto-start failed: {e}");
                        }
                    })
                    .await;
                });
            }

            // 1. Start local OBS HTTP + WebSocket Overlay Server
            let server_state = OverlayServerState {
                chat: chat.clone(),
                media: media.clone(),
                router: router_setup.clone(),
                server_port,
            };
            tauri::async_runtime::spawn(async move {
                start_overlay_server(server_state, server_port).await;
            });

            // 2. Bridge Chat broadcast -> spam/blacklist filter -> recent buffer + Tauri events + Unified Bot
            let mut chat_rx = chat.tx.subscribe();
            let handle_chat = handle.clone();
            let chat_recent_ref = chat.clone();
            let bot_chat_ref = bot_setup.clone();
            let media_chat_ref = media.clone();
            let mic_chat_ref = mic_setup.clone();
            tauri::async_runtime::spawn(async move {
                use tokio::sync::broadcast::error::RecvError;
                loop {
                    match chat_rx.recv().await {
                        Ok(msg) => {
                            if chat_recent_ref.is_message_blocked(&msg) {
                                chat_recent_ref.record_blocked();
                                continue;
                            }
                            chat_recent_ref.record_recent(msg.clone());
                            let _ = handle_chat.emit("chat-message", &msg);

                            let np = media_chat_ref
                                .current
                                .lock()
                                .map(|g| g.clone())
                                .unwrap_or_default();
                            let streamer_name = chat_recent_ref
                                .config
                                .lock()
                                .map(|c| c.streamer_name.clone())
                                .unwrap_or_default();
                            let bot_res = if BOT_ENGINE_ACTIVE {
                                bot_chat_ref.handle_chat_message(&msg, &np, &streamer_name)
                            } else {
                                BotProcessResult {
                                    matched: false,
                                    reply: None,
                                    action: None,
                                    redemption_entry: None,
                                    config_changed: false,
                                }
                            };

                            if let Some(action) = bot_res.action {
                                let app_a = handle_chat.clone();
                                let mic_a = mic_chat_ref.clone();
                                let bot_a = bot_chat_ref.clone();
                                tauri::async_runtime::spawn(async move {
                                    if let Err(e) =
                                        execute_bot_action(app_a.clone(), mic_a, bot_a, action)
                                            .await
                                    {
                                        let _ = app_a.emit(
                                            "bot-activity-event",
                                            BotActivityEvent {
                                                kind: "error".into(),
                                                text: format!("Reward action failed: {e}"),
                                                platform: "local".into(),
                                                timestamp: Utc::now().to_rfc3339(),
                                            },
                                        );
                                    }
                                });
                            }

                            if let Some(reply) = bot_res.reply {
                                let _ = handle_chat.emit(
                                    "bot-activity-event",
                                    BotActivityEvent {
                                        kind: "reply".into(),
                                        text: reply.clone(),
                                        platform: msg.platform.clone(),
                                        timestamp: Utc::now().to_rfc3339(),
                                    },
                                );
                                // Strict per-platform reply isolation:
                                // Twitch -> Twitch ONLY | YT Horizontal -> YT Horizontal ONLY | YT Shorts -> YT Shorts ONLY
                                let bot_cfg = bot_chat_ref.get_config();
                                match msg.platform.as_str() {
                                    "twitch" => {
                                        if bot_cfg.auto_reply_twitch
                                            && bot_chat_ref.twitch.is_connected()
                                        {
                                            let tw = bot_chat_ref.twitch.clone();
                                            tauri::async_runtime::spawn(async move {
                                                let _ = tw.send_chat_message(&reply).await;
                                            });
                                        }
                                    }
                                    "yt-h" => {
                                        if bot_cfg.auto_reply_youtube
                                            && bot_chat_ref.youtube.is_connected()
                                        {
                                            let yt = bot_chat_ref.youtube.clone();
                                            let url = chat_recent_ref
                                                .config
                                                .lock()
                                                .map(|c| c.yt_horizontal_url.clone())
                                                .unwrap_or_default();
                                            let app_yt = handle_chat.clone();
                                            tauri::async_runtime::spawn(async move {
                                                let _ =
                                                    yt.send_chat_message("yt-h", &url, &reply).await;
                                                let _ = app_yt.emit("bot-updated", ());
                                            });
                                        }
                                    }
                                    "yt-v" => {
                                        if bot_cfg.auto_reply_youtube
                                            && bot_chat_ref.youtube.is_connected()
                                        {
                                            let yt = bot_chat_ref.youtube.clone();
                                            let url = chat_recent_ref
                                                .config
                                                .lock()
                                                .map(|c| c.yt_vertical_url.clone())
                                                .unwrap_or_default();
                                            let app_yt = handle_chat.clone();
                                            tauri::async_runtime::spawn(async move {
                                                let _ =
                                                    yt.send_chat_message("yt-v", &url, &reply).await;
                                                let _ = app_yt.emit("bot-updated", ());
                                            });
                                        }
                                    }
                                    _ => {}
                                }
                            }

                            if bot_res.config_changed || bot_res.redemption_entry.is_some() {
                                let _ = handle_chat.emit("bot-updated", ());
                            }
                        }
                        Err(RecvError::Lagged(skipped)) => {
                            eprintln!("[StreamerKit] Chat bridge lagged by {skipped} messages; continuing.");
                            continue;
                        }
                        Err(RecvError::Closed) => break,
                    }
                }
            });

            // 2b. Unified Bot Smart Timer Loop (10s) + Batched Loyalty Flush (30s) + Twitch EventSub Listener
            {
                let bot_bg = bot_setup.clone();
                let media_bg = media.clone();
                let chat_bg = chat.clone();
                let handle_bg = handle.clone();
                tauri::async_runtime::spawn(async move {
                    let mut ticks: u64 = 0;
                    loop {
                        tokio::time::sleep(std::time::Duration::from_secs(10)).await;
                        if bot_bg.shutdown.load(Ordering::Relaxed) {
                            break;
                        }
                        ticks = ticks.wrapping_add(1);
                        if !BOT_ENGINE_ACTIVE {
                            // Bot panel hidden: no timers, no loyalty accrual.
                            continue;
                        }
                        let np = media_bg
                            .current
                            .lock()
                            .map(|g| g.clone())
                            .unwrap_or_default();
                        if let Some((timer_msg, targets)) = bot_bg.poll_due_timer(&np) {
                            let bot_cfg = bot_bg.get_config();
                            let (yt_h_url, yt_v_url) = chat_bg
                                .config
                                .lock()
                                .map(|c| (c.yt_horizontal_url.clone(), c.yt_vertical_url.clone()))
                                .unwrap_or_default();

                            for target in targets {
                                let _ = handle_bg.emit(
                                    "bot-activity-event",
                                    BotActivityEvent {
                                        kind: "timer".into(),
                                        text: timer_msg.clone(),
                                        platform: target.clone(),
                                        timestamp: Utc::now().to_rfc3339(),
                                    },
                                );
                                match target.as_str() {
                                    "twitch" => {
                                        if bot_cfg.auto_reply_twitch
                                            && bot_bg.twitch.is_connected()
                                        {
                                            let _ =
                                                bot_bg.twitch.send_chat_message(&timer_msg).await;
                                        }
                                    }
                                    "yt-h" => {
                                        if bot_cfg.auto_reply_youtube
                                            && bot_bg.youtube.is_connected()
                                        {
                                            let _ = bot_bg
                                                .youtube
                                                .send_chat_message("yt-h", &yt_h_url, &timer_msg)
                                                .await;
                                            let _ = handle_bg.emit("bot-updated", ());
                                        }
                                    }
                                    "yt-v" => {
                                        if bot_cfg.auto_reply_youtube
                                            && bot_bg.youtube.is_connected()
                                        {
                                            let _ = bot_bg
                                                .youtube
                                                .send_chat_message("yt-v", &yt_v_url, &timer_msg)
                                                .await;
                                            let _ = handle_bg.emit("bot-updated", ());
                                        }
                                    }
                                    _ => {}
                                }
                            }
                        }
                        if ticks % 3 == 0 {
                            bot_bg.flush_loyalty_if_dirty();
                        }
                    }
                });

                ensure_twitch_eventsub_running(
                    handle.clone(),
                    bot_setup.clone(),
                    mic_setup.clone(),
                    media.clone(),
                );
            }

            // 3. Bridge Media broadcast -> Tauri events
            let mut media_rx = media.tx.subscribe();
            let handle_media = handle.clone();
            tauri::async_runtime::spawn(async move {
                use tokio::sync::broadcast::error::RecvError;
                loop {
                    match media_rx.recv().await {
                        Ok(info) => {
                            let _ = handle_media.emit("media-update", &info);
                        }
                        Err(RecvError::Lagged(_)) => continue,
                        Err(RecvError::Closed) => break,
                    }
                }
            });

            // 4. Physical PnP Mic Volume Watchdog (runs COM enumeration in spawn_blocking so Tokio worker never stalls!)
            let cfg_watchdog = app_settings_setup.clone();
            let mic_watchdog = mic_setup.clone();
            tauri::async_runtime::spawn(async move {
                loop {
                    let c = cfg_watchdog.get();
                    if c.lock_hw_mic_volume {
                        let sel_in = mic_watchdog.get_profile().selected_input;
                        let target_pct = c.hw_mic_target_pct;
                        let _ = tokio::task::spawn_blocking(move || {
                            let pref = if sel_in.is_empty() {
                                None
                            } else {
                                Some(sel_in.as_str())
                            };
                            let _ = get_or_set_physical_mic_volume(pref, Some(target_pct), false);
                        })
                        .await;
                    }
                    tokio::time::sleep(std::time::Duration::from_secs(2)).await;
                }
            });

            // 5. Ghost HUD Cursor-Proximity Auto-Dodge Monitor (works even while WS_EX_TRANSPARENT click-through is locked!)
            #[cfg(windows)]
            {
                let handle_dodge = handle.clone();
                let chat_dodge = chat.clone();
                tauri::async_runtime::spawn(async move {
                    use windows::Win32::Foundation::{HWND, POINT, RECT};
                    use windows::Win32::UI::WindowsAndMessaging::{GetCursorPos, GetWindowRect};

                    loop {
                        tokio::time::sleep(std::time::Duration::from_millis(65)).await;
                        let dodge_enabled = chat_dodge
                            .config
                            .lock()
                            .map(|c| c.mouse_dodge_enabled)
                            .unwrap_or(true);
                        let (vis, locked, prev_hover) = chat_dodge
                            .overlay_state
                            .lock()
                            .map(|o| (o.visible, o.clickthrough, o.cursor_hovering))
                            .unwrap_or((false, false, false));

                        if !vis || !locked || !dodge_enabled {
                            if prev_hover {
                                if let Ok(mut ov) = chat_dodge.overlay_state.lock() {
                                    ov.cursor_hovering = false;
                                }
                                sync_and_emit_overlay_state(&handle_dodge, &chat_dodge);
                            }
                            continue;
                        }

                        let mut is_inside = false;
                        if let Some(win) = handle_dodge.get_webview_window("chat-overlay") {
                            if let Ok(raw) = win.hwnd() {
                                let hwnd = HWND(raw.0 as *mut core::ffi::c_void);
                                let mut pt = POINT::default();
                                let mut rect = RECT::default();
                                unsafe {
                                    if GetCursorPos(&mut pt).is_ok()
                                        && GetWindowRect(hwnd, &mut rect).is_ok()
                                    {
                                        is_inside = pt.x >= rect.left
                                            && pt.x <= rect.right
                                            && pt.y >= rect.top
                                            && pt.y <= rect.bottom;
                                    }
                                }
                            }
                        }

                        if is_inside != prev_hover {
                            if let Ok(mut ov) = chat_dodge.overlay_state.lock() {
                                ov.cursor_hovering = is_inside;
                            }
                            sync_and_emit_overlay_state(&handle_dodge, &chat_dodge);
                        }
                    }
                });
            }

            // 6. Anti-Cheat-Safe OS Global Hotkeys (Win32 RegisterHotKey — zero keyboard hooks, 100% Vanguard/VAC/EAC safe)
            #[cfg(windows)]
            {
                let handle_hk = handle.clone();
                let chat_hk = chat.clone();
                let mic_hk = mic_setup.clone();
                let router_hk = router_setup.clone();
                let cfg_hk = app_settings_setup.clone();
                let sm_hk = sm_active_setup.clone();
                let dt_hk = disc_toggled_setup.clone();
                let dr_hk = disc_running_setup.clone();
                let br_hk = bcast_running_setup.clone();
                std::thread::spawn(move || {
                    use windows::Win32::UI::Input::KeyboardAndMouse::{
                        RegisterHotKey, UnregisterHotKey, MOD_ALT, MOD_NOREPEAT,
                    };
                    use windows::Win32::UI::WindowsAndMessaging::{
                        PeekMessageW, MSG, PM_REMOVE, WM_HOTKEY,
                    };

                    const HK_PEEK: i32 = 9101; // Alt + C
                    const HK_LOCK: i32 = 9102; // Alt + L
                    const HK_SHOW: i32 = 9103; // Alt + G
                    const HK_MUTE: i32 = 9104; // Alt + M
                    const HK_STREAMER: i32 = 9105; // Alt + S

                    let mut registered_ids: Vec<i32> = Vec::new();
                    let mut was_enabled = false;
                    let hotkey_defs: [(i32, u32, &str); 5] = [
                        (HK_PEEK, 0x43, "Alt+C (Peek Chat)"),
                        (HK_LOCK, 0x4C, "Alt+L (Lock HUD)"),
                        (HK_SHOW, 0x47, "Alt+G (Toggle HUD)"),
                        (HK_MUTE, 0x4D, "Alt+M (Mute Mic)"),
                        (HK_STREAMER, 0x53, "Alt+S (Streamer Mode)"),
                    ];
                    loop {
                        let want_enabled = chat_hk
                            .config
                            .lock()
                            .map(|c| c.hotkeys_enabled)
                            .unwrap_or(true);

                        unsafe {
                            if want_enabled && !was_enabled {
                                let mods = MOD_ALT | MOD_NOREPEAT;
                                for &(id, vk, label) in &hotkey_defs {
                                    if RegisterHotKey(None, id, mods, vk).is_ok() {
                                        registered_ids.push(id);
                                    } else {
                                        eprintln!(
                                            "[StreamerKit] Global hotkey {label} could not be registered (already used by another app)."
                                        );
                                    }
                                }
                                was_enabled = true;
                            } else if !want_enabled && was_enabled {
                                for id in registered_ids.drain(..) {
                                    let _ = UnregisterHotKey(None, id);
                                }
                                was_enabled = false;
                            }

                            let mut msg = MSG::default();
                            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                                if msg.message == WM_HOTKEY {
                                    let h = handle_hk.clone();
                                    let c = chat_hk.clone();
                                    let m = mic_hk.clone();
                                    match msg.wParam.0 as i32 {
                                        HK_PEEK => {
                                            let _ = handle_hk.run_on_main_thread(move || {
                                                let _ = trigger_peek_internal(&h, &c);
                                            });
                                        }
                                        HK_LOCK => {
                                            let _ = handle_hk.run_on_main_thread(move || {
                                                let cur_lock = c
                                                    .overlay_state
                                                    .lock()
                                                    .map(|o| o.clickthrough)
                                                    .unwrap_or(false);
                                                let _ = apply_overlay_clickthrough_internal(
                                                    &h,
                                                    &c,
                                                    !cur_lock,
                                                );
                                            });
                                        }
                                        HK_SHOW => {
                                            let _ = handle_hk.run_on_main_thread(move || {
                                                let cur_vis = c
                                                    .overlay_state
                                                    .lock()
                                                    .map(|o| o.visible)
                                                    .unwrap_or(false);
                                                let _ = apply_overlay_visibility_internal(
                                                    &h,
                                                    &c,
                                                    !cur_vis,
                                                );
                                            });
                                        }
                                        HK_MUTE => {
                                            let next_muted = !m.is_muted();
                                            m.set_muted(next_muted);
                                            let _ = h.emit("mic-mute-changed", next_muted);
                                        }
                                        HK_STREAMER => {
                                            let r = router_hk.clone();
                                            let s = cfg_hk.clone();
                                            let sm = sm_hk.clone();
                                            let dt = dt_hk.clone();
                                            let dr = dr_hk.clone();
                                            let br = br_hk.clone();
                                            let next = !sm.load(Ordering::SeqCst);
                                            tauri::async_runtime::spawn(async move {
                                                // Brief pause so physical Alt+S is released before SendInput sends Discord combo
                                                tokio::time::sleep(std::time::Duration::from_millis(140)).await;
                                                let _ = apply_streamer_mode_internal(
                                                    h, m, r, c, s, sm, dt, dr, br, next, "Alt+S",
                                                )
                                                .await;
                                            });
                                        }
                                        _ => {}
                                    }
                                }
                            }
                        }

                        std::thread::sleep(std::time::Duration::from_millis(55));
                    }
                });
            }

            // 7. Non-Destructive Latency Guard, USB Hardware Fault Reconnect & Discord/OBS/Meld Watchdog
            {
                let handle_rec = handle.clone();
                let mic_rec = mic_setup.clone();
                let router_rec = router_setup.clone();
                let chat_rec = chat.clone();
                let cfg_rec = app_settings_setup.clone();
                let sm_rec = sm_active_setup.clone();
                let dt_rec = disc_toggled_setup.clone();
                let dr_rec = disc_running_setup.clone();
                let br_rec = bcast_running_setup.clone();

                tauri::async_runtime::spawn(async move {
                    const POLL_MS: i64 = 500;
                    let mut tick_counter: u64 = 0;
                    let mut pending_recovery = false;
                    let mut pending_reason = String::new();
                    let mut last_emitted_wait = String::new();
                    let mut last_device_fingerprint: Option<Vec<String>> = None;
                    let mut prev_broadcast_running = false;
                    let mut auto_enabled_by_broadcast = false;
                    let mut late_discord_ticks: u32 = 0;

                    loop {
                        // Measure wall-clock jump STRICTLY across the sleep itself so blocking `.await`
                        // calls (COM enumeration / EnumProcesses) can NEVER false-trigger a wake event!
                        let sleep_start_ms = Utc::now().timestamp_millis();
                        tokio::time::sleep(std::time::Duration::from_millis(POLL_MS as u64)).await;
                        let sleep_elapsed_ms = Utc::now().timestamp_millis() - sleep_start_ms;
                        tick_counter = tick_counter.wrapping_add(1);

                        // A. Genuine Windows Sleep/Wake -> NON-DESTRUCTIVE live buffer flush ONLY!
                        // Never tears down or shuts off a live mic; simply sheds stale queued audio
                        // and re-enforces the 80% hardware mic level so zero 1s-2s delay can persist.
                        if mic::detect_sleep_wake_jump(sleep_elapsed_ms, POLL_MS) {
                            mic_rec.flush_live_buffers();
                            let m_wake = mic_rec.clone();
                            let c_wake = cfg_rec.clone();
                            let _ = tokio::task::spawn_blocking(move || {
                                let app_c = c_wake.get();
                                if app_c.lock_hw_mic_volume {
                                    let sel_in = m_wake.get_profile().selected_input;
                                    let pref = if sel_in.is_empty() {
                                        None
                                    } else {
                                        Some(sel_in.as_str())
                                    };
                                    let _ = get_or_set_physical_mic_volume(
                                        pref,
                                        Some(app_c.hw_mic_target_pct),
                                        false,
                                    );
                                }
                            })
                            .await;
                            let _ = handle_rec.emit("audio-devices-changed", ());
                        }

                        let auto_recover = cfg_rec.get().auto_recover_audio;

                        // B. Genuine CPAL hardware stream disconnect ONLY (e.g. physical USB mic unplugged).
                        // Never tears down a working mic on timers, CPU spikes, or sleep/wake!
                        if let Some(fault) = mic_rec.take_stream_fault() {
                            if auto_recover && mic_rec.wants_running() {
                                let m_stop = mic_rec.clone();
                                let f_clone = fault.clone();
                                let _ = tokio::task::spawn_blocking(move || {
                                    m_stop.stop_for_recovery(&f_clone);
                                })
                                .await;
                                pending_recovery = true;
                                pending_reason = fault.clone();
                                last_emitted_wait.clear();
                                let _ = handle_rec.emit(
                                    "audio-recovery-event",
                                    AudioRecoveryEvent {
                                        kind: "recovering".into(),
                                        message: format!("{fault} — waiting for device reconnect..."),
                                        timestamp: Utc::now().to_rfc3339(),
                                        recovery_count: mic_rec.recovery_count(),
                                    },
                                );
                            } else if mic_rec.is_running() || mic_rec.wants_running() {
                                let m_fault = mic_rec.clone();
                                let f_clone = fault.clone();
                                let _ = tokio::task::spawn_blocking(move || {
                                    m_fault.mark_stream_faulted(&f_clone);
                                })
                                .await;
                                let _ = handle_rec.emit(
                                    "audio-recovery-event",
                                    AudioRecoveryEvent {
                                        kind: "failed".into(),
                                        message: format!(
                                            "{fault} — click Resync or Start Mic to reconnect."
                                        ),
                                        timestamp: Utc::now().to_rfc3339(),
                                        recovery_count: mic_rec.recovery_count(),
                                    },
                                );
                            }
                        }

                        // C. Retry loop ONLY after a confirmed hardware disconnect fault (every 2.0s)
                        if !auto_recover {
                            pending_recovery = false;
                            pending_reason.clear();
                            last_emitted_wait.clear();
                            if mic_rec.is_recovering() {
                                mic_rec.mark_recovering(false, Some("Stopped"));
                            }
                        } else if tick_counter % 4 == 0 && pending_recovery && mic_rec.wants_running()
                        {
                            if pending_reason.is_empty() {
                                pending_reason = "USB device reconnect".into();
                            }
                            let m_try = mic_rec.clone();
                            let r_try = router_rec.clone();
                            let c_try = cfg_rec.clone();
                            let reason_try = pending_reason.clone();
                            let try_res = tokio::task::spawn_blocking(move || {
                                let (_, req_out) = m_try.requested_devices();
                                if let Some(ref out_dev) = req_out {
                                    r_try.release_if_conflicting_with_mic(out_dev);
                                }
                                let res = m_try.attempt_auto_recovery(&reason_try);
                                if res.is_ok() {
                                    let app_c = c_try.get();
                                    if app_c.lock_hw_mic_volume {
                                        let sel_in = m_try.get_profile().selected_input;
                                        let pref = if sel_in.is_empty() {
                                            None
                                        } else {
                                            Some(sel_in.as_str())
                                        };
                                        let _ = get_or_set_physical_mic_volume(
                                            pref,
                                            Some(app_c.hw_mic_target_pct),
                                            false,
                                        );
                                    }
                                }
                                res
                            })
                            .await;

                            if let Ok(Ok(msg)) = try_res {
                                pending_recovery = false;
                                pending_reason.clear();
                                last_emitted_wait.clear();
                                let _ = handle_rec.emit("audio-devices-changed", ());
                                let _ = handle_rec.emit(
                                    "audio-recovery-event",
                                    AudioRecoveryEvent {
                                        kind: "recovered".into(),
                                        message: msg,
                                        timestamp: Utc::now().to_rfc3339(),
                                        recovery_count: mic_rec.recovery_count(),
                                    },
                                );
                            } else if let Ok(Err(wait_msg)) = try_res {
                                if wait_msg != last_emitted_wait && mic_rec.wants_running() {
                                    last_emitted_wait = wait_msg.clone();
                                    let _ = handle_rec.emit(
                                        "audio-recovery-event",
                                        AudioRecoveryEvent {
                                            kind: "recovering".into(),
                                            message: wait_msg,
                                            timestamp: Utc::now().to_rfc3339(),
                                            recovery_count: mic_rec.recovery_count(),
                                        },
                                    );
                                }
                            }
                        } else if !mic_rec.wants_running() {
                            pending_recovery = false;
                            pending_reason.clear();
                            last_emitted_wait.clear();
                        }

                        // D. Periodic USB device topology refresh (every 6s) so UI dropdowns update automatically
                        if tick_counter % 12 == 0 {
                            let fp_res = tokio::task::spawn_blocking(|| {
                                let mut names: Vec<String> = MicEngine::list_input_devices()
                                    .into_iter()
                                    .map(|d| format!("in:{}", d.name))
                                    .chain(
                                        MicEngine::list_output_devices()
                                            .into_iter()
                                            .map(|d| format!("out:{}", d.name)),
                                    )
                                    .collect();
                                names.sort();
                                names
                            })
                            .await;

                            if let Ok(fp) = fp_res {
                                if let Some(ref prev_fp) = last_device_fingerprint {
                                    if *prev_fp != fp {
                                        let _ = handle_rec.emit("audio-devices-changed", ());
                                    }
                                }
                                last_device_fingerprint = Some(fp);
                            }
                        }
                        // F. Periodic Discord / OBS / Meld Studio detection (every 2s)
                        if tick_counter % 4 == 0 {
                            if let Ok((disc_run, bcast_run)) =
                                tokio::task::spawn_blocking(detect_streaming_processes).await
                            {
                                dr_rec.store(disc_run, Ordering::Relaxed);
                                br_rec.store(bcast_run, Ordering::Relaxed);

                                let app_c = cfg_rec.get();
                                let sm_on = sm_rec.load(Ordering::SeqCst);

                                // If Discord closes while Streamer Mode is active, clear sync flag so reopening re-syncs
                                if !disc_run {
                                    dt_rec.store(false, Ordering::SeqCst);
                                    late_discord_ticks = 0;
                                } else if sm_on
                                    && app_c.streamer_mode_discord_sync
                                    && !dt_rec.load(Ordering::SeqCst)
                                {
                                    // Discord opened while Streamer Mode was already ON: wait 1 poll (~2s) for Discord UI to initialize, then trigger keybind once
                                    late_discord_ticks = late_discord_ticks.saturating_add(1);
                                    if late_discord_ticks >= 2 {
                                        late_discord_ticks = 0;
                                        let hk = app_c.streamer_mode_discord_hotkey.clone();
                                        let ok = tokio::task::spawn_blocking(move || {
                                            send_discord_streamer_keybind(&hk)
                                        })
                                        .await
                                        .ok()
                                        .and_then(|r| r.ok())
                                        .is_some();
                                        if ok {
                                            dt_rec.store(true, Ordering::SeqCst);
                                            let _ = handle_rec.emit(
                                                "streamer-mode-changed",
                                                StreamerModeStatus {
                                                    active: true,
                                                    discord_running: true,
                                                    broadcast_app_running: bcast_run,
                                                    discord_sync_enabled: true,
                                                    discord_synced: true,
                                                    discord_hotkey: app_c
                                                        .streamer_mode_discord_hotkey
                                                        .clone(),
                                                    message: "Discord opened — Streamer Mode synced automatically".into(),
                                                },
                                            );
                                        }
                                    }
                                } else {
                                    late_discord_ticks = 0;
                                }

                                // Optional: auto-enable Streamer Mode when OBS / Meld Studio launches (only on state transitions)
                                if app_c.streamer_mode_auto_detect_obs_meld {
                                    if bcast_run && !prev_broadcast_running && !sm_on {
                                        auto_enabled_by_broadcast = true;
                                        let _ = apply_streamer_mode_internal(
                                            handle_rec.clone(),
                                            mic_rec.clone(),
                                            router_rec.clone(),
                                            chat_rec.clone(),
                                            cfg_rec.clone(),
                                            sm_rec.clone(),
                                            dt_rec.clone(),
                                            dr_rec.clone(),
                                            br_rec.clone(),
                                            true,
                                            "OBS/Meld detected",
                                        )
                                        .await;
                                    } else if !bcast_run
                                        && prev_broadcast_running
                                        && sm_on
                                        && auto_enabled_by_broadcast
                                    {
                                        auto_enabled_by_broadcast = false;
                                        let _ = apply_streamer_mode_internal(
                                            handle_rec.clone(),
                                            mic_rec.clone(),
                                            router_rec.clone(),
                                            chat_rec.clone(),
                                            cfg_rec.clone(),
                                            sm_rec.clone(),
                                            dt_rec.clone(),
                                            dr_rec.clone(),
                                            br_rec.clone(),
                                            false,
                                            "OBS/Meld closed",
                                        )
                                        .await;
                                    }
                                } else {
                                    auto_enabled_by_broadcast = false;
                                }
                                prev_broadcast_running = bcast_run;
                            }
                        }
                    }
                });
            }

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_app_settings,
            update_app_settings,
            get_app_version_info,
            check_for_updates,
            install_release_version,
            get_hw_mic_status,
            set_hw_mic_volume,
            hide_main_to_tray,
            get_mic_presets,
            get_mic_profile,
            save_mic_profile_prefs,
            save_custom_mic_preset,
            get_mic_settings,
            update_mic_settings,
            apply_mic_preset,
            start_mic_test_record,
            stop_mic_test_record,
            toggle_mic_test_playback,
            list_audio_devices,
            start_mic_engine,
            stop_mic_engine,
            reset_mic_latency_stats,
            resync_audio_engines,
            get_mic_meters,
            toggle_mic_mute,
            set_mic_muted,
            get_flight_check,
            get_streamer_mode_status,
            set_streamer_mode,
            toggle_streamer_mode,
            send_discord_keybind_after_delay,
            get_router_state_instant,
            refresh_audio_router,
            get_router_meters,
            update_router_strip,
            assign_router_app,
            update_router_master,
            auto_setup_obs_audio,
            get_router_audio_urls,
            set_router_stream_cable,
            rename_stream_cable_windows,
            install_bundled_stream_driver,
            repair_virtual_cable_audio,
            open_sound_control_panel,
            open_external_link,
            get_chat_config,
            update_chat_config,
            get_chat_status,
            get_chat_overlay_state,
            get_recent_chat_messages,
            clear_chat_messages,
            connect_chats,
            disconnect_chats,
            send_test_chat_messages,
            set_chat_overlay_visible,
            set_chat_overlay_clickthrough,
            trigger_chat_peek,
            get_now_playing,
            get_media_config,
            update_media_config,
            set_media_filter,
            get_overlay_urls,
            get_bot_snapshot,
            update_bot_config,
            save_bot_obs_password,
            simulate_bot_chat,
            trigger_bot_reward_test,
            adjust_viewer_points,
            reset_bot_counters,
            get_twitch_auth_status,
            twitch_start_device_auth,
            twitch_poll_device_auth,
            twitch_disconnect,
            twitch_get_channel_info,
            twitch_search_categories,
            twitch_update_channel_info,
            twitch_list_custom_rewards,
            twitch_sync_reward,
            twitch_import_rewards,
            twitch_delete_reward,
            twitch_send_test_message,
            get_youtube_auth_status,
            youtube_connect_oauth,
            youtube_disconnect,
            youtube_list_broadcasts,
            youtube_update_broadcast,
            youtube_send_test_message,
            export_full_backup,
            import_full_backup,
            save_backup_to_folder,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Streamer Kit");
}
