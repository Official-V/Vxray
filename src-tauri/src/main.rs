#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use serde_json::json;
use tauri::{
    menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    AppHandle, Emitter, Listener, Manager,
};
use vxray_rust::core::logs::LogRing;
use vxray_rust::core::manager::CoreManager;
use vxray_rust::core::settings::SettingsManager;
use vxray_rust::{commands, core};

const TRAY_ID: &str = "vxray-main-tray";
static TRAY_SERVER_LINKS: once_cell::sync::Lazy<Mutex<Vec<String>>> =
    once_cell::sync::Lazy::new(|| Mutex::new(Vec::new()));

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
        let dir_wide: Option<Vec<u16>> = dir.as_ref().map(|p| {
            p.as_os_str()
                .encode_wide()
                .chain(std::iter::once(0))
                .collect()
        });
        let verb: Vec<u16> = std::ffi::OsStr::new("runas")
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();

        let res = windows_sys::Win32::UI::Shell::ShellExecuteW(
            0_isize,
            verb.as_ptr(),
            exe_wide.as_ptr(),
            params_wide.as_ptr(),
            dir_wide.as_ref().map_or(std::ptr::null(), |v| v.as_ptr()),
            windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL,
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
                        if let Some(body) = response.strip_prefix("OK:") {
                            if let Ok(pid) = body.trim_end_matches('!').parse::<u32>() {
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

fn show_main_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

/// Rebuilds the tray menu so status/node, Quick Connect/Disconnect, Toggle TUN, and
/// recent server entries always reflect live session state.
fn refresh_tray(app: &AppHandle) {
    let (running, current_link, tun_enabled, tun_running, recent): (
        bool,
        Option<String>,
        bool,
        bool,
        Vec<(String, String)>,
    ) = {
        let cst = app.state::<Mutex<CoreManager>>();
        let sst = app.state::<Mutex<SettingsManager>>();
        let mut c = vxray_rust::core::lock_unpoisoned(&cst);
        let s = vxray_rust::core::lock_unpoisoned(&sst);
        let running = c.is_alive();
        let current_link = s
            .settings
            .ui
            .last_selected
            .clone()
            .filter(|l| !l.is_empty())
            .or_else(|| {
                s.settings
                    .ui
                    .last_connection_link
                    .clone()
                    .filter(|l| !l.is_empty())
            });
        let mut entries: Vec<(String, String)> = Vec::new();
        if let Some(ref cl) = current_link {
            let remark = s
                .settings
                .servers
                .values()
                .flat_map(|g| g.servers.iter())
                .find(|it| it.get("link").and_then(|v| v.as_str()) == Some(cl.as_str()))
                .and_then(|it| it.get("remark").and_then(|v| v.as_str()))
                .unwrap_or("Current server");
            entries.push((cl.clone(), format!("• {}", remark)));
        }
        for g in s.settings.servers.values() {
            for item in g.servers.iter().take(6) {
                if entries.len() >= 5 {
                    break;
                }
                if let Some(l) = item.get("link").and_then(|v| v.as_str()) {
                    if entries.iter().any(|(ex, _)| ex == l) {
                        continue;
                    }
                    let remark = item
                        .get("remark")
                        .and_then(|v| v.as_str())
                        .unwrap_or("Server");
                    entries.push((
                        l.to_string(),
                        format!("  {}", remark.chars().take(32).collect::<String>()),
                    ));
                }
            }
            if entries.len() >= 5 {
                break;
            }
        }
        (
            running,
            current_link,
            s.settings.ui.tun_enabled,
            c.tun_expected && running,
            entries,
        )
    };

    let node_short = current_link
        .as_deref()
        .and_then(|l| l.split_once('#').map(|(_, r)| r.to_string()))
        .unwrap_or_else(|| "node".to_string());
    let status_label = if running {
        if tun_running {
            format!(
                "Status: Connected · TUN ({})",
                node_short.chars().take(24).collect::<String>()
            )
        } else {
            format!(
                "Status: Connected · System Proxy ({})",
                node_short.chars().take(20).collect::<String>()
            )
        }
    } else {
        "Status: Disconnected".to_string()
    };
    let quick_label = if running {
        "Quick Disconnect"
    } else {
        "Quick Connect"
    };

    let Ok(status_i) = MenuItem::with_id(app, "status", status_label, false, None::<&str>) else {
        return;
    };
    let Ok(quick_i) = MenuItem::with_id(app, "toggle-connect", quick_label, true, None::<&str>)
    else {
        return;
    };
    let Ok(tun_i) = CheckMenuItem::with_id(
        app,
        "toggle-tun",
        "TUN Mode",
        true,
        tun_enabled,
        None::<&str>,
    ) else {
        return;
    };
    let Ok(show_i) = MenuItem::with_id(app, "show", "Show Vxray", true, None::<&str>) else {
        return;
    };
    let Ok(quit_i) = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>) else {
        return;
    };
    let Ok(sep1) = PredefinedMenuItem::separator(app) else {
        return;
    };
    let Ok(sep2) = PredefinedMenuItem::separator(app) else {
        return;
    };

    let Ok(sep3) = PredefinedMenuItem::separator(app) else {
        return;
    };

    let mut server_items = Vec::new();
    {
        let mut links = vxray_rust::core::lock_unpoisoned(&TRAY_SERVER_LINKS);
        links.clear();
        for (idx, (link, label)) in recent.into_iter().enumerate() {
            if let Ok(mi) =
                MenuItem::with_id(app, format!("srv-{}", idx), label, true, None::<&str>)
            {
                links.push(link);
                server_items.push(mi);
            }
        }
    }
    let mut refs: Vec<&dyn tauri::menu::IsMenuItem<tauri::Wry>> =
        vec![&status_i, &sep1, &quick_i, &tun_i];
    if !server_items.is_empty() {
        refs.extend(
            server_items
                .iter()
                .map(|m| m as &dyn tauri::menu::IsMenuItem<tauri::Wry>),
        );
        refs.push(&sep3);
    }
    refs.push(&sep2);
    refs.push(&show_i);
    refs.push(&quit_i);

    if let (Ok(menu), Some(tray)) = (Menu::with_items(app, &refs), app.tray_by_id(TRAY_ID)) {
        let tip = if running {
            if tun_running {
                "Vxray — Connected (TUN)"
            } else {
                "Vxray — Connected (System Proxy)"
            }
        } else {
            "Vxray — Disconnected"
        };
        let _ = tray.set_tooltip(Some(tip));
        let _ = tray.set_menu(Some(menu));
    }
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

    vxray_rust::setup_job_object();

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

    let log_ring = Arc::new(LogRing::new());

    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            show_main_window(app);
        }))
        .plugin(tauri_plugin_shell::init())
        .manage(Mutex::new(core_manager))
        .manage(Mutex::new(settings_manager))
        .manage(log_ring.clone())
        .setup(move |app| {
            let app_handle = app.handle().clone();

            // Remove stale downloaded installers from earlier runs (best-effort cleanup).
            core::update::cleanup_old_installer();

            // TCP single-instance wakeup with UAC elevation handoff protocol (authoritative).
            std::thread::spawn(move || {
                use std::io::{Read, Write};
                let listener = std::net::TcpListener::bind("127.0.0.1:51337");
                if let Ok(listener) = listener {
                    for mut s in listener.incoming().flatten() {
                        let mut buf = [0u8; 12];
                        let _ = s.set_read_timeout(Some(std::time::Duration::from_millis(500)));
                        if s.read_exact(&mut buf).is_ok() && &buf == b"WAKEUP_VXRAY" {
                            if vxray_rust::HANDING_OFF_TO_ELEVATED.load(Ordering::SeqCst) {
                                let _ = s.write_all(b"EXITING!");
                                continue;
                            }
                            let pid = std::process::id();
                            let response = format!("OK:{}!", pid);
                            let _ = s.write_all(response.as_bytes());
                            show_main_window(&app_handle);
                        }
                    }
                }
            });

            // Live core log ring buffer + throttled "core-log" event stream (redacted).
            {
                let data_dir = {
                    let state = app.state::<Mutex<CoreManager>>();
                    let g = vxray_rust::core::lock_unpoisoned(&state);
                    g.data_dir.clone()
                };
                let handle_emit = app.handle().clone();
                let on_new: Arc<dyn Fn(Vec<String>) + Send + Sync> = Arc::new(move |lines| {
                    let _ = handle_emit.emit("core-log", json!({ "lines": lines }));
                });
                core::logs::spawn_log_tailer(
                    data_dir,
                    log_ring.clone(),
                    on_new,
                    Arc::new(AtomicBool::new(false)),
                );
            }

            // Supervise core health, network changes, and sleep/wake recovery.
            core::watchdog::spawn_core_watchdog(app.handle().clone());

            // Cleanup orphaned cores and proxy settings. Done here so secondary instances (which exit early) don't trigger it.
            {
                let state = app.state::<Mutex<CoreManager>>();
                let core_guard = vxray_rust::core::lock_unpoisoned(&state);
                core_guard.kill_all_cores();
                core_guard.clear_system_proxy_if_vxray_leftover();
            }

            let _tray = TrayIconBuilder::with_id(TRAY_ID)
                .tooltip("Vxray")
                .icon(app.default_window_icon().unwrap().clone())
                .on_menu_event(|app, event| match event.id.as_ref() {
                    "quit" => {
                        let app_q = app.clone();
                        std::thread::spawn(move || {
                            tauri::async_runtime::block_on(async move {
                                let _ = commands::disconnect_session(&app_q).await;
                            });
                            std::process::exit(0);
                        });
                    }
                    "show" => show_main_window(app),
                    "toggle-connect" => {
                        let app_c = app.clone();
                        tauri::async_runtime::spawn(async move {
                            let running = {
                                let st = app_c.state::<Mutex<CoreManager>>();
                                let mut c = vxray_rust::core::lock_unpoisoned(&st);
                                c.is_alive()
                            };
                            if running {
                                let _ = commands::disconnect_session(&app_c).await;
                            } else {
                                let (link, tun_mode) = {
                                    let sst = app_c.state::<Mutex<SettingsManager>>();
                                    let s = vxray_rust::core::lock_unpoisoned(&sst);
                                    let link = s
                                        .settings
                                        .ui
                                        .last_selected
                                        .clone()
                                        .filter(|l| !l.is_empty())
                                        .or_else(|| {
                                            s.settings
                                                .ui
                                                .last_connection_link
                                                .clone()
                                                .filter(|l| !l.is_empty())
                                        })
                                        .or_else(|| {
                                            s.settings.servers.values().find_map(|g| {
                                                g.servers.first().and_then(|it| {
                                                    it.get("link")
                                                        .and_then(|v| v.as_str())
                                                        .map(String::from)
                                                })
                                            })
                                        });
                                    (link, s.settings.ui.tun_enabled)
                                };
                                if let Some(l) = link {
                                    if let Err(e) = commands::establish_session(
                                        app_c.clone(),
                                        l,
                                        tun_mode,
                                        false,
                                    )
                                    .await
                                    {
                                        eprintln!("tray quick connect failed: {e}");
                                    }
                                }
                            }
                        });
                    }
                    "toggle-tun" => {
                        let app_c = app.clone();
                        tauri::async_runtime::spawn(async move {
                            let (next_tun, link, running) = {
                                let sst = app_c.state::<Mutex<SettingsManager>>();
                                let s = vxray_rust::core::lock_unpoisoned(&sst);
                                let cst = app_c.state::<Mutex<CoreManager>>();
                                let mut c = vxray_rust::core::lock_unpoisoned(&cst);
                                let next_tun = !s.settings.ui.tun_enabled;
                                let link = s
                                    .settings
                                    .ui
                                    .last_selected
                                    .clone()
                                    .filter(|l| !l.is_empty())
                                    .or_else(|| {
                                        s.settings
                                            .ui
                                            .last_connection_link
                                            .clone()
                                            .filter(|l| !l.is_empty())
                                    });
                                (next_tun, link, c.is_alive())
                            };
                            if running {
                                if let Some(l) = link {
                                    if let Err(e) = commands::establish_session(
                                        app_c.clone(),
                                        l,
                                        next_tun,
                                        false,
                                    )
                                    .await
                                    {
                                        eprintln!("tray toggle tun failed: {e}");
                                    }
                                }
                            } else {
                                let sst = app_c.state::<Mutex<SettingsManager>>();
                                let mut s = vxray_rust::core::lock_unpoisoned(&sst);
                                s.settings.ui.tun_enabled = next_tun;
                                let _ = s.save();
                                refresh_tray(&app_c);
                            }
                        });
                    }
                    "status" => {}
                    id if id.starts_with("srv-") => {
                        let idx: usize = id[4..].parse().unwrap_or(usize::MAX);
                        let link = {
                            let links = vxray_rust::core::lock_unpoisoned(&TRAY_SERVER_LINKS);
                            links.get(idx).cloned()
                        };
                        if let Some(l) = link {
                            let app_c = app.clone();
                            tauri::async_runtime::spawn(async move {
                                let tun_mode = {
                                    let sst = app_c.state::<Mutex<SettingsManager>>();
                                    let g = vxray_rust::core::lock_unpoisoned(&sst);
                                    g.settings.ui.tun_enabled
                                };
                                if let Err(e) =
                                    commands::establish_session(app_c, l, tun_mode, false).await
                                {
                                    eprintln!("tray server switch failed: {e}");
                                }
                            });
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
                        show_main_window(tray.app_handle());
                    }
                })
                .build(app)?;

            refresh_tray(app.handle());

            // Rebuild tray status/entries whenever a session starts, stops, or falls back.
            let app_for_session_evt = app.handle().clone();
            app.listen("session-changed", move |_event| {
                refresh_tray(&app_for_session_evt);
            });

            // Handle start-minimized: if auto_start + start_minimized are both on AND launched via --autostart, hide the window
            {
                let settings_state = app.state::<Mutex<SettingsManager>>();
                let s = vxray_rust::core::lock_unpoisoned(&settings_state);
                let is_autostart_launch = std::env::args().any(|arg| arg == "--autostart");

                let should_hide = s.settings.ui.auto_start
                    && s.settings.ui.start_minimized
                    && is_autostart_launch;
                if !should_hide {
                    show_main_window(app.handle());
                }
            }

            Ok(())
        })
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                window.hide().unwrap_or(());
                api.prevent_close();
            }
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
            commands::clear_manual_servers,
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
            commands::get_recent_logs,
            commands::get_diagnostic_bundle,
            commands::connect_to_fastest,
            commands::find_fastest_server,
            commands::update_geo_rules,
            commands::get_network_settings,
            commands::update_network_settings,
            commands::set_allow_lan,
            core::update::check_for_updates,
            core::update::get_release_notes,
            core::update::download_update,
            core::update::install_update,
            core::update::get_system_info,
            core::update::get_app_version,
            core::update::open_external_url
        ])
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
