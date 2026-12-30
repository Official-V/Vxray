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
            let build = hklm.get_value::<String, _>("CurrentBuild").unwrap_or_default();
            let display = hklm.get_value::<String, _>("DisplayVersion").unwrap_or_default();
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

fn decode_base64_forgiving(s: &str) -> Result<Vec<u8>, base64::DecodeError> {
    use base64::Engine;
    let mut padded = s.trim().to_string();
    while padded.len() % 4 != 0 {
        padded.push('=');
    }
    base64::engine::general_purpose::STANDARD.decode(&padded)
}

#[tauri::command]
pub fn delete_manual_server(
    link: String,
    settings: tauri::State<std::sync::Mutex<crate::core::settings::SettingsManager>>,
) {
    let mut s = settings.lock().unwrap();
    if let Some(manual) = s.settings.servers.get_mut("manual") {
        manual.servers.retain(|v| {
            v.get("link").and_then(|l| l.as_str()) != Some(link.as_str())
                && v.as_str() != Some(link.as_str())
        });
    }
    let _ = s.save();
}

#[tauri::command]
pub fn get_routing_rules(
    settings: tauri::State<std::sync::Mutex<crate::core::settings::SettingsManager>>,
) -> Result<serde_json::Value, String> {
    let s = settings.lock().unwrap();
    Ok(json!(s.settings.routing_rules))
}

#[tauri::command]
#[allow(non_snake_case)]
pub fn get_item_stats(
    is_group: bool,
    key: String,
    settings: tauri::State<std::sync::Mutex<crate::core::settings::SettingsManager>>,
) -> Result<serde_json::Value, String> {
    let s = settings.lock().unwrap();
    let mut stat = s.settings.stats.get(&key).cloned().unwrap_or_default();
    
    if is_group {
        if let Some(group) = s.settings.servers.get(&key) {
            let mut all_pings = Vec::new();
            for server in &group.servers {
                if let Some(link) = server.get("link").and_then(|v| v.as_str()) {
                    if let Some(server_stat) = s.settings.stats.get(link) {
                        all_pings.extend(server_stat.ping_history.clone());
                    }
                }
            }
            if !all_pings.is_empty() {
                stat.ping_history = all_pings;
            }
        }
    }
    
    Ok(json!(stat))
}

#[tauri::command]
pub fn add_live_traffic(
    link: String,
    group: Option<String>,
    speed: u64,
    upload: Option<u64>,
    date: String,
    hour: Option<String>,
    settings: tauri::State<std::sync::Mutex<crate::core::settings::SettingsManager>>,
) -> Result<serde_json::Value, String> {
    let mut s = settings.lock().unwrap();
    let up = upload.unwrap_or(0);
    let server_total;
    let server_upload;
    let mut group_total = 0;
    let mut group_upload = 0;
    
    // Add to specific server link
    {
        let stat = s
            .settings
            .stats
            .entry(link)
            .or_insert_with(crate::core::settings::ServerStats::default);
        stat.total_used += speed;
        stat.total_upload += up;
        server_total = stat.total_used;
        server_upload = stat.total_upload;
        let daily = stat.daily_usage.entry(date.clone()).or_insert(0);
        *daily += speed;
        if let Some(ref h) = hour {
            stat.record_hourly(h, speed);
        }
        stat.usage_history.clear();
    }

    // Add to group link if available
    if let Some(g) = group {
        let stat = s
            .settings
            .stats
            .entry(g)
            .or_insert_with(crate::core::settings::ServerStats::default);
        stat.total_used += speed;
        stat.total_upload += up;
        group_total = stat.total_used;
        group_upload = stat.total_upload;
        let daily = stat.daily_usage.entry(date).or_insert(0);
        *daily += speed;
        if let Some(ref h) = hour {
            stat.record_hourly(h, speed);
        }
        stat.usage_history.clear();
    }

    if speed > 0 {
        // Flush stats.json at most once every 15s and keep settings.json untouched.
        s.mark_stats_dirty_and_maybe_save();
    }
    
    Ok(serde_json::json!({
        "server_total": server_total,
        "server_upload": server_upload,
        "group_total": group_total,
        "group_upload": group_upload
    }))
}

#[tauri::command]
pub fn get_routing_settings(
    settings: tauri::State<std::sync::Mutex<crate::core::settings::SettingsManager>>,
) -> Result<serde_json::Value, String> {
    let s = settings.lock().unwrap();
    Ok(json!({
        "bypass_iran": s.settings.bypass_iran,
        "bypass_lan": s.settings.bypass_lan,
        "block_ads": s.settings.block_ads,
        "proxy_only_mode": s.settings.proxy_only_mode
    }))
}

#[tauri::command]
pub fn add_routing_rule(
    rule: crate::core::settings::RoutingRule,
    settings: tauri::State<std::sync::Mutex<crate::core::settings::SettingsManager>>,
    _core: tauri::State<std::sync::Mutex<crate::core::manager::CoreManager>>,
) -> Result<bool, String> {
    {
        let mut s = settings.lock().unwrap();
        s.settings.routing_rules.push(rule);
        let _ = s.save();
    }
    // Always let the frontend trigger a full reconnect when active so both Proxy mode
    // and the TUN virtual adapter apply every updated routing rule cleanly.
    Ok(false)
}

#[tauri::command]
pub fn delete_routing_rule(
    id: String,
    settings: tauri::State<std::sync::Mutex<crate::core::settings::SettingsManager>>,
    _core: tauri::State<std::sync::Mutex<crate::core::manager::CoreManager>>,
) -> Result<bool, String> {
    {
        let mut s = settings.lock().unwrap();
        s.settings.routing_rules.retain(|r| r.id != id);
        let _ = s.save();
    }
    Ok(false)
}

#[tauri::command]
pub fn toggle_routing_rule(
    id: String,
    enabled: bool,
    settings: tauri::State<std::sync::Mutex<crate::core::settings::SettingsManager>>,
    _core: tauri::State<std::sync::Mutex<crate::core::manager::CoreManager>>,
) -> Result<bool, String> {
    {
        let mut s = settings.lock().unwrap();
        if let Some(rule) = s.settings.routing_rules.iter_mut().find(|r| r.id == id) {
            rule.enabled = enabled;
            let _ = s.save();
        }
    }
    Ok(false)
}

#[tauri::command]
pub fn update_routing_preset(
    preset: String,
    enabled: bool,
    settings: tauri::State<std::sync::Mutex<crate::core::settings::SettingsManager>>,
    _core: tauri::State<std::sync::Mutex<crate::core::manager::CoreManager>>,
) -> Result<bool, String> {
    {
        let mut s = settings.lock().unwrap();
        match preset.as_str() {
            "bypass_iran" => s.settings.bypass_iran = enabled,
            "bypass_lan" => s.settings.bypass_lan = enabled,
            "block_ads" => s.settings.block_ads = enabled,
            "proxy_only_mode" => s.settings.proxy_only_mode = enabled,
            _ => {}
        }
        let _ = s.save();
    }
    // Always trigger full reconnect (including virtual adapter restart in TUN mode)
    // because routing presets are baked into both the main core and TUN sidecar configs.
    Ok(false)
}

#[tauri::command]
pub fn update_dns_settings(
    remote: String,
    local: String,
    settings: tauri::State<std::sync::Mutex<crate::core::settings::SettingsManager>>,
    _core: tauri::State<std::sync::Mutex<crate::core::manager::CoreManager>>,
) -> Result<bool, String> {
    {
        let mut s = settings.lock().unwrap();
        s.settings.remote_dns = remote;
        s.settings.local_dns = local;
        let _ = s.save();
    }
    // DNS settings are embedded in both main core and TUN configs; trigger full reconnect.
    Ok(false)
}

#[tauri::command]
pub fn is_start_minimized(
    settings: tauri::State<std::sync::Mutex<crate::core::settings::SettingsManager>>,
) -> bool {
    let s = settings.lock().unwrap();
    s.settings.ui.start_minimized
}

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
use crate::core::config::*;
use crate::core::manager::CoreManager;
use crate::core::settings::SettingsManager;
use reqwest::Client;
use serde_json::json;
use serde_json::Value;
#[cfg(windows)]
use std::os::windows::ffi::OsStrExt;
use std::sync::Mutex;
use std::time::Duration;
use tauri::State;

#[tauri::command]
pub fn get_servers(settings: State<Mutex<SettingsManager>>) -> Value {
    settings.lock().unwrap().get_server_groups()
}

#[tauri::command]
pub fn add_server(link: String, settings: State<Mutex<SettingsManager>>) {
    let remark = if let Some(idx) = link.rfind('#') {
        urlencoding::decode(&link[idx + 1..])
            .unwrap_or(std::borrow::Cow::Borrowed(""))
            .to_string()
    } else if link.starts_with("vmess://") {
        if let Some(b64) = link.strip_prefix("vmess://") {
            let decoded_json = crate::core::config::decode_base64_content(b64);
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(&decoded_json) {
                v.get("ps")
                    .and_then(|v| v.as_str())
                    .unwrap_or("Unknown")
                    .to_string()
            } else {
                "Unknown".to_string()
            }
        } else {
            "Unknown".to_string()
        }
    } else {
        "Unknown".to_string()
    };
    settings.lock().unwrap().add_manual_server(link, remark);
}

#[tauri::command]
pub fn add_servers(links: Vec<String>, settings: State<Mutex<SettingsManager>>) -> usize {
    let mut s = settings.lock().unwrap();
    let mut added = 0;

    if !s.settings.servers.contains_key("manual") {
        s.settings.servers.insert(
            "manual".to_string(),
            crate::core::settings::ServerGroup {
                name: "Manually Added".to_string(),
                servers: vec![],
                upload: None,
                download: None,
                total: None,
                expire: None,
                auto_update: false,
                update_interval: None,
                announcement: None,
            },
        );
    }

    if let Some(group) = s.settings.servers.get_mut("manual") {
        for link in links {
            let link_trimmed = link.trim();
            if link_trimmed.is_empty() {
                continue;
            }

            // Avoid duplicates
            let exists = group.servers.iter().any(|srv| {
                srv.get("link").and_then(|l| l.as_str()) == Some(link_trimmed)
            });
            if exists {
                continue;
            }

            let remark = if let Some(idx) = link_trimmed.rfind('#') {
                urlencoding::decode(&link_trimmed[idx + 1..])
                    .unwrap_or(std::borrow::Cow::Borrowed(""))
                    .to_string()
            } else if link_trimmed.starts_with("vmess://") {
                if let Some(b64) = link_trimmed.strip_prefix("vmess://") {
                    let decoded_json = crate::core::config::decode_base64_content(b64);
                    if let Ok(v) = serde_json::from_str::<serde_json::Value>(&decoded_json) {
                        v.get("ps")
                            .and_then(|v| v.as_str())
                            .unwrap_or("Unknown")
                            .to_string()
                    } else {
                        "Unknown".to_string()
                    }
                } else {
                    "Unknown".to_string()
                }
            } else {
                "Unknown".to_string()
            };

            group.servers.push(json!({
                "link": link_trimmed.to_string(),
                "remark": remark,
            }));
            added += 1;
        }
    }

    if added > 0 {
        let _ = s.save();
    }
    added
}

#[tauri::command]
pub fn get_subscriptions(settings: State<Mutex<SettingsManager>>) -> Value {
    settings.lock().unwrap().get_subscriptions()
}

#[tauri::command]
pub fn add_subscription(url: String, settings: State<Mutex<SettingsManager>>) {
    settings.lock().unwrap().add_subscription(url);
}

#[tauri::command]
pub fn toggle_auto_update(
    group_key: String,
    enabled: bool,
    settings: State<Mutex<SettingsManager>>,
) {
    let mut s = settings.lock().unwrap();
    if let Some(group) = s.settings.servers.get_mut(&group_key) {
        group.auto_update = enabled;
    }
    let _ = s.save();
}

#[tauri::command]
pub fn delete_server(group: String, link: String, settings: State<Mutex<SettingsManager>>) {
    let mut s = settings.lock().unwrap();
    if let Some(g) = s.settings.servers.get_mut(&group) {
        g.servers.retain(|server| {
            if let Some(l) = server.get("link").and_then(|v| v.as_str()) {
                l != link
            } else {
                true
            }
        });
    }
    let _ = s.save();
}

#[tauri::command]
pub fn edit_server(
    group: String,
    old_link: String,
    new_link: String,
    settings: State<Mutex<SettingsManager>>,
) {
    let mut s = settings.lock().unwrap();
    
    // Calculate new remark from new_link
    let new_link_trimmed = new_link.trim();
    if new_link_trimmed.is_empty() {
        return;
    }
    
    let remark = if let Some(idx) = new_link_trimmed.rfind('#') {
        urlencoding::decode(&new_link_trimmed[idx + 1..])
            .unwrap_or(std::borrow::Cow::Borrowed(""))
            .to_string()
    } else if new_link_trimmed.starts_with("vmess://") {
        if let Some(b64) = new_link_trimmed.strip_prefix("vmess://") {
            let decoded_json = crate::core::config::decode_base64_content(b64);
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(&decoded_json) {
                v.get("ps")
                    .and_then(|v| v.as_str())
                    .unwrap_or("Unknown")
                    .to_string()
            } else {
                "Unknown".to_string()
            }
        } else {
            "Unknown".to_string()
        }
    } else {
        "Unknown".to_string()
    };

    if let Some(g) = s.settings.servers.get_mut(&group) {
        for srv in &mut g.servers {
            if let Some(l) = srv.get("link").and_then(|l| l.as_str()) {
                if l == old_link.trim() {
                    *srv = json!({
                        "link": new_link_trimmed.to_string(),
                        "remark": remark,
                    });
                    break;
                }
            }
        }
    }
    
    // Migrate stats
    if let Some(stats) = s.settings.stats.remove(&old_link) {
        s.settings.stats.insert(new_link_trimmed.to_string(), stats);
    }
    
    let _ = s.save();
    let _ = s.save_stats();
}

#[tauri::command]
pub fn delete_subscription(group_key: String, settings: State<Mutex<SettingsManager>>) {
    let mut s = settings.lock().unwrap();
    s.delete_subscription(&group_key);
}

