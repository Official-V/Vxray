#[allow(unused_imports)]
pub use crate::core::config::*;
#[allow(unused_imports)]
pub use crate::core::config::{
    self, extract_host_and_port, generate_session_config, generate_tun_config_with_clash,
    link_transport_requires_xray, parse_link, process_rule_conflict,
};
#[allow(unused_imports)]
pub use crate::core::lock_unpoisoned;
#[allow(unused_imports)]
pub use crate::core::logs::{build_diagnostic_bundle, redact_secrets, tail_log_file};
#[allow(unused_imports)]
pub use crate::core::manager::CoreManager;
#[allow(unused_imports)]
pub use crate::core::manager::{pick_free_port, TUN_READY_WINDOW};
#[allow(unused_imports)]
pub use crate::core::settings::SettingsManager;
#[allow(unused_imports)]
pub use crate::core::settings::{RoutingRule, Settings};
#[allow(unused_imports)]
pub use crate::core::traffic::{start_clash_traffic_reader, start_mixed_relay};
#[allow(unused_imports)]
pub use once_cell::sync::Lazy;
#[allow(unused_imports)]
pub use reqwest::Client;
#[allow(unused_imports)]
pub use serde_json::json;
#[allow(unused_imports)]
pub use serde_json::Value;
#[allow(unused_imports)]
#[cfg(windows)]
pub use std::os::windows::ffi::OsStrExt;
#[allow(unused_imports)]
pub use std::path::{Path, PathBuf};
#[allow(unused_imports)]
pub use std::sync::atomic::{AtomicBool, Ordering};
#[allow(unused_imports)]
pub use std::sync::Arc;
#[allow(unused_imports)]
pub use std::sync::Mutex;
#[allow(unused_imports)]
pub use std::time::Duration;
#[allow(unused_imports)]
pub use tauri::State;
#[allow(unused_imports)]
pub use tauri::{AppHandle, Emitter, Manager};

/// Returns a stable per-device hardware ID string.
/// On Windows reads `HKLM\SOFTWARE\Microsoft\Cryptography\MachineGuid`.
/// Falls back to a SHA-256 of the hostname so it works on Linux too.
fn get_device_hwid() -> String {
    #[cfg(windows)]
    {
        if let Ok(hklm) = winreg::RegKey::predef(winreg::enums::HKEY_LOCAL_MACHINE)
            .open_subkey(r"SOFTWARE\Microsoft\Cryptography")
        {
            if let Ok(guid) = hklm.get_value::<String, _>("MachineGuid") {
                if !guid.is_empty() {
                    return guid;
                }
            }
        }
    }
    // Fallback: hash the hostname
    use std::collections::hash_map::DefaultHasher;
    use std::hash::{Hash, Hasher};
    let hostname = hostname::get()
        .map(|h| h.to_string_lossy().to_string())
        .unwrap_or_else(|_| "vxray-device".to_string());
    let mut hasher = DefaultHasher::new();
    hostname.hash(&mut hasher);
    format!("{:016x}", hasher.finish())
}

/// Returns OS version metadata for standard `x-ver-os` subscription headers.
fn get_device_os_version() -> String {
    #[cfg(windows)]
    {
        if let Ok(hklm) = winreg::RegKey::predef(winreg::enums::HKEY_LOCAL_MACHINE)
            .open_subkey(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion")
        {
            let build = hklm
                .get_value::<String, _>("CurrentBuild")
                .unwrap_or_default();
            let display = hklm
                .get_value::<String, _>("DisplayVersion")
                .unwrap_or_default();
            if let Ok(num) = build.trim().parse::<u32>() {
                let win_ver = if num >= 22000 { "11" } else { "10" };
                if !display.trim().is_empty() {
                    return format!("{} ({})", win_ver, display.trim());
                }
                return format!("{} ({})", win_ver, num);
            }
            if !build.trim().is_empty() {
                return build.trim().to_string();
            }
        }
    }
    "1.0".to_string()
}

#[allow(dead_code)]
fn decode_base64_forgiving(s: &str) -> Result<Vec<u8>, base64::DecodeError> {
    use base64::Engine;
    let mut padded = s.trim().to_string();
    while padded.len() % 4 != 0 {
        padded.push('=');
    }
    base64::engine::general_purpose::STANDARD.decode(&padded)
}

#[allow(dead_code)]
fn get_default_gateway() -> Option<String> {
    crate::core::config::get_physical_network_info().and_then(|n| n.gateway_ip)
}

#[cfg(target_os = "windows")]
fn add_server_host_route(ip: &str, gw: &str) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x08000000;
    if ip.parse::<std::net::Ipv4Addr>().is_ok() {
        // Remove any stale /32 host route (e.g. pointing to an old gateway) before adding.
        let _ = std::process::Command::new("route")
            .creation_flags(CREATE_NO_WINDOW)
            .args(["delete", ip])
            .output();
        let _ = std::process::Command::new("route")
            .creation_flags(CREATE_NO_WINDOW)
            .args(["add", ip, "mask", "255.255.255.255", gw, "METRIC", "1"])
            .output();
    }
}

#[cfg(target_os = "linux")]
fn add_server_host_route(ip: &str, gw: &str) {
    if ip.parse::<std::net::Ipv4Addr>().is_ok() {
        let mut args = vec![
            "route".to_string(),
            "replace".to_string(),
            format!("{}/32", ip),
            "via".to_string(),
            gw.to_string(),
        ];
        if let Some(iface) = crate::core::config::get_physical_interface_name() {
            args.push("dev".to_string());
            args.push(iface);
        }
        let _ = std::process::Command::new("ip").args(&args).output();
    }
}

#[cfg(not(any(target_os = "windows", target_os = "linux")))]
fn add_server_host_route(_ip: &str, _gw: &str) {}

#[cfg(target_os = "windows")]
fn remove_server_host_route(ip: &str) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x08000000;
    if ip.parse::<std::net::Ipv4Addr>().is_ok() {
        let _ = std::process::Command::new("route")
            .creation_flags(CREATE_NO_WINDOW)
            .args(["delete", ip])
            .output();
    }
}

