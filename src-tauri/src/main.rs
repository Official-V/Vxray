#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod commands;
mod core;

use core::manager::CoreManager;
use core::settings::SettingsManager;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

pub static HANDING_OFF_TO_ELEVATED: AtomicBool = AtomicBool::new(false);
static JOB_HANDLE: AtomicIsize = AtomicIsize::new(0);
static LAST_TRAY_OPEN_MS: AtomicU64 = AtomicU64::new(0);

pub struct TrayTelemetryState {
    pub snapshot: Mutex<serde_json::Value>,
    pub last_click: Mutex<Option<(i32, i32)>>,
}

use tauri::{
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    Emitter, Manager,
};

#[cfg(not(windows))]
use tauri::menu::{Menu, MenuItem};

fn now_epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Clamps the tray popup top-left coordinates (in physical screen pixels) so it
/// opens right above the taskbar centered over the click point and stays wholly
/// inside the active monitor's work area.
fn clamp_tray_popup_position(
    click_x: i32,
    click_y: i32,
    popup_w: i32,
    popup_h: i32,
    work_left: i32,
    work_top: i32,
    work_right: i32,
    work_bottom: i32,
    margin: i32,
) -> (i32, i32) {
    let min_x = work_left + margin;
    let max_x = (work_right - popup_w - margin).max(min_x);
    let x = (click_x - popup_w / 2).clamp(min_x, max_x);

    let min_y = work_top + margin;
    let max_y = (work_bottom - popup_h - margin).max(min_y);
    let work_mid_y = work_top + (work_bottom - work_top) / 2;
    let desired_y = if click_y >= work_mid_y {
        // Bottom taskbar (standard Windows): sit cleanly above the work area bottom edge
        work_bottom - popup_h - margin
    } else {
        // Top taskbar: drop cleanly below the top edge
        work_top + margin
    };
    let y = desired_y.clamp(min_y, max_y);
    (x, y)
}

