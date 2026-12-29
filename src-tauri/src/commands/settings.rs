// Auto-organized Tauri commands split from the original monolithic commands.rs.
use super::*;

#[tauri::command]
pub fn is_start_minimized(
    settings: tauri::State<std::sync::Mutex<crate::core::settings::SettingsManager>>,
) -> bool {
    let s = crate::core::lock_unpoisoned(&settings);
    s.settings.ui.start_minimized
}

#[tauri::command]
pub fn set_live_ping_enabled(
    enabled: bool,
    settings: tauri::State<std::sync::Mutex<SettingsManager>>,
) -> Result<(), String> {
    let mut s = crate::core::lock_unpoisoned(&settings);
    s.settings.ui.live_ping_enabled = enabled;
    let _ = s.save();
    Ok(())
}

#[tauri::command]
pub fn set_auto_reconnect(
    enabled: bool,
    settings: tauri::State<std::sync::Mutex<SettingsManager>>,
) -> Result<(), String> {
    let mut s = crate::core::lock_unpoisoned(&settings);
    s.settings.ui.auto_reconnect = enabled;
    let _ = s.save();
    Ok(())
}

#[tauri::command]
pub fn set_auto_start(
    enabled: bool,
    settings: tauri::State<std::sync::Mutex<SettingsManager>>,
) -> Result<(), String> {
    #[cfg(windows)]
    sync_windows_autostart(enabled)?;

    let mut s = crate::core::lock_unpoisoned(&settings);
    s.settings.ui.auto_start = enabled;
    s.save()?;

    Ok(())
}

#[tauri::command]
pub fn set_start_minimized(
    enabled: bool,
    settings: tauri::State<std::sync::Mutex<SettingsManager>>,
) -> Result<(), String> {
    let mut s = crate::core::lock_unpoisoned(&settings);
    s.settings.ui.start_minimized = enabled;
    s.save()
}

#[tauri::command]
pub fn get_auto_reconnect_info(
    settings: tauri::State<std::sync::Mutex<SettingsManager>>,
) -> Result<serde_json::Value, String> {
    let s = crate::core::lock_unpoisoned(&settings);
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
    let mut s = crate::core::lock_unpoisoned(&settings);
    s.settings.tls_fragment = fragment;
    s.settings.strict_route = strict_route;
    s.settings.core_choice = core_choice;
    s.save().map_err(|e| e.to_string())
}

#[tauri::command]
pub fn get_core_settings(
    settings: tauri::State<std::sync::Mutex<SettingsManager>>,
) -> Result<serde_json::Value, String> {
    let s = crate::core::lock_unpoisoned(&settings);
    Ok(json!({
        "tls_fragment": s.settings.tls_fragment,
        "strict_route": s.settings.strict_route,
        "core_choice": s.settings.core_choice
    }))
}

#[tauri::command]
pub fn get_startup_settings(
    settings: tauri::State<std::sync::Mutex<SettingsManager>>,
) -> Result<serde_json::Value, String> {
    Ok(serde_json::to_value(&crate::core::lock_unpoisoned(&settings).settings.ui).unwrap())
}

#[tauri::command]
pub fn get_language(
    settings: tauri::State<'_, std::sync::Mutex<crate::core::settings::SettingsManager>>,
) -> String {
    let s = crate::core::lock_unpoisoned(&settings);
    s.settings.ui.language.clone()
}

#[tauri::command]
pub fn set_language(
    lang: String,
    settings: tauri::State<'_, std::sync::Mutex<crate::core::settings::SettingsManager>>,
) -> Result<(), String> {
    if !["en", "fa", "ru", "zh", "tr"].contains(&lang.as_str()) {
        return Err(format!("Unsupported language: {}", lang));
    }
    let mut s = lock_unpoisoned(&settings);
    s.settings.ui.language = lang;
    s.save()
        .map_err(|e| format!("failed to save language: {e}"))
}

#[tauri::command]
pub fn set_theme(
    theme: String,
    settings: tauri::State<'_, std::sync::Mutex<crate::core::settings::SettingsManager>>,
) -> Result<(), String> {
    let mut s = crate::core::lock_unpoisoned(&settings);
    s.settings.ui.theme = theme;
    let _ = s.save();
    Ok(())
}