#[cfg(target_os = "linux")]
fn remove_server_host_route(ip: &str) {
    if ip.parse::<std::net::Ipv4Addr>().is_ok() {
        let _ = std::process::Command::new("ip")
            .args(["route", "del", &format!("{}/32", ip)])
            .output();
    }
}

#[cfg(not(any(target_os = "windows", target_os = "linux")))]
fn remove_server_host_route(_ip: &str) {}

fn read_redacted_log_tail(data_dir: &Path) -> String {
    let mut lines = tail_log_file(&data_dir.join("core.log"), 20);
    lines.extend(tail_log_file(&data_dir.join("tun.log"), 15));
    let text = redact_secrets(&lines.join("\n"));
    let trimmed: String = text
        .chars()
        .rev()
        .take(2400)
        .collect::<String>()
        .chars()
        .rev()
        .collect();
    trimmed.trim().to_string()
}

fn emit_session_changed(
    app: &tauri::AppHandle,
    connected: bool,
    tun_mode: bool,
    link: Option<&str>,
) {
    let _ = app.emit(
        "session-changed",
        json!({ "connected": connected, "tun_mode": tun_mode, "link": link }),
    );
}

static CORE_SESSION_LOCK: Lazy<tokio::sync::Mutex<()>> = Lazy::new(|| tokio::sync::Mutex::new(()));