#[tauri::command]
pub fn edit_subscription(
    url: String,
    new_url: Option<String>,
    name: String,
    auto_update: bool,
    update_interval: u32,
    settings: State<Mutex<SettingsManager>>,
) -> Result<(), String> {
    let mut s = settings.lock().unwrap();
    let target_url = new_url.as_ref().map(|u| u.trim().to_string()).filter(|u| !u.is_empty()).unwrap_or_else(|| url.clone());

    if target_url != url {
        // Move server group to target_url
        if let Some(mut group) = s.settings.servers.remove(&url) {
            group.name = name;
            group.auto_update = auto_update;
            group.update_interval = Some(update_interval);
            s.settings.servers.insert(target_url.clone(), group);
        } else {
            return Err("Subscription not found".to_string());
        }

        // Update subscriptions array
        for sub in &mut s.settings.subscriptions {
            if let Some(u) = sub.get_mut("url") {
                if u.as_str() == Some(&url) {
                    *u = serde_json::json!(target_url);
                }
            }
        }

        // Move stats entry
        if let Some(stat) = s.settings.stats.remove(&url) {
            s.settings.stats.insert(target_url.clone(), stat);
        }

        // Update pinned subscriptions
        for p in &mut s.settings.ui.pinned_subscriptions {
            if p == &url {
                *p = target_url.clone();
            }
        }

        // Update subscription order
        for o in &mut s.settings.ui.subscription_order {
            if o == &url {
                *o = target_url.clone();
            }
        }

        s.save().map_err(|e| e.to_string())?;
        let _ = s.save_stats();
        Ok(())
    } else {
        if let Some(group) = s.settings.servers.get_mut(&url) {
            group.name = name;
            group.auto_update = auto_update;
            group.update_interval = Some(update_interval);
            s.save().map_err(|e| e.to_string())?;
            Ok(())
        } else {
            Err("Subscription not found".to_string())
        }
    }
}

#[tauri::command]
pub async fn update_subscription(
    url: String,
    settings: State<'_, Mutex<SettingsManager>>,
    core: State<'_, Mutex<CoreManager>>,
) -> Result<(), String> {
    // Generate a stable HWID from the Windows MachineGuid (or hostname fallback).
    // Remnawave / PasarGuard / Marzban panels require the standard `x-hwid` headers.
    let hwid = get_device_hwid();
    let device_os = if cfg!(target_os = "windows") {
        "Windows"
    } else if cfg!(target_os = "macos") {
        "macOS"
    } else {
        "Linux"
    };
    let os_ver = get_device_os_version();
    let proxy_available = core
        .lock()
        .map(|mut c| c.is_alive())
        .unwrap_or(false);

    let send_sub_request = |client: &Client, user_agent: &str| {
        client
            .get(&url)
            .header("User-Agent", user_agent)
            .header("Accept", "*/*")
            .header("x-hwid", &hwid)
            .header("x-device-os", device_os)
            .header("x-ver-os", &os_ver)
            .header("x-device-model", "Desktop")
            .send()
    };

    let direct_client = Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(12))
        .build()
        .map_err(|e| e.to_string())?;

    let mut active_client = direct_client.clone();
    let response = match send_sub_request(&direct_client, "Vxray/2.2").await {
        Ok(resp) => resp,
        Err(direct_err) => {
            if proxy_available {
                let proxy = reqwest::Proxy::all("http://127.0.0.1:2080")
                    .map_err(|e| e.to_string())?;
                let proxied_client = Client::builder()
                    .proxy(proxy)
                    .timeout(Duration::from_secs(12))
                    .build()
                    .map_err(|e| e.to_string())?;
                active_client = proxied_client.clone();
                send_sub_request(&proxied_client, "Vxray/2.2")
                    .await
                    .map_err(|_| direct_err.to_string())?
            } else {
                return Err(direct_err.to_string());
            }
        }
    };

    // Check HTTP status before processing – a 403/4xx means the panel rejected us
    let status = response.status();
    if !status.is_success() {
        let body = response.text().await.unwrap_or_default();
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&body) {
            let detail = v
                .get("detail")
                .or_else(|| v.get("message"))
                .or_else(|| v.get("error"))
                .and_then(|d| d.as_str());
            if let Some(detail) = detail {
                if detail.to_ascii_lowercase().contains("device limit") {
                    return Err(format!(
                        "Server rejected request ({}): {} — reset/remove an old device on your provider panel and try again",
                        status.as_u16(),
                        detail
                    ));
                }
                return Err(format!("Server rejected request ({}): {}", status.as_u16(), detail));
            }
        }
        return Err(format!("Server returned HTTP {} for subscription", status.as_u16()));
    }

    let is_html_content_type = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.to_ascii_lowercase().contains("text/html"))
        .unwrap_or(false);
    let mut headers = response.headers().clone();
    let mut content = response.text().await.map_err(|e| e.to_string())?;

    // Some panels serve an HTML info page unless User-Agent matches a recognized V2Ray client.
    let trimmed_lower = content.trim_start().to_ascii_lowercase();
    let looks_like_html = is_html_content_type
        || trimmed_lower.starts_with("<!doctype html")
        || trimmed_lower.starts_with("<html");
    let mut parsed_links = crate::core::config::extract_subscription_links(&content);
    if looks_like_html && parsed_links.is_empty() {
        if let Ok(retry_resp) = send_sub_request(&active_client, "v2rayN/7.0").await {
            if retry_resp.status().is_success() {
                let retry_headers = retry_resp.headers().clone();
                if let Ok(retry_body) = retry_resp.text().await {
                    let retry_links = crate::core::config::extract_subscription_links(&retry_body);
                    if !retry_links.is_empty() {
                        headers = retry_headers;
                        content = retry_body;
                        parsed_links = retry_links;
                    }
                }
            }
        }
    }

    let mut upload = None;
    let mut download = None;
    let mut total = None;
    let mut expire = None;

    if let Some(userinfo) = headers.get("subscription-userinfo") {
        if let Ok(info_str) = userinfo.to_str() {
            for part in info_str.split(';') {
                let parts: Vec<&str> = part.trim().split('=').collect();
                if parts.len() == 2 {
                    if let Ok(val) = parts[1].parse::<u64>() {
                        match parts[0].trim() {
                            "upload" => upload = Some(val),
                            "download" => download = Some(val),
                            "total" => total = Some(val),
                            "expire" => expire = Some(val),
                            _ => {}
                        }
                    }
                }
            }
        }
    }

    // 1. Detect backend title from HTTP headers or URL fragment
    let mut backend_title: Option<String> = None;
    if let Some(title_header) = headers.get("profile-title") {
        if let Ok(title_str) = title_header.to_str() {
            let t = title_str.trim();
            if let Some(b64_content) = t.strip_prefix("base64:") {
                if let Ok(bytes) = decode_base64_forgiving(b64_content) {
                    if let Ok(s) = String::from_utf8(bytes) {
                        let clean = s.trim();
                        if !clean.is_empty() {
                            backend_title = Some(clean.to_string());
                        }
                    }
                }
            } else {
                let decoded = urlencoding::decode(t).unwrap_or(std::borrow::Cow::Borrowed(t));
                let clean = decoded.trim();
                if !clean.is_empty() {
                    backend_title = Some(clean.to_string());
                }
            }
        }
    }

    // 2. Fallback to Content-Disposition filename
    if backend_title.is_none() {
        if let Some(cd_header) = headers.get("content-disposition") {
            if let Ok(cd_str) = cd_header.to_str() {
                if let Some(idx) = cd_str.find("filename*=") {
                    let rest = &cd_str[idx + 10..];
                    let val = rest.split(';').next().unwrap_or("").trim().trim_matches('"');
                    let clean = if let Some(stripped) = val.strip_prefix("UTF-8''") { stripped } else { val };
                    let decoded = urlencoding::decode(clean).unwrap_or(std::borrow::Cow::Borrowed(clean));
                    let trimmed = decoded.trim();
                    if !trimmed.is_empty() {
                        backend_title = Some(trimmed.to_string());
                    }
                } else if let Some(idx) = cd_str.find("filename=") {
                    let rest = &cd_str[idx + 9..];
                    let val = rest.split(';').next().unwrap_or("").trim().trim_matches('"');
                    if !val.trim().is_empty() {
                        backend_title = Some(val.trim().to_string());
                    }
                }
            }
        }
    }

    // 3. Fallback to URL fragment (#SubscriptionName)
    if backend_title.is_none() {
        if let Some(idx) = url.rfind('#') {
            let fragment = &url[idx + 1..];
            let decoded = urlencoding::decode(fragment).unwrap_or(std::borrow::Cow::Borrowed(fragment));
            let trimmed = decoded.trim();
            if !trimmed.is_empty() {
                backend_title = Some(trimmed.to_string());
            }
        }
    }

    // 4. Detect recommended update interval from header (in hours or seconds)
    let mut header_interval: Option<u32> = None;
    if let Some(interval_header) = headers.get("profile-update-interval") {
        if let Ok(s) = interval_header.to_str() {
            if let Ok(n) = s.trim().parse::<u32>() {
                let hours = if n > 72 { (n / 3600).max(1) } else { n.max(1) };
                header_interval = Some(hours);
            }
        }
    }

    // 5. Detect announcement from headers (standard V2Box / proxy subscription headers)
    let mut backend_announcement: Option<String> = None;
    let announcement_headers = [
        "announcement",
        "announce",
        "profile-announcement",
        "subscription-announcement",
        "notice",
        "profile-notice",
        "x-announcement",
    ];
    for h in announcement_headers {
        if let Some(val) = headers.get(h) {
            if let Ok(raw_str) = val.to_str() {
                let t = raw_str.trim();
                if t.is_empty() {
                    continue;
                }
                if let Some(b64_content) = t.strip_prefix("base64:") {
                    if let Ok(bytes) = decode_base64_forgiving(b64_content) {
                        if let Ok(s) = String::from_utf8(bytes) {
                            let clean = s.trim();
                            if !clean.is_empty() {
                                backend_announcement = Some(clean.to_string());
                                break;
                            }
                        }
                    }
                } else if t.contains('%') {
                    let decoded = urlencoding::decode(t).unwrap_or(std::borrow::Cow::Borrowed(t));
                    let clean = decoded.trim();
                    if !clean.is_empty() {
                        backend_announcement = Some(clean.to_string());
                        break;
                    }
                } else {
                    let mut handled = false;
                    if t.len() % 4 == 0 && t.len() >= 4 && !t.contains(' ') {
                        if let Ok(bytes) = decode_base64_forgiving(t) {
                            if let Ok(s) = String::from_utf8(bytes) {
                                let clean = s.trim();
                                if !clean.is_empty() && clean.chars().all(|c| !c.is_control() || c == '\n' || c == '\r' || c == '\t') {
                                    backend_announcement = Some(clean.to_string());
                                    handled = true;
                                }
                            }
                        }
                    }
                    if !handled {
                        backend_announcement = Some(t.to_string());
                    }
                    break;
                }
            }
        }
    }

    // Check JSON content for announcement if not found in headers
    if backend_announcement.is_none() {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&content) {
            if let Some(ann) = v.get("announcement").or_else(|| v.get("notice")).or_else(|| v.get("message")) {
                if let Some(s) = ann.as_str() {
                    let clean = s.trim();
                    if !clean.is_empty() {
                        backend_announcement = Some(clean.to_string());
                    }
                }
            }
        }
    }

    let mut servers = vec![];

    for link_owned in parsed_links {
        let link = link_owned.trim();
        if link.is_empty() {
            continue;
        }

        let remark = if let Some(idx) = link.rfind('#') {
            urlencoding::decode(&link[idx + 1..])
                .unwrap_or(std::borrow::Cow::Borrowed(""))
                .to_string()
        } else if link.starts_with("vmess://") {
            if let Some(b64) = link.strip_prefix("vmess://") {
                let decoded_json = crate::core::config::decode_base64_content(b64);
                if let Ok(v) = serde_json::from_str::<serde_json::Value>(&decoded_json) {
                    v.get("ps")
                        .and_then(|v| v.as_str())
                        .unwrap_or("Unknown")
                        .to_string()
                } else {
                    "Unknown".to_string()
                }
            } else {
                "Unknown".to_string()
            }
        } else {
            "Unknown".to_string()
        };

        // Check for dummy announcement server node (common in V2Ray subscriptions)
        let is_dummy_announcement = (link.contains("127.0.0.1") || link.contains("0.0.0.0") || link.contains("localhost") || link.contains("1.0.0.1")) && (remark.to_lowercase().contains("announcement") || remark.to_lowercase().contains("notice"));

        let is_explicit_announcement = remark.starts_with("Announcement:");

        if (is_dummy_announcement || is_explicit_announcement) && backend_announcement.is_none() {
            backend_announcement = Some(remark.clone());
            if is_dummy_announcement {
                continue; // Skip adding dummy node to active server list
            }
        }

        servers.push(serde_json::json!({
            "link": link,
            "remark": remark,
            "latency": serde_json::Value::Null
        }));
    }

    if servers.is_empty() {
        return Err("Subscription returned no valid servers (check link or panel response)".to_string());
    }

    let default_domain = url.split('/').nth(2).unwrap_or("Subscription").to_string();

    {
        let mut s = settings.lock().unwrap();
        // Preserve existing settings if this group already exists, or apply smart backend title & announcement
        let (name, prev_auto_update, prev_update_interval, prev_up, prev_down, prev_tot, prev_exp, prev_ann) =
            if let Some(existing) = s.settings.servers.get(&url) {
                // If current name is just the default domain or empty, upgrade it to backend title if found
                let active_name = if (existing.name == default_domain || existing.name == "Subscription" || existing.name.is_empty())
                    && backend_title.is_some()
                {
                    backend_title.unwrap()
                } else {
                    existing.name.clone()
                };
                (
                    active_name,
                    existing.auto_update,
                    existing.update_interval.or(header_interval),
                    existing.upload,
                    existing.download,
                    existing.total,
                    existing.expire,
                    existing.announcement.clone(),
                )
            } else {
                let initial_name = backend_title.unwrap_or(default_domain);
                (initial_name, true, header_interval.or(Some(24)), None, None, None, None, None)
            };
        s.settings.servers.insert(
            url.clone(),
            crate::core::settings::ServerGroup {
                name,
                servers,
                upload: upload.or(prev_up),
                download: download.or(prev_down),
                total: total.or(prev_tot),
                expire: expire.or(prev_exp),
                auto_update: prev_auto_update,
                update_interval: prev_update_interval,
                announcement: backend_announcement.or(prev_ann),
            },
        );
        let _ = s.save();
    }

    Ok(())
}

#[cfg(target_os = "windows")]
fn get_default_gateway() -> Option<String> {
    // Fast native Win32 IpHelper lookup (< 0.5 ms, no subprocess)
    if let Some(gw) = crate::core::config::get_physical_network_info().and_then(|n| n.gateway_ip) {
        if gw != "172.19.0.1" && gw != "127.0.0.1" {
            return Some(gw);
        }
    }
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x08000000;
    let output = std::process::Command::new("route")
        .creation_flags(CREATE_NO_WINDOW)
        .arg("print")
        .arg("0.0.0.0")
        .output()
        .ok()?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    for line in stdout.lines() {
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() >= 4 && parts[0] == "0.0.0.0" && parts[1] == "0.0.0.0" {
            let gw = parts[2];
            if gw != "On-link" && gw != "172.19.0.1" && gw != "127.0.0.1" {
                return Some(gw.to_string());
            }
        }
    }
    None
}

#[cfg(not(target_os = "windows"))]
fn get_default_gateway() -> Option<String> {
    None
}

