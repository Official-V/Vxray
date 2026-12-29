// Auto-organized Tauri commands split from the original monolithic commands.rs.
use super::*;

#[tauri::command]
pub async fn check_ip(
    use_proxy: bool,
    core: State<'_, Mutex<CoreManager>>,
) -> Result<serde_json::Value, String> {
    let (local_port, tun_routed) = {
        let mut c = lock_unpoisoned(&core);
        let port = if c.local_port != 0 {
            c.local_port
        } else {
            2080
        };
        // Only unproxied probes ride a live TUN adapter directly.
        let routed = !use_proxy && c.tun_expected && c.is_tun_operational();
        (port, routed)
    };
    let mut builder = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(4))
        .no_proxy();
    if use_proxy {
        let proxy = reqwest::Proxy::all(format!("http://127.0.0.1:{}", local_port))
            .map_err(|e| e.to_string())?;
        builder = builder.proxy(proxy);
    }

    let client = builder.build().map_err(|e| e.to_string())?;
    let probe = probe_exit_ip(client, tun_routed);
    match tokio::time::timeout(std::time::Duration::from_secs(15), probe).await {
        Ok(res) => res,
        Err(_) => Err("IP check timed out".to_string()),
    }
}

async fn probe_exit_ip(
    client: reqwest::Client,
    tun_routed: bool,
) -> Result<serde_json::Value, String> {
    let tag = |mut val: serde_json::Value| -> serde_json::Value {
        if let Some(obj) = val.as_object_mut() {
            obj.insert("tun_routed".to_string(), serde_json::json!(tun_routed));
        }
        val
    };

    // Try Cloudflare trace first (HTTPS to an IP literal: no DNS lookup needed)
    if let Ok(res) = client.get("https://1.1.1.1/cdn-cgi/trace").send().await {
        if let Ok(text) = res.text().await {
            let mut ip = String::new();
            let mut loc = String::new();
            for line in text.lines() {
                if let Some(rest) = line.strip_prefix("ip=") {
                    ip = rest.trim().to_string();
                } else if let Some(rest) = line.strip_prefix("loc=") {
                    loc = rest.trim().to_string();
                }
            }
            if !ip.is_empty() {
                return Ok(tag(serde_json::json!({
                    "query": ip,
                    "country": loc.clone(),
                    "countryCode": loc
                })));
            }
        }
    }

    // Try ip-api.com
    if let Ok(res) = client.get("http://ip-api.com/json").send().await {
        if let Ok(val) = res.json::<serde_json::Value>().await {
            if val.get("query").is_some() {
                return Ok(tag(val));
            }
        }
    }

    // Fallback to ipwho.is
    if let Ok(res) = client.get("https://ipwho.is/").send().await {
        if let Ok(mut val) = res.json::<serde_json::Value>().await {
            if let Some(ip) = val.get("ip").cloned() {
                val.as_object_mut().unwrap().insert("query".to_string(), ip);
                if let Some(country_code) = val.get("country_code").cloned() {
                    val.as_object_mut()
                        .unwrap()
                        .insert("countryCode".to_string(), country_code);
                }
                if let Some(country) = val.get("country").cloned() {
                    val.as_object_mut()
                        .unwrap()
                        .insert("country".to_string(), country);
                }
                return Ok(tag(val));
            }
        }
    }

    // Fallback to freeipapi.com
    if let Ok(res) = client.get("https://freeipapi.com/api/json/").send().await {
        if let Ok(mut val) = res.json::<serde_json::Value>().await {
            if let Some(ip) = val.get("ipAddress").cloned() {
                val.as_object_mut().unwrap().insert("query".to_string(), ip);
                if let Some(country_code) = val.get("countryCode").cloned() {
                    val.as_object_mut()
                        .unwrap()
                        .insert("countryCode".to_string(), country_code);
                }
                if let Some(country) = val.get("countryName").cloned() {
                    val.as_object_mut()
                        .unwrap()
                        .insert("country".to_string(), country);
                }
                return Ok(tag(val));
            }
        }
    }

    // Fallback to api.myip.com
    if let Ok(res) = client.get("https://api.myip.com/").send().await {
        if let Ok(mut val) = res.json::<serde_json::Value>().await {
            if let Some(ip) = val.get("ip").cloned() {
                val.as_object_mut().unwrap().insert("query".to_string(), ip);
                if let Some(country_code) = val.get("cc").cloned() {
                    val.as_object_mut()
                        .unwrap()
                        .insert("countryCode".to_string(), country_code);
                }
                if let Some(country) = val.get("country").cloned() {
                    val.as_object_mut()
                        .unwrap()
                        .insert("country".to_string(), country);
                }
                return Ok(tag(val));
            }
        }
    }

    // Final fallback just to check internet connectivity
    if client
        .get("https://cp.cloudflare.com/generate_204")
        .send()
        .await
        .is_ok()
    {
        return Ok(tag(serde_json::json!({
            "query": "Unknown IP",
            "country": "Connected",
            "countryCode": "UN"
        })));
    }

    Err("All IP checks failed".into())
}