/// Full, race-free session bring-up shared by `connect`, `switch_tun_mode`, `revive_tun`,
/// tray menu actions, and auto-failover.
///
/// - Uses explicit `tun_mode` everywhere (never reads `settings.ui.tun_enabled` to pick runtime mode).
/// - Picks dynamic local / Clash API ports after freeing our previous listeners, and a fresh random secret.
/// - Runs process spawning, system proxy registry/gsettings calls, and route changes on blocking threads
///   with no async `.await` while holding `CoreManager`/`SettingsManager` mutexes.
/// - On main core startup failure returns an `Err` carrying a redacted log tail.
/// - On TUN adapter failure (when the core is healthy) restores System Proxy, persists `ui.tun_enabled = false`,
///   and returns the tagged `"i18n:log.tun_adapter_unstable|..."` error understood by `tunFellBackToProxy`.
pub async fn establish_session(
    app: tauri::AppHandle,
    link: String,
    tun_mode: bool,
    reuse_tun: bool,
) -> Result<(), String> {
    let _guard = CORE_SESSION_LOCK.lock().await;
    if parse_link(&link).is_none() {
        return Err("Invalid or unsupported proxy link".to_string());
    }
    if tun_mode && !CoreManager::is_admin() {
        return Err("Administrator privileges required for TUN mode".into());
    }

    let (preferred_local, preferred_clash, settings_clone) = {
        let st = app.state::<Mutex<SettingsManager>>();
        let s = lock_unpoisoned(&st);
        (
            s.settings.local_port,
            s.settings.clash_api_port,
            s.settings.clone(),
        )
    };

    // Short lock: stop old traffic readers, mark teardown intentional, and detach old child handles.
    let (old_children, old_ip, target_local) = {
        let st = app.state::<Mutex<CoreManager>>();
        let mut c = lock_unpoisoned(&st);
        c.intentional_stop.store(true, Ordering::SeqCst);
        c.tun_expected = false;
        c.stop_traffic_monitor();
        c.stop_mixed_relay();
        let old_ip = c.current_server_ip.take();
        let target_local = if c.local_port != 0 {
            c.local_port
        } else {
            preferred_local
        };
        let old_core = c.take_core_process();
        let old_tracker = c.take_tracker_process();
        // Only keep the existing sidecar briefly if it is currently alive; after port checks below
        // we either reuse it (only when server IP matches) or replace it via start_tun_core.
        let keep_tun_temp = tun_mode && reuse_tun && {
            let alive = c.is_tun_alive();
            c.tun_process.is_some() && alive
        };
        let old_tun = if keep_tun_temp {
            None
        } else {
            c.take_tun_process()
        };
        let mut children = Vec::new();
        if let Some(p) = old_core {
            children.push(p);
        }
        if let Some(p) = old_tracker {
            children.push(p);
        }
        if let Some(p) = old_tun {
            children.push(p);
        }
        (children, old_ip, target_local)
    };

    let app_bg = app.clone();
    let old_ip_for_route = old_ip.clone();
    tokio::task::spawn_blocking(move || {
        let mut pids = Vec::new();
        for mut child in old_children {
            pids.push(child.id());
            let _ = child.kill();
            let _ = child.wait();
        }
        if !pids.is_empty() {
            let st = app_bg.state::<Mutex<CoreManager>>();
            let c = lock_unpoisoned(&st);
            for pid in pids {
                c.remove_tracked_pid(pid);
            }
            c.clear_system_proxy();
        }
        if let Some(old) = old_ip_for_route {
            remove_server_host_route(&old);
        }
        std::thread::sleep(Duration::from_millis(120));
    })
    .await
    .map_err(|e| format!("core teardown task failed: {e}"))?;

    // Pick local port (avoid Xray SOCKS port collision with Clash API port).
    let local_port = pick_free_port(target_local);
    let mut clash_port = pick_free_port(preferred_clash);
    let mut guard = 0;
    while (clash_port == local_port || clash_port == local_port.saturating_add(1)) && guard < 10 {
        clash_port = pick_free_port(0);
        guard += 1;
    }
    let clash_secret = crate::core::random_hex_secret();

    // If a reused sidecar is still running in manager, ensure it does not reference a different local_port.
    let local_for_cfg = local_port;
    let s_for_cfg = settings_clone.clone();
    let link_for_cfg = link.clone();
    let secret_for_cfg = clash_secret.clone();
    let (config, exact_ip, is_xray) = tokio::task::spawn_blocking(move || {
        generate_session_config(
            &link_for_cfg,
            local_for_cfg,
            &s_for_cfg,
            tun_mode,
            clash_port,
            &secret_for_cfg,
        )
    })
    .await
    .map_err(|e| format!("config generation task failed: {e}"))??;

    if tun_mode {
        if let Some(gw) = get_default_gateway() {
            let gw_bg = gw.clone();
            let ip_for_route = exact_ip.clone();
            let app_route = app.clone();
            tokio::task::spawn_blocking(move || {
                if let Some(ref ip) = ip_for_route {
                    add_server_host_route(ip, &gw_bg);
                }
                if let Some(ref old) = old_ip {
                    if ip_for_route.as_deref() != Some(old.as_str()) {
                        remove_server_host_route(old);
                    }
                }
                let _ = app_route;
            })
            .await
            .map_err(|e| format!("route update task failed: {e}"))?;
        }
    }

    let tun_sidecar_cfg = if tun_mode && is_xray {
        Some(generate_tun_config_with_clash(
            local_port,
            &link,
            exact_ip.clone(),
            true,
            settings_clone.strict_route,
            settings_clone.remote_dns.clone(),
            settings_clone.local_dns.clone(),
            Some(&settings_clone),
            clash_port,
            &clash_secret,
        ))
    } else {
        None
    };
    let clear_proxy_flag = tun_mode;
    let set_proxy_port = local_port;
    let allow_lan_flag = settings_clone.allow_lan;

    // Start core (and sidecar if Xray+TUN) on a blocking thread.
    let app_start = app.clone();
    let start_res: Result<(), String> = tokio::task::spawn_blocking(move || {
        let st = app_start.state::<Mutex<CoreManager>>();
        let mut c = lock_unpoisoned(&st);
        c.local_port = local_port;
        c.clash_port = clash_port;
        c.clash_secret = clash_secret.clone();
        c.current_server_ip = exact_ip.clone();
        c.tun_expected = tun_mode;
        c.last_is_xray = is_xray;
        c.start_core(config)?;
        if is_xray {
            // Xray binds SOCKS5 on local_port+1; our relay provides HTTP CONNECT + SOCKS5 on
            // local_port in BOTH System Proxy and TUN modes so check_ip/get_live_ping and an
            // instant TUN->SystemProxy fallback always have a live listener on local_port.
            if let Err(relay_err) =
                c.ensure_mixed_relay(app_start.clone(), allow_lan_flag, !tun_mode)
            {
                return Err(format!("__MAIN_START_FAILED__:{relay_err}"));
            }
        }
        if let Some(scfg) = tun_sidecar_cfg {
            if let Err(sidecar_err) = c.start_tun_core(scfg, true) {
                if let Some(mut dead_sidecar) = c.take_tun_process() {
                    let _ = dead_sidecar.kill();
                    let _ = dead_sidecar.wait();
                }
                // Do NOT kill the healthy main core here; outer handler falls back to System Proxy.
                return Err(format!("__TUN_SIDECAR_FAILED__:{sidecar_err}"));
            }
        }
        c.clear_proxy_if(clear_proxy_flag);
        if clear_proxy_flag {
            c.clear_system_proxy();
        } else {
            c.set_system_proxy("127.0.0.1", set_proxy_port);
        }
        Ok(())
    })
    .await
    .map_err(|e| format!("core start task failed: {e}"))?;

    if let Err(e) = start_res {
        if tun_mode && is_xray {
            if let Some(sidecar_detail) = e.strip_prefix("__TUN_SIDECAR_FAILED__:") {
                if fallback_to_system_proxy(&app, link.clone(), true, allow_lan_flag).await {
                    {
                        let st = app.state::<Mutex<SettingsManager>>();
                        let mut s = lock_unpoisoned(&st);
                        s.update_ui_state(Some(link.clone()), Some(false));
                    }
                    emit_session_changed(&app, true, false, Some(&link));
                    reset_live_client();
                    return Err(format!(
                        "i18n:log.tun_adapter_unstable|{}",
                        redact_secrets(sidecar_detail)
                    ));
                }
            }
        }
        let app_cleanup = app.clone();
        let tail = tokio::task::spawn_blocking(move || {
            let st = app_cleanup.state::<Mutex<CoreManager>>();
            let (data_dir, kids) = {
                let mut c = lock_unpoisoned(&st);
                c.tun_expected = false;
                c.stop_traffic_monitor();
                c.stop_mixed_relay();
                let kids: Vec<_> = [c.take_core_process(), c.take_tun_process()]
                    .into_iter()
                    .flatten()
                    .collect();
                (c.data_dir.clone(), kids)
            };
            let pids: Vec<u32> = kids.iter().map(|p| p.id()).collect();
            for mut p in kids {
                let _ = p.kill();
                let _ = p.wait();
            }
            {
                let mut c = lock_unpoisoned(&st);
                for pid in pids {
                    c.remove_tracked_pid(pid);
                }
                c.clear_system_proxy();
                c.clear_server_host_route();
            }
            read_redacted_log_tail(&data_dir)
        })
        .await
        .unwrap_or_default();
        if tun_mode {
            let st = app.state::<Mutex<SettingsManager>>();
            let mut s = lock_unpoisoned(&st);
            s.settings.ui.tun_enabled = false;
            let _ = s.save();
        }
        emit_session_changed(&app, false, false, None);
        return Err(if tail.is_empty() {
            format!("Failed to start proxy core: {}", e)
        } else {
            format!("Failed to start proxy core ({}): {}", e, tail)
        });
    }

    // Start traffic accounting readers (in Rust, authenticated Clash API or local relay).
    start_session_traffic_monitors(&app, is_xray, tun_mode, allow_lan_flag);

    // Async readiness check using tokio TCP connect with timeout (never std::net::TcpStream on async thread).
    let check_ports: Vec<u16> = if is_xray {
        vec![local_port.saturating_add(1)]
    } else {
        vec![local_port]
    };
    let mut ports_ready = false;
    for _ in 0..40 {
        {
            let st = app.state::<Mutex<CoreManager>>();
            let mut c = lock_unpoisoned(&st);
            if !c.is_main_core_alive() {
                break;
            }
        }
        let mut all_ok = true;
        for &p in &check_ports {
            match tokio::time::timeout(
                Duration::from_millis(250),
                tokio::net::TcpStream::connect(("127.0.0.1", p)),
            )
            .await
            {
                Ok(Ok(_)) => {}
                _ => {
                    all_ok = false;
                }
            }
        }
        if all_ok {
            ports_ready = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    let core_alive = {
        let st = app.state::<Mutex<CoreManager>>();
        let mut c = lock_unpoisoned(&st);
        c.is_main_core_alive()
    };

    if !core_alive || (!ports_ready && !tun_mode) {
        // Clean up failed startup so system is never left pointing at a dead local proxy.
        let _ = disconnect_session(&app).await;
        let data_dir = {
            let st = app.state::<Mutex<CoreManager>>();
            let g = lock_unpoisoned(&st);
            g.data_dir.clone()
        };
        let tail = read_redacted_log_tail(&data_dir);
        if tun_mode {
            let st = app.state::<Mutex<SettingsManager>>();
            let mut s = lock_unpoisoned(&st);
            s.settings.ui.tun_enabled = false;
            let _ = s.save();
        }
        return Err(if tail.is_empty() {
            "Core failed to start or bind local ports within timeout".to_string()
        } else {
            format!("Core failed to start: {}", tail)
        });
    }

    if tun_mode {
        let deadline = tokio::time::Instant::now() + TUN_READY_WINDOW;
        let mut tun_ok = false;
        while tokio::time::Instant::now() < deadline {
            {
                let st = app.state::<Mutex<CoreManager>>();
                let mut c = lock_unpoisoned(&st);
                if !c.is_main_core_alive() {
                    break;
                }
                if c.is_tun_operational() {
                    tun_ok = true;
                    break;
                }
            }
            tokio::time::sleep(Duration::from_millis(150)).await;
        }

        if !tun_ok {
            // Core is (or can be) alive; fall back cleanly to System Proxy and keep session working.
            let fallback_ok =
                fallback_to_system_proxy(&app, link.clone(), is_xray, settings_clone.allow_lan)
                    .await;
            if fallback_ok {
                {
                    let st = app.state::<Mutex<SettingsManager>>();
                    let mut s = lock_unpoisoned(&st);
                    s.update_ui_state(Some(link.clone()), Some(false));
                }
                emit_session_changed(&app, true, false, Some(&link));
                reset_live_client();
                return Err("i18n:log.tun_adapter_unstable|".to_string()
                    + &redact_secrets("adapter readiness check timed out"));
            } else {
                let _ = disconnect_session(&app).await;
                return Err("Core stopped while setting up TUN".to_string());
            }
        }
    }

    {
        let st = app.state::<Mutex<SettingsManager>>();
        let mut s = lock_unpoisoned(&st);
        s.update_ui_state(Some(link.clone()), Some(tun_mode));
    }
    reset_live_client();
    emit_session_changed(&app, true, tun_mode, Some(&link));
    Ok(())
}

fn start_session_traffic_monitors(
    app: &tauri::AppHandle,
    is_xray: bool,
    tun_mode: bool,
    allow_lan: bool,
) {
    let clash_info = {
        let st = app.state::<Mutex<CoreManager>>();
        let mut c = lock_unpoisoned(&st);
        c.stop_traffic_monitor();
        if is_xray && !tun_mode {
            None
        } else {
            c.relay_emit_traffic.store(false, Ordering::SeqCst);
            let stop_flag = Arc::new(std::sync::atomic::AtomicBool::new(false));
            c.traffic_stop = Some(stop_flag.clone());
            Some((c.clash_port, c.clash_secret.clone(), stop_flag))
        }
    };
    if is_xray && !tun_mode {
        // Local mixed relay is running and emitting traffic-tick itself.
        // Ensure it is bound (e.g. after fallback) as a safety net.
        let app_r = app.clone();
        drop(tokio::task::spawn_blocking(move || {
            let st = app_r.state::<Mutex<CoreManager>>();
            let mut c = lock_unpoisoned(&st);
            let _ = c.ensure_mixed_relay(app_r.clone(), allow_lan, true);
        }));
    } else if let Some((clash_port, secret, stop_flag)) = clash_info {
        // TUN sessions: read authenticated Clash API traffic from unified Sing-box or TUN sidecar.
        start_clash_traffic_reader(app.clone(), clash_port, secret, stop_flag);
    }
}

async fn fallback_to_system_proxy(
    app: &tauri::AppHandle,
    link: String,
    is_xray: bool,
    allow_lan: bool,
) -> bool {
    if is_xray {
        let alive = {
            let st = app.state::<Mutex<CoreManager>>();
            let mut c = lock_unpoisoned(&st);
            c.is_main_core_alive()
        };
        if !alive {
            return false;
        }
        let app_bg = app.clone();
        let proxy_set_ok = tokio::task::spawn_blocking(move || -> bool {
            let old_tun = {
                let st = app_bg.state::<Mutex<CoreManager>>();
                let mut c = lock_unpoisoned(&st);
                c.intentional_stop.store(false, Ordering::SeqCst);
                c.tun_expected = false;
                c.take_tun_process()
            };
            if let Some(mut p) = old_tun {
                let pid = p.id();
                let _ = p.kill();
                let _ = p.wait();
                let st = app_bg.state::<Mutex<CoreManager>>();
                let c = lock_unpoisoned(&st);
                c.remove_tracked_pid(pid);
            }
            let st = app_bg.state::<Mutex<CoreManager>>();
            let mut c = lock_unpoisoned(&st);
            if let Some(ref ip) = c.current_server_ip.clone() {
                remove_server_host_route(ip);
            }
            if c.ensure_mixed_relay(app_bg.clone(), allow_lan, true)
                .is_err()
            {
                return false;
            }
            c.set_system_proxy("127.0.0.1", c.local_port);
            true
        })
        .await
        .unwrap_or(false);
        if !proxy_set_ok {
            return false;
        }
        start_session_traffic_monitors(app, true, false, allow_lan);
        return true;
    }

    // Unified single-process Sing-box TUN: `tun-in` lives inside the main process, so merely
    // clearing system proxy and dropping a (nonexistent) tun_process leaves TUN routes active.
    // Rebuild a non-TUN session config and restart the main Sing-box process cleanly.
    let settings_snapshot = {
        let st = app.state::<Mutex<SettingsManager>>();
        let s = lock_unpoisoned(&st);
        s.settings.clone()
    };
    let (old_local, clash_port, secret) = {
        let st = app.state::<Mutex<CoreManager>>();
        let c = lock_unpoisoned(&st);
        (c.local_port, c.clash_port, c.clash_secret.clone())
    };
    let new_local = pick_free_port(old_local);
    let gen_link = link.clone();
    let gen_settings = settings_snapshot;
    let cfg_res = tokio::task::spawn_blocking(move || {
        generate_session_config(
            &gen_link,
            new_local,
            &gen_settings,
            false,
            clash_port,
            &secret,
        )
    })
    .await;
    let Ok(Ok((mut new_cfg, new_ip, gen_is_xray))) = cfg_res else {
        return false;
    };
    if let Some(obj) = new_cfg.as_object_mut() {
        obj.remove("__core__");
        if gen_is_xray {
            obj.insert("__core__".to_string(), json!("xray"));
        }
    }

    let app_bg = app.clone();
    let restarted = tokio::task::spawn_blocking(move || -> bool {
        let (old_kids, data_dir) = {
            let st = app_bg.state::<Mutex<CoreManager>>();
            let mut c = lock_unpoisoned(&st);
            c.intentional_stop.store(true, Ordering::SeqCst);
            c.tun_expected = false;
            c.stop_traffic_monitor();
            c.stop_mixed_relay();
            let kids: Vec<std::process::Child> = [
                c.take_core_process(),
                c.take_tun_process(),
                c.take_tracker_process(),
            ]
            .into_iter()
            .flatten()
            .collect();
            (kids, c.data_dir.clone())
        };
        let mut pids = Vec::new();
        for mut p in old_kids {
            pids.push(p.id());
            let _ = p.kill();
            let _ = p.wait();
        }
        std::thread::sleep(Duration::from_millis(200));
        {
            let st = app_bg.state::<Mutex<CoreManager>>();
            let mut c = lock_unpoisoned(&st);
            for pid in pids {
                c.remove_tracked_pid(pid);
            }
            c.clear_system_proxy();
            let _ = data_dir;
            c.clear_server_host_route();
            c.local_port = new_local;
            c.last_is_xray = gen_is_xray;
            c.current_server_ip = new_ip.clone();
            if c.start_core(new_cfg).is_err() {
                return false;
            }
            if gen_is_xray
                && c.ensure_mixed_relay(app_bg.clone(), allow_lan, true)
                    .is_err()
            {
                return false;
            }
            c.set_system_proxy("127.0.0.1", new_local);
        }
        true
    })
    .await
    .unwrap_or(false);

    if !restarted {
        return false;
    }
    start_session_traffic_monitors(app, gen_is_xray, false, allow_lan);
    true
}

pub async fn disconnect_session(app: &tauri::AppHandle) -> Result<(), String> {
    reset_live_client();
    {
        let st = app.state::<Mutex<SettingsManager>>();
        let s = lock_unpoisoned(&st);
        s.flush_stats_if_dirty();
    }
    let (children, data_dir_check) = {
        let st = app.state::<Mutex<CoreManager>>();
        let mut c = lock_unpoisoned(&st);
        c.intentional_stop.store(true, Ordering::SeqCst);
        c.tun_expected = false;
        c.stop_traffic_monitor();
        c.stop_mixed_relay();
        let kids: Vec<std::process::Child> = [
            c.take_core_process(),
            c.take_tun_process(),
            c.take_tracker_process(),
        ]
        .into_iter()
        .flatten()
        .collect();
        (kids, c.data_dir.clone())
    };
    let _ = data_dir_check;
    let app_bg = app.clone();
    tokio::task::spawn_blocking(move || {
        let mut pids = Vec::new();
        for mut p in children {
            pids.push(p.id());
            let _ = p.kill();
            let _ = p.wait();
        }
        let st = app_bg.state::<Mutex<CoreManager>>();
        let mut c = lock_unpoisoned(&st);
        for pid in pids {
            c.remove_tracked_pid(pid);
        }
        c.clear_system_proxy();
        c.clear_server_host_route();
        c.current_server_ip = None;
        std::thread::sleep(Duration::from_millis(100));
    })
    .await
    .map_err(|e| format!("disconnect task failed: {e}"))?;
    emit_session_changed(app, false, false, None);
    Ok(())
}

async fn do_single_ping(
    link: String,
    bin_dir: std::path::PathBuf,
    data_dir: std::path::PathBuf,
    force_xray: bool,
) -> i64 {
    if CANCEL_TESTS.load(std::sync::atomic::Ordering::SeqCst) {
        return -1;
    }
    #[cfg(windows)]
    use std::os::windows::process::CommandExt;
    #[cfg(windows)]
    const CREATE_NO_WINDOW: u32 = 0x08000000;

    let mut port = PING_PORT.fetch_add(2, std::sync::atomic::Ordering::SeqCst);
    if port > 40000 {
        PING_PORT.store(30000, std::sync::atomic::Ordering::SeqCst);
        port = 30000;
    }
    let mut config =
        crate::core::config::generate_single_test_config_with_core(&link, port, force_xray);

    let sb_name = format!("sing-box{}", crate::core::manager::EXE_EXT);
    let xr_name = format!("xray{}", crate::core::manager::EXE_EXT);
    let mut exe_name = sb_name.as_str();
    if let Some(core_type) = config.get("__core__").and_then(|v| v.as_str()) {
        if core_type == "xray" {
            exe_name = xr_name.as_str();
        }
    }
    if let Some(obj) = config.as_object_mut() {
        obj.remove("__core__");
    }

    struct FileCleanup(std::path::PathBuf);
    impl Drop for FileCleanup {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }

    if !data_dir.exists() {
        let _ = std::fs::create_dir_all(&data_dir);
    }
    let config_path = data_dir.join(format!("test_config_{}.json", port));
    let _cleanup = FileCleanup(config_path.clone());
    let _ = std::fs::write(&config_path, config.to_string());

    let exe_path = bin_dir.join(exe_name);

    let mut ping_cmd = std::process::Command::new(&exe_path);
    ping_cmd
        .current_dir(&bin_dir)
        .args(["run", "-c", &config_path.to_string_lossy()]);
    #[cfg(windows)]
    ping_cmd.creation_flags(CREATE_NO_WINDOW);
    let child_res = ping_cmd.spawn();

    let mut latency = -1;
    if let Ok(mut child) = child_res {
        let mut ready = false;
        for _ in 0..30 {
            if CANCEL_TESTS.load(std::sync::atomic::Ordering::SeqCst) {
                break;
            }
            if std::net::TcpStream::connect(("127.0.0.1", port)).is_ok() {
                ready = true;
                break;
            }
            tokio::time::sleep(tokio::time::Duration::from_millis(100)).await;
        }

        if ready && !CANCEL_TESTS.load(std::sync::atomic::Ordering::SeqCst) {
            latency = real_delay_ping(port, false).await;
        }

        let _ = child.kill();
        let _ = child.wait();
    }
    latency
}

static PING_PORT: std::sync::atomic::AtomicU16 = std::sync::atomic::AtomicU16::new(30000);
static CANCEL_TESTS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Real delay ping exactly mirroring V2RayN algorithm
static LIVE_CLIENT: Lazy<Mutex<Option<(u16, Client)>>> = Lazy::new(|| Mutex::new(None));

pub fn get_or_create_live_client(port: u16) -> reqwest::Client {
    let mut state = lock_unpoisoned(&LIVE_CLIENT);
    if let Some((cached_port, c)) = state.as_ref() {
        if *cached_port == port {
            return c.clone();
        }
    }
    let proxy = reqwest::Proxy::all(format!("http://127.0.0.1:{}", port))
        .expect("valid loopback proxy URL");
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(3))
        .connect_timeout(std::time::Duration::from_secs(3))
        .proxy(proxy)
        .build()
        .unwrap_or_default();
    *state = Some((port, client.clone()));
    client
}

pub fn reset_live_client() {
    let mut guard = lock_unpoisoned(&LIVE_CLIENT);
    *guard = None;
}

async fn real_delay_ping(port: u16, reuse: bool) -> i64 {
    let client = if reuse {
        get_or_create_live_client(port)
    } else {
        let proxy = match reqwest::Proxy::all(format!("http://127.0.0.1:{}", port)) {
            Ok(p) => p,
            Err(_) => return -1,
        };
        match reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(5))
            .connect_timeout(std::time::Duration::from_secs(4))
            .proxy(proxy)
            .build()
        {
            Ok(c) => c,
            Err(_) => return -1,
        }
    };

    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis();
    // Live connected ping keeps cp.cloudflare.com (whitelisted in proxy_only_mode);
    // standalone server latency tests use HTTP gstatic generate_204 (same endpoint as V2RayN/Clash,
    // avoiding a redundant nested TLS handshake inside the already-encrypted proxy tunnel).
    let url = if reuse {
        format!("https://cp.cloudflare.com/generate_204?nocache={}", ts)
    } else {
        format!("http://www.gstatic.com/generate_204?nocache={}", ts)
    };

    let mut attempts = if reuse { 1 } else { 2 };
    let mut one_time = Vec::new();

    for i in 0..2 {
        let start = tokio::time::Instant::now();
        let req_res = client.get(&url).send().await;
        let elapsed = start.elapsed().as_millis() as i64;
        if let Ok(res) = req_res {
            if res.status().is_success()
                || res.status().as_u16() == 204
                || res.status().as_u16() == 200
            {
                one_time.push(elapsed.max(1));
            }
        } else if !reuse && i == 0 && elapsed >= 4200 {
            // Hard timeout on first attempt — don't waste another 5s retrying a dead server
            break;
        }

        if reuse && attempts == 1 && !one_time.is_empty() {
            if one_time[0] < 600 {
                break;
            } else {
                attempts = 2; // Cold start detected, try again to get a real ping
            }
        }

        if i < attempts - 1 {
            tokio::time::sleep(tokio::time::Duration::from_millis(120)).await;
        } else {
            break;
        }
    }

    if one_time.is_empty() {
        if reuse {
            reset_live_client();
        }
        -1
    } else {
        *one_time.iter().min().unwrap()
    }
}

