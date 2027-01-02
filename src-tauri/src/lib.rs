mod chat;
mod media;
mod mic;
mod router;
mod server;
mod settings;
mod sha256;
mod tray_icon;
mod updater;

use chat::{ChatAggregator, ChatConfig, ChatMessage, ChatOverlayState, ChatStatus};
use chrono::Utc;
use media::{MediaConfig, MediaMonitor, NowPlayingInfo};
use mic::{
    AudioDeviceInfo, MicDspSettings, MicEngine, MicMeterSnapshot, PersistedMicProfile,
    SonarMicPreset,
};
use router::{
    cable::{
        is_mic_virtual_cable_name, open_url_in_browser, open_windows_sound_panel,
        rename_mic_cable_endpoints, rename_virtual_cable_endpoints, repair_virtual_cable_sync,
        run_bundled_driver_provisioner, run_bundled_mic_driver_provisioner,
    },
    obs::auto_configure_obs,
    AudioRouter, RouterMeterSnapshot, RouterState, StripConfig,
};
use server::{start_overlay_server, OverlayServerState};
use settings::{
    apply_linux_output_boost, detect_streaming_processes, get_or_set_physical_mic_volume,
    parse_backup_json, send_discord_streamer_keybind, unlock_linux_hardware_alsa_amp,
    write_backup_to_folder, AppGlobalSettings, AppSettingsManager, FullBackupBundle, HwMicStatus,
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
    menu::{Menu, MenuItem, PredefinedMenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    AppHandle, Emitter, Manager, State, WindowEvent,
};

pub struct AppState {
    pub mic: Arc<MicEngine>,
    pub router: Arc<AudioRouter>,
    pub chat: Arc<ChatAggregator>,
    pub media: Arc<MediaMonitor>,
    pub app_settings: Arc<AppSettingsManager>,
    pub streamer_mode_active: Arc<AtomicBool>,
    pub discord_toggled_by_us: Arc<AtomicBool>,
    pub discord_running_cached: Arc<AtomicBool>,
    pub broadcast_app_running_cached: Arc<AtomicBool>,
    pub server_port: u16,
}

/// Pure guard for Linux GTK3/tao-0.38.0: `WindowRequest::CursorIgnoreEvents(true)`
/// unwraps `gtk_window.window()` which is `None` while a window is hidden/unrealized.
/// Only allow `ignore = true` when the window is currently visible; `ignore = false`
/// is always safe.
#[cfg(any(target_os = "linux", test))]
fn should_apply_linux_cursor_ignore(ignore: bool, is_visible: bool) -> bool {
    !ignore || is_visible
}

/// Returns `(pre_provision_delay_ms, post_provision_settle_ms, post_boot_resync_delay_ms)`
/// for Linux startup sequencing.
/// - On `--autostart` (PC boot), waits 3 s for PipeWire/WirePlumber/USB profiles to settle,
///   provisions virtual devices, waits 500 ms for WirePlumber links, starts the mic, and runs
///   one silent post-boot resync 4 s later if still running.
/// - On manual launch, skips the boot delay and extra resync (instant launch), while still
///   provisioning strictly BEFORE mic auto-start with a 300 ms link settle.
#[cfg(any(target_os = "linux", test))]
fn linux_startup_settle_ms(is_autostart: bool) -> (u64, u64, u64) {
    if is_autostart {
        (3_000, 500, 4_000)
    } else {
        (0, 300, 0)
    }
}

fn set_ignore_cursor_events_safe(win: &tauri::WebviewWindow, ignore: bool) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    {
        let visible = win.is_visible().unwrap_or(false);
        if !should_apply_linux_cursor_ignore(ignore, visible) {
            return Ok(());
        }
    }
    win.set_ignore_cursor_events(ignore).map_err(|e| e.to_string())
}

/// Pure guard for Linux `chat-overlay` repaint requests: only allow repaints from
/// `chat-overlay` or `main` while the overlay window is visible (never touch hidden
/// unrealized GTK surfaces).
#[cfg(any(target_os = "linux", test))]
fn should_repaint_linux_chat_overlay(caller_label: &str, overlay_visible: bool) -> bool {
    overlay_visible && matches!(caller_label, "chat-overlay" | "main")
}

/// Default Linux WebKitGTK / NVIDIA Wayland environment overrides applied BEFORE
/// GTK or WebKit initializes so transparent overlay windows never retain stale
/// DMA-BUF or accelerated compositing frames (`tauri#12800` / `tauri#14924`).
#[cfg(any(target_os = "linux", test))]
const LINUX_WEBKIT_ENV_DEFAULTS: [(&str, &str); 3] = [
    ("WEBKIT_DISABLE_DMABUF_RENDERER", "1"),
    ("WEBKIT_DISABLE_COMPOSITING_MODE", "1"),
    ("__NV_DISABLE_EXPLICIT_SYNC", "1"),
];

/// Pure helper returning only those Linux WebKit startup env defaults that are not
/// already explicitly supplied by the user's environment.
#[cfg(any(target_os = "linux", test))]
fn select_missing_linux_webkit_env_defaults<'a, F>(is_set: F) -> Vec<(&'a str, &'a str)>
where
    F: Fn(&str) -> bool,
{
    LINUX_WEBKIT_ENV_DEFAULTS
        .iter()
        .copied()
        .filter(|(k, _)| !is_set(k))
        .collect()
}

/// Applies safe Linux WebKitGTK rendering defaults before Tauri/GTK starts,
/// preserving any explicit overrides already set in the process environment.
#[cfg(target_os = "linux")]
pub fn apply_linux_webkit_env_defaults() {
    for (key, value) in select_missing_linux_webkit_env_defaults(|k| std::env::var_os(k).is_some())
    {
        std::env::set_var(key, value);
    }
}

/// Linux GTK3/WebKitGTK transparent overlay hardening:
/// - Explicitly binds the screen's RGBA visual on `GtkApplicationWindow` so alpha `0.0`
///   clears cleanly under KDE/Wayland compositors.
/// - Disables accelerated compositing on `chat-overlay` and attaches `CAIRO_OPERATOR_CLEAR`
///   pre-draw hooks on both the `GtkApplicationWindow` and `WebKitWebView` so every frame
///   wipes previous transparent pixels to `rgba(0,0,0,0)` before new chat rows paint.
#[cfg(target_os = "linux")]
fn configure_linux_chat_overlay_transparency(win: &tauri::WebviewWindow) {
    if let Ok(gtk_win) = win.gtk_window() {
        use gtk::prelude::WidgetExt;
        if let Some(screen) = gtk_win.screen() {
            if let Some(visual) = screen.rgba_visual() {
                gtk_win.set_visual(Some(&visual));
            }
        }
        gtk_win.set_app_paintable(true);
        gtk_win.connect_draw(|_, cr| {
            if cr.save().is_ok() {
                cr.set_operator(gtk::cairo::Operator::Clear);
                let _ = cr.paint();
                let _ = cr.restore();
            }
            gtk::glib::Propagation::Proceed
        });
    }

    let _ = win.with_webview(|webview| {
        let wv = webview.inner();
        {
            use webkit2gtk::{HardwareAccelerationPolicy, SettingsExt, WebViewExt};
            wv.set_background_color(&gtk::gdk::RGBA::new(0.0, 0.0, 0.0, 0.0));
            if let Some(settings) = wv.settings() {
                settings.set_hardware_acceleration_policy(HardwareAccelerationPolicy::Never);
            }
        }
        {
            use gtk::prelude::WidgetExt;
            wv.set_app_paintable(true);
            wv.connect_draw(|_, cr| {
                if cr.save().is_ok() {
                    cr.set_operator(gtk::cairo::Operator::Clear);
                    let _ = cr.paint();
                    let _ = cr.restore();
                }
                gtk::glib::Propagation::Proceed
            });
        }
    });
}

/// Forces a full-surface backing-store invalidation and GTK3 redraw on `chat-overlay`
/// (strictly guarded by visibility) so WebKitGTK/GDK cannot retain stale text or emote
/// pixels from previous transparent frames.
#[cfg(target_os = "linux")]
fn queue_chat_overlay_redraw_linux(win: &tauri::WebviewWindow) {
    if !win.is_visible().unwrap_or(false) {
        return;
    }
    let _ = win.with_webview(|webview| {
        let wv = webview.inner();
        {
            use webkit2gtk::WebViewExt;
            // Nudge WebKit's cached RGBA so it marks the entire transparent backing
            // store dirty instead of early-returning on unchanged `rgba(0,0,0,0)`.
            wv.set_background_color(&gtk::gdk::RGBA::new(0.0, 0.0, 0.0, 0.004));
            wv.set_background_color(&gtk::gdk::RGBA::new(0.0, 0.0, 0.0, 0.0));
        }
        {
            use gtk::prelude::WidgetExt;
            if let Some(gdk_win) = wv.window() {
                gdk_win.invalidate_rect(None, true);
            }
            wv.queue_draw();
        }
    });
    if let Ok(gtk_win) = win.gtk_window() {
        use gtk::prelude::WidgetExt;
        if let Some(gdk_win) = gtk_win.window() {
            gdk_win.invalidate_rect(None, true);
        }
        gtk_win.queue_draw();
    }
}

#[cfg(target_os = "linux")]
fn hide_window_linux_safe(app: &AppHandle, label: &str, delay_ms: u64) {
    let app_handle = app.clone();
    let label_owned = label.to_string();
    std::thread::spawn(move || {
        if delay_ms > 0 {
            std::thread::sleep(std::time::Duration::from_millis(delay_ms));
        }
        let h = app_handle.clone();
        let _ = app_handle.run_on_main_thread(move || {
            if let Some(win) = h.get_webview_window(&label_owned) {
                // Remove from KDE/Wayland left Taskbar so the app lives ONLY in the
                // right-side System Tray while hidden, then minimize + hide so
                // Wayland unmaps the toplevel cleanly.
                let _ = win.set_skip_taskbar(true);
                let _ = win.hide();
                let _ = win.minimize();
                let _ = win.hide();
            }
        });
    });
}

#[cfg(target_os = "linux")]
struct LinuxSingleInstanceGuard {
    _file: std::fs::File,
}

/// Lock-acquisition attempts for `acquire_linux_single_instance_lock`.
/// A `--relaunch` child (spawned by the updater via `setsid`) must keep
/// retrying until the OLD process has cleanly exited and released the flock
/// (80 × 100 ms ≈ 8 s); a normal launch fails fast (1 attempt) so a second
/// manual instance exits immediately.
#[cfg(any(target_os = "linux", test))]
fn linux_lock_retry_attempts(is_relaunch: bool) -> u32 {
    if is_relaunch {
        80
    } else {
        1
    }
}

#[cfg(any(target_os = "linux", test))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LinuxShortcutAction {
    ToggleMicMute,
    ToggleStreamerMode,
    ToggleGhostHud,
    LockGhostHud,
    PeekGhostHud,
}

#[cfg(any(target_os = "linux", test))]
fn parse_linux_portal_shortcut_id(id: &str) -> Option<LinuxShortcutAction> {
    match id.trim() {
        "toggle-mic-mute" => Some(LinuxShortcutAction::ToggleMicMute),
        "toggle-streamer-mode" => Some(LinuxShortcutAction::ToggleStreamerMode),
        "toggle-ghost-hud" => Some(LinuxShortcutAction::ToggleGhostHud),
        "lock-ghost-hud" => Some(LinuxShortcutAction::LockGhostHud),
        "peek-ghost-hud" => Some(LinuxShortcutAction::PeekGhostHud),
        _ => None,
    }
}

#[cfg(any(target_os = "linux", test))]
fn xdg_portal_request_path(unique_name: &str, handle_token: &str) -> String {
    let sender = unique_name.trim_start_matches(':').replace('.', "_");
    format!("/org/freedesktop/portal/desktop/request/{sender}/{handle_token}")
}

