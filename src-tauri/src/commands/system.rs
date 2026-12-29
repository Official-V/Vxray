// Auto-organized Tauri commands split from the original monolithic commands.rs.
use super::*;

#[tauri::command]
pub fn minimize_window(window: tauri::Window) {
    window.minimize().unwrap_or(());
}

#[tauri::command]
pub fn close_window(window: tauri::Window) {
    window.close().unwrap_or(());
}

#[tauri::command]
pub fn drag_window(window: tauri::Window) {
    window.start_dragging().unwrap_or(());
}

#[tauri::command]
pub fn maximize_window(window: tauri::Window) {
    if window.is_maximized().unwrap_or(false) {
        window.unmaximize().unwrap_or(());
    } else {
        window.maximize().unwrap_or(());
    }
}

#[tauri::command]
pub async fn restart_as_admin(
    app: tauri::AppHandle,
    settings: tauri::State<'_, std::sync::Mutex<SettingsManager>>,
) -> Result<(), String> {
    if let Ok(s) = settings.lock() {
        let _ = s.save();
        s.flush_stats_if_dirty();
    }

    let exe = std::env::current_exe().map_err(|e| e.to_string())?;

    // Launch elevated replacement OUTSIDE our KILL_ON_JOB_CLOSE job object via a
    // breakaway `--elevator-handoff` helper, while keeping this process alive until UAC
    // succeeds so declining UAC keeps Vxray open cleanly.
    // Keep `--autostart` ONLY if this process auto-started AND the window is still hidden.
    #[cfg(target_os = "windows")]
    {
        use std::io::{BufRead, BufReader};
        use std::os::windows::process::CommandExt;
        use std::process::{Command, Stdio};

        let my_pid = std::process::id();
        let was_autostart = std::env::args().any(|a| a == "--autostart");
        let window_visible = app
            .get_webview_window("main")
            .and_then(|w| w.is_visible().ok())
            .unwrap_or(true);
        let forward_autostart = was_autostart && !window_visible;
        let exe_clone = exe.clone();

        tokio::task::spawn_blocking(move || -> Result<(), String> {
            const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x01000000;
            const CREATE_NO_WINDOW: u32 = 0x08000000;

            let mut cmd = Command::new(&exe_clone);
            cmd.args(["--elevator-handoff", &my_pid.to_string()]);
            if forward_autostart {
                cmd.arg("--autostart");
            }
            cmd.creation_flags(CREATE_BREAKAWAY_FROM_JOB | CREATE_NO_WINDOW)
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::null());

            match cmd.spawn() {
                Ok(mut child) => {
                    let line = child
                        .stdout
                        .take()
                        .and_then(|out| {
                            let mut reader = BufReader::new(out);
                            let mut s = String::new();
                            reader.read_line(&mut s).ok().map(|_| s)
                        })
                        .unwrap_or_default();
                    let trimmed = line.trim();
                    if trimmed == "OK" {
                        return Ok(());
                    }
                    let _ = child.wait();
                    if let Some(code) = trimmed.strip_prefix("ERR:") {
                        return Err(format!("Elevation cancelled or failed (code {})", code));
                    }
                    return Err("Elevation helper exited unexpectedly".to_string());
                }
                Err(_) => {
                    // Fallback when an outer job forbids CREATE_BREAKAWAY_FROM_JOB:
                    // clear KILL_ON_JOB_CLOSE on our own job so exit(0) does not kill the child.
                    crate::set_job_kill_on_close(false);
                }
            }

            let mut params = format!("--wait-elevate {}", my_pid);
            if forward_autostart {
                params.push_str(" --autostart");
            }
            let dir_clone = exe_clone.parent().map(|p| p.to_path_buf());
            let hinst = unsafe {
                let _ = windows_sys::Win32::System::Com::CoInitializeEx(
                    std::ptr::null(),
                    (windows_sys::Win32::System::Com::COINIT_APARTMENTTHREADED
                        | windows_sys::Win32::System::Com::COINIT_DISABLE_OLE1DDE)
                        as u32,
                );
                let exe_wide: Vec<u16> = exe_clone
                    .as_os_str()
                    .encode_wide()
                    .chain(std::iter::once(0))
                    .collect();
                let params_wide: Vec<u16> = std::ffi::OsStr::new(&params)
                    .encode_wide()
                    .chain(std::iter::once(0))
                    .collect();
                let dir_wide: Option<Vec<u16>> = dir_clone.as_ref().map(|p| {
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
            if hinst <= 32 {
                crate::set_job_kill_on_close(true);
                return Err(format!("Elevation cancelled or failed (code {})", hinst));
            }
            Ok(())
        })
        .await
        .map_err(|e| format!("Elevation launcher failed: {}", e))??;

        unsafe {
            windows_sys::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(u32::MAX);
        }
    }

    #[cfg(not(target_os = "windows"))]
    {
        std::process::Command::new("pkexec")
            .arg(&exe)
            .spawn()
            .map_err(|e| e.to_string())?;
    }

    // Signal TCP wakeup probe and release single-instance locks on the owning main thread
    // so ReleaseMutex / DestroyWindow succeed reliably before we exit.
    crate::HANDING_OFF_TO_ELEVATED.store(true, std::sync::atomic::Ordering::SeqCst);
    let (tx, rx) = std::sync::mpsc::channel();
    let app_for_main = app.clone();
    if app
        .run_on_main_thread(move || {
            tauri_plugin_single_instance::destroy(&app_for_main);
            if let Some(window) = app_for_main.get_webview_window("main") {
                let _ = window.hide();
            }
            let _ = tx.send(());
        })
        .is_ok()
    {
        let _ = rx.recv_timeout(std::time::Duration::from_millis(800));
    } else {
        tauri_plugin_single_instance::destroy(&app);
    }

    // Elevated replacement is launching cleanly; tear down active cores, routes, and proxy before exit.
    {
        let app_ref = app.clone();
        let _ = disconnect_session(&app_ref).await;
    }

    std::process::exit(0);
}

#[tauri::command]
pub fn is_admin(core: tauri::State<std::sync::Mutex<CoreManager>>) -> bool {
    let _c = crate::core::lock_unpoisoned(&core);
    crate::core::manager::CoreManager::is_admin()
}

#[tauri::command]
pub fn clear_data(settings: tauri::State<std::sync::Mutex<SettingsManager>>) -> Result<(), String> {
    let mut s = crate::core::lock_unpoisoned(&settings);
    s.settings.stats.clear();
    let _ = s.save_stats();
    Ok(())
}

#[tauri::command]
pub fn copy_to_clipboard(text: String) -> Result<(), String> {
    let mut clipboard = arboard::Clipboard::new().map_err(|e| e.to_string())?;
    clipboard.set_text(text).map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
pub fn read_from_clipboard() -> Result<String, String> {
    let mut clipboard = arboard::Clipboard::new().map_err(|e| e.to_string())?;
    clipboard.get_text().map_err(|e| e.to_string())
}

#[tauri::command]
pub fn get_recent_logs(ring: tauri::State<'_, Arc<crate::core::logs::LogRing>>) -> Vec<String> {
    ring.recent()
}

#[tauri::command]
pub fn get_diagnostic_bundle(
    ring: tauri::State<'_, Arc<crate::core::logs::LogRing>>,
    settings: tauri::State<'_, Mutex<SettingsManager>>,
    core: tauri::State<'_, Mutex<CoreManager>>,
) -> String {
    let summary = {
        let s = lock_unpoisoned(&settings);
        let mut c = lock_unpoisoned(&core);
        json!({
            "core_choice": s.settings.core_choice,
            "running": c.is_alive(),
            "tun_expected": c.tun_expected,
            "ui_tun_enabled": s.settings.ui.tun_enabled,
            "local_port": c.local_port,
            "clash_port": c.clash_port,
            "tls_fragment": s.settings.tls_fragment,
            "strict_route": s.settings.strict_route,
            "ipv6_mode": s.settings.ipv6_mode,
            "tun_stack": s.settings.tun_stack,
            "tun_mtu": s.settings.tun_mtu,
            "fakeip_enabled": s.settings.fakeip_enabled,
            "block_quic": s.settings.block_quic,
            "allow_lan": s.settings.allow_lan,
            "allow_insecure_tls": s.settings.allow_insecure_tls,
            "bypass_iran": s.settings.bypass_iran,
            "bypass_lan": s.settings.bypass_lan,
            "block_ads": s.settings.block_ads,
            "proxy_only_mode": s.settings.proxy_only_mode,
            "remote_dns": s.settings.remote_dns,
            "local_dns": s.settings.local_dns,
        })
        .to_string()
    };
    let data_dir = { lock_unpoisoned(&core).data_dir.clone() };
    let extra = vec![
        format!(
            "--- core.log tail ---\n{}",
            tail_log_file(&data_dir.join("core.log"), 40).join("\n")
        ),
        format!(
            "--- tun.log tail ---\n{}",
            tail_log_file(&data_dir.join("tun.log"), 40).join("\n")
        ),
    ];
    let version = env!("CARGO_PKG_VERSION");
    build_diagnostic_bundle(version, &summary, ring.inner(), &extra)
}