#[allow(dead_code)]
fn xml_escape(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
    out
}

/// Builds a clean Windows Task Scheduler 1.2 XML definition for immediate logon launch.
/// Uses `HighestAvailable`, `Priority=4` (Normal CPU/I/O/Memory instead of default 7 Below Normal),
/// battery-safe settings, and zero execution timeout so elevated/RUNASADMIN/TUN startup works
/// reliably at logon with zero custom registry hacks.
#[allow(dead_code)]
fn build_autostart_task_xml(user_id: &str, exe_path: &str, working_dir: &str) -> String {
    let user_xml = xml_escape(user_id);
    let exe_xml = xml_escape(exe_path);
    let dir_xml = xml_escape(working_dir);
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-16\"?>\r\n\
<Task version=\"1.2\" xmlns=\"http://schemas.microsoft.com/windows/2004/02/mit/task\">\r\n\
  <RegistrationInfo>\r\n\
    <Description>Vxray VPN Autostart</Description>\r\n\
  </RegistrationInfo>\r\n\
  <Triggers>\r\n\
    <LogonTrigger>\r\n\
      <Enabled>true</Enabled>\r\n\
      <UserId>{user}</UserId>\r\n\
    </LogonTrigger>\r\n\
  </Triggers>\r\n\
  <Principals>\r\n\
    <Principal id=\"Author\">\r\n\
      <UserId>{user}</UserId>\r\n\
      <LogonType>InteractiveToken</LogonType>\r\n\
      <RunLevel>HighestAvailable</RunLevel>\r\n\
    </Principal>\r\n\
  </Principals>\r\n\
  <Settings>\r\n\
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>\r\n\
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>\r\n\
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>\r\n\
    <AllowHardTerminate>false</AllowHardTerminate>\r\n\
    <StartWhenAvailable>true</StartWhenAvailable>\r\n\
    <RunOnlyIfNetworkAvailable>false</RunOnlyIfNetworkAvailable>\r\n\
    <IdleSettings>\r\n\
      <StopOnIdleEnd>false</StopOnIdleEnd>\r\n\
      <RestartOnIdle>false</RestartOnIdle>\r\n\
    </IdleSettings>\r\n\
    <AllowStartOnDemand>true</AllowStartOnDemand>\r\n\
    <Enabled>true</Enabled>\r\n\
    <Hidden>false</Hidden>\r\n\
    <RunOnlyIfIdle>false</RunOnlyIfIdle>\r\n\
    <WakeToRun>false</WakeToRun>\r\n\
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>\r\n\
    <Priority>4</Priority>\r\n\
  </Settings>\r\n\
  <Actions Context=\"Author\">\r\n\
    <Exec>\r\n\
      <Command>{exe}</Command>\r\n\
      <Arguments>--autostart</Arguments>\r\n\
      <WorkingDirectory>{dir}</WorkingDirectory>\r\n\
    </Exec>\r\n\
  </Actions>\r\n\
</Task>\r\n",
        user = user_xml,
        exe = exe_xml,
        dir = dir_xml
    )
}