#[tauri::command]
pub async fn test_all_latency(
    links: Vec<String>,
    core: tauri::State<'_, std::sync::Mutex<crate::core::manager::CoreManager>>,
    settings: tauri::State<'_, std::sync::Mutex<SettingsManager>>,
) -> Result<serde_json::Value, String> {
    let (bin_dir, data_dir) = {
        let c = crate::core::lock_unpoisoned(&core);
        (c.bin_dir.clone(), c.data_dir.clone())
    };

    let force_xray = {
        let s = crate::core::lock_unpoisoned(&settings);
        s.settings.core_choice == "xray"
    };

    let mut sb_links = vec![];
    let mut xray_links = vec![];

    for link in links {
        let mut is_xray = force_xray;
        if !is_xray {
            if let Some(parsed) = crate::core::config::parse_link(&link) {
                if crate::core::config::link_transport_requires_xray(&parsed) {
                    is_xray = true;
                }
            }
        }
        if is_xray {
            xray_links.push(link);
        } else {
            sb_links.push(link);
        }
    }

    let sb_config = crate::core::config::generate_mass_test_config(sb_links.clone(), 25000);
    let first_sb_port = sb_config
        .get("inbounds")
        .and_then(|v| v.as_array())
        .and_then(|arr| arr.first())
        .and_then(|ib| ib.get("listen_port"))
        .and_then(|p| p.as_u64())
        .map(|p| p as u16);

    if first_sb_port.is_some() {
        let mut c = crate::core::lock_unpoisoned(&core);
        if let Err(_e) = c.start_test_core(sb_config) {
            // Ignore failure, just continue
        }
    }

    // Launch a single multi-inbound Xray process for all Xray links (V2RayN-style batch speedtest)
    // with automatic fallback to per-link do_single_ping if batch config startup fails.
    struct XrayBatchGuard {
        child: Option<std::process::Child>,
        cfg_path: Option<std::path::PathBuf>,
    }
    impl Drop for XrayBatchGuard {
        fn drop(&mut self) {
            if let Some(mut c) = self.child.take() {
                let _ = c.kill();
                let _ = c.wait();
            }
            if let Some(p) = self.cfg_path.take() {
                let _ = std::fs::remove_file(p);
            }
        }
    }

    let mut xray_guard = XrayBatchGuard {
        child: None,
        cfg_path: None,
    };
    let mut first_xray_port: Option<u16> = None;

    if !xray_links.is_empty() {
        let xr_config =
            crate::core::config::generate_mass_xray_test_config(xray_links.clone(), 26000);
        first_xray_port = xr_config
            .get("inbounds")
            .and_then(|v| v.as_array())
            .and_then(|arr| arr.first())
            .and_then(|ib| ib.get("port"))
            .and_then(|p| p.as_u64())
            .map(|p| p as u16);

        if first_xray_port.is_some() {
            if !data_dir.exists() {
                let _ = std::fs::create_dir_all(&data_dir);
            }
            let xr_cfg_path = data_dir.join("test_xray_mass_config.json");
            if std::fs::write(&xr_cfg_path, xr_config.to_string()).is_ok() {
                xray_guard.cfg_path = Some(xr_cfg_path.clone());
                let xr_exe = bin_dir.join(format!("xray{}", crate::core::manager::EXE_EXT));
                let mut cmd = std::process::Command::new(&xr_exe);
                cmd.current_dir(&bin_dir)
                    .args(["run", "-c", &xr_cfg_path.to_string_lossy()]);
                #[cfg(windows)]
                {
                    use std::os::windows::process::CommandExt;
                    cmd.creation_flags(0x08000000);
                }
                if let Ok(child) = cmd.spawn() {
                    xray_guard.child = Some(child);
                }
            }
        }
    }

    // Wait concurrently for sing-box and xray batch processes to open their first inbound ports
    let mut sb_ready = false;
    let mut xr_ready = false;
    for _ in 0..30 {
        if CANCEL_TESTS.load(std::sync::atomic::Ordering::SeqCst) {
            break;
        }
        if !sb_ready {
            if let Some(p) = first_sb_port {
                sb_ready = std::net::TcpStream::connect(("127.0.0.1", p)).is_ok();
            } else {
                sb_ready = true;
            }
        }
        if !xr_ready {
            if let Some(p) = first_xray_port {
                if xray_guard.child.is_some() {
                    xr_ready = std::net::TcpStream::connect(("127.0.0.1", p)).is_ok();
                } else {
                    xr_ready = false;
                }
            } else {
                xr_ready = true;
            }
        }
        if sb_ready && (xr_ready || xray_guard.child.is_none()) {
            break;
        }
        tokio::time::sleep(tokio::time::Duration::from_millis(100)).await;
    }

    // Bound simultaneous ping probes (matching V2RayN's concurrency limit) so large
    // subscriptions don't flood the home router/ISP with 30+ simultaneous DNS/TLS bursts.
    let ping_sem = std::sync::Arc::new(tokio::sync::Semaphore::new(8));
    let mut tasks = vec![];
    for (i, link) in sb_links.into_iter().enumerate() {
        let port = 25000 + (i as u16);
        let sem = ping_sem.clone();
        let task = tokio::spawn(async move {
            let _permit = sem.acquire().await.ok();
            if CANCEL_TESTS.load(std::sync::atomic::Ordering::SeqCst) {
                return (link, -1);
            }
            let latency = real_delay_ping(port, false).await;
            (link, latency)
        });
        tasks.push(task);
    }

    if xr_ready && first_xray_port.is_some() {
        for (i, link) in xray_links.into_iter().enumerate() {
            let port = 26000 + (i as u16);
            let sem = ping_sem.clone();
            let task = tokio::spawn(async move {
                let _permit = sem.acquire().await.ok();
                if CANCEL_TESTS.load(std::sync::atomic::Ordering::SeqCst) {
                    return (link, -1);
                }
                let latency = real_delay_ping(port, false).await;
                (link, latency)
            });
            tasks.push(task);
        }
    } else if !xray_links.is_empty() {
        // Batch Xray config failed to bind (e.g. a malformed node in the subscription);
        // fall back cleanly to isolated per-link probes so valid nodes still get pings.
        drop(xray_guard);
        xray_guard = XrayBatchGuard {
            child: None,
            cfg_path: None,
        };
        let xray_sem = std::sync::Arc::new(tokio::sync::Semaphore::new(8));
        for link in xray_links {
            let l = link.clone();
            let bd = bin_dir.clone();
            let dd = data_dir.clone();
            let sem = xray_sem.clone();
            let task = tokio::spawn(async move {
                let _permit = sem.acquire().await.ok();
                if CANCEL_TESTS.load(std::sync::atomic::Ordering::SeqCst) {
                    return (l, -1);
                }
                let latency = do_single_ping(l.clone(), bd, dd, force_xray).await;
                (l, latency)
            });
            tasks.push(task);
        }
    }

    let mut results = serde_json::Map::new();
    let mut stats_updated = false;
    for task in tasks {
        if let Ok((link, latency)) = task.await {
            results.insert(link.clone(), serde_json::json!(latency));
            if latency > 0 {
                let mut s = crate::core::lock_unpoisoned(&settings);
                let stat = s.settings.stats.entry(link).or_default();
                stat.ping_history.push(latency as u64);
                if stat.ping_history.len() > 30 {
                    stat.ping_history.remove(0);
                }
                stats_updated = true;
            }
        }
    }
    if stats_updated {
        let _ = crate::core::lock_unpoisoned(&settings).save_stats();
    }

    {
        let mut c = crate::core::lock_unpoisoned(&core);
        c.stop_test_core();
    }
    drop(xray_guard);

    Ok(serde_json::Value::Object(results))
}