fn show_main_window(app: &tauri::AppHandle) {
    if let Some(tray_win) = app.get_webview_window("tray-popup") {
        let _ = tray_win.hide();
    }
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

fn quit_app_cleanly(app: &tauri::AppHandle) {
    if let Some(tray_win) = app.get_webview_window("tray-popup") {
        let _ = tray_win.hide();
    }
    {
        let settings_state = app.state::<Mutex<SettingsManager>>();
        if let Ok(s) = settings_state.lock() {
            s.flush_stats_if_dirty();
        };
    }
    let state = app.state::<Mutex<CoreManager>>();
    let (core_p, tracker_p, tun_p) = {
        let mut core = state.lock().unwrap();
        core.clear_proxy_if(true);
        core.clear_server_host_route();
        (
            core.take_core_process(),
            core.take_tracker_process(),
            core.take_tun_process(),
        )
    };
    if let Some(mut p) = core_p {
        let _ = p.kill();
        let _ = p.wait();
    }
    if let Some(mut p) = tracker_p {
        let _ = p.kill();
        let _ = p.wait();
    }
    if let Some(mut p) = tun_p {
        let _ = p.kill();
        let _ = p.wait();
    }
    std::process::exit(0);
}

#[cfg(windows)]
fn get_monitor_work_area(px: i32, py: i32) -> Option<(i32, i32, i32, i32)> {
    unsafe {
        use windows_sys::Win32::Foundation::POINT;
        use windows_sys::Win32::Graphics::Gdi::{
            GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTONEAREST,
        };
        let pt = POINT { x: px, y: py };
        let hmon = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
        if hmon == 0 {
            return None;
        }
        let mut mi: MONITORINFO = std::mem::zeroed();
        mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        if GetMonitorInfoW(hmon, &mut mi) == 0 {
            return None;
        }
        Some((
            mi.rcWork.left,
            mi.rcWork.top,
            mi.rcWork.right,
            mi.rcWork.bottom,
        ))
    }
}

#[cfg(windows)]
fn position_and_toggle_tray_popup(app: &tauri::AppHandle, click_x: f64, click_y: f64) {
    let Some(tray_win) = app.get_webview_window("tray-popup") else {
        return;
    };

    if tray_win.is_visible().unwrap_or(false) {
        let _ = tray_win.hide();
        return;
    }

    let scale = tray_win.scale_factor().unwrap_or(1.0);
    let size = tray_win
        .outer_size()
        .unwrap_or_else(|_| tauri::PhysicalSize::new((288.0 * scale) as u32, (304.0 * scale) as u32));
    let popup_w = size.width as i32;
    let popup_h = size.height as i32;
    let cx = click_x.round() as i32;
    let cy = click_y.round() as i32;
    let margin = (8.0 * scale).round() as i32;

    {
        let tray_state = app.state::<TrayTelemetryState>();
        if let Ok(mut guard) = tray_state.last_click.lock() {
            *guard = Some((cx, cy));
        };
    }

    if let Some((wl, wt, wr, wb)) = get_monitor_work_area(cx, cy) {
        let (x, y) = clamp_tray_popup_position(cx, cy, popup_w, popup_h, wl, wt, wr, wb, margin);
        let _ = tray_win.set_position(tauri::Position::Physical(tauri::PhysicalPosition::new(x, y)));
    }

    LAST_TRAY_OPEN_MS.store(now_epoch_ms(), Ordering::SeqCst);
    let _ = tray_win.show();
    let _ = tray_win.set_focus();
    let _ = app.emit_to("tray-popup", "tray-popup-shown", ());
}

#[tauri::command]
fn update_tray_state(
    app: tauri::AppHandle,
    state: tauri::State<'_, TrayTelemetryState>,
    snapshot: serde_json::Value,
) {
    if let Ok(mut guard) = state.snapshot.lock() {
        *guard = snapshot.clone();
    }
    let _ = app.emit_to("tray-popup", "tray-state-update", &snapshot);
}

#[tauri::command]
fn get_tray_state(state: tauri::State<'_, TrayTelemetryState>) -> serde_json::Value {
    state
        .snapshot
        .lock()
        .map(|g| g.clone())
        .unwrap_or_else(|_| serde_json::json!({ "state": "offline" }))
}

#[tauri::command]
fn tray_action(
    app: tauri::AppHandle,
    state: tauri::State<'_, TrayTelemetryState>,
    action: String,
) {
    if let Some(h_str) = action.strip_prefix("resize:") {
        if let Ok(logical_h) = h_str.parse::<f64>() {
            let clamped_h = logical_h.clamp(170.0, 420.0);
            if let Some(tray_win) = app.get_webview_window("tray-popup") {
                let _ = tray_win.set_size(tauri::Size::Logical(tauri::LogicalSize::new(288.0, clamped_h)));
                #[cfg(windows)]
                {
                    let last_click = state.last_click.lock().ok().and_then(|g| *g);
                    if let Some((cx, cy)) = last_click {
                        let scale = tray_win.scale_factor().unwrap_or(1.0);
                        let popup_w = (288.0 * scale).round() as i32;
                        let popup_h = (clamped_h * scale).round() as i32;
                        let margin = (8.0 * scale).round() as i32;
                        if let Some((wl, wt, wr, wb)) = get_monitor_work_area(cx, cy) {
                            let (x, y) = clamp_tray_popup_position(
                                cx, cy, popup_w, popup_h, wl, wt, wr, wb, margin,
                            );
                            let _ = tray_win.set_position(tauri::Position::Physical(
                                tauri::PhysicalPosition::new(x, y),
                            ));
                        }
                    }
                }
            }
        }
        return;
    }

    match action.as_str() {
        "show" => show_main_window(&app),
        "quit" => quit_app_cleanly(&app),
        "hide" => {
            if let Some(tray_win) = app.get_webview_window("tray-popup") {
                let _ = tray_win.hide();
            }
        }
        "toggle_tun" => {
            let _ = app.emit_to("main", "tray-toggle-tun", ());
        }
        _ => {}
    }
}

fn setup_job_object() {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::JobObjects::{
            CreateJobObjectW, SetInformationJobObject, JobObjectExtendedLimitInformation,
            JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
            AssignProcessToJobObject, JOB_OBJECT_LIMIT_BREAKAWAY_OK
        };
        use windows_sys::Win32::System::Threading::GetCurrentProcess;

        let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        if job != 0 {
            let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_BREAKAWAY_OK;
            SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                &info as *const _ as *const _,
                std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            );
            AssignProcessToJobObject(job, GetCurrentProcess());
            JOB_HANDLE.store(job, Ordering::SeqCst);
        }
    }
}