/// Checks whether an existing `VxrayAutoStart` task XML already matches the expected
/// executable path and healthy high-priority elevated settings, avoiding needless rewrites.
#[allow(dead_code)]
fn task_matches_expected(existing_xml: &str, exe_path: &str) -> bool {
    let lower = existing_xml.to_ascii_lowercase();
    let expected_cmd = format!(
        "<command>{}</command>",
        xml_escape(exe_path).to_ascii_lowercase()
    );
    let expected_cmd_quoted = format!(
        "<command>&quot;{}&quot;</command>",
        xml_escape(exe_path).to_ascii_lowercase()
    );
    let cmd_ok = lower.contains(&expected_cmd) || lower.contains(&expected_cmd_quoted);
    cmd_ok
        && lower.contains("<arguments>--autostart</arguments>")
        && lower.contains("<runlevel>highestavailable</runlevel>")
        && lower.contains("<disallowstartifonbatteries>false</disallowstartifonbatteries>")
        && lower.contains("<stopifgoingonbatteries>false</stopifgoingonbatteries>")
        && lower.contains("<executiontimelimit>pt0s</executiontimelimit>")
        && lower.contains("<priority>4</priority>")
        && lower.contains("<logontrigger>")
}

#[cfg(windows)]
fn current_windows_user_id() -> Option<String> {
    use std::os::windows::process::CommandExt;
    if let (Ok(domain), Ok(user)) = (std::env::var("USERDOMAIN"), std::env::var("USERNAME")) {
        if !domain.trim().is_empty() && !user.trim().is_empty() {
            return Some(format!("{}\\{}", domain.trim(), user.trim()));
        }
    }
    let out = std::process::Command::new("whoami")
        .creation_flags(0x08000000)
        .output()
        .ok()?;
    if out.status.success() {
        let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if !s.is_empty() {
            return Some(s);
        }
    }
    None
}