#[tauri::command]
pub async fn connect(
    link: String,
    tun_mode: bool,
    reuse_tun: Option<bool>,
    core: tauri::State<'_, std::sync::Mutex<crate::core::manager::CoreManager>>,
    settings: tauri::State<'_, std::sync::Mutex<crate::core::settings::SettingsManager>>,
) -> Result<(), String> {
    let port = 2080;
    if tun_mode && !crate::core::manager::CoreManager::is_admin() {
        return Err("Administrator privileges required for TUN mode".into());
    }

    // Clone settings out of the mutex BEFORE generating config / doing DNS resolution
    // so UI commands never block behind network I/O.
    let settings_clone = { settings.lock().unwrap().settings.clone() };
    let strict_route = settings_clone.strict_route;
    let remote_dns = settings_clone.remote_dns.clone();
    let local_dns = settings_clone.local_dns.clone();

    let (mut config, mut exact_ip, mut is_xray) = {
        let link_for_gen = link.clone();
        let settings_for_gen = settings_clone.clone();
        tokio::task::spawn_blocking(move || {
            crate::core::config::generate_config(&link_for_gen, port, Some(&settings_for_gen), tun_mode)
        })
        .await
        .map_err(|e| e.to_string())??
    };

    let want_reuse_tun = tun_mode && reuse_tun.unwrap_or(false);
    // If we tried to keep TUN alive while switching servers, verify the new server's IP
    // actually resolved. If the old VPN tunnel was dead and WFP blocked UDP/53 so DNS failed,
    // automatically drop and recreate TUN so we can resolve via physical LAN DNS cleanly.
    let resolved_to_ip = exact_ip
        .as_deref()
        .map(|ip| ip.parse::<std::net::IpAddr>().is_ok())
        .unwrap_or(false);
    let needs_tun_dns_recovery = want_reuse_tun && !resolved_to_ip;
    let effective_reuse_tun = want_reuse_tun && !needs_tun_dns_recovery;

    let desired_tracker_cfg = if is_xray {
        Some(crate::core::config::generate_tracker_config(
            port,
            Some(&settings_clone),
            tun_mode,
        ))
    } else {
        None
    };
    let desired_tracker_str = desired_tracker_cfg.as_ref().map(|v| v.to_string());

    let mut old_tracker = None;
    let old_tun;
    let old_core;
    let mut start_new_tun = false;
    let old_ip_for_route;
    {
        let mut c = core.lock().unwrap();
        old_ip_for_route = c.current_server_ip.clone();
        c.current_server_ip = exact_ip.clone();
        old_core = c.take_core_process();
        // Keep `stat-tracker` warm across Xray connects/switches in BOTH TUN and Proxy modes
        // whenever its routing/DNS config is unchanged; restart immediately if rules/mode changed.
        if !is_xray
            || !c.is_tracker_running()
            || c.last_tracker_config.as_deref() != desired_tracker_str.as_deref()
        {
            old_tracker = c.take_tracker_process();
        }

        if tun_mode {
            // Keep the Wintun virtual adapter alive when ONLY switching servers (`effective_reuse_tun`)
            // and the TUN sidecar is already healthy. Any routing/DNS/core setting change (or dead-TUN
            // DNS recovery) tears down and recreates Wintun with fresh rules.
            if effective_reuse_tun && c.is_tun_alive() {
                old_tun = None;
                start_new_tun = false;
            } else {
                c.clear_system_proxy();
                old_tun = c.take_tun_process();
                start_new_tun = true;
            }
        } else {
            old_tun = c.take_tun_process();
        }
    }

    // Await process termination and host-route updates together on a blocking thread outside
    // `core.lock()` so ports are freed cleanly and `route.exe` never stalls the mutex.
    let hotspot_active_before_connect = crate::core::hotspot::is_managed_active();
    let route_new_ip = if tun_mode && !needs_tun_dns_recovery {
        exact_ip.clone()
    } else {
        None
    };
    let route_old_ip = if !needs_tun_dns_recovery {
        old_ip_for_route.clone()
    } else {
        None
    };
    let _ = tokio::task::spawn_blocking(move || {
        #[cfg(target_os = "windows")]
        let route_handle = std::thread::spawn(move || {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x08000000;
            if tun_mode {
                if let Some(gw) = get_default_gateway() {
                    if let Some(new_ip) = &route_new_ip {
                        if new_ip.parse::<std::net::Ipv4Addr>().is_ok() {
                            let _ = std::process::Command::new("route")
                                .creation_flags(CREATE_NO_WINDOW)
                                .args(["add", new_ip, "mask", "255.255.255.255", &gw])
                                .output();
                        }
                    }
                    if let Some(old) = &route_old_ip {
                        if old.parse::<std::net::Ipv4Addr>().is_ok()
                            && route_new_ip.as_deref() != Some(old.as_str())
                        {
                            let _ = std::process::Command::new("route")
                                .creation_flags(CREATE_NO_WINDOW)
                                .args(["delete", old])
                                .output();
                        }
                    }
                }
            } else if let Some(old) = &route_old_ip {
                if old.parse::<std::net::Ipv4Addr>().is_ok() {
                    let _ = std::process::Command::new("route")
                        .creation_flags(CREATE_NO_WINDOW)
                        .args(["delete", old])
                        .output();
                }
            }
        });

        let mut tun_killed = false;
        let mut core_killed = false;
        if old_tun.is_some() && hotspot_active_before_connect {
            if tun_mode {
                // Unbind ICS before recreating the Wintun adapter (e.g. routing rules changed);
                // we will re-attach ICS once the fresh Vxray TUN adapter comes back up.
                crate::core::hotspot::unbind_ics_before_tun_restart_sync();
            } else {
                crate::core::hotspot::stop_if_active_sync();
            }
        }
        if let Some(mut p) = old_core {
            let _ = p.kill();
            let _ = p.wait();
            core_killed = true;
        }
        if let Some(mut p) = old_tracker {
            let _ = p.kill();
            let _ = p.wait();
            core_killed = true;
        }
        if let Some(mut p) = old_tun {
            let _ = p.kill();
            let _ = p.wait();
            tun_killed = true;
        }

        #[cfg(target_os = "windows")]
        let _ = route_handle.join();

        if tun_killed {
            // Give Wintun driver a brief moment to deregister
            std::thread::sleep(std::time::Duration::from_millis(120));
        } else if core_killed {
            // TCP ports are freed immediately on process exit
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    })
    .await;

    // Dead-TUN DNS recovery: now that the old `vxray-tun.exe` (and its WFP port-53 filter) is gone,
    // re-resolve the new server via fast physical LAN UDP/53 and install its /32 host route.
    if needs_tun_dns_recovery {
        let link_for_gen = link.clone();
        let settings_for_gen = settings_clone.clone();
        if let Ok(Ok((fresh_cfg, fresh_ip, fresh_is_xray))) = tokio::task::spawn_blocking(move || {
            crate::core::config::generate_config(&link_for_gen, port, Some(&settings_for_gen), tun_mode)
        })
        .await
        {
            config = fresh_cfg;
            exact_ip = fresh_ip;
            is_xray = fresh_is_xray;
            core.lock().unwrap().current_server_ip = exact_ip.clone();
        }
        #[cfg(target_os = "windows")]
        if let Some(gw) = get_default_gateway() {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x08000000;
            if let Some(new_ip) = &exact_ip {
                if new_ip.parse::<std::net::Ipv4Addr>().is_ok() {
                    let _ = std::process::Command::new("route")
                        .creation_flags(CREATE_NO_WINDOW)
                        .args(["add", new_ip, "mask", "255.255.255.255", &gw])
                        .output();
                }
            }
            if let Some(old) = &old_ip_for_route {
                if old.parse::<std::net::Ipv4Addr>().is_ok()
                    && exact_ip.as_deref() != Some(old.as_str())
                {
                    let _ = std::process::Command::new("route")
                        .creation_flags(CREATE_NO_WINDOW)
                        .args(["delete", old])
                        .output();
                }
            }
        }
    }

    // Step 1: Start the main core (and Xray stat-tracker) FIRST, before attaching TUN.
    // Waiting for port 2080 (and 2081 for Xray) to bind BEFORE launching vxray-tun.exe
    // eliminates the cold-connect race where Wintun grabs the default route before the
    // local SOCKS core is listening (which previously required Proxy-first then TUN).
    {
        let mut c = core.lock().unwrap();
        c.start_core(config)?;

        if is_xray && !c.is_tracker_running() {
            let tracker_config = desired_tracker_cfg.unwrap_or_else(|| {
                crate::core::config::generate_tracker_config(
                    port,
                    Some(&settings_clone),
                    tun_mode,
                )
            });
            c.start_tracker_core(tracker_config)?;
        }
    }

    // Step 2: Wait for the main core (and tracker on port 2080 for Xray) to bind (up to 4s).
    let mut ports_ready = false;
    for _ in 0..260 {
        let ready = if is_xray {
            std::net::TcpStream::connect(("127.0.0.1", port + 1)).is_ok()
                && std::net::TcpStream::connect(("127.0.0.1", port)).is_ok()
        } else {
            std::net::TcpStream::connect(("127.0.0.1", port)).is_ok()
        };
        if ready {
            ports_ready = true;
            break;
        }
        // Abort early if user clicked Disconnect or the core crashed on startup.
        if !core.lock().unwrap().is_main_core_alive() {
            return Err("Connection aborted by user".to_string());
        }
        tokio::time::sleep(tokio::time::Duration::from_millis(15)).await;
    }

    if !ports_ready {
        println!("Core did not bind local proxy port within 4s; continuing startup sequence.");
    }

    // Step 3: Attach TUN sidecar (only once local port 2080 is listening!) or System Proxy.
    let mut spawned_fresh_tun = false;
    {
        let mut c = core.lock().unwrap();
        if !c.is_main_core_alive() {
            return Err("Connection aborted by user".to_string());
        }
        if tun_mode {
            if start_new_tun || !c.is_tun_alive() {
                c.clear_system_proxy();
                let tun_config = generate_tun_config(
                    port,
                    &link,
                    exact_ip.clone(),
                    is_xray,
                    strict_route,
                    remote_dns.clone(),
                    local_dns.clone(),
                    Some(&settings_clone),
                );
                c.start_tun_core(tun_config, is_xray)?;
                spawned_fresh_tun = true;
            }
        } else {
            c.set_system_proxy("127.0.0.1", port);
        }
    }

    // Step 4: Guard against transient Windows Wintun handle contention on fresh TUN start.
    // If vxray-tun.exe exits immediately (e.g. previous adapter still releasing), retry once.
    if spawned_fresh_tun {
        tokio::time::sleep(tokio::time::Duration::from_millis(120)).await;
        let tun_died_early = {
            let mut c = core.lock().unwrap();
            c.is_main_core_alive() && !c.is_tun_alive()
        };
        if tun_died_early {
            tokio::time::sleep(tokio::time::Duration::from_millis(300)).await;
            {
                let mut c = core.lock().unwrap();
                if !c.is_main_core_alive() {
                    return Err("Connection aborted by user".to_string());
                }
                let tun_config = generate_tun_config(
                    port,
                    &link,
                    exact_ip.clone(),
                    is_xray,
                    strict_route,
                    remote_dns,
                    local_dns,
                    Some(&settings_clone),
                );
                c.start_tun_core(tun_config, is_xray)?;
            }
            tokio::time::sleep(tokio::time::Duration::from_millis(200)).await;
            if !core.lock().unwrap().is_tun_alive() {
                return Err("log.tun_start_failed:TUN adapter failed to initialize".to_string());
            }
        }
    }

    // Flush pooled keep-alive sockets so live ping / IP probes immediately hit the new server
    reset_live_client();

    // If a managed VPN Wi-Fi Hotspot was running and TUN was recreated (e.g. routing change),
    // re-bind Windows ICS to the new Vxray Wintun adapter seamlessly in the background.
    if spawned_fresh_tun && tun_mode && crate::core::hotspot::is_managed_active() {
        tokio::task::spawn_blocking(|| {
            let _ = crate::core::hotspot::rebind_ics_after_tun_restart_sync();
        });
    }

    // Final alive check (catches disconnect clicked while waiting)
    {
        let mut c = core.lock().unwrap();
        if !c.is_alive() {
            return Err("Connection aborted by user".to_string());
        }
    }

    {
        let mut s = settings.lock().unwrap();
        s.update_ui_state(Some(link), Some(tun_mode));
    }

    Ok(())
}

#[tauri::command]
pub async fn disconnect(
    core: State<'_, Mutex<CoreManager>>,
    settings: State<'_, Mutex<SettingsManager>>,
) -> Result<(), String> {
    reset_live_client();
    if let Ok(s) = settings.lock() {
        s.flush_stats_if_dirty();
    }
    let (core_p, tracker_p, tun_p) = {
        let mut c = core.lock().unwrap();
        c.clear_proxy_if(true);
        c.clear_server_host_route();
        (
            c.take_core_process(),
            c.take_tracker_process(),
            c.take_tun_process(),
        )
    };

    let _ = tokio::task::spawn_blocking(move || {
        // Always cleanly tear down VPN Wi-Fi Hotspot & ICS BEFORE removing the Wintun adapter.
        crate::core::hotspot::stop_if_active_sync();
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
            // Wait for Wintun kernel adapter teardown so an immediate reconnect does not collide.
            std::thread::sleep(std::time::Duration::from_millis(150));
        }
    })
    .await;

    Ok(())
}