/// Returns the portal session handle from a `CreateSession` `Response`
/// payload, or `None` when the response is an error or carries no usable
/// (non-blank) `session_handle`. Pure — no D-Bus round-trip required.
#[cfg(target_os = "linux")]
fn linux_portal_session_handle(code: u32, results: &dbus::arg::PropMap) -> Option<String> {
    use dbus::arg::RefArg;
    if code != 0 {
        return None;
    }
    results
        .get("session_handle")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .filter(|s| !s.trim().is_empty())
}

/// Drives Linux global hotkeys (Alt+M/S/G/L/C) through the XDG
/// `org.freedesktop.portal.GlobalShortcuts` portal.
///
/// Returns `true` when the `conn.process` loop ended because the D-Bus
/// channel died, and `false` when setup failed (no session bus, portal
/// missing, or `CreateSession` rejected). The caller retries with backoff,
/// so a portal that is not ready at boot or a transient failure does not
/// permanently disable the hotkeys — crucially, this path is independent
/// of the main window, so Alt+M keeps working while the window is
/// minimized/hidden to the tray (where the in-window keydown fallback in
/// `App.tsx` cannot fire). Dispatch is by shortcut id, never by trigger,
/// so user-reassigned triggers in portal settings still work.
/// Everything fails silently: no session bus or no portal support just
/// means no global hotkeys, no crash.
#[cfg(target_os = "linux")]
fn run_linux_portal_hotkeys(
    handle: AppHandle,
    chat: Arc<ChatAggregator>,
    mic: Arc<MicEngine>,
    router: Arc<AudioRouter>,
    cfg: Arc<AppSettingsManager>,
    sm_active: Arc<AtomicBool>,
    disc_toggled: Arc<AtomicBool>,
    disc_running: Arc<AtomicBool>,
    bcast_running: Arc<AtomicBool>,
) -> bool {
    use dbus::arg::{PropMap, Variant};
    use dbus::blocking::Connection;
    use dbus::message::MatchRule;
    use std::sync::Mutex as StdMutex;
    use std::time::Duration;

    let Ok(conn) = Connection::new_session() else {
        return false;
    };
    let proxy = conn.with_proxy(
        "org.freedesktop.portal.Desktop",
        "/org/freedesktop/portal/desktop",
        Duration::from_secs(5),
    );

    // Register our native .deb app ID with the host portal (best-effort).
    let empty_reg: PropMap = PropMap::new();
    if proxy
        .method_call::<(), _, _, _>(
            "org.freedesktop.host.portal.Registry",
            "Register",
            ("Streamer Kit", empty_reg),
        )
        .is_err()
    {
        let empty_reg2: PropMap = PropMap::new();
        let _ = proxy.method_call::<(), _, _, _>(
            "org.freedesktop.host.portal.Registry",
            "Register",
            ("com.streamerkit.app", empty_reg2),
        );
    }

    let pid = std::process::id();
    let created_session: Arc<StdMutex<Option<String>>> = Arc::new(StdMutex::new(None));
    let expected_req: Arc<StdMutex<Option<String>>> = Arc::new(StdMutex::new(None));
    let mut session_str: Option<String> = None;

    // Up to 3 startup retries (2 s apart) in case xdg-desktop-portal-kde
    // is still starting on --autostart. The expected request path is
    // computed BEFORE CreateSession, so a Response arriving synchronously
    // during method_call already sees path_ok == true.
    for attempt in 0..3 {
        let req_token = format!("sk_cs_{pid}_{attempt}");
        let sess_token = format!("sk_sess_{pid}_{attempt}");
        let pre_req_path = xdg_portal_request_path(&*conn.unique_name(), &req_token);
        if let Ok(mut g) = expected_req.lock() {
            *g = Some(pre_req_path.clone());
        }
        if let Ok(mut g) = created_session.lock() {
            *g = None;
        }
        let cs_cb = created_session.clone();
        let exp_cb = expected_req.clone();
        let mr_resp = MatchRule::new_signal("org.freedesktop.portal.Request", "Response");
        let Ok(resp_tok) = conn.add_match(
            mr_resp,
            move |(code, results): (u32, PropMap), _c, msg| {
                let path_ok = exp_cb
                    .lock()
                    .ok()
                    .and_then(|g| g.clone())
                    .is_some_and(|want| msg.path().as_deref() == Some(want.as_str()));
                if path_ok {
                    if let Some(handle) = linux_portal_session_handle(code, &results) {
                        if let Ok(mut g) = cs_cb.lock() {
                            *g = Some(handle);
                        }
                    }
                }
                true
            },
        ) else {
            break;
        };
        let mut cs_opts: PropMap = PropMap::new();
        cs_opts.insert("handle_token".into(), Variant(Box::new(req_token)));
        cs_opts.insert("session_handle_token".into(), Variant(Box::new(sess_token)));
        if proxy
            .method_call::<(dbus::Path<'static>,), _, _, _>(
                "org.freedesktop.portal.GlobalShortcuts",
                "CreateSession",
                (cs_opts,),
            )
            .is_err()
        {
            let _ = conn.remove_match(resp_tok);
            if attempt < 2 {
                std::thread::sleep(Duration::from_secs(2));
            }
            continue;
        }
        // Fallback: keep expected_req updated after CreateSession returns.
        if let Ok(mut g) = expected_req.lock() {
            *g = Some(pre_req_path.clone());
        }
        for _ in 0..25 {
            let _ = conn.process(Duration::from_millis(200));
            if created_session.lock().ok().and_then(|g| g.clone()).is_some() {
                break;
            }
        }
        let _ = conn.remove_match(resp_tok);
        if let Some(found) = created_session.lock().ok().and_then(|g| g.clone()) {
            session_str = Some(found);
            break;
        }
        if attempt < 2 {
            std::thread::sleep(Duration::from_secs(2));
        }
    }
    let Some(session_str) = session_str else {
        eprintln!("[StreamerKit] Linux GlobalShortcuts portal unavailable; using in-window hotkeys.");
        return false;
    };
    let Ok(session_path) = dbus::Path::new(session_str) else {
        return false;
    };

    let mr_act = MatchRule::new_signal("org.freedesktop.portal.GlobalShortcuts", "Activated");
    let Ok(_act_tok) = conn.add_match(
        mr_act,
        move |(_sess, shortcut_id, _ts, _opts): (
            dbus::Path<'static>,
            String,
            u64,
            PropMap,
        ),
              _c,
              _m| {
            let want_enabled = chat
                .config
                .lock()
                .map(|c| c.hotkeys_enabled)
                .unwrap_or(true);
            if !want_enabled {
                return true;
            }
            let Some(action) = parse_linux_portal_shortcut_id(&shortcut_id) else {
                return true;
            };
            let h = handle.clone();
            let c = chat.clone();
            let m = mic.clone();
            match action {
                LinuxShortcutAction::ToggleMicMute => {
                    let next_muted = !m.is_muted();
                    m.set_muted(next_muted);
                    let _ = h.emit("mic-mute-changed", next_muted);
                }
                LinuxShortcutAction::ToggleStreamerMode => {
                    let r = router.clone();
                    let s = cfg.clone();
                    let sm = sm_active.clone();
                    let dt = disc_toggled.clone();
                    let dr = disc_running.clone();
                    let br = bcast_running.clone();
                    tauri::async_runtime::spawn(async move {
                        let _ = apply_streamer_mode_internal(
                            h, m, r, c, s, sm, dt, dr, br, None, "Alt+S",
                        )
                        .await;
                    });
                }
                LinuxShortcutAction::ToggleGhostHud => {
                    let h_main = h.clone();
                    let _ = h.run_on_main_thread(move || {
                        let cur_vis = c
                            .overlay_state
                            .lock()
                            .map(|o| o.visible)
                            .unwrap_or(false);
                        let _ = apply_overlay_visibility_internal(&h_main, &c, !cur_vis);
                    });
                }
                LinuxShortcutAction::LockGhostHud => {
                    let h_main = h.clone();
                    let _ = h.run_on_main_thread(move || {
                        let cur_lock = c
                            .overlay_state
                            .lock()
                            .map(|o| o.clickthrough)
                            .unwrap_or(false);
                        let _ = apply_overlay_clickthrough_internal(&h_main, &c, !cur_lock);
                    });
                }
                LinuxShortcutAction::PeekGhostHud => {
                    let h_main = h.clone();
                    let _ = h.run_on_main_thread(move || {
                        let _ = trigger_peek_internal(&h_main, &c);
                    });
                }
            }
            true
        },
    ) else {
        return false;
    };

    let shortcut_defs: [(&str, &str, &str); 5] = [
        ("toggle-mic-mute", "Mute / Unmute AI Mic", "ALT+m"),
        ("toggle-streamer-mode", "Toggle Streamer Mode", "ALT+s"),
        ("toggle-ghost-hud", "Toggle Ghost Chat HUD", "ALT+g"),
        ("lock-ghost-hud", "Lock / Unlock Ghost Chat HUD", "ALT+l"),
        ("peek-ghost-hud", "Peek Ghost Chat HUD", "ALT+c"),
    ];
    // Bind the shortcuts and give the portal a bounded window to answer.
    // A missing/slow response does not block forever: the session stays
    // usable, and a rejected bind is retried a few times before the caller
    // re-runs the whole setup with backoff. PropMap is not Clone, so the
    // shortcut list is rebuilt per attempt.
    for attempt in 0..3 {
        let shortcuts: Vec<(String, PropMap)> = shortcut_defs
            .iter()
            .map(|(id, desc, trigger)| {
                let mut props: PropMap = PropMap::new();
                props.insert(
                    "description".into(),
                    Variant(Box::new((*desc).to_string())),
                );
                props.insert(
                    "preferred_trigger".into(),
                    Variant(Box::new((*trigger).to_string())),
                );
                ((*id).to_string(), props)
            })
            .collect();
        let mut bind_opts: PropMap = PropMap::new();
        bind_opts.insert(
            "handle_token".into(),
            Variant(Box::new(format!("sk_bind_{pid}_{attempt}"))),
        );
        if proxy
            .method_call::<(dbus::Path<'static>,), _, _, _>(
                "org.freedesktop.portal.GlobalShortcuts",
                "BindShortcuts",
                (session_path.clone(), shortcuts, "", bind_opts),
            )
            .is_err()
        {
            continue;
        }
        for _ in 0..5 {
            let _ = conn.process(Duration::from_millis(200));
        }
        break;
    }

    loop {
        if conn.process(Duration::from_millis(250)).is_err() {
            return true; // channel dead -> caller retries with a fresh session
        }
    }
}

#[cfg(target_os = "linux")]
fn acquire_linux_single_instance_lock() -> Option<LinuxSingleInstanceGuard> {
    use std::os::unix::io::AsRawFd;
    let lock_dir = std::env::var("XDG_RUNTIME_DIR")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let uid = unsafe { libc::geteuid() };
    let lock_path = lock_dir.join(format!("streamer-kit-{uid}.lock"));
    let Ok(file) = std::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .open(&lock_path)
    else {
        return None;
    };
    let is_relaunch = std::env::args().any(|a| a == "--relaunch");
    let max_attempts = linux_lock_retry_attempts(is_relaunch);
    for attempt in 0..max_attempts {
        let rc = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
        if rc == 0 {
            return Some(LinuxSingleInstanceGuard { _file: file });
        }
        if attempt + 1 < max_attempts {
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
    }
    None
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
        MAIN_WINDOW_VISIBLE.store(true, std::sync::atomic::Ordering::Relaxed);
    }
}