#[cfg(windows)]
fn query_autostart_task_xml() -> Option<String> {
    use std::os::windows::process::CommandExt;
    let out = std::process::Command::new("schtasks")
        .args(["/Query", "/TN", "VxrayAutoStart", "/XML"])
        .creation_flags(0x08000000)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&out.stdout).to_string())
}

#[cfg(windows)]
fn register_elevated_autostart_task(exe_path: &std::path::Path) -> Result<(), String> {
    use std::os::windows::process::CommandExt;

    let exe_str = exe_path.to_string_lossy().to_string();
    if let Some(existing) = query_autostart_task_xml() {
        if task_matches_expected(&existing, &exe_str) {
            return Ok(());
        }
    }

    let user_id = current_windows_user_id()
        .ok_or_else(|| "Failed to determine Windows user identity for startup task".to_string())?;
    let working_dir = exe_path
        .parent()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_default();

    let xml = build_autostart_task_xml(&user_id, &exe_str, &working_dir);
    let mut utf16_bytes = Vec::with_capacity(2 + xml.len() * 2);
    utf16_bytes.extend_from_slice(&[0xFF, 0xFE]); // UTF-16LE BOM
    for unit in xml.encode_utf16() {
        utf16_bytes.extend_from_slice(&unit.to_le_bytes());
    }

    let tmp_path = std::env::temp_dir().join(format!("vxray_autostart_{}.xml", std::process::id()));
    std::fs::write(&tmp_path, &utf16_bytes)
        .map_err(|e| format!("Failed to write startup task XML: {}", e))?;

    let output = std::process::Command::new("schtasks")
        .args([
            "/Create",
            "/TN",
            "VxrayAutoStart",
            "/XML",
            &tmp_path.to_string_lossy(),
            "/F",
        ])
        .creation_flags(0x08000000)
        .output();

    let _ = std::fs::remove_file(&tmp_path);

    let out = output.map_err(|e| format!("Failed to invoke schtasks: {}", e))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
        let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
        return Err(format!(
            "Failed to register Windows startup task: {} {}",
            stderr, stdout
        ));
    }
    Ok(())
}

