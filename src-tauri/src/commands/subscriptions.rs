// Auto-organized Tauri commands split from the original monolithic commands.rs.
use super::*;

#[tauri::command]
#[allow(non_snake_case)]
pub fn get_item_stats(
    is_group: bool,
    key: String,
    settings: tauri::State<std::sync::Mutex<crate::core::settings::SettingsManager>>,
) -> Result<serde_json::Value, String> {
    let s = crate::core::lock_unpoisoned(&settings);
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
    let mut s = crate::core::lock_unpoisoned(&settings);
    let up = upload.unwrap_or(0);
    let server_total;
    let server_upload;
    let mut group_total = 0;
    let mut group_upload = 0;

    // Add to specific server link
    {
        let stat = s.settings.stats.entry(link).or_default();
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
        let stat = s.settings.stats.entry(g).or_default();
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
pub fn get_subscriptions(settings: State<Mutex<SettingsManager>>) -> Value {
    crate::core::lock_unpoisoned(&settings).get_subscriptions()
}

#[tauri::command]
pub fn add_subscription(url: String, settings: State<Mutex<SettingsManager>>) {
    crate::core::lock_unpoisoned(&settings).add_subscription(url);
}

#[tauri::command]
pub fn toggle_auto_update(
    group_key: String,
    enabled: bool,
    settings: State<Mutex<SettingsManager>>,
) {
    let mut s = crate::core::lock_unpoisoned(&settings);
    if let Some(group) = s.settings.servers.get_mut(&group_key) {
        group.auto_update = enabled;
    }
    let _ = s.save();
}

#[tauri::command]
pub fn delete_subscription(group_key: String, settings: State<Mutex<SettingsManager>>) {
    let mut s = crate::core::lock_unpoisoned(&settings);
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
    let mut s = crate::core::lock_unpoisoned(&settings);
    let target_url = new_url
        .as_ref()
        .map(|u| u.trim().to_string())
        .filter(|u| !u.is_empty())
        .unwrap_or_else(|| url.clone());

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
    let proxy_available = core.lock().map(|mut c| c.is_alive()).unwrap_or(false);
    let local_port = {
        let c = lock_unpoisoned(&core);
        if c.local_port != 0 {
            c.local_port
        } else {
            2080
        }
    };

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
                let proxy = reqwest::Proxy::all(format!("http://127.0.0.1:{}", local_port))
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
                return Err(format!(
                    "Server rejected request ({}): {}",
                    status.as_u16(),
                    detail
                ));
            }
        }
        return Err(format!(
            "Server returned HTTP {} for subscription",
            status.as_u16()
        ));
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
                    let val = rest
                        .split(';')
                        .next()
                        .unwrap_or("")
                        .trim()
                        .trim_matches('"');
                    let clean = if let Some(stripped) = val.strip_prefix("UTF-8''") {
                        stripped
                    } else {
                        val
                    };
                    let decoded =
                        urlencoding::decode(clean).unwrap_or(std::borrow::Cow::Borrowed(clean));
                    let trimmed = decoded.trim();
                    if !trimmed.is_empty() {
                        backend_title = Some(trimmed.to_string());
                    }
                } else if let Some(idx) = cd_str.find("filename=") {
                    let rest = &cd_str[idx + 9..];
                    let val = rest
                        .split(';')
                        .next()
                        .unwrap_or("")
                        .trim()
                        .trim_matches('"');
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
            let decoded =
                urlencoding::decode(fragment).unwrap_or(std::borrow::Cow::Borrowed(fragment));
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
                                if !clean.is_empty()
                                    && clean.chars().all(|c| {
                                        !c.is_control() || c == '\n' || c == '\r' || c == '\t'
                                    })
                                {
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
            if let Some(ann) = v
                .get("announcement")
                .or_else(|| v.get("notice"))
                .or_else(|| v.get("message"))
            {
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
        let is_dummy_announcement = (link.contains("127.0.0.1")
            || link.contains("0.0.0.0")
            || link.contains("localhost")
            || link.contains("1.0.0.1"))
            && (remark.to_lowercase().contains("announcement")
                || remark.to_lowercase().contains("notice"));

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
        return Err(
            "Subscription returned no valid servers (check link or panel response)".to_string(),
        );
    }

    let default_domain = url.split('/').nth(2).unwrap_or("Subscription").to_string();

    {
        let mut s = crate::core::lock_unpoisoned(&settings);
        // Preserve existing settings if this group already exists, or apply smart backend title & announcement
        let (
            name,
            prev_auto_update,
            prev_update_interval,
            prev_up,
            prev_down,
            prev_tot,
            prev_exp,
            prev_ann,
        ) = if let Some(existing) = s.settings.servers.get(&url) {
            // If current name is just the default domain or empty, upgrade it to backend title if found
            let needs_rename = existing.name == default_domain
                || existing.name == "Subscription"
                || existing.name.is_empty();
            let active_name = if needs_rename {
                backend_title
                    .clone()
                    .unwrap_or_else(|| existing.name.clone())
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
            (
                initial_name,
                true,
                header_interval.or(Some(24)),
                None,
                None,
                None,
                None,
                None,
            )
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

#[tauri::command]
pub fn set_auto_update_subs(
    enabled: bool,
    settings: tauri::State<std::sync::Mutex<SettingsManager>>,
) -> Result<(), String> {
    let mut s = crate::core::lock_unpoisoned(&settings);
    s.settings.ui.auto_update_subs = enabled;
    let _ = s.save();
    Ok(())
}

#[tauri::command]
pub fn toggle_pin_subscription(
    url: String,
    settings: tauri::State<std::sync::Mutex<crate::core::settings::SettingsManager>>,
) -> Result<Vec<String>, String> {
    let mut s = crate::core::lock_unpoisoned(&settings);
    let pinned = s.toggle_pin_subscription(&url);
    let _ = s.save();
    Ok(pinned)
}

#[tauri::command]
pub fn save_subscription_order(
    urls: Vec<String>,
    settings: tauri::State<std::sync::Mutex<crate::core::settings::SettingsManager>>,
) -> Result<(), String> {
    let mut s = crate::core::lock_unpoisoned(&settings);
    s.save_subscription_order(urls);
    let _ = s.save();
    Ok(())
}