#[tauri::command]
pub async fn check_ip(use_proxy: bool) -> Result<serde_json::Value, String> {
    use futures_util::stream::{FuturesUnordered, StreamExt};

    let mut builder = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(4))
        .connect_timeout(std::time::Duration::from_secs(3))
        .no_proxy()
        .local_address("0.0.0.0".parse().ok());
    if use_proxy {
        let proxy = reqwest::Proxy::all("http://127.0.0.1:2080").map_err(|e| e.to_string())?;
        builder = builder.proxy(proxy);
    }

    let client = builder.build().map_err(|e| e.to_string())?;

    // Tier 1: Race the two fastest IP geolocation providers in parallel so a rate-limited or
    // slow endpoint never stalls connect/switch UI for 5-7 seconds.
    let c1 = client.clone();
    let f_ipapi = async move {
        let res = c1.get("http://ip-api.com/json").send().await.ok()?;
        let val = res.json::<serde_json::Value>().await.ok()?;
        if val.get("query").and_then(|v| v.as_str()).map(|s| !s.is_empty()).unwrap_or(false) {
            Some(val)
        } else {
            None
        }
    };

    let c2 = client.clone();
    let f_ipwho = async move {
        let res = c2.get("https://ipwho.is/").send().await.ok()?;
        let mut val = res.json::<serde_json::Value>().await.ok()?;
        let ip = val.get("ip").cloned()?;
        if ip.as_str().map(|s| s.is_empty()).unwrap_or(true) {
            return None;
        }
        val.as_object_mut()?.insert("query".to_string(), ip);
        if let Some(cc) = val.get("country_code").cloned() {
            val.as_object_mut()?.insert("countryCode".to_string(), cc);
        }
        Some(val)
    };

    let mut tier1: FuturesUnordered<std::pin::Pin<Box<dyn std::future::Future<Output = Option<serde_json::Value>> + Send>>> =
        FuturesUnordered::new();
    tier1.push(Box::pin(f_ipapi));
    tier1.push(Box::pin(f_ipwho));
    while let Some(res) = tier1.next().await {
        if let Some(val) = res {
            return Ok(val);
        }
    }

    // Tier 2: Race resilient fallback providers in parallel
    let c3 = client.clone();
    let f_cf = async move {
        let res = c3.get("https://1.1.1.1/cdn-cgi/trace").send().await.ok()?;
        let text = res.text().await.ok()?;
        let mut ip = String::new();
        let mut loc = String::new();
        for line in text.lines() {
            if let Some(rest) = line.strip_prefix("ip=") {
                ip = rest.trim().to_string();
            } else if let Some(rest) = line.strip_prefix("loc=") {
                loc = rest.trim().to_string();
            }
        }
        if ip.is_empty() {
            None
        } else {
            Some(serde_json::json!({
                "query": ip,
                "country": loc.clone(),
                "countryCode": loc
            }))
        }
    };

    let c4 = client.clone();
    let f_freeip = async move {
        let res = c4.get("https://freeipapi.com/api/json/").send().await.ok()?;
        let mut val = res.json::<serde_json::Value>().await.ok()?;
        let ip = val.get("ipAddress").cloned()?;
        val.as_object_mut()?.insert("query".to_string(), ip);
        if let Some(cc) = val.get("countryCode").cloned() {
            val.as_object_mut()?.insert("countryCode".to_string(), cc);
        }
        if let Some(cn) = val.get("countryName").cloned() {
            val.as_object_mut()?.insert("country".to_string(), cn);
        }
        Some(val)
    };

    let c5 = client.clone();
    let f_myip = async move {
        let res = c5.get("https://api.myip.com/").send().await.ok()?;
        let mut val = res.json::<serde_json::Value>().await.ok()?;
        let ip = val.get("ip").cloned()?;
        val.as_object_mut()?.insert("query".to_string(), ip);
        if let Some(cc) = val.get("cc").cloned() {
            val.as_object_mut()?.insert("countryCode".to_string(), cc);
        }
        Some(val)
    };

    let mut tier2: FuturesUnordered<std::pin::Pin<Box<dyn std::future::Future<Output = Option<serde_json::Value>> + Send>>> =
        FuturesUnordered::new();
    tier2.push(Box::pin(f_cf));
    tier2.push(Box::pin(f_freeip));
    tier2.push(Box::pin(f_myip));
    while let Some(res) = tier2.next().await {
        if let Some(val) = res {
            return Ok(val);
        }
    }

    // Final fallback just to check internet connectivity
    if client
        .get("https://cp.cloudflare.com/generate_204")
        .send()
        .await
        .is_ok()
    {
        return Ok(serde_json::json!({
            "query": "Unknown IP",
            "country": "Connected",
            "countryCode": "UN"
        }));
    }

    Err("All IP checks failed".into())
}


/// Reserves `count` distinct free loopback TCP ports from the OS simultaneously
/// so batch test inbounds never collide with running cores, previous runs, or
/// Windows Hyper-V excluded port ranges.
fn allocate_free_ports(count: usize) -> Vec<u16> {
    let mut listeners = Vec::with_capacity(count);
    let mut ports = Vec::with_capacity(count);
    for _ in 0..count {
        if let Ok(listener) = std::net::TcpListener::bind(("127.0.0.1", 0)) {
            if let Ok(addr) = listener.local_addr() {
                ports.push(addr.port());
                listeners.push(listener);
                continue;
            }
        }
        let mut p = PING_PORT.fetch_add(2, std::sync::atomic::Ordering::SeqCst);
        if p > 45000 {
            PING_PORT.store(30000, std::sync::atomic::Ordering::SeqCst);
            p = 30000;
        }
        ports.push(p);
    }
    drop(listeners);
    ports
}

/// Allocates a free port where `port + 1` is also free (needed by single-server Xray configs
/// which bind HTTP on `port` and SOCKS on `port + 1`).
fn allocate_free_port_pair() -> u16 {
    for _ in 0..16 {
        if let Ok(l1) = std::net::TcpListener::bind(("127.0.0.1", 0)) {
            if let Ok(addr) = l1.local_addr() {
                let p = addr.port();
                if p < u16::MAX {
                    if let Ok(l2) = std::net::TcpListener::bind(("127.0.0.1", p + 1)) {
                        drop(l2);
                        drop(l1);
                        return p;
                    }
                }
            }
        }
    }
    let mut p = PING_PORT.fetch_add(2, std::sync::atomic::Ordering::SeqCst);
    if p > 45000 {
        PING_PORT.store(30000, std::sync::atomic::Ordering::SeqCst);
        p = 30000;
    }
    p
}

struct BatchCoreGuard {
    child: Option<std::process::Child>,
    cfg_path: Option<std::path::PathBuf>,
}

impl BatchCoreGuard {
    fn empty() -> Self {
        Self {
            child: None,
            cfg_path: None,
        }
    }

    fn spawn(
        bin_dir: &std::path::Path,
        data_dir: &std::path::Path,
        exe_name: &str,
        cfg_filename: &str,
        config: &serde_json::Value,
    ) -> Self {
        if !data_dir.exists() {
            let _ = std::fs::create_dir_all(data_dir);
        }
        let cfg_path = data_dir.join(cfg_filename);
        if std::fs::write(&cfg_path, config.to_string()).is_err() {
            return Self::empty();
        }
        let exe_path = bin_dir.join(exe_name);
        let mut cmd = std::process::Command::new(&exe_path);
        cmd.current_dir(bin_dir)
            .args(["run", "-c", &cfg_path.to_string_lossy()])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000);
        }
        match cmd.spawn() {
            Ok(child) => Self {
                child: Some(child),
                cfg_path: Some(cfg_path),
            },
            Err(_) => {
                let _ = std::fs::remove_file(&cfg_path);
                Self::empty()
            }
        }
    }

    fn has_exited(&mut self) -> bool {
        match self.child.as_mut() {
            Some(c) => matches!(c.try_wait(), Ok(Some(_)) | Err(_)),
            None => true,
        }
    }
}

