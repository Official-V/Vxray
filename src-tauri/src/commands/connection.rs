// Auto-organized Tauri commands split from the original monolithic commands.rs.
use super::*;

#[tauri::command]
pub async fn connect(
    link: String,
    tun_mode: bool,
    reuse_tun: Option<bool>,
    app: tauri::AppHandle,
) -> Result<(), String> {
    establish_session(app, link, tun_mode, reuse_tun.unwrap_or(false)).await
}

#[tauri::command]
pub async fn disconnect(app: tauri::AppHandle) -> Result<(), String> {
    disconnect_session(&app).await
}

#[tauri::command]
pub fn save_last_connection(
    link: String,
    tun_mode: bool,
    settings: tauri::State<std::sync::Mutex<SettingsManager>>,
) -> Result<(), String> {
    let mut s = crate::core::lock_unpoisoned(&settings);
    s.settings.ui.last_connection_link = Some(link);
    s.settings.ui.last_connection_tun = tun_mode;
    let _ = s.save();
    Ok(())
}

#[tauri::command]
#[allow(non_snake_case)]
pub async fn switch_tun_mode(
    tunMode: bool,
    link: String,
    app: tauri::AppHandle,
    core: tauri::State<'_, std::sync::Mutex<CoreManager>>,
) -> Result<(), String> {
    let running = {
        let mut c = lock_unpoisoned(&core);
        c.is_alive()
    };
    if !running {
        // Core is not running; persist the user's mode choice without spawning a session behind their back.
        let st = app.state::<Mutex<SettingsManager>>();
        let mut s = lock_unpoisoned(&st);
        s.settings.ui.tun_enabled = tunMode;
        let _ = s.save();
        if link.is_empty() {
            return Ok(());
        }
    }
    establish_session(app, link, tunMode, false).await
}

#[tauri::command]
pub fn toggle_tun(enabled: bool, settings: tauri::State<std::sync::Mutex<SettingsManager>>) {
    let auto_start_enabled = {
        let mut s = crate::core::lock_unpoisoned(&settings);
        s.settings.ui.tun_enabled = enabled;
        let _ = s.save();
        s.settings.ui.auto_start
    };
    #[cfg(windows)]
    if enabled && auto_start_enabled && CoreManager::is_admin() {
        let _ = sync_windows_autostart(true);
    }
}

#[tauri::command]
pub fn is_tracker_running(
    core: tauri::State<std::sync::Mutex<crate::core::manager::CoreManager>>,
) -> bool {
    let mut c = crate::core::lock_unpoisoned(&core);
    c.is_tracker_running()
}

#[tauri::command]
pub fn is_core_alive(
    core: tauri::State<std::sync::Mutex<crate::core::manager::CoreManager>>,
) -> bool {
    let mut c = crate::core::lock_unpoisoned(&core);
    c.is_alive()
}

#[tauri::command]
pub fn get_tun_enabled(settings: tauri::State<std::sync::Mutex<SettingsManager>>) -> bool {
    crate::core::lock_unpoisoned(&settings)
        .settings
        .ui
        .tun_enabled
}

#[tauri::command]
#[allow(non_snake_case)]
pub fn process_rule_status(
    link: String,
    tunMode: Option<bool>,
    settings: tauri::State<'_, std::sync::Mutex<crate::core::settings::SettingsManager>>,
    core: tauri::State<'_, std::sync::Mutex<CoreManager>>,
) -> Result<String, String> {
    let s = lock_unpoisoned(&settings);
    let effective_tun = match tunMode {
        Some(v) => v,
        None => {
            let mut c = lock_unpoisoned(&core);
            if c.is_alive() {
                c.get_tun_enabled()
            } else {
                s.settings.ui.tun_enabled
            }
        }
    };
    let has_enabled_process_rule = s.settings.routing_rules.iter().any(|r| {
        r.enabled
            && (r.kind == "process" || r.kind == "process_path")
            && !r.pattern.trim().is_empty()
    });
    if !effective_tun && has_enabled_process_rule {
        if let Some(parsed) = parse_link(&link) {
            if link_transport_requires_xray(&parsed) {
                return Ok("link_forces_xray".to_string());
            }
        }
        if let Some(code) = process_rule_conflict(&s.settings.routing_rules, &link, false) {
            return Ok(code);
        }
    }
    Ok(String::new())
}

