#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod commands;
mod core;

use core::manager::CoreManager;
use core::settings::SettingsManager;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::Mutex;

pub static HANDING_OFF_TO_ELEVATED: AtomicBool = AtomicBool::new(false);
static JOB_HANDLE: AtomicIsize = AtomicIsize::new(0);
use tauri::{
    menu::{Menu, MenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    Manager,
};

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

            let quit_i = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
            let show_i = MenuItem::with_id(app, "show", "Show", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&show_i, &quit_i])?;

            let _tray = TrayIconBuilder::new()
                .menu(&menu)
                .icon(app.default_window_icon().unwrap().clone())
                .on_menu_event(|app, event| match event.id.as_ref() {
                    "quit" => {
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
                    "show" => {
                        if let Some(window) = app.get_webview_window("main") {
                            let _ = window.show();
                            let _ = window.unminimize();
                            let _ = window.set_focus();
                        }
                    }
                    _ => {}
                })
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = event
                    {
                        if let Some(window) = tray.app_handle().get_webview_window("main") {
                            let _ = window.show();
                            let _ = window.unminimize();
                            let _ = window.set_focus();
                        }
                    }
                })
                .build(app)?;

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
                window.hide().unwrap();
                api.prevent_close();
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
            crate::core::update::open_external_url])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

#[cfg(test)]
mod tests {
    use super::parse_handoff_args;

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
}