impl Drop for BatchCoreGuard {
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

async fn do_single_ping(
    link: String,
    bin_dir: std::path::PathBuf,
    data_dir: std::path::PathBuf,
    force_xray: bool,
    cancel: Option<(u64, tokio::sync::watch::Receiver<u64>)>,
) -> i64 {
    let is_cancelled = |c: &Option<(u64, tokio::sync::watch::Receiver<u64>)>| -> bool {
        if let Some((gen, rx)) = c {
            *rx.borrow() != *gen
        } else {
            false
        }
    };
    if is_cancelled(&cancel) {
        return -1;
    }

    let port = allocate_free_port_pair();
    let effective_force_xray = force_xray
        && crate::core::config::parse_link(&link)
            .map(|p| crate::core::config::link_supported_by_xray(&p))
            .unwrap_or(false);
    let mut config = crate::core::config::generate_single_test_config_with_core(
        &link,
        port,
        effective_force_xray,
    );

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

    let unique_id = SINGLE_CFG_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let mut guard = BatchCoreGuard::spawn(
        &bin_dir,
        &data_dir,
        exe_name,
        &format!("test_single_{}_{}.json", port, unique_id),
        &config,
    );
    if guard.child.is_none() {
        return -1;
    }

    let mut ready = false;
    for _ in 0..40 {
        if is_cancelled(&cancel) || guard.has_exited() {
            break;
        }
        if std::net::TcpStream::connect(("127.0.0.1", port)).is_ok() {
            ready = true;
            break;
        }
        tokio::time::sleep(tokio::time::Duration::from_millis(50)).await;
    }

    let mut latency = -1;
    if ready && !is_cancelled(&cancel) {
        latency = real_delay_ping_cancellable(port, false, cancel).await;
    }
    drop(guard);
    latency
}

#[tauri::command]
pub async fn test_all_latency(
    links: Vec<String>,
    run_id: Option<u64>,
    app: tauri::AppHandle,
    core: tauri::State<'_, std::sync::Mutex<crate::core::manager::CoreManager>>,
    settings: tauri::State<'_, std::sync::Mutex<SettingsManager>>,
) -> Result<serde_json::Value, String> {
    use tauri::Emitter;

    // Bump batch generation immediately so any prior overlapping batch test aborts right away.
    // MUST use `send_replace` (never `send`): `tokio::sync::watch::Sender::send` refuses to update
    // the stored generation when there are 0 active receivers, which would leave `cancel_rx`
    // observing the stale previous generation and aborting the brand-new batch immediately!
    let my_gen = BATCH_TEST_GEN.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
    let _ = BATCH_GEN_TX.send_replace(my_gen);
    let mut cancel_rx = BATCH_GEN_TX.subscribe();

    if links.is_empty() {
        return Ok(serde_json::Value::Object(serde_json::Map::new()));
    }

    let (bin_dir, data_dir) = {
        let mut c = core.lock().unwrap();
        // Clean up any legacy test_process if still present
        c.stop_test_core();
        (c.bin_dir.clone(), c.data_dir.clone())
    };

    let force_xray = {
        let s = settings.lock().unwrap();
        s.settings.core_choice == "xray"
    };

    // Deduplicate links while preserving order so we never spawn duplicate inbounds
    let mut seen = std::collections::HashSet::with_capacity(links.len());
    let mut sb_links = Vec::new();
    let mut xray_links = Vec::new();
    let mut unparseable_links = Vec::new();

    for link in links {
        if !seen.insert(link.clone()) {
            continue;
        }
        let Some(parsed) = crate::core::config::parse_link(&link) else {
            unparseable_links.push(link);
            continue;
        };
        let requires_xray = crate::core::config::link_transport_requires_xray(&parsed);
        let supported_by_xray = crate::core::config::link_supported_by_xray(&parsed);
        if requires_xray || (force_xray && supported_by_xray) {
            xray_links.push(link);
        } else {
            sb_links.push(link);
        }
    }

    // Reserve distinct OS-verified free ports for every valid link in one shot
    let total_valid = sb_links.len() + xray_links.len();
    let free_ports = allocate_free_ports(total_valid);
    let sb_entries: Vec<(String, u16)> = sb_links
        .into_iter()
        .zip(free_ports.iter().copied())
        .collect();
    let xr_entries: Vec<(String, u16)> = xray_links
        .into_iter()
        .zip(free_ports.iter().skip(sb_entries.len()).copied())
        .collect();

    let sb_exe = format!("sing-box{}", crate::core::manager::EXE_EXT);
    let xr_exe = format!("xray{}", crate::core::manager::EXE_EXT);

    // Build configs (including parallel LAN DNS pre-resolution for Xray) and spawn both batch
    // processes on a blocking thread so the Tokio async runtime / UI IPC thread never stalls.
    let sb_entries_for_spawn = sb_entries.clone();
    let xr_entries_for_spawn = xr_entries.clone();
    let bin_dir_spawn = bin_dir.clone();
    let data_dir_spawn = data_dir.clone();
    let (mut sb_guard, sb_ports_check, mut xray_guard, xr_ports_check) =
        tokio::task::spawn_blocking(move || {
            let mut sb_g = BatchCoreGuard::empty();
            let mut sb_check: Option<(u16, u16)> = None;
            if !sb_entries_for_spawn.is_empty() {
                let sb_config =
                    crate::core::config::generate_mass_test_config_with_ports(&sb_entries_for_spawn);
                if let Some(arr) = sb_config.get("inbounds").and_then(|v| v.as_array()) {
                    let first = arr
                        .first()
                        .and_then(|ib| ib.get("listen_port"))
                        .and_then(|p| p.as_u64())
                        .map(|p| p as u16);
                    let last = arr
                        .last()
                        .and_then(|ib| ib.get("listen_port"))
                        .and_then(|p| p.as_u64())
                        .map(|p| p as u16);
                    if let (Some(f), Some(l)) = (first, last) {
                        sb_check = Some((f, l));
                        sb_g = BatchCoreGuard::spawn(
                            &bin_dir_spawn,
                            &data_dir_spawn,
                            &sb_exe,
                            &format!("test_sb_mass_{}.json", my_gen),
                            &sb_config,
                        );
                    }
                }
            }

            let mut xr_g = BatchCoreGuard::empty();
            let mut xr_check: Option<(u16, u16)> = None;
            if !xr_entries_for_spawn.is_empty() {
                let xr_config = crate::core::config::generate_mass_xray_test_config_with_ports(
                    &xr_entries_for_spawn,
                );
                if let Some(arr) = xr_config.get("inbounds").and_then(|v| v.as_array()) {
                    let first = arr
                        .first()
                        .and_then(|ib| ib.get("port"))
                        .and_then(|p| p.as_u64())
                        .map(|p| p as u16);
                    let last = arr
                        .last()
                        .and_then(|ib| ib.get("port"))
                        .and_then(|p| p.as_u64())
                        .map(|p| p as u16);
                    if let (Some(f), Some(l)) = (first, last) {
                        xr_check = Some((f, l));
                        xr_g = BatchCoreGuard::spawn(
                            &bin_dir_spawn,
                            &data_dir_spawn,
                            &xr_exe,
                            &format!("test_xr_mass_{}.json", my_gen),
                            &xr_config,
                        );
                    }
                }
            }

            (sb_g, sb_check, xr_g, xr_check)
        })
        .await
        .unwrap_or_else(|_| (BatchCoreGuard::empty(), None, BatchCoreGuard::empty(), None));

    // Wait concurrently for both batch processes to open BOTH their first and last inbound ports
    // (avoiding a startup race where port 0 binds before ports 1..N are listening), aborting
    // immediately if a child crashes or the user cancels.
    let mut sb_ready = sb_entries.is_empty();
    let mut xr_ready = xr_entries.is_empty();
    for _ in 0..70 {
        if *cancel_rx.borrow() != my_gen {
            break;
        }
        if !sb_ready {
            if sb_guard.has_exited() {
                // Crashed on startup — don't waste remaining readiness budget
            } else if let Some((first_p, last_p)) = sb_ports_check {
                let f_ok = tokio::net::TcpStream::connect(("127.0.0.1", first_p)).await.is_ok();
                let l_ok = if first_p == last_p {
                    f_ok
                } else {
                    tokio::net::TcpStream::connect(("127.0.0.1", last_p)).await.is_ok()
                };
                sb_ready = f_ok && l_ok;
            }
        }
        if !xr_ready {
            if xray_guard.has_exited() {
                // Crashed on startup — don't waste remaining readiness budget
            } else if let Some((first_p, last_p)) = xr_ports_check {
                let f_ok = tokio::net::TcpStream::connect(("127.0.0.1", first_p)).await.is_ok();
                let l_ok = if first_p == last_p {
                    f_ok
                } else {
                    tokio::net::TcpStream::connect(("127.0.0.1", last_p)).await.is_ok()
                };
                xr_ready = f_ok && l_ok;
            }
        }
        let sb_done = sb_ready || sb_guard.has_exited();
        let xr_done = xr_ready || xray_guard.has_exited();
        if sb_done && xr_done {
            break;
        }
        tokio::select! {
            _ = tokio::time::sleep(tokio::time::Duration::from_millis(50)) => {}
            _ = cancel_rx.changed() => { break; }
        }
    }

    let mut results = serde_json::Map::new();
    for bad in unparseable_links {
        results.insert(bad.clone(), serde_json::json!(-1));
        if *cancel_rx.borrow() == my_gen {
            let _ = app.emit(
                "latency-result",
                serde_json::json!({ "runId": run_id, "link": bad, "latency": -1 }),
            );
        }
    }

    if *cancel_rx.borrow() != my_gen {
        let _ = tokio::task::spawn_blocking(move || {
            drop(sb_guard);
            drop(xray_guard);
        })
        .await;
        return Ok(serde_json::Value::Object(results));
    }

    // Bound simultaneous ping probes cleanly (6 concurrent) so shared proxy servers and
    // residential ISPs don't drop burst TLS handshakes while still finishing ~23 servers fast.
    let ping_sem = std::sync::Arc::new(tokio::sync::Semaphore::new(6));
    let mut sb_tasks = vec![];
    let mut xr_tasks = vec![];
    let sb_used_batch = sb_ready && !sb_entries.is_empty();
    let xr_used_batch = xr_ready && !xr_entries.is_empty();

    if sb_used_batch {
        for (link, port) in &sb_entries {
            let link = link.clone();
            let port = *port;
            let sem = ping_sem.clone();
            let app_h = app.clone();
            let rx = BATCH_GEN_TX.subscribe();
            sb_tasks.push(tokio::spawn(async move {
                let _permit = sem.acquire().await.ok();
                if *rx.borrow() != my_gen {
                    return (link, None);
                }
                let latency =
                    real_delay_ping_cancellable(port, false, Some((my_gen, rx.clone()))).await;
                if *rx.borrow() != my_gen {
                    return (link, None);
                }
                let _ = app_h.emit(
                    "latency-result",
                    serde_json::json!({ "runId": run_id, "link": link, "latency": latency }),
                );
                (link, Some(latency))
            }));
        }
    } else if !sb_entries.is_empty() {
        // Batch sing-box failed to bind (e.g. a malformed node); fall back to isolated per-link probes
        let old = std::mem::replace(&mut sb_guard, BatchCoreGuard::empty());
        let _ = tokio::task::spawn_blocking(move || drop(old)).await;
        for (link, _) in &sb_entries {
            let link = link.clone();
            let bd = bin_dir.clone();
            let dd = data_dir.clone();
            let sem = ping_sem.clone();
            let app_h = app.clone();
            let rx = BATCH_GEN_TX.subscribe();
            sb_tasks.push(tokio::spawn(async move {
                let _permit = sem.acquire().await.ok();
                if *rx.borrow() != my_gen {
                    return (link, None);
                }
                let latency =
                    do_single_ping(link.clone(), bd, dd, false, Some((my_gen, rx.clone()))).await;
                if *rx.borrow() != my_gen {
                    return (link, None);
                }
                let _ = app_h.emit(
                    "latency-result",
                    serde_json::json!({ "runId": run_id, "link": link, "latency": latency }),
                );
                (link, Some(latency))
            }));
        }
    }

    if xr_used_batch {
        for (link, port) in &xr_entries {
            let link = link.clone();
            let port = *port;
            let sem = ping_sem.clone();
            let app_h = app.clone();
            let rx = BATCH_GEN_TX.subscribe();
            xr_tasks.push(tokio::spawn(async move {
                let _permit = sem.acquire().await.ok();
                if *rx.borrow() != my_gen {
                    return (link, None);
                }
                let latency =
                    real_delay_ping_cancellable(port, false, Some((my_gen, rx.clone()))).await;
                if *rx.borrow() != my_gen {
                    return (link, None);
                }
                let _ = app_h.emit(
                    "latency-result",
                    serde_json::json!({ "runId": run_id, "link": link, "latency": latency }),
                );
                (link, Some(latency))
            }));
        }
    } else if !xr_entries.is_empty() {
        // Batch Xray config failed to bind; fall back cleanly to isolated per-link probes.
        let old = std::mem::replace(&mut xray_guard, BatchCoreGuard::empty());
        let _ = tokio::task::spawn_blocking(move || drop(old)).await;
        for (link, _) in &xr_entries {
            let link = link.clone();
            let bd = bin_dir.clone();
            let dd = data_dir.clone();
            let sem = ping_sem.clone();
            let app_h = app.clone();
            let rx = BATCH_GEN_TX.subscribe();
            xr_tasks.push(tokio::spawn(async move {
                let _permit = sem.acquire().await.ok();
                if *rx.borrow() != my_gen {
                    return (link, None);
                }
                let latency =
                    do_single_ping(link.clone(), bd, dd, force_xray, Some((my_gen, rx.clone())))
                        .await;
                if *rx.borrow() != my_gen {
                    return (link, None);
                }
                let _ = app_h.emit(
                    "latency-result",
                    serde_json::json!({ "runId": run_id, "link": link, "latency": latency }),
                );
                (link, Some(latency))
            }));
        }
    }

    let mut sb_successes = 0usize;
    let mut xr_successes = 0usize;
    let mut stats_updated = false;

    for task in sb_tasks {
        if let Ok((link, Some(latency))) = task.await {
            if latency > 0 {
                sb_successes += 1;
            }
            results.insert(link.clone(), serde_json::json!(latency));
            if latency > 0 {
                let mut s = settings.lock().unwrap();
                let stat = s
                    .settings
                    .stats
                    .entry(link)
                    .or_insert_with(crate::core::settings::ServerStats::default);
                stat.ping_history.push(latency as u64);
                if stat.ping_history.len() > 30 {
                    stat.ping_history.remove(0);
                }
                stats_updated = true;
            }
        }
    }
    for task in xr_tasks {
        if let Ok((link, Some(latency))) = task.await {
            if latency > 0 {
                xr_successes += 1;
            }
            results.insert(link.clone(), serde_json::json!(latency));
            if latency > 0 {
                let mut s = settings.lock().unwrap();
                let stat = s
                    .settings
                    .stats
                    .entry(link)
                    .or_insert_with(crate::core::settings::ServerStats::default);
                stat.ping_history.push(latency as u64);
                if stat.ping_history.len() > 30 {
                    stat.ping_history.remove(0);
                }
                stats_updated = true;
            }
        }
    }

    // Safety net: if a batch core started cleanly yet yielded 0 successes across >= 2 links
    // (e.g. crashed mid-run or hit a batch-only issue while single-server tests work), tear
    // down the batch core and retry those links via isolated `do_single_ping` probes.
    let sb_needs_retry =
        sb_used_batch && sb_entries.len() >= 2 && sb_successes == 0 && *cancel_rx.borrow() == my_gen;
    let xr_needs_retry =
        xr_used_batch && xr_entries.len() >= 2 && xr_successes == 0 && *cancel_rx.borrow() == my_gen;

    let _ = tokio::task::spawn_blocking(move || {
        drop(sb_guard);
        drop(xray_guard);
    })
    .await;

    if sb_needs_retry || xr_needs_retry {
        let retry_sem = std::sync::Arc::new(tokio::sync::Semaphore::new(4));
        let mut retry_tasks = vec![];
        if sb_needs_retry {
            for (link, _) in sb_entries {
                let bd = bin_dir.clone();
                let dd = data_dir.clone();
                let sem = retry_sem.clone();
                let app_h = app.clone();
                let rx = BATCH_GEN_TX.subscribe();
                retry_tasks.push(tokio::spawn(async move {
                    let _permit = sem.acquire().await.ok();
                    if *rx.borrow() != my_gen {
                        return (link, None);
                    }
                    let latency =
                        do_single_ping(link.clone(), bd, dd, false, Some((my_gen, rx.clone())))
                            .await;
                    if *rx.borrow() != my_gen {
                        return (link, None);
                    }
                    if latency > 0 {
                        let _ = app_h.emit(
                            "latency-result",
                            serde_json::json!({ "runId": run_id, "link": link, "latency": latency }),
                        );
                    }
                    (link, Some(latency))
                }));
            }
        }
        if xr_needs_retry {
            for (link, _) in xr_entries {
                let bd = bin_dir.clone();
                let dd = data_dir.clone();
                let sem = retry_sem.clone();
                let app_h = app.clone();
                let rx = BATCH_GEN_TX.subscribe();
                retry_tasks.push(tokio::spawn(async move {
                    let _permit = sem.acquire().await.ok();
                    if *rx.borrow() != my_gen {
                        return (link, None);
                    }
                    let latency = do_single_ping(
                        link.clone(),
                        bd,
                        dd,
                        force_xray,
                        Some((my_gen, rx.clone())),
                    )
                    .await;
                    if *rx.borrow() != my_gen {
                        return (link, None);
                    }
                    if latency > 0 {
                        let _ = app_h.emit(
                            "latency-result",
                            serde_json::json!({ "runId": run_id, "link": link, "latency": latency }),
                        );
                    }
                    (link, Some(latency))
                }));
            }
        }
        for task in retry_tasks {
            if let Ok((link, Some(latency))) = task.await {
                if latency > 0 {
                    results.insert(link.clone(), serde_json::json!(latency));
                    let mut s = settings.lock().unwrap();
                    let stat = s
                        .settings
                        .stats
                        .entry(link)
                        .or_insert_with(crate::core::settings::ServerStats::default);
                    stat.ping_history.push(latency as u64);
                    if stat.ping_history.len() > 30 {
                        stat.ping_history.remove(0);
                    }
                    stats_updated = true;
                }
            }
        }
    }

    if stats_updated {
        let _ = settings.lock().unwrap().save_stats();
    }

    Ok(serde_json::Value::Object(results))
}

static PING_PORT: std::sync::atomic::AtomicU16 = std::sync::atomic::AtomicU16::new(30000);
static SINGLE_CFG_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
static BATCH_TEST_GEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static BATCH_GEN_TX: Lazy<tokio::sync::watch::Sender<u64>> = Lazy::new(|| {
    let (tx, _rx) = tokio::sync::watch::channel(0u64);
    tx
});

#[tauri::command]
pub fn cancel_latency_tests() {
    let next = BATCH_TEST_GEN.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
    let _ = BATCH_GEN_TX.send_replace(next);
}

#[tauri::command]
pub fn start_latency_tests() {
    // No-op: each `test_all_latency` run advances `BATCH_TEST_GEN` atomically so single-server
    // pings and batch tests never clobber each other's cancellation state.
}

#[tauri::command]
pub async fn test_single_latency(
    link: String,
    core: tauri::State<'_, std::sync::Mutex<crate::core::manager::CoreManager>>,
    settings: tauri::State<'_, std::sync::Mutex<SettingsManager>>,
) -> Result<u64, String> {
    let (bin_dir, data_dir) = {
        let c = core.lock().unwrap();
        (c.bin_dir.clone(), c.data_dir.clone())
    };
    let force_xray = {
        let s = settings.lock().unwrap();
        s.settings.core_choice == "xray"
    };

    let latency = do_single_ping(link.clone(), bin_dir, data_dir, force_xray, None).await;

    if latency > 0 {
        let lat = latency as u64;
        let mut s = settings.lock().unwrap();
        let stat = s
            .settings
            .stats
            .entry(link)
            .or_insert_with(crate::core::settings::ServerStats::default);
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
    settings: tauri::State<'_, std::sync::Mutex<SettingsManager>>,
) -> Result<u64, String> {
    let latency = real_delay_ping(2080, true).await;

    if latency > 0 {
        let lat = latency as u64;
        let mut s = settings.lock().unwrap();
        let stat = s
            .settings
            .stats
            .entry(link)
            .or_insert_with(crate::core::settings::ServerStats::default);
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

/// Real delay ping exactly mirroring V2RayN algorithm
use once_cell::sync::Lazy;

static LIVE_CLIENT: Lazy<Mutex<Option<Client>>> = Lazy::new(|| Mutex::new(None));

pub fn get_or_create_live_client(port: u16) -> reqwest::Client {
    let mut state = LIVE_CLIENT.lock().unwrap();
    if let Some(c) = state.as_ref() {
        return c.clone();
    }
    let proxy = reqwest::Proxy::all(format!("http://127.0.0.1:{}", port)).unwrap();
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(4))
        .connect_timeout(std::time::Duration::from_secs(3))
        .pool_idle_timeout(std::time::Duration::from_secs(20))
        .pool_max_idle_per_host(1)
        .tcp_keepalive(std::time::Duration::from_secs(15))
        .proxy(proxy)
        .build()
        .unwrap();
    *state = Some(client.clone());
    client
}

pub fn reset_live_client() {
    let mut guard = LIVE_CLIENT.lock().unwrap();
    *guard = None;
}

async fn real_delay_ping(port: u16, reuse: bool) -> i64 {
    real_delay_ping_cancellable(port, reuse, None).await
}

async fn real_delay_ping_cancellable(
    port: u16,
    reuse: bool,
    mut cancel: Option<(u64, tokio::sync::watch::Receiver<u64>)>,
) -> i64 {
    if let Some((gen, ref rx)) = cancel {
        if *rx.borrow() != gen {
            return -1;
        }
    }

    let client = if reuse {
        get_or_create_live_client(port)
    } else {
        let proxy = match reqwest::Proxy::all(format!("http://127.0.0.1:{}", port)) {
            Ok(p) => p,
            Err(_) => return -1,
        };
        match reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(4))
            .connect_timeout(std::time::Duration::from_secs(3))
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
        let req_fut = client.get(&url).send();
        let req_res = if let Some((gen, ref mut rx)) = cancel {
            tokio::select! {
                res = req_fut => res,
                _ = async {
                    while *rx.borrow() == gen {
                        if rx.changed().await.is_err() {
                            break;
                        }
                    }
                } => {
                    return -1;
                }
            }
        } else {
            req_fut.await
        };

        let elapsed = start.elapsed().as_millis() as i64;
        if let Ok(res) = req_res {
            let code = res.status().as_u16();
            if res.status().is_success() || code == 204 || code == 200 {
                one_time.push(elapsed.max(1));
                // Fast successful response on first try: no need for a redundant second round-trip
                if !reuse && i == 0 && elapsed < 900 {
                    break;
                }
            } else if !reuse && i == 0 && (code == 502 || code == 503 || code == 504) && elapsed >= 1500 {
                // Slow proxy gateway failure — don't stall another 4s
                break;
            }
        } else if !reuse && i == 0 && elapsed >= 2200 {
            // Hard timeout / unreachable host on first attempt — don't waste another 4s retrying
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
            if let Some((gen, ref mut rx)) = cancel {
                tokio::select! {
                    _ = tokio::time::sleep(tokio::time::Duration::from_millis(100)) => {}
                    _ = async {
                        while *rx.borrow() == gen {
                            if rx.changed().await.is_err() {
                                break;
                            }
                        }
                    } => { return -1; }
                }
            } else {
                tokio::time::sleep(tokio::time::Duration::from_millis(100)).await;
            }
        } else {
            break;
        }
    }

    if one_time.is_empty() {
        if reuse {
            // Self-heal stale/half-open keep-alive sockets AND single-CDN (Cloudflare) hiccups:
            // immediately flush LIVE_CLIENT and race Cloudflare + Google gstatic on a brand-new
            // socket before ever reporting a failure to the UI.
            reset_live_client();
            let fresh = get_or_create_live_client(port);
            let ts2 = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_millis();
            let cf_url = format!("https://cp.cloudflare.com/generate_204?nocache={}", ts2);
            let gs_url = format!("http://www.gstatic.com/generate_204?nocache={}", ts2);

            let c_cf = fresh.clone();
            let f_cf = async move {
                let t0 = tokio::time::Instant::now();
                let res = c_cf.get(&cf_url).send().await.ok()?;
                let code = res.status().as_u16();
                if res.status().is_success() || code == 204 || code == 200 {
                    Some((t0.elapsed().as_millis() as i64).max(1))
                } else {
                    None
                }
            };

            let c_gs = fresh;
            let f_gs = async move {
                let t0 = tokio::time::Instant::now();
                let res = c_gs.get(&gs_url).send().await.ok()?;
                let code = res.status().as_u16();
                if res.status().is_success() || code == 204 || code == 200 {
                    Some((t0.elapsed().as_millis() as i64).max(1))
                } else {
                    None
                }
            };

            use futures_util::stream::{FuturesUnordered, StreamExt};
            let mut probes: FuturesUnordered<std::pin::Pin<Box<dyn std::future::Future<Output = Option<i64>> + Send>>> =
                FuturesUnordered::new();
            probes.push(Box::pin(f_cf));
            probes.push(Box::pin(f_gs));
            while let Some(res) = probes.next().await {
                if let Some(ms) = res {
                    return ms;
                }
            }
            reset_live_client();
        }
        -1
    } else {
        *one_time.iter().min().unwrap()
    }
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
pub fn set_auto_update_subs(
    enabled: bool,
    settings: tauri::State<std::sync::Mutex<SettingsManager>>,
) -> Result<(), String> {
    let mut s = settings.lock().unwrap();
    s.settings.ui.auto_update_subs = enabled;
    let _ = s.save();
    Ok(())
}

#[tauri::command]
pub fn set_live_ping_enabled(
    enabled: bool,
    settings: tauri::State<std::sync::Mutex<SettingsManager>>,
) -> Result<(), String> {
    let mut s = settings.lock().unwrap();
    s.settings.ui.live_ping_enabled = enabled;
    let _ = s.save();
    Ok(())
}

#[tauri::command]
pub fn set_auto_reconnect(
    enabled: bool,
    settings: tauri::State<std::sync::Mutex<SettingsManager>>,
) -> Result<(), String> {
    let mut s = settings.lock().unwrap();
    s.settings.ui.auto_reconnect = enabled;
    let _ = s.save();
    Ok(())
}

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
fn task_matches_expected(existing_xml: &str, exe_path: &str) -> bool {
    let lower = existing_xml.to_ascii_lowercase();
    let expected_cmd = format!("<command>{}</command>", xml_escape(exe_path).to_ascii_lowercase());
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

#[tauri::command]
pub fn set_auto_start(
    enabled: bool,
    settings: tauri::State<std::sync::Mutex<SettingsManager>>,
) -> Result<(), String> {
    #[cfg(windows)]
    sync_windows_autostart(enabled)?;

    let mut s = settings.lock().unwrap();
    s.settings.ui.auto_start = enabled;
    s.save()?;

    Ok(())
}

#[tauri::command]
pub fn set_start_minimized(
    enabled: bool,
    settings: tauri::State<std::sync::Mutex<SettingsManager>>,
) -> Result<(), String> {
    let mut s = settings.lock().unwrap();
    s.settings.ui.start_minimized = enabled;
    s.save()
}

#[tauri::command]
pub fn save_last_connection(
    link: String,
    tun_mode: bool,
    settings: tauri::State<std::sync::Mutex<SettingsManager>>,
) -> Result<(), String> {
    let mut s = settings.lock().unwrap();
    s.settings.ui.last_connection_link = Some(link);
    s.settings.ui.last_connection_tun = tun_mode;
    let _ = s.save();
    Ok(())
}

#[tauri::command]
pub fn get_auto_reconnect_info(
    settings: tauri::State<std::sync::Mutex<SettingsManager>>,
) -> Result<serde_json::Value, String> {
    let s = settings.lock().unwrap();
    let enabled = s.settings.ui.auto_reconnect;
    let link = s.settings.ui.last_connection_link.clone();
    let tun_mode = s.settings.ui.last_connection_tun;

    Ok(json!({
        "auto_reconnect": enabled,
        "link": link,
        "tun_mode": tun_mode
    }))
}

#[tauri::command]
pub fn update_core_settings(
    fragment: bool,
    strict_route: bool,
    core_choice: String,
    settings: tauri::State<std::sync::Mutex<SettingsManager>>,
) -> Result<(), String> {
    let mut s = settings.lock().unwrap();
    s.settings.tls_fragment = fragment;
    s.settings.strict_route = strict_route;
    s.settings.core_choice = core_choice;
    s.save().map_err(|e| e.to_string())
}

#[tauri::command]
pub fn get_core_settings(
    settings: tauri::State<std::sync::Mutex<SettingsManager>>,
) -> Result<serde_json::Value, String> {
    let s = settings.lock().unwrap();
    Ok(json!({
        "tls_fragment": s.settings.tls_fragment,
        "strict_route": s.settings.strict_route,
        "core_choice": s.settings.core_choice
    }))
}

#[tauri::command]
#[allow(non_snake_case)]
pub async fn switch_tun_mode(
    tunMode: bool,
    link: String,
    core: tauri::State<'_, std::sync::Mutex<crate::core::manager::CoreManager>>,
    settings: tauri::State<'_, std::sync::Mutex<SettingsManager>>,
) -> Result<(), String> {
    let (new_config, exact_ip, is_xray, strict_route, remote_dns, local_dns, settings_clone) = {
        let s = settings.lock().unwrap();
        let (cfg, ip, xray) = crate::core::config::generate_config(&link, 2080, Some(&s.settings), tunMode)
            .map_err(|e| e.to_string())?;
        (cfg, ip, xray, s.settings.strict_route, s.settings.remote_dns.clone(), s.settings.local_dns.clone(), s.settings.clone())
    };

    let needs_core_restart = settings_clone.proxy_only_mode;

    let (old_tracker, old_tun, old_core) = {
        let mut c = core.lock().unwrap();
        if !c.is_alive() {
            return Ok(());
        }

        let old_ip = c.current_server_ip.clone();
        c.current_server_ip = exact_ip.clone();
        if tunMode {
            c.clear_system_proxy();
            #[cfg(target_os = "windows")]
            if let Some(gw) = get_default_gateway() {
                use std::os::windows::process::CommandExt;
                const CREATE_NO_WINDOW: u32 = 0x08000000;
                if let Some(new_ip) = &exact_ip {
                    if new_ip.parse::<std::net::Ipv4Addr>().is_ok() {
                        let _ = std::process::Command::new("route")
                            .creation_flags(CREATE_NO_WINDOW)
                            .args(["add", new_ip, "mask", "255.255.255.255", &gw])
                            .output();
                    }
                }
                if let Some(old) = &old_ip {
                    if old.parse::<std::net::Ipv4Addr>().is_ok()
                        && exact_ip.as_deref() != Some(old.as_str())
                    {
                        let _ = std::process::Command::new("route")
                            .creation_flags(CREATE_NO_WINDOW)
                            .args(["delete", old])
                            .output();
                    }
                }
            }
        } else {
            #[cfg(target_os = "windows")]
            {
                use std::os::windows::process::CommandExt;
                const CREATE_NO_WINDOW: u32 = 0x08000000;
                if let Some(old) = &old_ip {
                    if old.parse::<std::net::Ipv4Addr>().is_ok() {
                        let _ = std::process::Command::new("route")
                            .creation_flags(CREATE_NO_WINDOW)
                            .args(["delete", old])
                            .output();
                    }
                }
            }
        }

        let old_core = if needs_core_restart {
            c.take_core_process()
        } else {
            None
        };
        let old_tracker = if is_xray {
            c.take_tracker_process()
        } else {
            None
        };

        (old_tracker, c.take_tun_process(), old_core)
    };

    // Await core/tracker and TUN termination on a blocking thread so the Wintun
    // adapter releases before we start a fresh TUN instance.
    let _ = tokio::task::spawn_blocking(move || {
        if !tunMode {
            // Turning TUN off while VPN Hotspot is active: cleanly stop ICS + Hotspot first.
            crate::core::hotspot::stop_if_active_sync();
        }
        if let Some(mut p) = old_core {
            let _ = p.kill();
            let _ = p.wait();
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        if let Some(mut p) = old_tracker {
            let _ = p.kill();
            let _ = p.wait();
        }
        if let Some(mut p) = old_tun {
            let _ = p.kill();
            let _ = p.wait();
            std::thread::sleep(std::time::Duration::from_millis(150));
        }
    })
    .await;

    {
        let mut c = core.lock().unwrap();
        if needs_core_restart {
            c.start_core(new_config)?;
        }
        if is_xray && !c.is_tracker_running() {
            let tracker_config = crate::core::config::generate_tracker_config(
                2080,
                Some(&settings_clone),
                tunMode,
            );
            let _ = c.start_tracker_core(tracker_config);
        }
    }

    // If core or Xray tracker restarted, wait for port 2080 (+ 2081) to bind before starting TUN.
    if needs_core_restart || is_xray {
        for _ in 0..60 {
            let ready = if is_xray {
                std::net::TcpStream::connect(("127.0.0.1", 2081)).is_ok()
                    && std::net::TcpStream::connect(("127.0.0.1", 2080)).is_ok()
            } else {
                std::net::TcpStream::connect(("127.0.0.1", 2080)).is_ok()
            };
            if ready {
                break;
            }
            tokio::time::sleep(tokio::time::Duration::from_millis(40)).await;
        }
    }

    {
        let mut c = core.lock().unwrap();
        if tunMode {
            c.clear_system_proxy();
            let tun_config = crate::core::config::generate_tun_config(
                2080,
                &link,
                exact_ip.clone(),
                is_xray,
                strict_route,
                remote_dns.clone(),
                local_dns.clone(),
                Some(&settings_clone),
            );
            c.start_tun_core(tun_config, is_xray)
                .map_err(|e| e.to_string())?;
        } else {
            c.set_system_proxy("127.0.0.1", 2080);
        }
    }

    if tunMode {
        tokio::time::sleep(tokio::time::Duration::from_millis(220)).await;
        let tun_died_early = {
            let mut c = core.lock().unwrap();
            c.is_main_core_alive() && !c.is_tun_alive()
        };
        if tun_died_early {
            tokio::time::sleep(tokio::time::Duration::from_millis(350)).await;
            let mut c = core.lock().unwrap();
            if c.is_main_core_alive() {
                let tun_config = crate::core::config::generate_tun_config(
                    2080,
                    &link,
                    exact_ip,
                    is_xray,
                    strict_route,
                    remote_dns,
                    local_dns,
                    Some(&settings_clone),
                );
                c.start_tun_core(tun_config, is_xray)
                    .map_err(|e| e.to_string())?;
            }
        }
    }
    reset_live_client();
    Ok(())
}

#[tauri::command]
pub async fn restart_as_admin(
    app: tauri::AppHandle,
    core: tauri::State<'_, std::sync::Mutex<crate::core::manager::CoreManager>>,
    settings: tauri::State<'_, std::sync::Mutex<SettingsManager>>,
) -> Result<(), String> {
    use tauri::Manager;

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
    let (core_p, tracker_p, tun_p) = {
        let mut c = core.lock().unwrap();
        c.clear_proxy_if(true);
        c.clear_server_host_route();
        (
            c.take_core_process(),
            c.take_tracker_process(),
            c.take_tun_process(),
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
#[tauri::command]
pub fn toggle_tun(enabled: bool, settings: tauri::State<std::sync::Mutex<SettingsManager>>) {
    let auto_start_enabled = {
        let mut s = settings.lock().unwrap();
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
pub fn is_admin(core: tauri::State<std::sync::Mutex<CoreManager>>) -> bool {
    let _c = core.lock().unwrap();
    crate::core::manager::CoreManager::is_admin()
}

#[tauri::command]
pub fn clear_data(settings: tauri::State<std::sync::Mutex<SettingsManager>>) -> Result<(), String> {
    let mut s = settings.lock().unwrap();
    s.settings.stats.clear();
    let _ = s.save_stats();
    Ok(())
}

#[tauri::command]
pub fn is_tracker_running(
    core: tauri::State<std::sync::Mutex<crate::core::manager::CoreManager>>,
) -> bool {
    let mut c = core.lock().unwrap();
    c.is_tracker_running()
}

#[tauri::command]
pub fn is_core_alive(
    core: tauri::State<std::sync::Mutex<crate::core::manager::CoreManager>>,
) -> bool {
    let mut c = core.lock().unwrap();
    c.is_alive()
}

#[tauri::command]
pub fn get_tun_enabled(settings: tauri::State<std::sync::Mutex<SettingsManager>>) -> bool {
    settings.lock().unwrap().settings.ui.tun_enabled
}

#[tauri::command]
pub fn get_startup_settings(
    settings: tauri::State<std::sync::Mutex<SettingsManager>>,
) -> Result<serde_json::Value, String> {
    Ok(serde_json::to_value(&settings.lock().unwrap().settings.ui).unwrap())
}

#[tauri::command]
pub fn toggle_pin_subscription(
    url: String,
    settings: tauri::State<std::sync::Mutex<crate::core::settings::SettingsManager>>,
) -> Result<Vec<String>, String> {
    let mut s = settings.lock().unwrap();
    let pinned = s.toggle_pin_subscription(&url);
    let _ = s.save();
    Ok(pinned)
}

#[tauri::command]
pub fn save_subscription_order(
    urls: Vec<String>,
    settings: tauri::State<std::sync::Mutex<crate::core::settings::SettingsManager>>,
) -> Result<(), String> {
    let mut s = settings.lock().unwrap();
    s.save_subscription_order(urls);
    let _ = s.save();
    Ok(())
}

#[tauri::command]
pub fn save_server_order(
    group_key: String,
    ordered_links: Vec<String>,
    settings: tauri::State<std::sync::Mutex<crate::core::settings::SettingsManager>>,
) -> Result<(), String> {
    let mut s = settings.lock().unwrap();
    if let Some(group) = s.settings.servers.get_mut(&group_key) {
        let mut new_servers = Vec::new();
        for link in &ordered_links {
            if let Some(pos) = group.servers.iter().position(|srv| {
                srv.get("link").and_then(|l| l.as_str()) == Some(link.as_str())
            }) {
                new_servers.push(group.servers.remove(pos));
            }
        }
        new_servers.append(&mut group.servers);
        group.servers = new_servers;
        let _ = s.save();
    }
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
pub fn clear_manual_servers(
    settings: tauri::State<std::sync::Mutex<crate::core::settings::SettingsManager>>,
) -> Result<(), String> {
    let mut s = settings.lock().unwrap();
    if let Some(manual) = s.settings.servers.get_mut("manual") {
        manual.servers.clear();
        let _ = s.save();
    }
    Ok(())
}












// ===== Extra Utilities for UI & Settings =====

#[tauri::command]
pub fn get_dns_settings(
    settings: tauri::State<std::sync::Mutex<crate::core::settings::SettingsManager>>,
) -> Result<serde_json::Value, String> {
    let s = settings.lock().unwrap();
    Ok(serde_json::json!({
        "remote_dns": s.settings.remote_dns,
        "local_dns": s.settings.local_dns
    }))
}

#[tauri::command]
pub async fn browse_executable() -> Result<Option<String>, String> {
    tokio::task::spawn_blocking(crate::core::apps::pick_executable)
        .await
        .map_err(|e| format!("the file dialog stopped responding: {e}"))?
}

#[tauri::command]
pub async fn detect_installed_apps(
    force: Option<bool>,
) -> Result<Vec<crate::core::apps::DetectedApp>, String> {
    let force_scan = force.unwrap_or(false);
    tokio::task::spawn_blocking(move || {
        if force_scan {
            crate::core::apps::detect_installed_apps()
        } else {
            crate::core::apps::detect_installed_apps_if_stale(
                std::time::Duration::from_secs(crate::core::apps::APP_CACHE_MAX_AGE_SECS),
            )
        }
    })
    .await
    .map_err(|e| format!("application scan failed: {e}"))
}

#[tauri::command]
pub fn cached_installed_apps() -> Vec<crate::core::apps::DetectedApp> {
    crate::core::apps::cached_apps()
}

#[tauri::command]
pub fn process_rule_status(
    _link: String,
    _settings: tauri::State<'_, std::sync::Mutex<crate::core::settings::SettingsManager>>,
) -> Result<String, String> {
    Ok(String::new())
}

#[tauri::command]
pub fn xray_configs_to_links(text: String) -> Vec<String> {
    let trimmed = text.trim();
    if !trimmed.starts_with('[') {
        return Vec::new();
    }
    match serde_json::from_str::<Vec<serde_json::Value>>(trimmed) {
        Ok(arr) => arr
            .iter()
            .filter_map(|c| crate::core::config::xray_config_to_link(c))
            .collect(),
        Err(_) => Vec::new(),
    }
}

#[tauri::command]
pub fn get_language(
    settings: tauri::State<'_, std::sync::Mutex<crate::core::settings::SettingsManager>>,
) -> String {
    let s = settings.lock().unwrap();
    s.settings.ui.language.clone()
}

#[tauri::command]
pub fn set_language(
    lang: String,
    settings: tauri::State<'_, std::sync::Mutex<crate::core::settings::SettingsManager>>,
) -> Result<(), String> {
    let normalized = match lang.trim() {
        "en" | "fa" | "ru" | "zh" | "tr" => lang.trim().to_string(),
        _ => "en".to_string(),
    };
    let mut s = settings.lock().unwrap();
    s.settings.ui.language = normalized;
    let _ = s.save();
    Ok(())
}

#[tauri::command]
pub fn set_theme(
    theme: String,
    app: tauri::AppHandle,
    settings: tauri::State<'_, std::sync::Mutex<crate::core::settings::SettingsManager>>,
) -> Result<(), String> {
    let normalized = crate::core::theme_icons::normalize_theme_id(&theme).to_string();
    let match_icon = {
        let mut s = settings.lock().unwrap();
        s.settings.ui.theme = normalized.clone();
        let _ = s.save();
        s.settings.ui.match_icon_with_theme
    };
    if match_icon {
        crate::core::theme_icons::apply_theme_icon(&app, &normalized);
    }
    Ok(())
}

#[tauri::command]
pub fn set_match_icon_with_theme(
    enabled: bool,
    app: tauri::AppHandle,
    settings: tauri::State<'_, std::sync::Mutex<crate::core::settings::SettingsManager>>,
) -> Result<(), String> {
    let icon_theme = {
        let mut s = settings.lock().unwrap();
        s.settings.ui.match_icon_with_theme = enabled;
        let _ = s.save();
        if enabled {
            crate::core::theme_icons::normalize_theme_id(&s.settings.ui.theme).to_string()
        } else {
            "dark".to_string()
        }
    };
    crate::core::theme_icons::apply_theme_icon(&app, &icon_theme);
    Ok(())
}

#[tauri::command]
pub fn set_server_layout(
    layout: String,
    settings: tauri::State<'_, std::sync::Mutex<crate::core::settings::SettingsManager>>,
) -> Result<(), String> {
    let normalized = match layout.as_str() {
        "comfortable" | "compact" | "list" | "grid" => layout,
        _ => "comfortable".to_string(),
    };
    let mut s = settings.lock().unwrap();
    s.settings.ui.server_layout = normalized;
    let _ = s.save();
    Ok(())
}

#[tauri::command]
pub async fn revive_tun(
    core: tauri::State<'_, std::sync::Mutex<crate::core::manager::CoreManager>>,
) -> Result<bool, String> {
    let mut c = core.lock().unwrap();
    Ok(c.is_alive())
}

#[tauri::command]
pub async fn test_all_tcp_ping(
    links: Vec<String>,
) -> Result<std::collections::HashMap<String, Option<u64>>, String> {
    use std::collections::HashMap;
    use std::sync::Arc;
    use tokio::sync::Semaphore;

    let semaphore = Arc::new(Semaphore::new(20));
    let mut tasks = Vec::new();

    for link in links {
        let sem = semaphore.clone();
        tasks.push(tokio::spawn(async move {
            let _permit = sem.acquire().await.ok();
            let host_port = crate::core::config::extract_host_and_port(&link);
            let result = if let Some((host, port)) = host_port {
                let start = std::time::Instant::now();
                match tokio::time::timeout(
                    std::time::Duration::from_millis(1500),
                    tokio::net::TcpStream::connect((host.as_str(), port)),
                )
                .await
                {
                    Ok(Ok(_)) => Some(start.elapsed().as_millis() as u64),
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

// ============================================================================
// Live Connection Monitor (Option 7 — Per-App & Per-Domain Traffic Inspector)
// ============================================================================

#[derive(Clone, serde::Serialize, serde::Deserialize, Debug, PartialEq, Eq)]
pub struct LiveConnectionItem {
    pub id: String,
    pub process: String,
    pub process_path: String,
    pub host: String,
    pub dst_ip: String,
    pub dst_port: String,
    pub network: String,
    pub route: String, // "proxy" | "direct" | "block"
    pub rule: String,
    pub upload: u64,
    pub download: u64,
    pub start: String,
}

#[derive(Clone, serde::Serialize, serde::Deserialize, Debug)]
pub struct LiveConnectionsSnapshot {
    pub connected: bool,
    pub mode: String, // "tun" | "proxy" | "offline"
    pub upload_total: u64,
    pub download_total: u64,
    pub active_count: usize,
    pub proxy_count: usize,
    pub direct_count: usize,
    pub block_count: usize,
    pub connections: Vec<LiveConnectionItem>,
}

fn clash_api_client() -> &'static reqwest::Client {
    static CLIENT: std::sync::OnceLock<reqwest::Client> = std::sync::OnceLock::new();
    CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .no_proxy()
            .timeout(std::time::Duration::from_millis(1400))
            .build()
            .expect("clash api reqwest client")
    })
}

fn classify_clash_chains(chains: &[String]) -> Option<&'static str> {
    let mut saw_direct = false;
    for raw in chains {
        let c = raw.trim().to_ascii_lowercase();
        if c == "dns-out" || c == "dns" {
            return None;
        }
        if c.contains("block") || c.contains("reject") || c.contains("blackhole") {
            return Some("block");
        }
        if c == "direct" || c == "freedom" || c.contains("direct") {
            saw_direct = true;
        }
    }
    if saw_direct {
        Some("direct")
    } else {
        Some("proxy")
    }
}

fn basename_from_process_path(path: &str) -> String {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    trimmed
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or(trimmed)
        .to_string()
}

pub(crate) fn parse_clash_connections_payload(
    val: &serde_json::Value,
    mode: &str,
) -> LiveConnectionsSnapshot {
    let upload_total = val.get("uploadTotal").and_then(|v| v.as_u64()).unwrap_or(0);
    let download_total = val.get("downloadTotal").and_then(|v| v.as_u64()).unwrap_or(0);

    let mut items = Vec::new();
    let mut proxy_count = 0usize;
    let mut direct_count = 0usize;
    let mut block_count = 0usize;

    if let Some(arr) = val.get("connections").and_then(|v| v.as_array()) {
        for c in arr {
            let chains: Vec<String> = c
                .get("chains")
                .and_then(|v| v.as_array())
                .map(|a| {
                    a.iter()
                        .filter_map(|x| x.as_str().map(|s| s.to_string()))
                        .collect()
                })
                .unwrap_or_default();

            let Some(route) = classify_clash_chains(&chains) else {
                continue;
            };

            let meta = c.get("metadata");
            let dst_ip = meta
                .and_then(|m| m.get("destinationIP"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            let dst_port = meta
                .and_then(|m| m.get("destinationPort"))
                .and_then(|v| {
                    v.as_str()
                        .map(|s| s.to_string())
                        .or_else(|| v.as_u64().map(|n| n.to_string()))
                })
                .unwrap_or_default();
            let host_raw = meta
                .and_then(|m| m.get("host"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();

            // Skip internal loopback plumbing (Clash API probes & local SOCKS hops)
            if dst_ip == "127.0.0.1"
                || dst_ip == "::1"
                || host_raw.eq_ignore_ascii_case("localhost")
            {
                continue;
            }

            let process_path = meta
                .and_then(|m| m.get("processPath"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            let process_raw = meta
                .and_then(|m| m.get("process"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            let process = if !process_raw.is_empty() {
                basename_from_process_path(&process_raw)
            } else {
                basename_from_process_path(&process_path)
            };

            // Hide Vxray's own core helper traffic so the inspector shows user apps & sites
            let proc_lower = process.to_ascii_lowercase();
            if matches!(
                proc_lower.as_str(),
                "xray.exe"
                    | "sing-box.exe"
                    | "stat-tracker.exe"
                    | "vxray-tun.exe"
                    | "vx-sing-box.exe"
                    | "vx-xray.exe"
                    | "vx-stat-tracker.exe"
            ) {
                continue;
            }

            let host = if !host_raw.is_empty() {
                host_raw
            } else {
                dst_ip.clone()
            };
            if host.is_empty() {
                continue;
            }

            let network = meta
                .and_then(|m| m.get("network"))
                .and_then(|v| v.as_str())
                .unwrap_or("tcp")
                .to_ascii_uppercase();

            let rule_name = c.get("rule").and_then(|v| v.as_str()).unwrap_or("").trim();
            let rule_payload = c
                .get("rulePayload")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim();
            let rule = match (rule_name.is_empty(), rule_payload.is_empty()) {
                (true, true) => String::new(),
                (false, true) => rule_name.to_string(),
                (true, false) => rule_payload.to_string(),
                (false, false) => format!("{}: {}", rule_name, rule_payload),
            };

            let upload = c.get("upload").and_then(|v| v.as_u64()).unwrap_or(0);
            let download = c.get("download").and_then(|v| v.as_u64()).unwrap_or(0);
            let id = c
                .get("id")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let start = c
                .get("start")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();

            match route {
                "proxy" => proxy_count += 1,
                "direct" => direct_count += 1,
                "block" => block_count += 1,
                _ => {}
            }

            items.push(LiveConnectionItem {
                id,
                process,
                process_path,
                host,
                dst_ip,
                dst_port,
                network,
                route: route.to_string(),
                rule,
                upload,
                download,
                start,
            });
        }
    }

    // Most active traffic first, then newest start time
    items.sort_by(|a, b| {
        let ta = a.download.saturating_add(a.upload);
        let tb = b.download.saturating_add(b.upload);
        tb.cmp(&ta).then_with(|| b.start.cmp(&a.start))
    });
    let active_count = items.len();
    items.truncate(250);

    LiveConnectionsSnapshot {
        connected: true,
        mode: mode.to_string(),
        upload_total,
        download_total,
        active_count,
        proxy_count,
        direct_count,
        block_count,
        connections: items,
    }
}

#[tauri::command]
pub async fn get_live_connections(
    core: tauri::State<'_, std::sync::Mutex<crate::core::manager::CoreManager>>,
) -> Result<LiveConnectionsSnapshot, String> {
    let (alive, tun_alive) = {
        let mut c = core.lock().unwrap();
        (c.is_alive(), c.is_tun_alive())
    };

    if !alive {
        return Ok(LiveConnectionsSnapshot {
            connected: false,
            mode: "offline".to_string(),
            upload_total: 0,
            download_total: 0,
            active_count: 0,
            proxy_count: 0,
            direct_count: 0,
            block_count: 0,
            connections: vec![],
        });
    }

    let client = clash_api_client();
    // In TUN mode, vxray-tun.exe on 9091 sees EVERY process_name, direct bypass, and VPN flow.
    // Fall back to 9090 (main sing-box / Xray stat-tracker) if 9091 is still warming up.
    let ports: &[u16] = if tun_alive { &[9091, 9090] } else { &[9090] };
    for &port in ports {
        let url = format!("http://127.0.0.1:{}/connections", port);
        if let Ok(resp) = client.get(&url).send().await {
            if resp.status().is_success() {
                if let Ok(val) = resp.json::<serde_json::Value>().await {
                    let mode = if port == 9091 { "tun" } else { "proxy" };
                    return Ok(parse_clash_connections_payload(&val, mode));
                }
            }
        }
    }

    Ok(LiveConnectionsSnapshot {
        connected: true,
        mode: if tun_alive { "tun" } else { "proxy" }.to_string(),
        upload_total: 0,
        download_total: 0,
        active_count: 0,
        proxy_count: 0,
        direct_count: 0,
        block_count: 0,
        connections: vec![],
    })
}

#[tauri::command]
pub async fn close_live_connection(
    id: String,
    core: tauri::State<'_, std::sync::Mutex<crate::core::manager::CoreManager>>,
) -> Result<(), String> {
    let trimmed = id.trim();
    if trimmed.is_empty() || trimmed.contains('/') || trimmed.contains("..") {
        return Err("Invalid connection ID".to_string());
    }
    let (alive, tun_alive) = {
        let mut c = core.lock().unwrap();
        (c.is_alive(), c.is_tun_alive())
    };
    if !alive {
        return Ok(());
    }
    let client = clash_api_client();
    let ports: &[u16] = if tun_alive { &[9091, 9090] } else { &[9090] };
    for &port in ports {
        let url = format!(
            "http://127.0.0.1:{}/connections/{}",
            port,
            urlencoding::encode(trimmed)
        );
        let _ = client.delete(&url).send().await;
    }
    Ok(())
}

#[tauri::command]
pub async fn close_all_live_connections(
    core: tauri::State<'_, std::sync::Mutex<crate::core::manager::CoreManager>>,
) -> Result<(), String> {
    let (alive, tun_alive) = {
        let mut c = core.lock().unwrap();
        (c.is_alive(), c.is_tun_alive())
    };
    if !alive {
        return Ok(());
    }
    let client = clash_api_client();
    let ports: &[u16] = if tun_alive { &[9091, 9090] } else { &[9090] };
    for &port in ports {
        let url = format!("http://127.0.0.1:{}/connections", port);
        let _ = client.delete(&url).send().await;
    }
    Ok(())
}

// ============================================================================
// One-Click Backup & Restore Config (Option 6)
// ============================================================================

#[tauri::command]
pub async fn export_config_backup(
    settings: tauri::State<'_, std::sync::Mutex<SettingsManager>>,
) -> Result<crate::core::backup::BackupResult, String> {
    let snapshot = {
        let s = settings.lock().unwrap();
        s.settings.clone()
    };
    let app_version = env!("CARGO_PKG_VERSION").to_string();

    tokio::task::spawn_blocking(move || {
        let Some(dest) = crate::core::backup::pick_backup_save_path()? else {
            return Ok(crate::core::backup::BackupResult {
                cancelled: true,
                path: String::new(),
                servers_count: 0,
                subscriptions_count: 0,
                rules_count: 0,
                theme: snapshot.ui.theme,
                server_layout: snapshot.ui.server_layout,
                language: snapshot.ui.language,
                safety_backup_path: None,
            });
        };
        crate::core::backup::export_to_path(&snapshot, &dest, &app_version)
    })
    .await
    .map_err(|e| format!("Export task failed: {}", e))?
}

#[tauri::command]
pub async fn import_config_backup(
    app: tauri::AppHandle,
    settings: tauri::State<'_, std::sync::Mutex<SettingsManager>>,
) -> Result<crate::core::backup::BackupResult, String> {
    let chosen = tokio::task::spawn_blocking(crate::core::backup::pick_backup_open_path)
        .await
        .map_err(|e| format!("Import picker failed: {}", e))??;

    let Some(src) = chosen else {
        let (theme, server_layout, language) = {
            let s = settings.lock().unwrap();
            (
                s.settings.ui.theme.clone(),
                s.settings.ui.server_layout.clone(),
                s.settings.ui.language.clone(),
            )
        };
        return Ok(crate::core::backup::BackupResult {
            cancelled: true,
            path: String::new(),
            servers_count: 0,
            subscriptions_count: 0,
            rules_count: 0,
            theme,
            server_layout,
            language,
            safety_backup_path: None,
        });
    };

    let (result, icon_theme) = {
        let mut s = settings.lock().unwrap();
        let res = crate::core::backup::apply_backup_from_path(&mut s, &src)?;
        let icon = if s.settings.ui.match_icon_with_theme {
            res.theme.clone()
        } else {
            "dark".to_string()
        };
        (res, icon)
    };
    crate::core::theme_icons::apply_theme_icon(&app, &icon_theme);
    Ok(result)
}

// ============================================================================
// True VPN Wi-Fi Personal Hotspot (Option 5)
// ============================================================================

#[tauri::command]
pub async fn get_hotspot_status(
    core: tauri::State<'_, std::sync::Mutex<crate::core::manager::CoreManager>>,
    settings: tauri::State<'_, std::sync::Mutex<SettingsManager>>,
) -> Result<crate::core::hotspot::HotspotStatus, String> {
    let (ssid, password) = {
        let s = settings.lock().unwrap();
        (
            s.settings.ui.hotspot_ssid.clone(),
            s.settings.ui.hotspot_password.clone(),
        )
    };
    let (vpn_connected, tun_active) = {
        let mut c = core.lock().unwrap();
        (c.is_alive(), c.is_tun_alive())
    };
    let is_admin = crate::core::manager::CoreManager::is_admin();

    tokio::task::spawn_blocking(move || {
        crate::core::hotspot::get_status(ssid, password, is_admin, vpn_connected, tun_active)
    })
    .await
    .map_err(|e| format!("Hotspot status check failed: {}", e))
}

#[tauri::command]
pub fn save_hotspot_config(
    ssid: String,
    password: String,
    settings: tauri::State<'_, std::sync::Mutex<SettingsManager>>,
) -> Result<serde_json::Value, String> {
    let (clean_ssid, clean_pass) =
        crate::core::hotspot::validate_hotspot_credentials(&ssid, &password)?;
    {
        let mut s = settings.lock().unwrap();
        s.settings.ui.hotspot_ssid = clean_ssid.clone();
        s.settings.ui.hotspot_password = clean_pass.clone();
        s.save()?;
    }
    let qr_payload = crate::core::hotspot::build_wifi_qr_payload(&clean_ssid, &clean_pass);
    let qr_svg = crate::core::hotspot::render_wifi_qr_svg(&qr_payload).unwrap_or_default();
    Ok(json!({
        "ssid": clean_ssid,
        "password": clean_pass,
        "qr_payload": qr_payload,
        "qr_svg": qr_svg
    }))
}

#[tauri::command]
pub async fn start_vpn_hotspot(
    ssid: String,
    password: String,
    core: tauri::State<'_, std::sync::Mutex<crate::core::manager::CoreManager>>,
    settings: tauri::State<'_, std::sync::Mutex<SettingsManager>>,
) -> Result<crate::core::hotspot::HotspotStatus, String> {
    let (clean_ssid, clean_pass) =
        crate::core::hotspot::validate_hotspot_credentials(&ssid, &password)?;
    {
        let mut s = settings.lock().unwrap();
        s.settings.ui.hotspot_ssid = clean_ssid.clone();
        s.settings.ui.hotspot_password = clean_pass.clone();
        let _ = s.save();
    }
    let (vpn_connected, tun_active) = {
        let mut c = core.lock().unwrap();
        (c.is_alive(), c.is_tun_alive())
    };
    let is_admin = crate::core::manager::CoreManager::is_admin();

    tokio::task::spawn_blocking(move || {
        crate::core::hotspot::start_vpn_hotspot(
            &clean_ssid,
            &clean_pass,
            is_admin,
            vpn_connected,
            tun_active,
        )
    })
    .await
    .map_err(|e| format!("Hotspot start failed: {}", e))?
}

#[tauri::command]
pub async fn stop_vpn_hotspot(
    core: tauri::State<'_, std::sync::Mutex<crate::core::manager::CoreManager>>,
    settings: tauri::State<'_, std::sync::Mutex<SettingsManager>>,
) -> Result<crate::core::hotspot::HotspotStatus, String> {
    let (ssid, password) = {
        let s = settings.lock().unwrap();
        (
            s.settings.ui.hotspot_ssid.clone(),
            s.settings.ui.hotspot_password.clone(),
        )
    };
    let (vpn_connected, tun_active) = {
        let mut c = core.lock().unwrap();
        (c.is_alive(), c.is_tun_alive())
    };
    let is_admin = crate::core::manager::CoreManager::is_admin();

    tokio::task::spawn_blocking(move || {
        crate::core::hotspot::stop_vpn_hotspot()?;
        Ok(crate::core::hotspot::get_status(
            ssid,
            password,
            is_admin,
            vpn_connected,
            tun_active,
        ))
    })
    .await
    .map_err(|e| format!("Hotspot stop failed: {}", e))?
}

#[cfg(test)]
mod tests {
    use super::{
        allocate_free_port_pair, allocate_free_ports, build_autostart_task_xml,
        real_delay_ping_cancellable, task_matches_expected, xml_escape,
    };

    #[test]
    fn xml_escape_handles_special_characters() {
        assert_eq!(xml_escape(r#"C:\Apps & Tools\<vx>"'a"#), r#"C:\Apps &amp; Tools\&lt;vx&gt;&quot;&apos;a"#);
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

    #[test]
    fn allocate_free_ports_returns_distinct_bindable_ports() {
        let ports = allocate_free_ports(24);
        assert_eq!(ports.len(), 24);
        let uniq: std::collections::HashSet<u16> = ports.iter().copied().collect();
        assert_eq!(uniq.len(), 24);
        assert!(ports.iter().all(|&p| p > 0));

        let pair = allocate_free_port_pair();
        assert!(pair > 0 && pair < u16::MAX);
    }

    #[test]
    fn real_delay_ping_cancellable_aborts_immediately_when_generation_bumps() {
        // Bind a silent TCP listener that accepts and never responds so an uncancellable
        // HTTP probe would hang for 4 seconds.
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).expect("bind dummy");
        let port = listener.local_addr().unwrap().port();
        let _accept = std::thread::spawn(move || {
            let _ = listener.accept();
            std::thread::sleep(std::time::Duration::from_secs(2));
        });

        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let elapsed_ms = rt.block_on(async {
            let (tx, rx) = tokio::sync::watch::channel(1u64);
            let cancel_task = tokio::spawn(async move {
                tokio::time::sleep(std::time::Duration::from_millis(80)).await;
                let _ = tx.send(2u64);
            });
            let start = std::time::Instant::now();
            let res = real_delay_ping_cancellable(port, false, Some((1u64, rx))).await;
            let ms = start.elapsed().as_millis();
            let _ = cancel_task.await;
            assert_eq!(res, -1);
            ms
        });
        assert!(
            elapsed_ms < 800,
            "expected fast cancellation (<800ms), got {}ms",
            elapsed_ms
        );
    }

    #[test]
    fn batch_gen_watch_updates_with_zero_subscribers() {
        // Regression test: `BATCH_GEN_TX` has 0 subscribers between batch ping runs because
        // `Lazy::new` drops its initial receiver. Using `send_replace` guarantees a fresh batch
        // run immediately sees its own generation instead of reading stale `0` and aborting
        // with an empty result map after ~1 second.
        let (tx, rx_init) = tokio::sync::watch::channel(0u64);
        drop(rx_init);
        assert_eq!(tx.receiver_count(), 0);
        let _ = tx.send_replace(1u64);
        let sub1 = tx.subscribe();
        assert_eq!(*sub1.borrow(), 1u64);
        drop(sub1);

        // Also test the live static channel used by `test_all_latency` / `cancel_latency_tests`
        let gen = super::BATCH_TEST_GEN.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
        let _ = super::BATCH_GEN_TX.send_replace(gen);
        let sub = super::BATCH_GEN_TX.subscribe();
        assert_eq!(*sub.borrow(), gen);
        super::cancel_latency_tests();
        assert_ne!(*sub.borrow(), gen);
    }

    #[test]
    fn parse_clash_connections_classifies_routes_and_filters_internal_noise() {
        let payload = serde_json::json!({
            "uploadTotal": 12000,
            "downloadTotal": 98000,
            "connections": [
                {
                    "id": "c1",
                    "upload": 500,
                    "download": 45000,
                    "start": "2026-12-30T10:00:01Z",
                    "chains": ["proxy"],
                    "rule": "final",
                    "rulePayload": "",
                    "metadata": {
                        "network": "tcp",
                        "host": "youtube.com",
                        "destinationIP": "142.250.185.78",
                        "destinationPort": "443",
                        "processPath": "C:\\Program Files\\Google\\Chrome\\chrome.exe"
                    }
                },
                {
                    "id": "c2",
                    "upload": 200,
                    "download": 2000,
                    "start": "2026-12-30T10:00:02Z",
                    "chains": ["direct"],
                    "rule": "domain_suffix",
                    "rulePayload": "ir",
                    "metadata": {
                        "network": "tcp",
                        "host": "digikala.com",
                        "destinationIP": "185.143.234.1",
                        "destinationPort": "443",
                        "process": "Muse.Root.exe"
                    }
                },
                {
                    "id": "c3",
                    "upload": 0,
                    "download": 0,
                    "start": "2026-12-30T10:00:03Z",
                    "chains": ["block"],
                    "rule": "geosite",
                    "rulePayload": "category-ads-all",
                    "metadata": {
                        "network": "tcp",
                        "host": "doubleclick.net",
                        "destinationIP": "1.2.3.4",
                        "destinationPort": "443",
                        "process": "chrome.exe"
                    }
                },
                {
                    "id": "c-dns",
                    "upload": 100,
                    "download": 100,
                    "chains": ["dns-out"],
                    "metadata": { "host": "8.8.8.8", "destinationIP": "8.8.8.8", "destinationPort": "53" }
                },
                {
                    "id": "c-core",
                    "upload": 999999,
                    "download": 999999,
                    "chains": ["direct"],
                    "metadata": {
                        "host": "1.2.3.4",
                        "destinationIP": "1.2.3.4",
                        "destinationPort": "443",
                        "processPath": "C:\\Program Files\\Vxray\\bin\\xray.exe"
                    }
                },
                {
                    "id": "c-loop",
                    "upload": 10,
                    "download": 10,
                    "chains": ["direct"],
                    "metadata": { "host": "localhost", "destinationIP": "127.0.0.1", "destinationPort": "9091" }
                }
            ]
        });

        let snap = super::parse_clash_connections_payload(&payload, "tun");
        assert!(snap.connected);
        assert_eq!(snap.mode, "tun");
        assert_eq!(snap.active_count, 3);
        assert_eq!(snap.proxy_count, 1);
        assert_eq!(snap.direct_count, 1);
        assert_eq!(snap.block_count, 1);
        // Sorted by total bytes desc: youtube.com (45500) -> digikala.com (2200) -> doubleclick.net (0)
        assert_eq!(snap.connections[0].host, "youtube.com");
        assert_eq!(snap.connections[0].process, "chrome.exe");
        assert_eq!(snap.connections[0].route, "proxy");
        assert_eq!(snap.connections[1].host, "digikala.com");
        assert_eq!(snap.connections[1].process, "Muse.Root.exe");
        assert_eq!(snap.connections[1].route, "direct");
        assert_eq!(snap.connections[1].rule, "domain_suffix: ir");
        assert_eq!(snap.connections[2].route, "block");
    }
}