/// Synchronizes Windows startup cleanly and mutually exclusively:
/// - Elevated (TUN mode or "Run this program as an administrator"): registers a clean
///   high-priority Task Scheduler LogonTrigger (`HighestAvailable`, `Priority=4`, battery-safe,
///   no timeout) and removes the `HKCU\...\Run` entry so there is never a duplicate launch or
///   `ERROR_ELEVATION_REQUIRED` failure.
/// - Non-elevated: uses the standard `HKCU\...\Run\Vxray` entry unless a valid elevated
///   `VxrayAutoStart` task is already registered for this binary.
#[cfg(windows)]
pub fn sync_windows_autostart(enabled: bool) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    use winreg::enums::*;
    use winreg::RegKey;

    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let (run_key, _) = hkcu
        .create_subkey(r"Software\Microsoft\Windows\CurrentVersion\Run")
        .map_err(|e| format!("Failed to open Windows Run registry key: {}", e))?;

    if enabled {
        let exe_path = std::env::current_exe()
            .map_err(|e| format!("Failed to resolve executable path: {}", e))?;
        let exe_plain = exe_path.to_string_lossy().to_string();

        if CoreManager::is_admin() {
            if register_elevated_autostart_task(&exe_path).is_ok() {
                // Keep autostart mutually exclusive so Vxray never launches twice on logon.
                let _ = run_key.delete_value("Vxray");
                return Ok(());
            }
        } else if let Some(existing_xml) = query_autostart_task_xml() {
            if task_matches_expected(&existing_xml, &exe_plain) {
                let _ = run_key.delete_value("Vxray");
                return Ok(());
            }
        }

        let exe_str = format!("\"{}\" --autostart", exe_plain);
        run_key
            .set_value("Vxray", &exe_str)
            .map_err(|e| format!("Failed to write Windows Run entry: {}", e))?;

        // If Task Manager previously marked Vxray disabled in StartupApproved\Run,
        // re-approve it cleanly when the user enables Start with Windows.
        if let Ok(approved) = hkcu.open_subkey_with_flags(
            r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run",
            KEY_READ | KEY_SET_VALUE,
        ) {
            if let Ok(raw) = approved.get_raw_value("Vxray") {
                if raw.bytes.first().copied() != Some(2) {
                    let enabled_bytes: [u8; 12] = [2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
                    let val = winreg::RegValue {
                        bytes: enabled_bytes.to_vec(),
                        vtype: REG_BINARY,
                    };
                    let _ = approved.set_raw_value("Vxray", &val);
                }
            }
        }
    } else {
        match run_key.delete_value("Vxray") {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("Failed to remove Windows Run entry: {}", e)),
        }

        let task_exists = RegKey::predef(HKEY_LOCAL_MACHINE)
            .open_subkey(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Schedule\TaskCache\Tree\VxrayAutoStart")
            .is_ok()
            || query_autostart_task_xml().is_some();
        if task_exists {
            let out = std::process::Command::new("schtasks")
                .args(["/Delete", "/F", "/TN", "VxrayAutoStart"])
                .creation_flags(0x08000000)
                .output();
            if let Ok(res) = out {
                if !res.status.success() && !CoreManager::is_admin() {
                    return Err(
                        "Administrator privileges required to disable elevated Windows startup task. Please run Vxray as administrator to disable it."
                            .to_string(),
                    );
                }
            }
        }
    }

    Ok(())
}

