// Auto-organized Tauri commands split from the original monolithic commands.rs.
use super::*;

#[tauri::command]
pub fn delete_manual_server(
    link: String,
    settings: tauri::State<std::sync::Mutex<crate::core::settings::SettingsManager>>,
) {
    let mut s = crate::core::lock_unpoisoned(&settings);
    if let Some(manual) = s.settings.servers.get_mut("manual") {
        manual.servers.retain(|v| {
            v.get("link").and_then(|l| l.as_str()) != Some(link.as_str())
                && v.as_str() != Some(link.as_str())
        });
    }
    let _ = s.save();
}

#[tauri::command]
pub fn get_servers(settings: State<Mutex<SettingsManager>>) -> Value {
    crate::core::lock_unpoisoned(&settings).get_server_groups()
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
    crate::core::lock_unpoisoned(&settings).add_manual_server(link, remark);
}

#[tauri::command]
pub fn add_servers(links: Vec<String>, settings: State<Mutex<SettingsManager>>) -> usize {
    let mut s = crate::core::lock_unpoisoned(&settings);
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
            let exists = group
                .servers
                .iter()
                .any(|srv| srv.get("link").and_then(|l| l.as_str()) == Some(link_trimmed));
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
pub fn delete_server(group: String, link: String, settings: State<Mutex<SettingsManager>>) {
    let mut s = crate::core::lock_unpoisoned(&settings);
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
    let mut s = crate::core::lock_unpoisoned(&settings);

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
pub fn save_server_order(
    group_key: String,
    ordered_links: Vec<String>,
    settings: tauri::State<std::sync::Mutex<crate::core::settings::SettingsManager>>,
) -> Result<(), String> {
    let mut s = crate::core::lock_unpoisoned(&settings);
    if let Some(group) = s.settings.servers.get_mut(&group_key) {
        let mut new_servers = Vec::new();
        for link in &ordered_links {
            if let Some(pos) = group
                .servers
                .iter()
                .position(|srv| srv.get("link").and_then(|l| l.as_str()) == Some(link.as_str()))
            {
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
pub fn clear_manual_servers(
    settings: tauri::State<std::sync::Mutex<crate::core::settings::SettingsManager>>,
) -> Result<(), String> {
    let mut s = crate::core::lock_unpoisoned(&settings);
    if let Some(manual) = s.settings.servers.get_mut("manual") {
        manual.servers.clear();
        let _ = s.save();
    }
    Ok(())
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
            .filter_map(crate::core::config::xray_config_to_link)
            .collect(),
        Err(_) => Vec::new(),
    }
}