fn position_volume_mixer_near_tray(win: &tauri::WebviewWindow) {
    let win_size = win
        .outer_size()
        .unwrap_or(tauri::PhysicalSize::new(560, 368));
    let margin = 12_i32;

    #[cfg(windows)]
    {
        use windows::Win32::Foundation::RECT;
        use windows::Win32::UI::WindowsAndMessaging::{
            SystemParametersInfoW, SPI_GETWORKAREA, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
        };
        let mut work_area = RECT::default();
        let ok = unsafe {
            SystemParametersInfoW(
                SPI_GETWORKAREA,
                0,
                Some(&mut work_area as *mut RECT as *mut core::ffi::c_void),
                SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
            )
            .is_ok()
        };
        if ok {
            let x = (work_area.right - win_size.width as i32 - margin).max(work_area.left + margin);
            let y =
                (work_area.bottom - win_size.height as i32 - margin).max(work_area.top + margin);
            let _ =
                win.set_position(tauri::Position::Physical(tauri::PhysicalPosition::new(x, y)));
            return;
        }
    }

    if let Ok(Some(monitor)) = win.primary_monitor() {
        let pos = monitor.position();
        let size = monitor.size();
        let taskbar_pad = 56_i32;
        let x = (pos.x + size.width as i32 - win_size.width as i32 - margin).max(pos.x + margin);
        let y = (pos.y + size.height as i32 - win_size.height as i32 - taskbar_pad)
            .max(pos.y + margin);
        let _ = win.set_position(tauri::Position::Physical(tauri::PhysicalPosition::new(x, y)));
    }
}

static VOLUME_MIXER_CREATING: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);
static MAIN_WINDOW_VISIBLE: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(true);

fn ensure_volume_mixer_window(app: &AppHandle) -> Option<tauri::WebviewWindow> {
    if let Some(win) = app.get_webview_window("volume-mixer") {
        return Some(win);
    }
    if VOLUME_MIXER_CREATING
        .compare_exchange(
            false,
            true,
            std::sync::atomic::Ordering::SeqCst,
            std::sync::atomic::Ordering::SeqCst,
        )
        .is_err()
    {
        return app.get_webview_window("volume-mixer");
    }
    let created = tauri::WebviewWindowBuilder::new(
        app,
        "volume-mixer",
        tauri::WebviewUrl::App("index.html?view=volume-mixer".into()),
    )
    .title("Streamer Kit — Volume Mixer")
    .inner_size(560.0, 368.0)
    .resizable(false)
    .decorations(false)
    .transparent(false)
    .shadow(true)
    .always_on_top(true)
    .skip_taskbar(true)
    .visible(false)
    .build()
    .ok();
    VOLUME_MIXER_CREATING.store(false, std::sync::atomic::Ordering::SeqCst);
    created
}

fn show_volume_mixer_window(app: &AppHandle) {
    if let Some(win) = ensure_volume_mixer_window(app) {
        let _ = win.set_skip_taskbar(true);
        let _ = win.set_always_on_top(true);
        position_volume_mixer_near_tray(&win);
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
        let _ = app.emit("volume-mixer-visibility", true);
    }
}

fn hide_volume_mixer_window(app: &AppHandle) {
    if let Some(win) = app.get_webview_window("volume-mixer") {
        let _ = win.hide();
    }
    let _ = app.emit("volume-mixer-visibility", false);
}

fn toggle_volume_mixer_window(app: &AppHandle) {
    if let Some(win) = app.get_webview_window("volume-mixer") {
        if win.is_visible().unwrap_or(false) {
            hide_volume_mixer_window(app);
        } else {
            show_volume_mixer_window(app);
        }
    } else {
        show_volume_mixer_window(app);
    }
}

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
    window: tauri::WebviewWindow,
    app: AppHandle,
    state: State<'_, AppState>,
    settings: AppGlobalSettings,
) -> Result<AppGlobalSettings, String> {
    if window.label() != "main" {
        return Err("Updating app settings is only permitted from the main window.".into());
    }
    let prev_cfg = state.app_settings.get();
    let saved = state.app_settings.try_update(settings)?;
    state.mic.set_ultra_low_latency(saved.ultra_low_latency);

    if let Some(win) = app.get_webview_window("main") {
        if win.is_visible().unwrap_or(true) {
            let _ = win.set_skip_taskbar(saved.always_hide_from_taskbar);
        }
    }

    #[cfg(target_os = "linux")]
    {
        // FPS-safe Clean Output Boost: only apply while Discord IEM pad is off
        // so the dedicated hardware path keeps untouched directional imaging.
        let iem_active = state.router.get_state_instant().discord_iem_mode;
        let changed = prev_cfg.linux_output_boost_enabled != saved.linux_output_boost_enabled
            || prev_cfg.linux_output_boost_pct != saved.linux_output_boost_pct;
        if changed && !iem_active {
            let apply_enabled = saved.linux_output_boost_enabled;
            let apply_pct = saved.linux_output_boost_pct;
            tauri::async_runtime::spawn(async move {
                let _ = tokio::task::spawn_blocking(move || {
                    let _ = apply_linux_output_boost(apply_enabled, apply_pct);
                })
                .await;
            });
        }
    }

    if saved.lock_hw_mic_volume {
        let pref_input = state.mic.get_profile().selected_input;
        let target_pct = saved.hw_mic_target_pct;
        tauri::async_runtime::spawn(async move {
            let _ = tokio::task::spawn_blocking(move || {
                let pref_ref = if pref_input.is_empty() {
                    None
                } else {
                    Some(pref_input.as_str())
                };
                let _ = get_or_set_physical_mic_volume(pref_ref, Some(target_pct), false);
            })
            .await;
        });
    }

    Ok(saved)
}

#[tauri::command]
fn get_app_version_info() -> AppVersionInfo {
    current_version_info()
}

#[tauri::command]
async fn check_for_updates(window: tauri::WebviewWindow) -> Result<UpdateCheckResult, String> {
    if window.label() != "main" {
        return Err("Checking for updates is only permitted from the main window.".into());
    }
    check_github_releases().await
}

#[tauri::command]
async fn install_release_version(
    window: tauri::WebviewWindow,
    app: AppHandle,
    state: State<'_, AppState>,
    asset_url: String,
    asset_name: String,
    tag_name: String,
    expected_sha256: Option<String>,
) -> Result<String, String> {
    if window.label() != "main" {
        return Err("Installing updates is only permitted from the main window.".into());
    }
    let msg = download_and_launch_installer(
        &asset_url,
        &asset_name,
        &tag_name,
        expected_sha256.as_deref(),
    )
    .await?;
    // Flush auto-backup, stop chat/mic/media cleanly, and restore Windows per-app session volumes before Inno Setup replaces StreamerKit.exe
    flush_auto_backup_on_exit(
        &state.app_settings,
        &state.mic,
        &state.router,
        &state.chat,
        &state.media,
    );
    #[cfg(target_os = "linux")]
    {
        // Restore the clean output path to 100% on true exit.
        if state.app_settings.get().linux_output_boost_enabled {
            let _ = apply_linux_output_boost(false, 100);
        }
    }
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
    window: tauri::WebviewWindow,
    app: AppHandle,
    state: State<'_, AppState>,
    volume_pct: u32,
    lock_volume: Option<bool>,
) -> Result<HwMicStatus, String> {
    if window.label() != "main" {
        return Err("Only permitted from the main window.".into());
    }
    let clamped = volume_pct.clamp(10, 100);
    let mut cfg = state.app_settings.get();
    cfg.hw_mic_target_pct = clamped;
    if let Some(lock_v) = lock_volume {
        cfg.lock_hw_mic_volume = lock_v;
    }
    let saved = state.app_settings.update(cfg);
    let _ = app.emit("app-settings-updated", ());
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
fn hide_main_to_tray(window: tauri::WebviewWindow, app: AppHandle) {
    if window.label() != "main" {
        return;
    }
    MAIN_WINDOW_VISIBLE.store(false, std::sync::atomic::Ordering::Relaxed);
    #[cfg(target_os = "linux")]
    {
        hide_window_linux_safe(&app, "main", 25);
    }
    #[cfg(not(target_os = "linux"))]
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.set_skip_taskbar(true);
        let _ = win.hide();
    }
}

/// Best-effort Linux hardware amp unlock (0 dB) for the Clean Output Boost.
/// Main-window guarded; no-op message on non-Linux builds.
#[tauri::command]
fn unlock_linux_hardware_amp(window: tauri::WebviewWindow) -> Result<String, String> {
    if window.label() != "main" {
        return Err("Unlocking the hardware amp is only permitted from the main window.".into());
    }
    unlock_linux_hardware_alsa_amp()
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
async fn save_mic_profile_prefs(
    state: State<'_, AppState>,
    selected_input: String,
    selected_output: String,
    auto_start_mic: bool,
    favorites: Vec<String>,
) -> Result<(), String> {
    let mic = state.mic.clone();
    let router = state.router.clone();
    let app_settings = state.app_settings.clone();
    tokio::task::spawn_blocking(move || {
        router.release_if_conflicting_with_mic(&selected_output);
        mic.update_profile_prefs(
            selected_input.clone(),
            selected_output,
            auto_start_mic,
            favorites,
        );
        let cfg = app_settings.get();
        if cfg.lock_hw_mic_volume {
            let pref_ref = if selected_input.is_empty() {
                None
            } else {
                Some(selected_input.as_str())
            };
            let _ = get_or_set_physical_mic_volume(pref_ref, Some(cfg.hw_mic_target_pct), false);
        }
    })
    .await
    .map_err(|e| format!("Failed to save mic profile preferences: {e}"))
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
    window: tauri::WebviewWindow,
    state: State<'_, AppState>,
    settings: MicDspSettings,
    persist: Option<bool>,
) -> Result<MicDspSettings, String> {
    if window.label() != "main" {
        return Err("Updating mic settings is only permitted from the main window.".into());
    }
    Ok(state
        .mic
        .update_settings_with_persist(settings, persist.unwrap_or(true)))
}

#[tauri::command]
fn apply_mic_preset(state: State<'_, AppState>, preset_id: String) -> Option<MicDspSettings> {
    state.mic.apply_preset(&preset_id)
}

#[tauri::command]
async fn toggle_mic_monitor(state: State<'_, AppState>) -> Result<bool, String> {
    let mic = state.mic.clone();
    tokio::task::spawn_blocking(move || mic.toggle_monitor())
        .await
        .map_err(|e| format!("Failed to toggle mic monitor: {e}"))?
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
async fn start_mic_engine(
    window: tauri::WebviewWindow,
    state: State<'_, AppState>,
    input_device: Option<String>,
    output_device: Option<String>,
) -> Result<(), String> {
    if window.label() != "main" {
        return Err("Starting the mic engine is only permitted from the main window.".into());
    }
    let mic = state.mic.clone();
    let router = state.router.clone();
    let app_settings = state.app_settings.clone();
    tokio::task::spawn_blocking(move || {
        if let Some(ref out_dev) = output_device {
            router.release_if_conflicting_with_mic(out_dev);
        }
        let cfg = app_settings.get();
        mic.set_ultra_low_latency(cfg.ultra_low_latency);
        if cfg.lock_hw_mic_volume {
            let _ = get_or_set_physical_mic_volume(
                input_device.as_deref(),
                Some(cfg.hw_mic_target_pct),
                false,
            );
        }
        mic.start(input_device, output_device)
    })
    .await
    .map_err(|e| format!("Failed to start AI mic engine: {e}"))?
}

#[tauri::command]
async fn stop_mic_engine(
    window: tauri::WebviewWindow,
    state: State<'_, AppState>,
) -> Result<(), String> {
    if window.label() != "main" {
        return Err("Stopping the mic engine is only permitted from the main window.".into());
    }
    let mic = state.mic.clone();
    tokio::task::spawn_blocking(move || mic.set_user_stopped())
        .await
        .map_err(|e| format!("Failed to stop AI mic engine: {e}"))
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
    window: tauri::WebviewWindow,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<String, String> {
    if window.label() != "main" {
        return Err("Resyncing audio engines is only permitted from the main window.".into());
    }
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

static STREAMER_MODE_LOCK: std::sync::OnceLock<tokio::sync::Mutex<()>> =
    std::sync::OnceLock::new();

fn streamer_mode_mutex() -> &'static tokio::sync::Mutex<()> {
    STREAMER_MODE_LOCK.get_or_init(|| tokio::sync::Mutex::new(()))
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
    target_enabled: Option<bool>,
    reason: &str,
) -> StreamerModeStatus {
    let _sm_guard = streamer_mode_mutex().lock().await;
    let enabled = target_enabled.unwrap_or_else(|| !streamer_mode_active.load(Ordering::SeqCst));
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
            #[cfg(target_os = "linux")]
            if let Some(win) = app_hud.get_webview_window("chat-overlay") {
                let _ = set_ignore_cursor_events_safe(&win, clickthrough);
            }
            #[cfg(not(any(windows, target_os = "linux")))]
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
    window: tauri::WebviewWindow,
    app: AppHandle,
    state: State<'_, AppState>,
    enabled: bool,
) -> Result<StreamerModeStatus, String> {
    if window.label() != "main" {
        return Err("Only permitted from the main window.".into());
    }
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
        Some(enabled),
        "manual",
    )
    .await)
}

#[tauri::command]
async fn toggle_streamer_mode(
    window: tauri::WebviewWindow,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<StreamerModeStatus, String> {
    if window.label() != "main" {
        return Err("Only permitted from the main window.".into());
    }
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
        None,
        "manual",
    )
    .await)
}