/// Toggles `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE` on the process job object.
/// Only used as a fallback when an outer job blocks `CREATE_BREAKAWAY_FROM_JOB`.
pub fn set_job_kill_on_close(enabled: bool) {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::JobObjects::{
            JobObjectExtendedLimitInformation, SetInformationJobObject,
            JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_BREAKAWAY_OK,
            JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        };
        let job = JOB_HANDLE.load(Ordering::SeqCst);
        if job != 0 {
            let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            info.BasicLimitInformation.LimitFlags = if enabled {
                JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_BREAKAWAY_OK
            } else {
                JOB_OBJECT_LIMIT_BREAKAWAY_OK
            };
            SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                &info as *const _ as *const _,
                std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            );
        }
    }
    #[cfg(not(windows))]
    let _ = enabled;
}

fn parse_handoff_args(args: &[String]) -> (u32, bool) {
    let parent_pid = args
        .iter()
        .position(|a| a == "--elevator-handoff")
        .and_then(|idx| args.get(idx + 1))
        .and_then(|s| s.parse::<u32>().ok())
        .unwrap_or(0);
    let forward_autostart = args.iter().any(|a| a == "--autostart");
    (parent_pid, forward_autostart)
}

/// Runs inside a breakaway helper (`--elevator-handoff <parent_pid> [--autostart]`)
/// completely outside the parent's `KILL_ON_JOB_CLOSE` job object so Windows Appinfo
/// does not assign the elevated child into the exiting parent's job.
#[cfg(windows)]
fn run_elevator_handoff(args: &[String]) -> ! {
    use std::io::Write;
    use std::os::windows::ffi::OsStrExt;

    let (parent_pid, forward_autostart) = parse_handoff_args(args);

    let exe = match std::env::current_exe() {
        Ok(p) => p,
        Err(e) => {
            println!("ERR:{}", e);
            let _ = std::io::stdout().flush();
            std::process::exit(0);
        }
    };
    let dir = exe.parent().map(|p| p.to_path_buf());
    let mut params = format!("--wait-elevate {}", parent_pid);
    if forward_autostart {
        params.push_str(" --autostart");
    }

    let hinst = unsafe {
        let _ = windows_sys::Win32::System::Com::CoInitializeEx(
            std::ptr::null(),
            (windows_sys::Win32::System::Com::COINIT_APARTMENTTHREADED
                | windows_sys::Win32::System::Com::COINIT_DISABLE_OLE1DDE) as u32,
        );
        let exe_wide: Vec<u16> = exe
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let params_wide: Vec<u16> = std::ffi::OsStr::new(&params)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let dir_wide: Option<Vec<u16>> = dir
            .as_ref()
            .map(|p| p.as_os_str().encode_wide().chain(std::iter::once(0)).collect());
        let verb: Vec<u16> = std::ffi::OsStr::new("runas")
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();

        let res = windows_sys::Win32::UI::Shell::ShellExecuteW(
            0 as isize,
            verb.as_ptr(),
            exe_wide.as_ptr(),
            params_wide.as_ptr(),
            dir_wide.as_ref().map_or(std::ptr::null(), |v| v.as_ptr()),
            windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL as i32,
        );
        windows_sys::Win32::System::Com::CoUninitialize();
        res
    };

    if hinst > 32 {
        println!("OK");
        let _ = std::io::stdout().flush();
        std::thread::sleep(std::time::Duration::from_millis(300));
    } else {
        println!("ERR:{}", hinst);
        let _ = std::io::stdout().flush();
    }
    std::process::exit(0);
}