#[tauri::command]
pub fn get_network_settings(
    settings: tauri::State<'_, Mutex<SettingsManager>>,
) -> serde_json::Value {
    let s = lock_unpoisoned(&settings);
    json!({
        "ipv6_mode": s.settings.ipv6_mode,
        "tun_stack": s.settings.tun_stack,
        "tun_mtu": s.settings.tun_mtu,
        "fakeip_enabled": s.settings.fakeip_enabled,
        "block_quic": s.settings.block_quic,
        "allow_lan": s.settings.allow_lan,
        "allow_insecure_tls": s.settings.allow_insecure_tls,
        "local_port": s.settings.local_port,
        "clash_api_port": s.settings.clash_api_port,
        "auto_failover": s.settings.auto_failover,
        "fragment_length": s.settings.fragment_length,
        "fragment_interval": s.settings.fragment_interval,
    })
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub fn update_network_settings(
    ipv6_mode: Option<String>,
    tun_stack: Option<String>,
    tun_mtu: Option<u16>,
    fakeip_enabled: Option<bool>,
    block_quic: Option<bool>,
    allow_lan: Option<bool>,
    allow_insecure_tls: Option<bool>,
    local_port: Option<u16>,
    clash_api_port: Option<u16>,
    auto_failover: Option<bool>,
    fragment_length: Option<String>,
    fragment_interval: Option<String>,
    settings: tauri::State<'_, Mutex<SettingsManager>>,
) -> Result<(), String> {
    let (def_ipv6, def_stack, def_mtu, def_local, def_clash) = {
        let g = lock_unpoisoned(&settings);
        (
            g.settings.ipv6_mode.clone(),
            g.settings.tun_stack.clone(),
            g.settings.tun_mtu,
            g.settings.local_port,
            g.settings.clash_api_port,
        )
    };
    let next_ipv6 = ipv6_mode.unwrap_or(def_ipv6);
    let next_stack = tun_stack.unwrap_or(def_stack);
    let next_mtu = tun_mtu.unwrap_or(def_mtu);
    let next_local = local_port.unwrap_or(def_local);
    let next_clash = clash_api_port.unwrap_or(def_clash);

    if !["block", "tunnel", "auto"].contains(&next_ipv6.as_str()) {
        return Err(format!("invalid ipv6_mode: {}", next_ipv6));
    }
    if !["mixed", "system", "gvisor"].contains(&next_stack.as_str()) {
        return Err(format!("invalid tun_stack: {}", next_stack));
    }
    if !(1280..=9000).contains(&next_mtu) {
        return Err(format!(
            "tun_mtu must be between 1280 and 9000 (got {})",
            next_mtu
        ));
    }
    if next_local < 1024 || next_clash < 1024 {
        return Err("proxy ports must be >= 1024".into());
    }
    if next_local == next_clash || next_local.saturating_add(1) == next_clash {
        return Err("local_port and clash_api_port (or local_port+1) collide".into());
    }

    let mut s = lock_unpoisoned(&settings);
    s.settings.ipv6_mode = next_ipv6;
    s.settings.tun_stack = next_stack;
    s.settings.tun_mtu = next_mtu;
    s.settings.local_port = next_local;
    s.settings.clash_api_port = next_clash;
    if let Some(b) = fakeip_enabled {
        s.settings.fakeip_enabled = b;
    }
    if let Some(b) = block_quic {
        s.settings.block_quic = b;
    }
    if let Some(b) = allow_lan {
        s.settings.allow_lan = b;
    }
    if let Some(b) = allow_insecure_tls {
        s.settings.allow_insecure_tls = b;
    }
    if let Some(b) = auto_failover {
        s.settings.auto_failover = b;
    }
    if let Some(fl) = fragment_length {
        s.settings.fragment_length = fl;
    }
    if let Some(fi) = fragment_interval {
        s.settings.fragment_interval = fi;
    }
    s.save()
}

#[tauri::command]
pub fn set_allow_lan(
    enabled: bool,
    settings: tauri::State<'_, Mutex<SettingsManager>>,
) -> Result<(), String> {
    let mut s = lock_unpoisoned(&settings);
    s.settings.allow_lan = enabled;
    s.save()
}