#[cfg(not(windows))]
pub fn sync_windows_autostart(_enabled: bool) -> Result<(), String> {
    Ok(())
}

const GEO_RULESETS: &[(&str, &str)] = &[
    ("geoip-ir.srs", "https://raw.githubusercontent.com/Chocolate4U/Iran-sing-box-rules/rule-set/geoip-ir.srs"),
    ("geosite-ir.srs", "https://raw.githubusercontent.com/Chocolate4U/Iran-sing-box-rules/rule-set/geosite-ir.srs"),
    ("geosite-category-ads-all.srs", "https://raw.githubusercontent.com/SagerNet/sing-geosite/rule-set/geosite-category-ads-all.srs"),
];

#[cfg(test)]
mod tests {
    use super::{build_autostart_task_xml, task_matches_expected, xml_escape};

    #[test]
    fn xml_escape_handles_special_characters() {
        assert_eq!(
            xml_escape(r#"C:\Apps & Tools\<vx>"'a"#),
            r#"C:\Apps &amp; Tools\&lt;vx&gt;&quot;&apos;a"#
        );
    }

    #[test]
    fn autostart_task_xml_has_high_priority_elevated_battery_safe_settings() {
        let exe = r#"C:\Program Files\vxray\vxray-rust.exe"#;
        let dir = r#"C:\Program Files\vxray"#;
        let xml = build_autostart_task_xml(r#"PC\sadra"#, exe, dir);
        assert!(task_matches_expected(&xml, exe));
        assert!(xml.contains("<LogonType>InteractiveToken</LogonType>"));
        assert!(xml.contains("<RunLevel>HighestAvailable</RunLevel>"));
        assert!(xml.contains("<DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>"));
        assert!(xml.contains("<StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>"));
        assert!(xml.contains("<ExecutionTimeLimit>PT0S</ExecutionTimeLimit>"));
        assert!(xml.contains("<Priority>4</Priority>"));
    }

    #[test]
    fn task_matches_expected_rejects_legacy_slow_or_mismatched_tasks() {
        let exe = r#"C:\Program Files\vxray\vxray-rust.exe"#;
        let xml = build_autostart_task_xml(r#"PC\sadra"#, exe, r#"C:\Program Files\vxray"#);
        assert!(!task_matches_expected(&xml, r#"D:\Other\vxray-rust.exe"#));
        let slow = xml.replace("<Priority>4</Priority>", "<Priority>7</Priority>");
        assert!(!task_matches_expected(&slow, exe));
        let battery_blocked = xml.replace(
            "<DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>",
            "<DisallowStartIfOnBatteries>true</DisallowStartIfOnBatteries>",
        );
        assert!(!task_matches_expected(&battery_blocked, exe));
    }
}

pub mod connection;
pub mod latency;
pub mod routing;
pub mod servers;
pub mod settings;
pub mod subscriptions;
pub mod system;

pub use connection::*;
pub use latency::*;
pub use routing::*;
pub use servers::*;
pub use settings::*;
pub use subscriptions::*;
pub use system::*;