#[cfg(windows)]
fn wait_for_parent_exit(parent_pid: u32) {
    unsafe {
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::System::Threading::{
            OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE,
        };
        let handle = OpenProcess(PROCESS_SYNCHRONIZE, 0, parent_pid);
        if handle != 0 {
            let _ = WaitForSingleObject(handle, 15000);
            CloseHandle(handle);
            // Brief settle so kernel finishes tearing down WebView2/single-instance handles.
            std::thread::sleep(std::time::Duration::from_millis(100));
        } else {
            std::thread::sleep(std::time::Duration::from_millis(250));
        }
    }
}

#[cfg(not(windows))]
fn wait_for_parent_exit(_parent_pid: u32) {
    std::thread::sleep(std::time::Duration::from_millis(300));
}

fn check_single_instance(elevate_parent_pid: Option<u32>) -> bool {
    use std::io::{Read, Write};
    use std::net::TcpStream;
    use std::time::Duration;

    let max_attempts = if elevate_parent_pid.is_some() { 50 } else { 1 };
    let addr = "127.0.0.1:51337".parse().unwrap();

    for attempt in 0..max_attempts {
        match TcpStream::connect_timeout(&addr, Duration::from_millis(500)) {
            Ok(mut stream) => {
                let _ = stream.set_write_timeout(Some(Duration::from_millis(500)));
                let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
                if stream.write_all(b"WAKEUP_VXRAY").is_ok() {
                    let mut buf = [0u8; 32];
                    if let Ok(sz) = stream.read(&mut buf) {
                        let response = String::from_utf8_lossy(&buf[..sz]);
                        if response.starts_with("EXITING") {
                            if attempt + 1 < max_attempts {
                                std::thread::sleep(std::time::Duration::from_millis(100));
                                continue;
                            }
                            return false;
                        }
                        if response.starts_with("OK:") {
                            if let Ok(pid) = response[3..].trim_end_matches('!').parse::<u32>() {
                                if elevate_parent_pid == Some(pid) && attempt + 1 < max_attempts {
                                    std::thread::sleep(std::time::Duration::from_millis(100));
                                    continue;
                                }
                                #[cfg(windows)]
                                unsafe {
                                    windows_sys::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(pid);
                                }
                            }
                            return true;
                        }
                    }
                }
                return false;
            }
            Err(_) => return false,
        }
    }
    false
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    #[cfg(windows)]
    if args.iter().any(|a| a == "--elevator-handoff") {
        run_elevator_handoff(&args);
    }

    let elevate_parent_pid = args
        .iter()
        .position(|a| a == "--wait-elevate")
        .and_then(|idx| args.get(idx + 1))
        .and_then(|s| s.parse::<u32>().ok());
    let has_wait_elevate = args.iter().any(|a| a == "--wait-elevate");

    if has_wait_elevate {
        if let Some(pid) = elevate_parent_pid {
            wait_for_parent_exit(pid);
        } else {
            std::thread::sleep(std::time::Duration::from_millis(500));
        }
    }

    if check_single_instance(elevate_parent_pid) {
        std::process::exit(0);
    }

    setup_job_object();

    let core_manager = CoreManager::new();
    let settings_manager = SettingsManager::new();

    #[cfg(windows)]
    {
        let is_autostart_launch = args.iter().any(|arg| arg == "--autostart");
        if !is_autostart_launch || has_wait_elevate {
            let _ = commands::sync_windows_autostart(settings_manager.settings.ui.auto_start);
            if !has_wait_elevate {
                std::thread::spawn(|| {
                    CoreManager::deduplicate_firewall_rules();
                });
            }
        }
    }

    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.show();
                let _ = window.unminimize();
                let _ = window.set_focus();
            }
        }))
        .plugin(tauri_plugin_shell::init())
        .manage(Mutex::new(core_manager))
        .manage(Mutex::new(settings_manager))
        .manage(TrayTelemetryState {
            snapshot: Mutex::new(serde_json::json!({ "state": "offline" })),
            last_click: Mutex::new(None),
        })
        .setup(|app| {
            let app_handle = app.handle().clone();
            std::thread::spawn(move || {
                use std::io::{Read, Write};
                let listener = std::net::TcpListener::bind("127.0.0.1:51337");
                if let Ok(listener) = listener {
                    for stream in listener.incoming() {
                        if let Ok(mut s) = stream {
                            let mut buf = [0u8; 12];
                            let _ = s.set_read_timeout(Some(std::time::Duration::from_millis(500)));
                            if s.read_exact(&mut buf).is_ok() && &buf == b"WAKEUP_VXRAY" {
                                if HANDING_OFF_TO_ELEVATED.load(Ordering::SeqCst) {
                                    let _ = s.write_all(b"EXITING!");
                                    continue;
                                }
                                let pid = std::process::id();
                                let response = format!("OK:{}!", pid);
                                let _ = s.write_all(response.as_bytes());
                                
                                let app_clone = app_handle.clone();
                                tauri::async_runtime::spawn(async move {
                                    if let Some(window) = app_clone.get_webview_window("main") {
                                        let _ = window.show();
                                        let _ = window.unminimize();
                                        let _ = window.set_focus();
                                    }
                                });
                            }
                        }
                    }
                }
            });

            // Cleanup orphaned cores and proxy settings. Done here so secondary instances (which exit early) don't trigger it.
            {
                let state = app.state::<Mutex<CoreManager>>();
                let core = state.lock().unwrap();
                core.kill_all_cores();
                core.clear_system_proxy();
            }

            #[cfg(windows)]
            let _tray = TrayIconBuilder::new()
                .icon(app.default_window_icon().unwrap().clone())
                .tooltip("Vxray")
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click {
                        button,
                        button_state: MouseButtonState::Up,
                        position,
                        ..
                    } = event
                    {
                        match button {
                            MouseButton::Left => show_main_window(tray.app_handle()),
                            MouseButton::Right => {
                                position_and_toggle_tray_popup(tray.app_handle(), position.x, position.y);
                            }
                            _ => {}
                        }
                    }
                })
                .build(app)?;

            #[cfg(not(windows))]
            let _tray = {
                let quit_i = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
                let show_i = MenuItem::with_id(app, "show", "Show", true, None::<&str>)?;
                let menu = Menu::with_items(app, &[&show_i, &quit_i])?;
                TrayIconBuilder::new()
                    .menu(&menu)
                    .icon(app.default_window_icon().unwrap().clone())
                    .on_menu_event(|app, event| match event.id.as_ref() {
                        "quit" => quit_app_cleanly(app),
                        "show" => show_main_window(app),
                        _ => {}
                    })
                    .on_tray_icon_event(|tray, event| {
                        if let TrayIconEvent::Click {
                            button: MouseButton::Left,
                            button_state: MouseButtonState::Up,
                            ..
                        } = event
                        {
                            show_main_window(tray.app_handle());
                        }
                    })
                    .build(app)?
            };

            // Handle start-minimized: if auto_start + start_minimized are both on AND launched via --autostart, hide the window
            {
                let settings_state = app.state::<Mutex<SettingsManager>>();
                let s = settings_state.lock().unwrap();
                let is_autostart_launch = std::env::args().any(|arg| arg == "--autostart");

                let should_hide = s.settings.ui.auto_start
                    && s.settings.ui.start_minimized
                    && is_autostart_launch;
                if !should_hide {
                    if let Some(window) = app.get_webview_window("main") {
                        let _ = window.show();
                        let _ = window.unminimize();
                        let _ = window.set_focus();
                    }
                }
            }

            Ok(())
        })
        .on_window_event(|window, event| match event {
            tauri::WindowEvent::CloseRequested { api, .. } => {
                let _ = window.hide();
                api.prevent_close();
            }
            tauri::WindowEvent::Focused(false) if window.label() == "tray-popup" => {
                let elapsed = now_epoch_ms().saturating_sub(LAST_TRAY_OPEN_MS.load(Ordering::SeqCst));
                if elapsed > 180 {
                    let _ = window.hide();
                }
            }
            _ => {}
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_item_stats,
            commands::switch_tun_mode,
            commands::delete_manual_server,
            commands::get_routing_rules,
            commands::add_live_traffic,
            commands::get_routing_settings,
            commands::add_routing_rule,
            commands::delete_routing_rule,
            commands::toggle_routing_rule,
            commands::update_routing_preset,
            commands::update_dns_settings,
            commands::is_start_minimized,
            commands::minimize_window,
            commands::close_window,
            commands::drag_window,
            commands::get_servers,
            commands::add_server,
            commands::add_servers,
            commands::get_subscriptions,
            commands::add_subscription,
            commands::toggle_auto_update,
            commands::delete_server,
            commands::edit_server,
            commands::delete_subscription,
            commands::edit_subscription,
            commands::update_subscription,
            commands::connect,
            commands::disconnect,
            commands::check_ip,
            commands::test_all_latency,
            commands::test_single_latency,
            commands::cancel_latency_tests,
            commands::start_latency_tests,
            commands::get_live_ping,
            commands::maximize_window,
            commands::set_auto_update_subs,
            commands::set_live_ping_enabled,
            commands::set_auto_reconnect,
            commands::set_auto_start,
            commands::set_start_minimized,
            commands::save_last_connection,
            commands::get_auto_reconnect_info,
            commands::update_core_settings,
            commands::get_core_settings,
            commands::restart_as_admin,
            commands::toggle_tun,
            commands::is_admin,
            commands::clear_data,
            commands::is_core_alive,
            commands::get_tun_enabled,
            commands::get_startup_settings,
            commands::toggle_pin_subscription,
            commands::save_subscription_order,
            commands::save_server_order,
            commands::is_tracker_running,
            commands::copy_to_clipboard,
            commands::read_from_clipboard,
            commands::clear_manual_servers
        ,
            commands::get_dns_settings,
            commands::set_theme,
            commands::set_language,
            commands::get_language,
            commands::browse_executable,
            commands::detect_installed_apps,
            commands::cached_installed_apps,
            commands::process_rule_status,
            commands::xray_configs_to_links,
            commands::revive_tun,
            commands::test_all_tcp_ping,
            crate::core::update::check_for_updates,
            crate::core::update::get_release_notes,
            crate::core::update::download_update,
            crate::core::update::pause_update_download,
            crate::core::update::cancel_update_download,
            crate::core::update::get_update_download_state,
            crate::core::update::install_update,
            crate::core::update::get_system_info,
            crate::core::update::get_app_version,
            crate::core::update::open_external_url,
            update_tray_state,
            get_tray_state,
            tray_action])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