#[tauri::command]
async fn send_discord_keybind_after_delay(
    window: tauri::WebviewWindow,
    state: State<'_, AppState>,
    delay_secs: u64,
) -> Result<String, String> {
    if window.label() != "main" {
        return Err("Only permitted from the main window.".into());
    }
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
fn toggle_mic_mute(
    window: tauri::WebviewWindow,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<bool, String> {
    if window.label() != "main" {
        return Err("Toggling mic mute is only permitted from the main window.".into());
    }
    let next = !state.mic.is_muted();
    state.mic.set_muted(next);
    let _ = app.emit("mic-mute-changed", next);
    Ok(next)
}

#[tauri::command]
fn set_mic_muted(
    window: tauri::WebviewWindow,
    app: AppHandle,
    state: State<'_, AppState>,
    muted: bool,
) -> Result<bool, String> {
    if window.label() != "main" {
        return Err("Setting mic mute is only permitted from the main window.".into());
    }
    state.mic.set_muted(muted);
    let _ = app.emit("mic-mute-changed", muted);
    Ok(muted)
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
async fn refresh_router_apps(state: State<'_, AppState>) -> Result<RouterState, String> {
    let router = state.router.clone();
    tokio::task::spawn_blocking(move || router.refresh_apps_fast())
        .await
        .map_err(|e| format!("Failed to refresh running apps: {e}"))
}

#[tauri::command]
fn get_router_meters(state: State<'_, AppState>) -> RouterMeterSnapshot {
    state.router.get_meters()
}

#[tauri::command]
async fn open_volume_mixer(app: AppHandle) {
    show_volume_mixer_window(&app);
}

#[tauri::command]
fn hide_volume_mixer(app: AppHandle) {
    hide_volume_mixer_window(&app);
}

#[tauri::command]
fn open_main_router(app: AppHandle, state: State<'_, AppState>) {
    hide_volume_mixer_window(&app);
    let c = state.app_settings.get();
    restore_main_window(&app, c.always_hide_from_taskbar);
    let _ = app.emit("navigate-tab", "router");
}

#[tauri::command]
async fn update_router_strip(
    window: tauri::WebviewWindow,
    app: AppHandle,
    state: State<'_, AppState>,
    strip: StripConfig,
    persist: Option<bool>,
) -> Result<RouterState, String> {
    if window.label() != "main" && window.label() != "volume-mixer" {
        return Err("Updating the router is only permitted from the main or Volume Mixer window.".into());
    }
    let router = state.router.clone();
    let should_persist = persist.unwrap_or(true);
    let updated =
        tokio::task::spawn_blocking(move || router.update_strip(strip, should_persist))
            .await
            .map_err(|e| format!("Failed to update strip: {e}"))?;
    let _ = app.emit("router-state-updated", &updated);
    Ok(updated)
}

#[tauri::command]
async fn assign_router_app(
    app: AppHandle,
    state: State<'_, AppState>,
    app_key: String,
    strip_id: Option<String>,
) -> Result<RouterState, String> {
    let router = state.router.clone();
    let updated = tokio::task::spawn_blocking(move || router.set_app_assignment(app_key, strip_id))
        .await
        .map_err(|e| format!("Failed to assign app strip: {e}"))?;
    let _ = app.emit("router-state-updated", &updated);
    Ok(updated)
}

#[tauri::command]
async fn update_router_master(
    window: tauri::WebviewWindow,
    app: AppHandle,
    state: State<'_, AppState>,
    monitor_master_volume: f32,
    stream_master_volume: f32,
    monitor_master_muted: bool,
    stream_privacy_shield: bool,
    preview_stream_in_headphones: bool,
    auto_duck_enabled: bool,
    persist: Option<bool>,
) -> Result<RouterState, String> {
    if window.label() != "main" && window.label() != "volume-mixer" {
        return Err("Updating the router is only permitted from the main or Volume Mixer window.".into());
    }
    let router = state.router.clone();
    let should_persist = persist.unwrap_or(true);
    let updated = tokio::task::spawn_blocking(move || {
        router.update_master(
            monitor_master_volume,
            stream_master_volume,
            monitor_master_muted,
            stream_privacy_shield,
            preview_stream_in_headphones,
            auto_duck_enabled,
            should_persist,
        )
    })
    .await
    .map_err(|e| format!("Failed to update router master: {e}"))?;
    let _ = app.emit("router-state-updated", &updated);
    Ok(updated)
}

#[tauri::command]
async fn update_discord_iem_mode(
    app: AppHandle,
    state: State<'_, AppState>,
    enabled: bool,
    pad_db: f32,
    boost_strips: Vec<String>,
    persist: Option<bool>,
) -> Result<RouterState, String> {
    let router = state.router.clone();
    let do_persist = persist.unwrap_or(true);
    let updated = tokio::task::spawn_blocking(move || {
        router.update_discord_iem_mode(enabled, pad_db, boost_strips, do_persist)
    })
    .await
    .map_err(|e| format!("Failed to update Discord IEM mode: {e}"))??;
    let _ = app.emit("router-state-updated", &updated);
    Ok(updated)
}

#[tauri::command]
async fn auto_setup_obs_audio(
    window: tauri::WebviewWindow,
    state: State<'_, AppState>,
    obs_port: Option<u16>,
    password: Option<String>,
) -> Result<String, String> {
    if window.label() != "main" {
        return Err("Only permitted from the main window.".into());
    }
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
    window: tauri::WebviewWindow,
    app: AppHandle,
    state: State<'_, AppState>,
    device_name: String,
    custom_label: Option<String>,
) -> Result<RouterState, String> {
    if window.label() != "main" && window.label() != "volume-mixer" {
        return Err("Setting the stream cable is only permitted from the main or Volume Mixer window.".into());
    }
    let router = state.router.clone();
    let updated =
        tokio::task::spawn_blocking(move || router.set_stream_cable(device_name, custom_label))
            .await
            .map_err(|e| format!("Failed to update stream cable: {e}"))?;
    let _ = app.emit("router-state-updated", &updated);
    Ok(updated)
}

#[tauri::command]
async fn rename_stream_cable_windows(
    window: tauri::WebviewWindow,
    app: AppHandle,
    state: State<'_, AppState>,
    selected_device_name: String,
    new_custom_name: String,
) -> Result<String, String> {
    if window.label() != "main" {
        return Err("Only permitted from the main window.".into());
    }
    let sel_for_task = selected_device_name.clone();
    let new_for_task = new_custom_name.clone();
    let res = tokio::task::spawn_blocking(move || {
        rename_virtual_cable_endpoints(&sel_for_task, &new_for_task)
    })
    .await
    .map_err(|e| e.to_string())??;
    let trimmed_new = new_custom_name.trim().to_string();
    let router = state.router.clone();
    let updated = tokio::task::spawn_blocking(move || {
        let low_new = trimmed_new.to_lowercase();
        let mon_dev = router.get_state_instant().monitor_device_name;
        let resolved_name = router
            .list_cable_options(&mon_dev)
            .into_iter()
            .find(|opt| {
                !opt.is_mic_cable && !opt.is_headset && opt.cpal_name.to_lowercase().contains(&low_new)
            })
            .map(|opt| opt.cpal_name)
            .unwrap_or(selected_device_name);
        router.set_stream_cable(resolved_name, Some(trimmed_new))
    })
    .await
    .map_err(|e| e.to_string())?;
    let _ = app.emit("router-state-updated", &updated);
    Ok(res)
}

#[tauri::command]
async fn install_bundled_stream_driver(
    window: tauri::WebviewWindow,
    app: AppHandle,
    state: State<'_, AppState>,
    custom_name: Option<String>,
) -> Result<RouterState, String> {
    if window.label() != "main" {
        return Err("Only permitted from the main window.".into());
    }
    let target_label = custom_name
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Stream Audio".into());

    tokio::task::spawn_blocking(move || run_bundled_driver_provisioner(&target_label))
        .await
        .map_err(|e| e.to_string())??;

    let router = state.router.clone();
    let updated = tokio::task::spawn_blocking(move || router.refresh_sessions())
        .await
        .map_err(|e| e.to_string())?;
    let _ = app.emit("router-state-updated", &updated);
    Ok(updated)
}

#[tauri::command]
async fn install_bundled_mic_driver(
    window: tauri::WebviewWindow,
    app: AppHandle,
    state: State<'_, AppState>,
    custom_name: Option<String>,
) -> Result<(Vec<AudioDeviceInfo>, Vec<AudioDeviceInfo>), String> {
    if window.label() != "main" {
        return Err("Only permitted from the main window.".into());
    }
    let target_label = custom_name
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Global Mic".into());

    tokio::task::spawn_blocking(move || run_bundled_mic_driver_provisioner(&target_label))
        .await
        .map_err(|e| e.to_string())??;

    let (inputs, outputs) = tokio::task::spawn_blocking(|| {
        (
            MicEngine::list_input_devices(),
            MicEngine::list_output_devices(),
        )
    })
    .await
    .map_err(|e| format!("Failed to enumerate audio devices: {e}"))?;

    let router = state.router.clone();
    if let Ok(updated) = tokio::task::spawn_blocking(move || router.refresh_sessions()).await {
        let _ = app.emit("router-state-updated", &updated);
    }
    Ok((inputs, outputs))
}

#[tauri::command]
async fn rename_mic_cable_windows(
    window: tauri::WebviewWindow,
    app: AppHandle,
    state: State<'_, AppState>,
    selected_device_name: String,
    new_custom_name: String,
) -> Result<String, String> {
    if window.label() != "main" {
        return Err("Only permitted from the main window.".into());
    }
    let sel_for_task = selected_device_name.clone();
    let new_for_task = new_custom_name.clone();
    let res = tokio::task::spawn_blocking(move || {
        rename_mic_cable_endpoints(&sel_for_task, &new_for_task)
    })
    .await
    .map_err(|e| e.to_string())??;

    let trimmed_new = new_custom_name.trim().to_string();
    let mic = state.mic.clone();
    let router = state.router.clone();
    let updated_router = tokio::task::spawn_blocking(move || {
        let outs = MicEngine::list_output_devices();
        let low_new = trimmed_new.to_lowercase();
        let resolved_name = outs
            .iter()
            .find(|d| {
                is_mic_virtual_cable_name(&d.name) && d.name.to_lowercase().contains(&low_new)
            })
            .or_else(|| outs.iter().find(|d| is_mic_virtual_cable_name(&d.name)))
            .map(|d| d.name.clone());

        if let Some(next_out) = resolved_name {
            let prof = mic.get_profile();
            if prof.selected_output.eq_ignore_ascii_case(&selected_device_name)
                || is_mic_virtual_cable_name(&prof.selected_output)
                || prof.selected_output.is_empty()
                || prof.selected_output == "None (Metering Only)"
            {
                mic.update_profile_prefs(
                    prof.selected_input,
                    next_out,
                    prof.auto_start_mic,
                    prof.favorites,
                );
            }
        }
        router.refresh_sessions()
    })
    .await
    .map_err(|e| e.to_string())?;

    let _ = app.emit("router-state-updated", &updated_router);
    Ok(res)
}

#[tauri::command]
async fn repair_virtual_cable_audio(
    window: tauri::WebviewWindow,
    app: AppHandle,
    state: State<'_, AppState>,
    device_name: Option<String>,
) -> Result<String, String> {
    if window.label() != "main" {
        return Err("Only permitted from the main window.".into());
    }
    let target = device_name
        .map(|s| s.trim().to_string())
        .unwrap_or_default();
    let msg = tokio::task::spawn_blocking(move || repair_virtual_cable_sync(&target))
        .await
        .map_err(|e| e.to_string())??;
    let router = state.router.clone();
    if let Ok(updated) = tokio::task::spawn_blocking(move || router.refresh_sessions()).await {
        let _ = app.emit("router-state-updated", &updated);
    }
    Ok(msg)
}

#[tauri::command]
fn open_sound_control_panel(window: tauri::WebviewWindow) {
    if window.label() != "main" {
        return;
    }
    open_windows_sound_panel();
}

#[tauri::command]
fn open_external_link(window: tauri::WebviewWindow, url: String) {
    if window.label() != "main" {
        return;
    }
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
        DwmEnableBlurBehindWindow, DwmSetWindowAttribute, DWMWA_BORDER_COLOR,
        DWMWA_NCRENDERING_POLICY, DWMWA_WINDOW_CORNER_PREFERENCE, DWM_BB_BLURREGION, DWM_BB_ENABLE,
        DWM_BLURBEHIND,
    };
    use windows::Win32::Graphics::Gdi::{CreateRectRgn, DeleteObject};
    use windows::Win32::UI::WindowsAndMessaging::{
        GetWindowLongPtrW, SetWindowDisplayAffinity, SetWindowLongPtrW, SetWindowPos, GWL_EXSTYLE,
        GWL_STYLE, HWND_TOPMOST, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
        WDA_EXCLUDEFROMCAPTURE, WDA_NONE, WS_BORDER, WS_CAPTION, WS_DLGFRAME, WS_EX_CLIENTEDGE,
        WS_EX_DLGMODALFRAME, WS_EX_NOACTIVATE, WS_EX_STATICEDGE, WS_EX_WINDOWEDGE, WS_MAXIMIZEBOX,
        WS_MINIMIZEBOX, WS_SYSMENU, WS_THICKFRAME,
    };

    // Sync tao's internal WindowFlags FIRST so tao never re-adds caption/min/max/close styles later
    let _ = win.set_decorations(false);
    let _ = win.set_shadow(false);
    let _ = win.set_minimizable(false);
    let _ = win.set_maximizable(false);
    let _ = win.set_closable(false);
    let _ = win.set_resizable(!no_activate);

    if let Ok(raw) = win.hwnd() {
        let hwnd = HWND(raw.0 as *mut core::ffi::c_void);
        unsafe {
            // 1. Kill Windows 11 DWM 1px border & rounded-corner halo while keeping DWM composition ENABLED for per-pixel alpha!
            let border_none: u32 = 0xFFFFFFFE; // DWMWA_COLOR_NONE
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_BORDER_COLOR,
                &border_none as *const u32 as *const core::ffi::c_void,
                core::mem::size_of::<u32>() as u32,
            );
            let corner_square: i32 = 1; // DWMWCP_DONOTROUND
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                &corner_square as *const i32 as *const core::ffi::c_void,
                core::mem::size_of::<i32>() as u32,
            );
            let ncrp_enabled: i32 = 2; // DWMNCRP_ENABLED — never disable NCR rendering: that breaks DWM transparency and draws classic Min/Max/Close
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_NCRENDERING_POLICY,
                &ncrp_enabled as *const i32 as *const core::ffi::c_void,
                core::mem::size_of::<i32>() as u32,
            );

            // Re-assert empty-region DWM blur-behind so WebView2 per-pixel transparency stays 100% clear
            let region = CreateRectRgn(0, 0, -1, -1);
            let bb = DWM_BLURBEHIND {
                dwFlags: DWM_BB_ENABLE | DWM_BB_BLURREGION,
                fEnable: true.into(),
                hRgnBlur: region,
                fTransitionOnMaximized: false.into(),
            };
            let _ = DwmEnableBlurBehindWindow(hwnd, &bb);
            if !region.is_invalid() {
                let _ = DeleteObject(region);
            }

            // 2. Capture-exclusion (invisible to Meld Studio, OBS Display Capture & Discord)
            let affinity = if hide_from_capture {
                WDA_EXCLUDEFROMCAPTURE
            } else {
                WDA_NONE
            };
            let _ = SetWindowDisplayAffinity(hwnd, affinity);

            // 3. Strip ALL titlebar, system-menu, min/max/close, and frame bits!
            let style = GetWindowLongPtrW(hwnd, GWL_STYLE);
            let chrome_bits = (WS_BORDER.0
                | WS_DLGFRAME.0
                | WS_CAPTION.0
                | WS_SYSMENU.0
                | WS_MINIMIZEBOX.0
                | WS_MAXIMIZEBOX.0) as isize;
            let new_win_style = if no_activate {
                style & !(chrome_bits | (WS_THICKFRAME.0 as isize))
            } else {
                (style & !chrome_bits) | (WS_THICKFRAME.0 as isize)
            };
            if new_win_style != style {
                let _ = SetWindowLongPtrW(hwnd, GWL_STYLE, new_win_style);
            }

            let ex_style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            let ex_edge_bits = (WS_EX_WINDOWEDGE.0
                | WS_EX_DLGMODALFRAME.0
                | WS_EX_CLIENTEDGE.0
                | WS_EX_STATICEDGE.0) as isize;
            let cleaned_ex = ex_style & !ex_edge_bits;
            let new_ex_style = if no_activate {
                cleaned_ex | (WS_EX_NOACTIVATE.0 as isize)
            } else {
                cleaned_ex & !(WS_EX_NOACTIVATE.0 as isize)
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
                // Pre-set WS_EX_NOACTIVATE before win.show() so waking WebView2 doesn't steal focus,
                // then run all tao state updates FIRST and apply_ghost_hud_win32_flags LAST so tao
                // never overwrites our borderless / transparent Win32 style bits!
                if clickthrough {
                    if let Ok(raw) = win.hwnd() {
                        use windows::Win32::Foundation::HWND;
                        use windows::Win32::UI::WindowsAndMessaging::{
                            GetWindowLongPtrW, SetWindowLongPtrW, GWL_EXSTYLE, WS_EX_NOACTIVATE,
                        };
                        let hwnd = HWND(raw.0 as *mut core::ffi::c_void);
                        unsafe {
                            let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
                            let _ = SetWindowLongPtrW(
                                hwnd,
                                GWL_EXSTYLE,
                                ex | (WS_EX_NOACTIVATE.0 as isize),
                            );
                        }
                    }
                }
                win.show().map_err(|e| e.to_string())?;
                let _ = win.set_always_on_top(true);
                let _ = win.set_ignore_cursor_events(clickthrough);
                apply_ghost_hud_win32_flags(&win, hide_cap, clickthrough);
                if clickthrough {
                    show_ghost_hud_no_focus_steal(&win);
                }
            }
            #[cfg(not(windows))]
            {
                let _ = hide_cap;
                win.show().map_err(|e| e.to_string())?;
                win.set_always_on_top(true).map_err(|e| e.to_string())?;
                let _ = set_ignore_cursor_events_safe(&win, clickthrough);
                #[cfg(target_os = "linux")]
                queue_chat_overlay_redraw_linux(&win);
            }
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
    let (hide_cap, auto_show) = {
        let mut ov = chat.overlay_state.lock().map_err(|e| e.to_string())?;
        ov.clickthrough = clickthrough;
        let mut should_show = false;
        if !clickthrough {
            ov.cursor_hovering = false;
            if !ov.visible {
                ov.visible = true;
                should_show = true;
            }
        }
        (ov.hide_from_capture, should_show)
    };
    #[cfg(not(windows))]
    let _ = hide_cap;

    if let Some(win) = app.get_webview_window("chat-overlay") {
        // Save new bounds whenever user finishes moving/resizing and locks the HUD!
        if clickthrough {
            if let (Ok(pos), Ok(size)) = (win.outer_position(), win.outer_size()) {
                let mut cfg = chat.config.lock().map(|g| g.clone()).unwrap_or_default();
                cfg.overlay_x = Some(pos.x);
                cfg.overlay_y = Some(pos.y);
                cfg.overlay_w = Some(size.width.max(220));
                cfg.overlay_h = Some(size.height.max(180));
                chat.save_config(cfg.clone());
                let _ = app.emit("chat-config-updated", &cfg);
            }
        }
        // Realize the GDK window BEFORE setting cursor-ignore: tao-0.38.0 panics
        // (`unwrap()` on `gtk_window.window()`) when ignore=true on a hidden window.
        if auto_show {
            win.show().map_err(|e| e.to_string())?;
            let _ = win.set_always_on_top(true);
        }
        set_ignore_cursor_events_safe(&win, clickthrough)?;
        #[cfg(windows)]
        apply_ghost_hud_win32_flags(&win, hide_cap, clickthrough);
        #[cfg(target_os = "linux")]
        queue_chat_overlay_redraw_linux(&win);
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
    mut config: ChatConfig,
) -> ChatConfig {
    if let Ok(existing) = state.chat.config.lock() {
        if config.overlay_x.is_none() {
            config.overlay_x = existing.overlay_x;
        }
        if config.overlay_y.is_none() {
            config.overlay_y = existing.overlay_y;
        }
        if config.overlay_w.is_none() {
            config.overlay_w = existing.overlay_w;
        }
        if config.overlay_h.is_none() {
            config.overlay_h = existing.overlay_h;
        }
    }
    state.chat.save_config(config.clone());
    let clickthrough = state
        .chat
        .overlay_state
        .lock()
        .map(|o| o.clickthrough)
        .unwrap_or(false);
    let hide = config.hide_from_capture;
    let app_hud = app.clone();
    let _ = app.run_on_main_thread(move || {
        #[cfg(windows)]
        if let Some(win) = app_hud.get_webview_window("chat-overlay") {
            apply_ghost_hud_win32_flags(&win, hide, clickthrough);
        }
        #[cfg(target_os = "linux")]
        {
            let _ = hide;
            if let Some(win) = app_hud.get_webview_window("chat-overlay") {
                let _ = set_ignore_cursor_events_safe(&win, clickthrough);
            }
        }
        #[cfg(not(any(windows, target_os = "linux")))]
        let _ = (&app_hud, hide, clickthrough);
    });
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
    window: tauri::WebviewWindow,
    app: AppHandle,
    state: State<'_, AppState>,
    mut config: ChatConfig,
) -> Result<ChatStatus, String> {
    if window.label() != "main" {
        return Err("Connecting chats is only permitted from the main window.".into());
    }
    if let Ok(existing) = state.chat.config.lock() {
        if config.overlay_x.is_none() {
            config.overlay_x = existing.overlay_x;
        }
        if config.overlay_y.is_none() {
            config.overlay_y = existing.overlay_y;
        }
        if config.overlay_w.is_none() {
            config.overlay_w = existing.overlay_w;
        }
        if config.overlay_h.is_none() {
            config.overlay_h = existing.overlay_h;
        }
    }
    let st = state.chat.connect(config.clone());
    let clickthrough = state
        .chat
        .overlay_state
        .lock()
        .map(|o| o.clickthrough)
        .unwrap_or(false);
    let hide = config.hide_from_capture;
    let app_hud = app.clone();
    let _ = app.run_on_main_thread(move || {
        #[cfg(windows)]
        if let Some(win) = app_hud.get_webview_window("chat-overlay") {
            apply_ghost_hud_win32_flags(&win, hide, clickthrough);
        }
        #[cfg(target_os = "linux")]
        {
            let _ = hide;
            if let Some(win) = app_hud.get_webview_window("chat-overlay") {
                let _ = set_ignore_cursor_events_safe(&win, clickthrough);
            }
        }
        #[cfg(not(any(windows, target_os = "linux")))]
        let _ = (&app_hud, hide, clickthrough);
    });
    let _ = app.emit("chat-config-updated", &config);
    sync_and_emit_overlay_state(&app, &state.chat);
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
    let now_ms = Utc::now().timestamp_millis();
    let samples = vec![
        ChatMessage {
            id: format!("test-{now_ms}-0"),
            platform: "twitch".into(),
            author: "NightOwlTV".into(),
            color: "#9146FF".into(),
            text: format!("Yo {streamer_tag} that clutch was insane! 🔥 Kappa"),
            badges: vec!["subscriber".into()],
            timestamp: Utc::now().to_rfc3339(),
            event_type: None,
            event_label: None,
            event_amount: None,
            emotes: vec![crate::chat::ChatEmote {
                code: "Kappa".into(),
                url: "https://static-cdn.jtvnw.net/emoticons/v2/25/default/dark/2.0".into(),
                is_sticker: false,
            }],
        },
        ChatMessage {
            id: format!("test-{now_ms}-1"),
            platform: "twitch".into(),
            author: "ApexValkyrie".into(),
            color: "#A855F7".into(),
            text: "500 bits for that insane ace! Cheer500 🏆".into(),
            badges: vec!["BITS".into(), "subscriber".into()],
            timestamp: Utc::now().to_rfc3339(),
            event_type: Some("bits".into()),
            event_label: Some("CHEER • 500 BITS".into()),
            event_amount: Some("500 Bits".into()),
            emotes: Vec::new(),
        },
        ChatMessage {
            id: format!("test-{now_ms}-2"),
            platform: "yt-h".into(),
            author: "TechGamerHD".into(),
            color: "#FACC15".into(),
            text: "Keep crushing these ranked matches! 🎉💯".into(),
            badges: vec!["YT-H".into(), "SUPERCHAT".into()],
            timestamp: Utc::now().to_rfc3339(),
            event_type: Some("superchat".into()),
            event_label: Some("SUPER CHAT • $5.00".into()),
            event_amount: Some("$5.00".into()),
            emotes: Vec::new(),
        },
        ChatMessage {
            id: format!("test-{now_ms}-3"),
            platform: "yt-v".into(),
            author: "ShortsViewer99".into(),
            color: "#34D399".into(),
            text: "Welcome to Channel Memberships! 🙌".into(),
            badges: vec!["YT-V".into(), "MEMBER".into()],
            timestamp: Utc::now().to_rfc3339(),
            event_type: Some("membership".into()),
            event_label: Some("NEW MEMBER".into()),
            event_amount: None,
            emotes: Vec::new(),
        },
        ChatMessage {
            id: format!("test-{now_ms}-4"),
            platform: "kick".into(),
            author: "GreenWave".into(),
            color: "#53FC18".into(),
            text: "gifted 5 subscriptions! KEKW 🚀".into(),
            badges: vec!["KICK".into(), "GIFT".into()],
            timestamp: Utc::now().to_rfc3339(),
            event_type: Some("gift_sub".into()),
            event_label: Some("GIFTED 5 SUBS".into()),
            event_amount: Some("5 Subs".into()),
            emotes: vec![crate::chat::ChatEmote {
                code: "KEKW".into(),
                url: "https://files.kick.com/emotes/37226/fullsize".into(),
                is_sticker: false,
            }],
        },
    ];
    for msg in samples {
        state.chat.push_message(msg);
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

#[tauri::command]
fn repaint_chat_overlay(window: tauri::WebviewWindow, app: AppHandle) -> Result<(), String> {
    if !matches!(window.label(), "chat-overlay" | "main") {
        return Err("Repainting the chat overlay is only permitted from main or chat-overlay.".into());
    }
    #[cfg(target_os = "linux")]
    {
        if let Some(overlay_win) = app.get_webview_window("chat-overlay") {
            let visible = overlay_win.is_visible().unwrap_or(false);
            if should_repaint_linux_chat_overlay(window.label(), visible) {
                let app_handle = app.clone();
                let _ = app.run_on_main_thread(move || {
                    if let Some(win) = app_handle.get_webview_window("chat-overlay") {
                        queue_chat_overlay_redraw_linux(&win);
                    }
                });
            }
        }
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = app;
    }
    Ok(())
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

// --- Full Backup & Folder Sync Commands ---

fn build_backup_bundle_from_parts(
    app_settings: &AppSettingsManager,
    mic: &MicEngine,
    router: &AudioRouter,
    chat: &ChatAggregator,
    media: &MediaMonitor,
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
    }
}

fn build_backup_bundle(state: &AppState) -> FullBackupBundle {
    build_backup_bundle_from_parts(
        &state.app_settings,
        &state.mic,
        &state.router,
        &state.chat,
        &state.media,
    )
}

fn flush_auto_backup_on_exit(
    app_settings: &AppSettingsManager,
    mic: &MicEngine,
    router: &AudioRouter,
    chat: &ChatAggregator,
    media: &MediaMonitor,
) {
    let folder = app_settings.get().auto_backup_folder;
    if folder.trim().is_empty() {
        return;
    }
    let bundle = build_backup_bundle_from_parts(app_settings, mic, router, chat, media);
    if let Err(e) = write_backup_to_folder(&folder, &bundle) {
        eprintln!("[StreamerKit] Auto-backup on exit skipped: {e}");
    }
}

#[tauri::command]
fn export_full_backup(
    window: tauri::WebviewWindow,
    state: State<'_, AppState>,
) -> Result<String, String> {
    if window.label() != "main" {
        return Err("Only permitted from the main window.".into());
    }
    let bundle = build_backup_bundle(&state);
    serde_json::to_string_pretty(&bundle)
        .map_err(|e| format!("Failed to serialize backup JSON: {e}"))
}

#[tauri::command]
fn import_full_backup(
    window: tauri::WebviewWindow,
    app: AppHandle,
    state: State<'_, AppState>,
    backup_json: String,
) -> Result<String, String> {
    if window.label() != "main" {
        return Err("Backup import is only permitted from the main window.".into());
    }
    let bundle = parse_backup_json(&backup_json)?;
    let existing_app = state.app_settings.get();
    let mut sanitized_app = bundle.app_settings;
    // Preserve host-level persistence & window-visibility settings so shared backups
    // cannot silently enable Windows startup or redirect auto-backups.
    sanitized_app.launch_at_startup = existing_app.launch_at_startup;
    sanitized_app.auto_backup_folder = existing_app.auto_backup_folder;
    sanitized_app.always_hide_from_taskbar = existing_app.always_hide_from_taskbar;
    let saved_app = state.app_settings.try_update(sanitized_app)?;
    state.mic.set_ultra_low_latency(saved_app.ultra_low_latency);
    if let Some(win) = app.get_webview_window("main") {
        if win.is_visible().unwrap_or(true) {
            let _ = win.set_skip_taskbar(saved_app.always_hide_from_taskbar);
        }
    }
    state.mic.import_profile(bundle.mic_profile);
    let mic_profile = state.mic.get_profile();
    let mic_settings = mic_profile.settings;
    let _ = state.router.import_persisted_config(bundle.router_config);
    if !mic_profile.selected_output.trim().is_empty() {
        state
            .router
            .release_if_conflicting_with_mic(&mic_profile.selected_output);
    }
    let router_state = state.router.get_state_instant();
    let chat_cfg = bundle.chat_config;
    state.chat.save_config(chat_cfg.clone());
    let clickthrough = state
        .chat
        .overlay_state
        .lock()
        .map(|o| o.clickthrough)
        .unwrap_or(false);
    let hide_hud = chat_cfg.hide_from_capture;
    let app_hud = app.clone();
    let _ = app.run_on_main_thread(move || {
        #[cfg(windows)]
        if let Some(win) = app_hud.get_webview_window("chat-overlay") {
            apply_ghost_hud_win32_flags(&win, hide_hud, clickthrough);
        }
        #[cfg(not(windows))]
        let _ = (&app_hud, hide_hud, clickthrough);
    });
    let media_cfg = state.media.update_config(bundle.media_config);
    let _ = app.emit("app-settings-updated", ());
    let _ = app.emit("mic-settings-updated", &mic_settings);
    let _ = app.emit("router-state-updated", &router_state);
    let _ = app.emit("chat-config-updated", &chat_cfg);
    sync_and_emit_overlay_state(&app, &state.chat);
    let _ = app.emit("media-config-updated", &media_cfg);
    let _ = app.emit("backup-restored", ());
    Ok(format!(
        "Restored Streamer Kit backup (exported {}).",
        bundle.exported_at
    ))
}

#[tauri::command]
fn save_backup_to_folder(
    window: tauri::WebviewWindow,
    state: State<'_, AppState>,
    folder_path: Option<String>,
) -> Result<String, String> {
    if window.label() != "main" {
        return Err("Only permitted from the main window.".into());
    }
    let target_folder = folder_path
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| state.app_settings.get().auto_backup_folder);
    let bundle = build_backup_bundle(&state);
    write_backup_to_folder(&target_folder, &bundle)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    #[cfg(target_os = "linux")]
    if std::env::var_os("PULSE_PROP").is_none() {
        std::env::set_var("PULSE_PROP", "node.dont-move=true");
    }
    #[cfg(target_os = "linux")]
    apply_linux_webkit_env_defaults();
    #[cfg(windows)]
    let Some(single_instance_guard) = acquire_single_instance_or_focus_existing() else {
        return;
    };
    #[cfg(target_os = "linux")]
    let Some(_linux_single_instance_guard) = acquire_linux_single_instance_lock() else {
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
            if window.label() == "volume-mixer" {
                if let WindowEvent::CloseRequested { api, .. } = event {
                    api.prevent_close();
                    #[cfg(target_os = "linux")]
                    hide_window_linux_safe(&window.app_handle(), "volume-mixer", 25);
                    #[cfg(not(target_os = "linux"))]
                    let _ = window.hide();
                    let _ = window.app_handle().emit("volume-mixer-visibility", false);
                }
                return;
            }
            if window.label() == "chat-overlay" {
                if let WindowEvent::CloseRequested { api, .. } = event {
                    api.prevent_close();
                    #[cfg(target_os = "linux")]
                    hide_window_linux_safe(&window.app_handle(), "chat-overlay", 25);
                    #[cfg(not(target_os = "linux"))]
                    let _ = window.hide();
                    {
                        let mut ov = chat_win_evt
                            .overlay_state
                            .lock()
                            .unwrap_or_else(|e| e.into_inner());
                        ov.visible = false;
                        ov.cursor_hovering = false;
                        ov.peeking = false;
                    }
                    sync_and_emit_overlay_state(&window.app_handle(), &chat_win_evt);
                }
                return;
            }
            if window.label() != "main" {
                return;
            }
            match event {
                WindowEvent::CloseRequested { api, .. } => {
                    let cfg = app_settings_win_evt.get();
                    if cfg.close_to_tray {
                        api.prevent_close();
                        #[cfg(windows)]
                        {
                            let _ = window.set_skip_taskbar(true);
                            let _ = window.hide();
                        }
                        #[cfg(target_os = "linux")]
                        {
                            hide_window_linux_safe(&window.app_handle(), "main", 25);
                        }
                        #[cfg(not(any(windows, target_os = "linux")))]
                        let _ = window.hide();
                        MAIN_WINDOW_VISIBLE.store(false, std::sync::atomic::Ordering::Relaxed);
                    } else {
                        flush_auto_backup_on_exit(
                            &app_settings_win_evt,
                            &mic_win_evt,
                            &router_win_evt,
                            &chat_win_evt,
                            &media_win_evt,
                        );
                        #[cfg(target_os = "linux")]
                        {
                            // Restore the clean output path to 100% on true exit.
                            if app_settings_win_evt.get().linux_output_boost_enabled {
                                let _ = apply_linux_output_boost(false, 100);
                            }
                        }
                        media_win_evt.stop_polling();
                        chat_win_evt.stop_all();
                        mic_win_evt.set_user_stopped();
                        router_win_evt.restore_all_sessions_on_exit();
                        window.app_handle().exit(0);
                        #[cfg(target_os = "linux")]
                        std::thread::spawn(|| {
                            std::thread::sleep(std::time::Duration::from_millis(250));
                            std::process::exit(0);
                        });
                    }
                }
                WindowEvent::Resized(_) => {
                    let cfg = app_settings_win_evt.get();
                    if cfg.minimize_to_tray && window.is_minimized().unwrap_or(false) {
                        #[cfg(target_os = "linux")]
                        hide_window_linux_safe(&window.app_handle(), "main", 25);
                        #[cfg(not(target_os = "linux"))]
                        {
                            let _ = window.set_skip_taskbar(true);
                            let _ = window.hide();
                        }
                        MAIN_WINDOW_VISIBLE.store(false, std::sync::atomic::Ordering::Relaxed);
                    }
                }
                _ => {}
            }
        })
        .setup(move |app| {
            let handle = app.handle().clone();

            // Apply startup tray/taskbar visibility rules.
            // Only start minimized to tray when Windows auto-started the app (--autostart)
            // so manual launches from the desktop/Start Menu always show the window.
            let launched_via_autostart = std::env::args().any(|a| a.eq_ignore_ascii_case("--autostart"));
            let start_cfg = app_settings_setup.get();
            if let Some(main_win) = app.get_webview_window("main") {
                if start_cfg.start_minimized_to_tray && launched_via_autostart {
                    #[cfg(target_os = "linux")]
                    hide_window_linux_safe(&handle, "main", 150);
                    #[cfg(not(target_os = "linux"))]
                    {
                        let _ = main_win.set_skip_taskbar(true);
                        let _ = main_win.hide();
                    }
                    MAIN_WINDOW_VISIBLE.store(false, std::sync::atomic::Ordering::Relaxed);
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

            #[cfg(target_os = "linux")]
            {
                // Re-apply the saved FPS-safe Clean Output Boost on startup, but
                // never while Discord IEM pad is active (keeps imaging untouched).
                if start_cfg.linux_output_boost_enabled {
                    let iem_active = router_setup.get_state_instant().discord_iem_mode;
                    if !iem_active {
                        // std::thread::spawn: setup() runs on the GTK main thread with
                        // no Tokio reactor entered, so tokio::task::spawn_blocking
                        // would panic ("there is no reactor running").
                        std::thread::spawn(move || {
                            let _ = apply_linux_output_boost(
                                start_cfg.linux_output_boost_enabled,
                                start_cfg.linux_output_boost_pct,
                            );
                        });
                    }
                }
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
                let _ = set_ignore_cursor_events_safe(&overlay_win, true);
                #[cfg(windows)]
                apply_ghost_hud_win32_flags(&overlay_win, init_chat_cfg.hide_from_capture, true);
                #[cfg(target_os = "linux")]
                configure_linux_chat_overlay_transparency(&overlay_win);
            }

            // Build Windows System Tray Icon + Context Menu
            let open_item = MenuItem::with_id(app, "open", "Open Streamer Kit", true, None::<&str>)?;
            let volume_mixer_item =
                MenuItem::with_id(app, "volume_mixer", "Volume Mixer", true, None::<&str>)?;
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
                    &volume_mixer_item,
                    &streamer_mode_item,
                    &ghost_hud_item,
                    &mic80_item,
                    &bypass_item,
                    &sep,
                    &quit_item,
                ],
            )?;

            let tray_icons = Arc::new(tray_icon::MicTrayIconSet::new(32));
            let initial_tray_state = if mic_setup.is_muted() {
                tray_icon::MicTrayVisualState::Muted
            } else if mic_setup.is_running() {
                tray_icon::MicTrayVisualState::LiveIdle
            } else {
                tray_icon::MicTrayVisualState::Stopped
            };
            let tray_img = Some(tray_icons.icon_owned(initial_tray_state));

            let cfg_for_menu = app_settings_setup.clone();
            let mic_for_menu = mic_setup.clone();
            let router_for_menu = router_setup.clone();
            let chat_for_menu = chat.clone();
            let media_for_menu = media.clone();
            let sm_for_menu = sm_active_setup.clone();
            let dt_for_menu = disc_toggled_setup.clone();
            let dr_for_menu = disc_running_setup.clone();
            let br_for_menu = bcast_running_setup.clone();
            let cfg_for_click = app_settings_setup.clone();

            let mut tray_builder = TrayIconBuilder::with_id("main-tray")
                .menu(&tray_menu)
                .tooltip(initial_tray_state.tooltip())
                .show_menu_on_left_click(false)
                .on_menu_event(move |app_handle, event| match event.id.as_ref() {
                    "open" => {
                        let c = cfg_for_menu.get();
                        restore_main_window(app_handle, c.always_hide_from_taskbar);
                    }
                    "volume_mixer" => {
                        let h = app_handle.clone();
                        tauri::async_runtime::spawn(async move {
                            toggle_volume_mixer_window(&h);
                        });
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
                        tauri::async_runtime::spawn(async move {
                            let _ = apply_streamer_mode_internal(
                                h, m, r, c, s, sm, dt, dr, br, None, "tray",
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
                        let h = app_handle.clone();
                        tauri::async_runtime::spawn(async move {
                            let _ = tokio::task::spawn_blocking(move || {
                                let pref = if sel_in.is_empty() {
                                    None
                                } else {
                                    Some(sel_in.as_str())
                                };
                                let _ = get_or_set_physical_mic_volume(pref, Some(80), true);
                            })
                            .await;
                            let _ = h.emit("app-settings-updated", ());
                        });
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
                        );
                        #[cfg(target_os = "linux")]
                        {
                            // Restore the clean output path to 100% on tray quit.
                            if cfg_for_menu.get().linux_output_boost_enabled {
                                let _ = apply_linux_output_boost(false, 100);
                            }
                        }
                        media_for_menu.stop_polling();
                        chat_for_menu.stop_all();
                        mic_for_menu.set_user_stopped();
                        router_for_menu.restore_all_sessions_on_exit();
                        app_handle.exit(0);
                        #[cfg(target_os = "linux")]
                        std::thread::spawn(|| {
                            std::thread::sleep(std::time::Duration::from_millis(250));
                            std::process::exit(0);
                        });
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

            // Live Discord-style dynamic Tray & Taskbar mic status icon watcher:
            // blinks/glows bright green when speaking, turns crimson-red with slash when muted,
            // indigo-cyan when live & idle, amber when reconnecting, and slate when stopped.
            {
                let handle_icon = handle.clone();
                let mic_icon = mic_setup.clone();
                let icons_watcher = tray_icons.clone();
                tauri::async_runtime::spawn(async move {
                    use std::time::{Duration, Instant};
                    const SPEECH_HOLD: Duration = Duration::from_millis(90);
                    let mut last_state = initial_tray_state;
                    let mut last_speech_at: Option<Instant> = None;
                    let mut last_main_visible = false;

                    loop {
                        let next_state = if mic_icon.is_muted() {
                            last_speech_at = None;
                            tray_icon::MicTrayVisualState::Muted
                        } else if mic_icon.is_recovering() {
                            last_speech_at = None;
                            tray_icon::MicTrayVisualState::Recovering
                        } else if !mic_icon.is_running() {
                            last_speech_at = None;
                            tray_icon::MicTrayVisualState::Stopped
                        } else if mic_icon.is_speaking_for_tray() {
                            last_speech_at = Some(Instant::now());
                            tray_icon::MicTrayVisualState::Speaking
                        } else if last_speech_at.is_some_and(|t| t.elapsed() < SPEECH_HOLD) {
                            tray_icon::MicTrayVisualState::Speaking
                        } else {
                            tray_icon::MicTrayVisualState::LiveIdle
                        };

                        let main_visible =
                            MAIN_WINDOW_VISIBLE.load(std::sync::atomic::Ordering::Relaxed);

                        if next_state != last_state {
                            last_state = next_state;
                            if let Some(tray) = handle_icon.tray_by_id("main-tray") {
                                let _ = tray.set_icon(Some(icons_watcher.icon_owned(next_state)));
                                let _ = tray.set_tooltip(Some(next_state.tooltip()));
                            }
                            if main_visible {
                                if let Some(win) = handle_icon.get_webview_window("main") {
                                    let _ = win.set_icon(icons_watcher.icon_owned(next_state));
                                }
                            }
                        } else if main_visible && !last_main_visible {
                            if let Some(win) = handle_icon.get_webview_window("main") {
                                let _ = win.set_icon(icons_watcher.icon_owned(last_state));
                            }
                        }
                        last_main_visible = main_visible;

                        let poll_delay = match next_state {
                            tray_icon::MicTrayVisualState::LiveIdle
                            | tray_icon::MicTrayVisualState::Speaking => Duration::from_millis(35),
                            tray_icon::MicTrayVisualState::Muted
                            | tray_icon::MicTrayVisualState::Recovering
                            | tray_icon::MicTrayVisualState::Stopped => Duration::from_millis(250),
                        };
                        tokio::time::sleep(poll_delay).await;
                    }
                });
            }

            // 0a. Deferred startup guard: restore Windows Default Input if Stream Audio (Hi-Fi Cable)
            // hijacked it at boot before Streamer Kit started.
            {
                let mic_guard = mic_setup.clone();
                tauri::async_runtime::spawn(async move {
                    let _ = tokio::task::spawn_blocking(move || {
                        let sel_in = mic_guard.get_profile().selected_input;
                        let pref = if sel_in.is_empty() {
                            None
                        } else {
                            Some(sel_in.as_str())
                        };
                        if let Some(restored) =
                            router::cable::restore_default_capture_if_hijacked(pref)
                        {
                            eprintln!(
                                "[StreamerKit] Restored Windows Default Input from Stream Audio hijack -> '{restored}'"
                            );
                        }
                    })
                    .await;
                });
            }

            // 0a. Linux: serialize PipeWire provisioning -> link settle -> AI Mic auto-start ->
            // optional post-boot resync, then keep the hotplug watcher. On `--autostart` (PC boot)
            // the pre-provision delay lets PipeWire/WirePlumber/USB profiles settle BEFORE the
            // virtual devices are created, so `mic_auto.start` never races module creation and
            // WirePlumber port linking (fresh-boot static). One silent post-boot resync then
            // clears any residual boot-time PipeWire clock/profile jitter automatically.
            #[cfg(target_os = "linux")]
            {
                let is_autostart = std::env::args().any(|a| a == "--autostart");
                let auto_devices = mic_setup.auto_start_devices();
                let mic_auto = mic_setup.clone();
                let router_auto = router_setup.clone();
                let cfg_auto = app_settings_setup.clone();
                let mic_resync = mic_setup.clone();
                let handle_pa = handle.clone();
                tauri::async_runtime::spawn(async move {
                    let (pre_ms, settle_ms, resync_ms) = linux_startup_settle_ms(is_autostart);
                    if pre_ms > 0 {
                        tokio::time::sleep(std::time::Duration::from_millis(pre_ms)).await;
                    }
                    let _ = tokio::task::spawn_blocking(|| {
                        let _ = router::cable::run_bundled_driver_provisioner("Global Mic");
                    })
                    .await;
                    let _ = handle_pa.emit("audio-devices-changed", ());
                    if settle_ms > 0 {
                        tokio::time::sleep(std::time::Duration::from_millis(settle_ms)).await;
                    }
                    if let Some((auto_in, auto_out)) = auto_devices {
                        let started_ok = tokio::task::spawn_blocking(move || {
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
                                false
                            } else {
                                true
                            }
                        })
                        .await
                        .unwrap_or(false);
                        if started_ok && resync_ms > 0 {
                            tauri::async_runtime::spawn(async move {
                                tokio::time::sleep(std::time::Duration::from_millis(resync_ms))
                                    .await;
                                if mic_resync.wants_running() && mic_resync.is_running() {
                                    let _ = tokio::task::spawn_blocking(move || {
                                        let _ = mic_resync.attempt_auto_recovery("post-boot settle");
                                    })
                                    .await;
                                }
                            });
                        }
                    }

                    let mut last_sig: Option<String> = None;
                    loop {
                        tokio::time::sleep(std::time::Duration::from_secs(5)).await;
                        let sig = tokio::task::spawn_blocking(|| {
                            let s = std::process::Command::new("pactl")
                                .env("LC_ALL", "C")
                                .args(["list", "short", "sources"])
                                .output()
                                .ok()
                                .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
                                .unwrap_or_default();
                            let k = std::process::Command::new("pactl")
                                .env("LC_ALL", "C")
                                .args(["list", "short", "sinks"])
                                .output()
                                .ok()
                                .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
                                .unwrap_or_default();
                            format!("{s}\n---\n{k}")
                        })
                        .await
                        .unwrap_or_default();

                        if let Some(ref prev) = last_sig {
                            if *prev != sig && !sig.trim().is_empty() {
                                let _ = handle_pa.emit("audio-devices-changed", ());
                            }
                        }
                        if !sig.trim().is_empty() {
                            last_sig = Some(sig);
                        }
                    }
                });
            }

            // 0. Deferred AI Mic auto-start (off the main thread, strictly after AudioRouter exists)
            // Linux runs auto-start inside Block 0a instead, serialized strictly AFTER
            // PipeWire provisioning + link settle (zero race on fresh boot).
            #[cfg(not(target_os = "linux"))]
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

            // 2. Bridge Chat broadcast -> spam/blacklist filter -> recent buffer + Tauri events
            let mut chat_rx = chat.tx.subscribe();
            let handle_chat = handle.clone();
            let chat_recent_ref = chat.clone();
            tauri::async_runtime::spawn(async move {
                use tokio::sync::broadcast::error::RecvError;
                loop {
                    match chat_rx.recv().await {
                        Ok(msg) => {
                            if chat_recent_ref.is_message_blocked(&msg) {
                                chat_recent_ref.record_blocked();
                                continue;
                            }
                            if chat_recent_ref.record_recent(msg.clone()) {
                                let _ = handle_chat.emit("chat-message", &msg);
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
                    #[cfg(target_os = "linux")]
                    {
                        let sel = mic_watchdog.get_profile().selected_input;
                        let _ = tokio::task::spawn_blocking(move || {
                            let pref = if sel.is_empty() {
                                None
                            } else {
                                Some(sel.as_str())
                            };
                            MicEngine::enforce_linux_global_mic_guards(pref);
                        })
                        .await;
                    }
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

                    let mut idle_wait = false;
                    loop {
                        let sleep_ms = if idle_wait { 500 } else { 65 };
                        tokio::time::sleep(std::time::Duration::from_millis(sleep_ms)).await;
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
                            idle_wait = true;
                            if prev_hover {
                                if let Ok(mut ov) = chat_dodge.overlay_state.lock() {
                                    ov.cursor_hovering = false;
                                }
                                sync_and_emit_overlay_state(&handle_dodge, &chat_dodge);
                            }
                            continue;
                        }
                        idle_wait = false;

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
                                            tauri::async_runtime::spawn(async move {
                                                // Brief pause so physical Alt+S is released before SendInput sends Discord combo
                                                tokio::time::sleep(std::time::Duration::from_millis(140)).await;
                                                let _ = apply_streamer_mode_internal(
                                                    h, m, r, c, s, sm, dt, dr, br, None, "Alt+S",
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

            // 6b. Linux Wayland/Desktop Global Shortcuts via XDG Portal (`org.freedesktop.portal.GlobalShortcuts`)
            #[cfg(target_os = "linux")]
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
                    // Retry with backoff: a portal not ready at boot or a
                    // transient failure must not permanently disable
                    // global hotkeys. The loop is window-independent, so
                    // Alt+M keeps working while minimized/hidden.
                    let mut backoff_ms = 1_000_u64;
                    loop {
                        let died = run_linux_portal_hotkeys(
                            handle_hk.clone(),
                            chat_hk.clone(),
                            mic_hk.clone(),
                            router_hk.clone(),
                            cfg_hk.clone(),
                            sm_hk.clone(),
                            dt_hk.clone(),
                            dr_hk.clone(),
                            br_hk.clone(),
                        );
                        std::thread::sleep(std::time::Duration::from_millis(backoff_ms));
                        backoff_ms = (backoff_ms * 2).min(10_000);
                        if !died {
                            backoff_ms = 1_000;
                        }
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
                                let sel_in = m_wake.get_profile().selected_input;
                                let pref = if sel_in.is_empty() {
                                    None
                                } else {
                                    Some(sel_in.as_str())
                                };
                                if let Some(restored) =
                                    router::cable::restore_default_capture_if_hijacked(pref)
                                {
                                    eprintln!(
                                        "[StreamerKit] Restored Windows Default Input after wake -> '{restored}'"
                                    );
                                }
                                let app_c = c_wake.get();
                                if app_c.lock_hw_mic_volume {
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
                                        let _sm_guard = streamer_mode_mutex().lock().await;
                                        let app_now = cfg_rec.get();
                                        if sm_rec.load(Ordering::SeqCst)
                                            && app_now.streamer_mode_discord_sync
                                            && !dt_rec.load(Ordering::SeqCst)
                                        {
                                            let hk = app_now.streamer_mode_discord_hotkey.clone();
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
                                                        discord_hotkey: app_now
                                                            .streamer_mode_discord_hotkey
                                                            .clone(),
                                                        message: "Discord opened — Streamer Mode synced automatically".into(),
                                                    },
                                                );
                                            }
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
                                            Some(true),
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
                                            Some(false),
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
            unlock_linux_hardware_amp,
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
            toggle_mic_monitor,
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
            refresh_router_apps,
            open_volume_mixer,
            hide_volume_mixer,
            open_main_router,
            get_router_meters,
            update_router_strip,
            assign_router_app,
            update_router_master,
            update_discord_iem_mode,
            auto_setup_obs_audio,
            get_router_audio_urls,
            set_router_stream_cable,
            rename_stream_cable_windows,
            install_bundled_stream_driver,
            install_bundled_mic_driver,
            rename_mic_cable_windows,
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
            repaint_chat_overlay,
            get_now_playing,
            get_media_config,
            update_media_config,
            set_media_filter,
            get_overlay_urls,
            export_full_backup,
            import_full_backup,
            save_backup_to_folder,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Streamer Kit");
}

#[cfg(test)]
mod tests {
    use super::{
        linux_lock_retry_attempts, linux_startup_settle_ms, parse_linux_portal_shortcut_id,
        should_apply_linux_cursor_ignore, should_repaint_linux_chat_overlay,
        xdg_portal_request_path, LinuxShortcutAction,
    };
    #[cfg(target_os = "linux")]
    use super::linux_portal_session_handle;

    #[test]
    fn linux_cursor_ignore_guard_blocks_hidden_window_panic() {
        // Hidden window -> skip to prevent tao-0.38.0 unwrap() panic
        assert!(!should_apply_linux_cursor_ignore(true, false));
        // Visible window -> safe to apply ignore
        assert!(should_apply_linux_cursor_ignore(true, true));
        // Clearing ignore is always safe, realized or not
        assert!(should_apply_linux_cursor_ignore(false, false));
        assert!(should_apply_linux_cursor_ignore(false, true));
    }

    #[test]
    fn linux_chat_overlay_repaint_guard_checks_caller_and_visibility() {
        assert!(should_repaint_linux_chat_overlay("chat-overlay", true));
        assert!(should_repaint_linux_chat_overlay("main", true));
        assert!(!should_repaint_linux_chat_overlay("chat-overlay", false));
        assert!(!should_repaint_linux_chat_overlay("main", false));
        assert!(!should_repaint_linux_chat_overlay("volume-mixer", true));
        assert!(!should_repaint_linux_chat_overlay("", true));
    }

    #[test]
    fn linux_startup_settle_delays_autostart_and_keeps_manual_launch_fast() {
        // PC boot: 3 s pre-provision settle + 500 ms link settle + 4 s post-boot resync.
        assert_eq!(linux_startup_settle_ms(true), (3_000, 500, 4_000));
        // Manual launch: instant (no boot delay, no extra resync) but still a 300 ms
        // link settle so provisioning precedes mic auto-start.
        assert_eq!(linux_startup_settle_ms(false), (0, 300, 0));
    }

    #[test]
    fn linux_lock_retry_attempts_waits_for_relaunch_only() {
        // Updater-spawned `--relaunch` child: retry flock 80 × 100 ms (~8 s) so it
        // survives until the old process exits cleanly and releases the lock.
        assert_eq!(linux_lock_retry_attempts(true), 80);
        // Normal launch: single attempt, exit immediately if another instance runs.
        assert_eq!(linux_lock_retry_attempts(false), 1);
    }

    #[test]
    fn xdg_portal_request_path_formats_dbus_unique_name() {
        assert_eq!(
            xdg_portal_request_path(":1.281", "sk_cs_42"),
            "/org/freedesktop/portal/desktop/request/1_281/sk_cs_42"
        );
        assert_eq!(
            xdg_portal_request_path("1.99", "tok"),
            "/org/freedesktop/portal/desktop/request/1_99/tok"
        );
    }

    #[test]
    fn linux_portal_shortcut_id_maps_all_five_actions_and_rejects_unknown() {
        assert_eq!(parse_linux_portal_shortcut_id("toggle-mic-mute"), Some(LinuxShortcutAction::ToggleMicMute));
        assert_eq!(parse_linux_portal_shortcut_id("toggle-streamer-mode"), Some(LinuxShortcutAction::ToggleStreamerMode));
        assert_eq!(parse_linux_portal_shortcut_id("toggle-ghost-hud"), Some(LinuxShortcutAction::ToggleGhostHud));
        assert_eq!(parse_linux_portal_shortcut_id("lock-ghost-hud"), Some(LinuxShortcutAction::LockGhostHud));
        assert_eq!(parse_linux_portal_shortcut_id("peek-ghost-hud"), Some(LinuxShortcutAction::PeekGhostHud));
        assert_eq!(parse_linux_portal_shortcut_id("unknown"), None);
        assert_eq!(parse_linux_portal_shortcut_id(""), None);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_portal_session_handle_extracts_only_successful_nonblank_handles() {
        use dbus::arg::{PropMap, Variant};
        let mut ok: PropMap = PropMap::new();
        ok.insert(
            "session_handle".into(),
            Variant(Box::new("/org/freedesktop/portal/desktop/session/1".to_string())),
        );
        assert_eq!(
            linux_portal_session_handle(0, &ok).as_deref(),
            Some("/org/freedesktop/portal/desktop/session/1")
        );
        // Error response: rejected even with a handle present.
        assert_eq!(linux_portal_session_handle(1, &ok), None);
        // Blank handle: rejected.
        let mut blank: PropMap = PropMap::new();
        blank.insert(
            "session_handle".into(),
            Variant(Box::new("   ".to_string())),
        );
        assert_eq!(linux_portal_session_handle(0, &blank), None);
        // No handle key at all: rejected.
        assert_eq!(linux_portal_session_handle(0, &PropMap::new()), None);
    }

    #[test]
    fn linux_webkit_env_defaults_preserve_explicit_user_overrides() {
        let all_missing = select_missing_linux_webkit_env_defaults(|_| false);
        assert_eq!(
            all_missing,
            vec![
                ("WEBKIT_DISABLE_DMABUF_RENDERER", "1"),
                ("WEBKIT_DISABLE_COMPOSITING_MODE", "1"),
                ("__NV_DISABLE_EXPLICIT_SYNC", "1"),
            ]
        );

        let partial = select_missing_linux_webkit_env_defaults(|k| {
            k == "WEBKIT_DISABLE_COMPOSITING_MODE"
        });
        assert_eq!(
            partial,
            vec![
                ("WEBKIT_DISABLE_DMABUF_RENDERER", "1"),
                ("__NV_DISABLE_EXPLICIT_SYNC", "1"),
            ]
        );

        let all_present = select_missing_linux_webkit_env_defaults(|_| true);
        assert!(all_present.is_empty());
    }
}