#[tauri::command]
pub async fn revive_tun(app: tauri::AppHandle) -> Result<bool, String> {
    let (main_alive, tun_enabled, last_is_xray, link_opt) = {
        let st = app.state::<Mutex<CoreManager>>();
        let mut c = lock_unpoisoned(&st);
        let link = {
            let sst = app.state::<Mutex<SettingsManager>>();
            let s = lock_unpoisoned(&sst);
            s.settings
                .ui
                .last_selected
                .clone()
                .or_else(|| s.settings.ui.last_connection_link.clone())
                .filter(|l| !l.is_empty())
        };
        (
            c.is_main_core_alive(),
            c.get_tun_enabled(),
            c.last_is_xray,
            link,
        )
    };
    if !main_alive {
        return Ok(false);
    }
    let Some(link) = link_opt else {
        return Ok(false);
    };
    if !tun_enabled {
        return Ok(true);
    }

    if last_is_xray {
        // Sidecar-based TUN: restart ONLY the sing-box TUN sidecar, leaving Xray alive.
        let app_bg = app.clone();
        let link_bg = link.clone();
        let repair_res = tokio::task::spawn_blocking(move || -> Result<(), String> {
            let sst = app_bg.state::<Mutex<SettingsManager>>();
            let settings_snapshot = {
                let s = lock_unpoisoned(&sst);
                s.settings.clone()
            };
            let cst = app_bg.state::<Mutex<CoreManager>>();
            let mut c = lock_unpoisoned(&cst);
            let lp = c.local_port;
            let cp = c.clash_port;
            let sec = c.clash_secret.clone();
            let exact_ip = extract_host_and_port(&link_bg)
                .map(|(h, _)| h)
                .filter(|h| crate::core::config::is_ip_address(h));
            let sidecar = generate_tun_config_with_clash(
                lp,
                &link_bg,
                exact_ip,
                true,
                settings_snapshot.strict_route,
                settings_snapshot.remote_dns.clone(),
                settings_snapshot.local_dns.clone(),
                Some(&settings_snapshot),
                cp,
                &sec,
            );
            c.tun_expected = true;
            c.start_tun_core(sidecar, true)
        })
        .await
        .map_err(|e| format!("revive task failed: {e}"))?;
        if repair_res.is_ok() {
            let deadline = tokio::time::Instant::now() + TUN_READY_WINDOW;
            while tokio::time::Instant::now() < deadline {
                {
                    let st = app.state::<Mutex<CoreManager>>();
                    let mut c = lock_unpoisoned(&st);
                    if c.is_tun_operational() {
                        let allow_lan = {
                            let sst = app.state::<Mutex<SettingsManager>>();
                            let val = lock_unpoisoned(&sst).settings.allow_lan;
                            val
                        };
                        drop(c);
                        start_session_traffic_monitors(&app, true, true, allow_lan);
                        reset_live_client();
                        emit_session_changed(&app, true, true, Some(&link));
                        return Ok(true);
                    }
                }
                tokio::time::sleep(Duration::from_millis(150)).await;
            }
        }
        // Sidecar could not stay up -> fall back to System Proxy on the still-alive Xray core.
        let ok = {
            let st = app.state::<Mutex<CoreManager>>();
            let mut g = lock_unpoisoned(&st);
            g.is_main_core_alive()
        };
        if ok {
            let allow_lan = {
                let sst = app.state::<Mutex<SettingsManager>>();
                let val = lock_unpoisoned(&sst).settings.allow_lan;
                val
            };
            let _ = fallback_to_system_proxy(&app, link.clone(), true, allow_lan).await;
            {
                let st = app.state::<Mutex<SettingsManager>>();
                let mut s = lock_unpoisoned(&st);
                s.update_ui_state(Some(link.clone()), Some(false));
            }
            emit_session_changed(&app, true, false, Some(&link));
            return Err("i18n:log.tun_adapter_unstable|sidecar did not become ready".to_string());
        }
        return Ok(false);
    }

    // Unified single-process sing-box TUN: full unified session re-bring-up with TUN readiness check.
    establish_session(app, link, true, false)
        .await
        .map(|_| true)
}

#[tauri::command]
pub async fn find_fastest_server(
    exclude_link: Option<String>,
    core: tauri::State<'_, Mutex<CoreManager>>,
    settings: tauri::State<'_, Mutex<SettingsManager>>,
) -> Result<String, String> {
    let links = {
        let s = lock_unpoisoned(&settings);
        let mut all = Vec::new();
        for g in s.settings.servers.values() {
            for item in &g.servers {
                if let Some(l) = item.get("link").and_then(|v| v.as_str()) {
                    if exclude_link.as_deref() != Some(l) {
                        all.push(l.to_string());
                    }
                }
            }
        }
        all
    };
    if links.is_empty() {
        return Err("No servers available".to_string());
    }
    // Probe up to 64 links via direct TCP ping (bound to physical NIC when TUN is active).
    let subset: Vec<String> = links.into_iter().take(64).collect();
    let results = test_all_tcp_ping(subset, core).await?;
    results
        .into_iter()
        .filter_map(|(l, p)| p.map(|ms| (ms, l)))
        .min_by_key(|(ms, _)| *ms)
        .map(|(_, l)| l)
        .ok_or_else(|| "No reachable server found by TCP ping".to_string())
}

#[tauri::command]
pub async fn connect_to_fastest(
    app: tauri::AppHandle,
    core: tauri::State<'_, Mutex<CoreManager>>,
    settings: tauri::State<'_, Mutex<SettingsManager>>,
) -> Result<String, String> {
    let tun_mode = {
        let c = lock_unpoisoned(&core);
        let s = lock_unpoisoned(&settings);
        c.tun_expected || s.settings.ui.tun_enabled
    };
    let best_link = find_fastest_server(None, core.clone(), settings.clone()).await?;
    establish_session(app, best_link.clone(), tun_mode, false).await?;
    Ok(best_link)
}