#[cfg(test)]
mod tests {
    use super::{clamp_tray_popup_position, parse_handoff_args};

    #[test]
    fn parse_handoff_args_extracts_pid_and_autostart() {
        let a = vec![
            "vxray-rust.exe".to_string(),
            "--elevator-handoff".to_string(),
            "4242".to_string(),
        ];
        assert_eq!(parse_handoff_args(&a), (4242, false));

        let b = vec![
            "vxray-rust.exe".to_string(),
            "--elevator-handoff".to_string(),
            "9001".to_string(),
            "--autostart".to_string(),
        ];
        assert_eq!(parse_handoff_args(&b), (9001, true));
    }

    #[test]
    fn clamp_tray_popup_stays_inside_work_area() {
        // Bottom-right corner click on 1920x1080 monitor (work area 1920x1040)
        let (x, y) = clamp_tray_popup_position(1850, 1060, 280, 280, 0, 0, 1920, 1040, 8);
        assert_eq!(x, 1920 - 280 - 8);
        assert_eq!(y, 1040 - 280 - 8);

        // Top taskbar click
        let (tx, ty) = clamp_tray_popup_position(1600, 18, 280, 280, 0, 40, 1920, 1080, 8);
        assert_eq!(tx, 1600 - 140);
        assert_eq!(ty, 48);
    }
}