#[tauri::command]
pub fn cancel_latency_tests() {
    CANCEL_TESTS.store(true, std::sync::atomic::Ordering::SeqCst);
}

#[tauri::command]
pub fn start_latency_tests() {
    CANCEL_TESTS.store(false, std::sync::atomic::Ordering::SeqCst);
}

#[tauri::command]
pub async fn test_single_latency(
    link: String,
    core: tauri::State<'_, std::sync::Mutex<crate::core::manager::CoreManager>>,
    settings: tauri::State<'_, std::sync::Mutex<SettingsManager>>,
) -> Result<u64, String> {
    if CANCEL_TESTS.load(std::sync::atomic::Ordering::SeqCst) {
        return Ok(0);
    }
    let (bin_dir, data_dir) = {
        let c = crate::core::lock_unpoisoned(&core);
        (c.bin_dir.clone(), c.data_dir.clone())
    };
    let force_xray = {
        let s = crate::core::lock_unpoisoned(&settings);
        s.settings.core_choice == "xray"
    };

    let latency = do_single_ping(link.clone(), bin_dir, data_dir, force_xray).await;

    if latency > 0 {
        let lat = latency as u64;
        let mut s = crate::core::lock_unpoisoned(&settings);
        let stat = s.settings.stats.entry(link).or_default();
        stat.ping_history.push(lat);
        if stat.ping_history.len() > 30 {
            stat.ping_history.remove(0);
        }
        s.mark_stats_dirty_and_maybe_save();
        Ok(lat)
    } else {
        Err("Ping failed".to_string())
    }
}

