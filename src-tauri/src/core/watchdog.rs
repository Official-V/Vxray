//! Background core supervision: detects unexpected main-core exit, reaps the child,
//! clears system proxy and server host routes, stops auxiliary cores, and emits
//! `"core-died"` with a redacted log tail. Also detects network changes and sleep/wake
//! resume so TUN routes and live clients can recover without a manual toggle.
//! All process termination, route/proxy mutations, and log reads run on a blocking thread
//! outside the `CoreManager` mutex on the async executor.

use serde_json::json;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};

use crate::core::lock_unpoisoned;
use crate::core::logs::{redact_secrets, tail_log_file};
use crate::core::manager::CoreManager;

pub fn spawn_core_watchdog(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(2));
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let started_at = Instant::now();
        let mut last_tick = Instant::now();
        let mut last_net_sig: Option<String> = None;
        let mut candidate_net_sig: Option<String> = None;
        let mut candidate_ticks = 0u8;
        let mut last_net_event_at: Option<Instant> = None;
        let mut death_notified = false;

        loop {
            interval.tick().await;
            let now = Instant::now();
            let slept_or_froze = now.duration_since(last_tick) > Duration::from_secs(12);
            last_tick = now;

            let net_info =
                tokio::task::spawn_blocking(crate::core::config::get_physical_network_info)
                    .await
                    .ok()
                    .flatten();
            let net_sig = net_info.as_ref().map(|n| {
                format!(
                    "{}|{}|{}",
                    n.interface_alias,
                    n.gateway_ip.clone().unwrap_or_default(),
                    n.physical_ipv4.clone().unwrap_or_default()
                )
            });
            // Debounce transient route/interface flaps: require two consecutive matching
            // observations of a new signature and a 6 s startup / 8 s post-event quiet window.
            let mut net_changed = false;
            if now.duration_since(started_at) >= Duration::from_secs(6) {
                if candidate_net_sig.as_deref() != net_sig.as_deref() {
                    candidate_net_sig = net_sig.clone();
                    candidate_ticks = 1;
                } else {
                    candidate_ticks = candidate_ticks.saturating_add(1);
                }
                let cooldown_ok = last_net_event_at
                    .map(|t| now.duration_since(t) >= Duration::from_secs(8))
                    .unwrap_or(true);
                if candidate_ticks >= 2
                    && cooldown_ok
                    && match (&last_net_sig, &net_sig) {
                        (Some(prev), Some(cur)) => prev != cur,
                        (None, Some(_)) => false,
                        _ => false,
                    }
                {
                    net_changed = true;
                    last_net_event_at = Some(now);
                }
                if net_sig.is_some() && (last_net_sig.is_none() || net_changed) {
                    last_net_sig = net_sig.clone();
                }
            } else if last_net_sig.is_none() {
                last_net_sig = net_sig.clone();
            }

            // Short lock: detect death and take child handles out of manager state.
            let death_handles = {
                let state = app.state::<std::sync::Mutex<CoreManager>>();
                let mut c = lock_unpoisoned(&state);
                let main_alive = c.is_main_core_alive();
                let intentional = c.intentional_stop.load(Ordering::SeqCst);
                if main_alive {
                    death_notified = false;
                    None
                } else if c.process.is_some() && !intentional {
                    c.intentional_stop.store(true, Ordering::SeqCst);
                    c.tun_expected = false;
                    c.stop_traffic_monitor();
                    c.stop_mixed_relay();
                    let children: Vec<std::process::Child> = [
                        c.take_core_process(),
                        c.take_tun_process(),
                        c.take_tracker_process(),
                    ]
                    .into_iter()
                    .flatten()
                    .collect();
                    let data_dir = c.data_dir.clone();
                    Some((children, data_dir))
                } else {
                    None
                }
            };

            if let Some((children, data_dir)) = death_handles {
                let app_bg = app.clone();
                let tail = tokio::task::spawn_blocking(move || {
                    for mut child in children {
                        let pid = child.id();
                        let _ = child.kill();
                        let _ = child.wait();
                        let st = app_bg.state::<std::sync::Mutex<CoreManager>>();
                        lock_unpoisoned(&st).remove_tracked_pid(pid);
                    }
                    {
                        let st = app_bg.state::<std::sync::Mutex<CoreManager>>();
                        let c = lock_unpoisoned(&st);
                        c.clear_system_proxy();
                    }
                    {
                        let st = app_bg.state::<std::sync::Mutex<CoreManager>>();
                        let mut c = lock_unpoisoned(&st);
                        c.clear_server_host_route();
                    }
                    let mut lines = tail_log_file(&data_dir.join("core.log"), 25);
                    lines.extend(tail_log_file(&data_dir.join("tun.log"), 15));
                    redact_secrets(&lines.join("\n"))
                })
                .await
                .unwrap_or_default();

                if !death_notified {
                    let payload = json!({
                        "log_tail": tail,
                        "reason": "core-exited-unexpectedly"
                    });
                    let _ = app.emit("core-died", payload);
                }
                death_notified = true;
            }

            if (net_changed || slept_or_froze) && !death_notified {
                // Only signal when a session is active so idle machines don't wake UI needlessly.
                let active = {
                    let state = app.state::<std::sync::Mutex<CoreManager>>();
                    let c = lock_unpoisoned(&state);
                    c.process.is_some() && !c.intentional_stop.load(Ordering::SeqCst)
                };
                if active {
                    let _ = app.emit(
                        "network-changed",
                        json!({
                            "interface": net_info.as_ref().map(|n| n.interface_alias.clone()),
                            "gateway": net_info.as_ref().and_then(|n| n.gateway_ip.clone()),
                            "resumed_from_sleep": slept_or_froze,
                        }),
                    );
                }
            }
        }
    });
}
