// Auto-organized Tauri commands split from the original monolithic commands.rs.
use super::*;

#[tauri::command]
pub fn get_routing_rules(
    settings: tauri::State<std::sync::Mutex<crate::core::settings::SettingsManager>>,
) -> Result<serde_json::Value, String> {
    let s = crate::core::lock_unpoisoned(&settings);
    Ok(json!(s.settings.routing_rules))
}

#[tauri::command]
pub fn get_routing_settings(
    settings: tauri::State<std::sync::Mutex<crate::core::settings::SettingsManager>>,
) -> Result<serde_json::Value, String> {
    let s = crate::core::lock_unpoisoned(&settings);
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
        let mut s = crate::core::lock_unpoisoned(&settings);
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
        let mut s = crate::core::lock_unpoisoned(&settings);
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
        let mut s = crate::core::lock_unpoisoned(&settings);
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
        let mut s = crate::core::lock_unpoisoned(&settings);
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
        let mut s = crate::core::lock_unpoisoned(&settings);
        s.settings.remote_dns = remote;
        s.settings.local_dns = local;
        let _ = s.save();
    }
    // DNS settings are embedded in both main core and TUN configs; trigger full reconnect.
    Ok(false)
}

#[tauri::command]
pub fn get_dns_settings(
    settings: tauri::State<std::sync::Mutex<crate::core::settings::SettingsManager>>,
) -> Result<serde_json::Value, String> {
    let s = crate::core::lock_unpoisoned(&settings);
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
            crate::core::apps::detect_installed_apps_if_stale(std::time::Duration::from_secs(
                crate::core::apps::APP_CACHE_MAX_AGE_SECS,
            ))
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
pub async fn update_geo_rules() -> Result<serde_json::Value, String> {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(45))
        .connect_timeout(Duration::from_secs(10))
        .user_agent("Vxray/2.2 GeoRuleUpdater")
        .build()
        .map_err(|e| e.to_string())?;
    let dir = crate::core::config::user_rule_sets_dir()
        .ok_or_else(|| "cannot determine user rule-set directory".to_string())?;
    tokio::fs::create_dir_all(&dir)
        .await
        .map_err(|e| format!("cannot create rule-set dir: {e}"))?;
    let mut updated = Vec::new();
    let mut total_bytes = 0u64;
    for (fname, url) in GEO_RULESETS {
        let resp = client
            .get(*url)
            .send()
            .await
            .map_err(|e| format!("download {} failed: {e}", fname))?;
        if !resp.status().is_success() {
            return Err(format!("download {} failed: HTTP {}", fname, resp.status()));
        }
        let bytes = resp
            .bytes()
            .await
            .map_err(|e| format!("read {} failed: {e}", fname))?;
        if bytes.len() < 16 || &bytes[..4] != b"SRS\x01" {
            return Err(format!(
                "{} is not a valid sing-box rule-set (bad magic header)",
                fname
            ));
        }
        let dest = dir.join(fname);
        let tmp = dir.join(format!("{}.tmp", fname));
        tokio::fs::write(&tmp, &bytes)
            .await
            .map_err(|e| format!("write {} failed: {e}", fname))?;
        tokio::fs::rename(&tmp, &dest)
            .await
            .map_err(|e| format!("replace {} failed: {e}", fname))?;
        total_bytes += bytes.len() as u64;
        updated.push(fname.to_string());
    }
    Ok(json!({ "updated": updated, "bytes": total_bytes, "dir": dir.to_string_lossy() }))
}