#[tauri::command]
pub async fn get_live_ping(
    link: String,
    core: tauri::State<'_, std::sync::Mutex<CoreManager>>,
    settings: tauri::State<'_, std::sync::Mutex<SettingsManager>>,
) -> Result<u64, String> {
    let port = {
        let c = lock_unpoisoned(&core);
        if c.local_port != 0 {
            c.local_port
        } else {
            2080
        }
    };
    let latency = real_delay_ping(port, true).await;

    if latency > 0 {
        let lat = latency as u64;
        let mut s = crate::core::lock_unpoisoned(&settings);
        let stat = s.settings.stats.entry(link).or_default();
        stat.ping_history.push(lat);
        if stat.ping_history.len() > 50 {
            stat.ping_history.remove(0);
        }
        s.mark_stats_dirty_and_maybe_save();
        Ok(lat)
    } else {
        {
            reset_live_client();
            Err("Timeout".into())
        }
    }
}

#[tauri::command]
pub async fn test_all_tcp_ping(
    links: Vec<String>,
    core: tauri::State<'_, std::sync::Mutex<CoreManager>>,
) -> Result<std::collections::HashMap<String, Option<u64>>, String> {
    use std::collections::HashMap;
    use std::net::{IpAddr, SocketAddr};
    use tokio::sync::Semaphore;

    // When TUN is active, bind TCP SYN probes to the physical NIC IPv4 address so probes
    // do not hairpin back into our own tunnel adapter.
    let bind_ipv4: Option<std::net::Ipv4Addr> = {
        let c = lock_unpoisoned(&core);
        if c.tun_expected {
            crate::core::config::get_physical_network_info()
                .and_then(|n| n.physical_ipv4)
                .and_then(|s| s.parse::<std::net::Ipv4Addr>().ok())
        } else {
            None
        }
    };

    let semaphore = Arc::new(Semaphore::new(24));
    let mut tasks = Vec::new();

    for link in links {
        let sem = semaphore.clone();
        tasks.push(tokio::spawn(async move {
            let _permit = sem.acquire().await.ok();
            let host_port = crate::core::config::extract_host_and_port(&link);
            let result = if let Some((host, port)) = host_port {
                let start = std::time::Instant::now();
                let resolved = tokio::time::timeout(
                    Duration::from_millis(900),
                    tokio::net::lookup_host((host.as_str(), port)),
                )
                .await;
                match resolved {
                    Ok(Ok(iter)) => {
                        let addrs: Vec<std::net::SocketAddr> = iter.collect();
                        let addr_opt = addrs
                            .iter()
                            .copied()
                            .find(|a| a.is_ipv4())
                            .or_else(|| addrs.first().copied());
                        if let Some(addr) = addr_opt {
                            let sock = match addr.ip() {
                                IpAddr::V4(_) => tokio::net::TcpSocket::new_v4().ok(),
                                IpAddr::V6(_) => tokio::net::TcpSocket::new_v6().ok(),
                            };
                            if let Some(sock) = sock {
                                if let (IpAddr::V4(_), Some(bv4)) = (addr.ip(), bind_ipv4) {
                                    let _ = sock.bind(SocketAddr::new(IpAddr::V4(bv4), 0));
                                }
                                match tokio::time::timeout(
                                    Duration::from_millis(1500),
                                    sock.connect(addr),
                                )
                                .await
                                {
                                    Ok(Ok(_)) => Some(start.elapsed().as_millis() as u64),
                                    _ => None,
                                }
                            } else {
                                None
                            }
                        } else {
                            None
                        }
                    }
                    _ => None,
                }
            } else {
                None
            };
            (link, result)
        }));
    }

    let mut results = HashMap::new();
    for task in tasks {
        if let Ok((link, ping)) = task.await {
            results.insert(link, ping);
        }
    }
    Ok(results)
}
