//! One-click configuration backup & restore (`.vxray` versioned JSON archive).
//!
//! Exports all subscriptions, servers, custom routing rules, DNS/core settings,
//! theme, layout, language, and UI preferences into a single portable file, and
//! restores backups with strict schema validation plus an automatic pre-restore
//! safety snapshot of the user's current `settings.json`.

use crate::core::settings::{ServerGroup, Settings, SettingsManager};
use serde::{Deserialize, Serialize};
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub const BACKUP_FORMAT: &str = "vxray-backup";
pub const BACKUP_VERSION: u32 = 1;
const MAX_BACKUP_BYTES: usize = 16 * 1024 * 1024; // 16 MB safety ceiling

#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct ConfigBackupEnvelope {
    pub format: String,
    pub version: u32,
    pub app_version: String,
    pub exported_at_unix: u64,
    pub settings: Settings,
}

#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct BackupResult {
    pub cancelled: bool,
    pub path: String,
    pub servers_count: usize,
    pub subscriptions_count: usize,
    pub rules_count: usize,
    pub theme: String,
    pub server_layout: String,
    pub language: String,
    pub safety_backup_path: Option<String>,
}

fn unix_secs_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn utc_ymd_stamp() -> String {
    let days = (unix_secs_now() / 86_400) as i64;
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = mp + if mp < 10 { 3 } else { -9 };
    let year = y + if m <= 2 { 1 } else { 0 };
    format!("{:04}{:02}{:02}", year, m, d)
}

pub fn count_settings_items(s: &Settings) -> (usize, usize, usize) {
    let servers: usize = s.servers.values().map(|g| g.servers.len()).sum();
    let subs = s.subscriptions.len();
    let rules = s.routing_rules.len();
    (servers, subs, rules)
}

fn sanitize_restored_settings(mut settings: Settings) -> Settings {
    if !settings.servers.contains_key("manual") {
        settings.servers.insert(
            "manual".to_string(),
            ServerGroup {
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

    settings.ui.theme = crate::core::theme_icons::normalize_theme_id(&settings.ui.theme).to_string();
    settings.ui.server_layout = match settings.ui.server_layout.as_str() {
        "comfortable" | "compact" | "list" | "grid" => settings.ui.server_layout,
        _ => "comfortable".to_string(),
    };
    settings.ui.language = match settings.ui.language.as_str() {
        "en" | "fa" | "ru" | "zh" | "tr" => settings.ui.language,
        _ => "en".to_string(),
    };
    settings.core_choice = match settings.core_choice.as_str() {
        "auto" | "sing-box" | "xray" => settings.core_choice,
        _ => "auto".to_string(),
    };

    settings.reconcile_process_rules();
    settings
}

pub fn build_backup_bytes(settings: &Settings, app_version: &str) -> Result<Vec<u8>, String> {
    let envelope = ConfigBackupEnvelope {
        format: BACKUP_FORMAT.to_string(),
        version: BACKUP_VERSION,
        app_version: app_version.to_string(),
        exported_at_unix: unix_secs_now(),
        settings: settings.clone(),
    };
    let json = serde_json::to_string_pretty(&envelope)
        .map_err(|e| format!("Failed to serialize backup: {}", e))?;
    Ok(json.into_bytes())
}

pub fn parse_backup_bytes(bytes: &[u8]) -> Result<Settings, String> {
    if bytes.is_empty() {
        return Err("Backup file is empty".to_string());
    }
    if bytes.len() > MAX_BACKUP_BYTES {
        return Err("Backup file exceeds maximum supported size (16 MB)".to_string());
    }

    let trimmed = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    let raw: serde_json::Value = serde_json::from_slice(trimmed)
        .map_err(|e| format!("Invalid backup file (not valid JSON): {}", e))?;
    let Some(obj) = raw.as_object() else {
        return Err("Invalid backup file: expected a JSON object".to_string());
    };

    // Case 1: Versioned `.vxray` envelope
    if let Some(fmt) = obj.get("format").and_then(|v| v.as_str()) {
        if fmt != BACKUP_FORMAT {
            return Err(format!("Unsupported backup format: {}", fmt));
        }
        let version = obj.get("version").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
        if version == 0 || version > BACKUP_VERSION {
            return Err(format!(
                "Unsupported backup version {} (this Vxray supports up to v{})",
                version, BACKUP_VERSION
            ));
        }
        let settings_val = obj
            .get("settings")
            .ok_or_else(|| "Invalid backup file: missing settings payload".to_string())?;
        if !settings_val.is_object() {
            return Err("Invalid backup file: settings payload must be an object".to_string());
        }
        let parsed: Settings = serde_json::from_value(settings_val.clone())
            .map_err(|e| format!("Corrupted settings inside backup: {}", e))?;
        return Ok(sanitize_restored_settings(parsed));
    }

    // Case 2: Raw `settings.json` backup — require at least 2 recognizable Vxray keys
    // so an unrelated JSON document can never accidentally wipe the user's config.
    const KNOWN_KEYS: &[&str] = &[
        "servers",
        "subscriptions",
        "routing_rules",
        "bypass_iran",
        "bypass_lan",
        "remote_dns",
        "local_dns",
        "core_choice",
        "ui",
    ];
    let matched = KNOWN_KEYS.iter().filter(|k| obj.contains_key(**k)).count();
    if matched < 2 {
        return Err("Unrecognized file: does not appear to be a Vxray backup".to_string());
    }

    let parsed: Settings = serde_json::from_value(raw)
        .map_err(|e| format!("Failed to parse Vxray settings file: {}", e))?;
    Ok(sanitize_restored_settings(parsed))
}

fn write_file_safely(target: &Path, data: &[u8]) -> Result<(), String> {
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("Failed to create folder: {}", e))?;
    }
    let tmp = target.with_file_name(format!(
        "{}.vxtmp",
        target
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("backup.vxray")
    ));
    {
        let mut f = File::create(&tmp).map_err(|e| format!("Failed to write file: {}", e))?;
        f.write_all(data)
            .map_err(|e| format!("Failed to write backup data: {}", e))?;
        let _ = f.flush();
        let _ = f.sync_all();
    }
    if fs::rename(&tmp, target).is_err() {
        fs::copy(&tmp, target).map_err(|e| {
            let _ = fs::remove_file(&tmp);
            format!("Failed to save backup file: {}", e)
        })?;
        let _ = fs::remove_file(&tmp);
    }
    Ok(())
}

#[cfg(windows)]
pub fn pick_backup_save_path() -> Result<Option<PathBuf>, String> {
    use std::mem::zeroed;
    use windows_sys::Win32::UI::Controls::Dialogs::{
        CommDlgExtendedError, GetSaveFileNameW, OFN_EXPLORER, OFN_NOCHANGEDIR,
        OFN_OVERWRITEPROMPT, OFN_PATHMUSTEXIST, OPENFILENAMEW,
    };

    let filter: Vec<u16> = "Vxray Backup (*.vxray)\0*.vxray\0JSON File (*.json)\0*.json\0"
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let title: Vec<u16> = "Export Vxray Configuration Backup"
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let def_ext: Vec<u16> = "vxray"
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();

    let default_name = format!("vxray-backup-{}.vxray", utc_ymd_stamp());
    let mut buf = vec![0u16; 1024];
    for (i, ch) in default_name.encode_utf16().take(buf.len() - 1).enumerate() {
        buf[i] = ch;
    }

    let mut ofn: OPENFILENAMEW = unsafe { zeroed() };
    ofn.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
    ofn.lpstrFilter = filter.as_ptr();
    ofn.nFilterIndex = 1;
    ofn.lpstrFile = buf.as_mut_ptr();
    ofn.nMaxFile = buf.len() as u32;
    ofn.lpstrTitle = title.as_ptr();
    ofn.lpstrDefExt = def_ext.as_ptr();
    ofn.Flags = OFN_EXPLORER | OFN_PATHMUSTEXIST | OFN_OVERWRITEPROMPT | OFN_NOCHANGEDIR;

    if unsafe { GetSaveFileNameW(&mut ofn) } == 0 {
        let code = unsafe { CommDlgExtendedError() };
        return if code == 0 {
            Ok(None)
        } else {
            Err(format!("Save dialog failed to open (error {})", code))
        };
    }

    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    let path_str = String::from_utf16_lossy(&buf[..len]);
    let trimmed = path_str.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    Ok(Some(PathBuf::from(trimmed)))
}

#[cfg(windows)]
pub fn pick_backup_open_path() -> Result<Option<PathBuf>, String> {
    use std::mem::zeroed;
    use windows_sys::Win32::UI::Controls::Dialogs::{
        CommDlgExtendedError, GetOpenFileNameW, OFN_EXPLORER, OFN_FILEMUSTEXIST,
        OFN_HIDEREADONLY, OFN_NOCHANGEDIR, OFN_PATHMUSTEXIST, OPENFILENAMEW,
    };

    let filter: Vec<u16> =
        "Vxray Backup (*.vxray;*.json)\0*.vxray;*.json\0All Files (*.*)\0*.*\0"
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
    let title: Vec<u16> = "Restore Vxray Configuration Backup"
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();

    let mut buf = vec![0u16; 1024];

    let mut ofn: OPENFILENAMEW = unsafe { zeroed() };
    ofn.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
    ofn.lpstrFilter = filter.as_ptr();
    ofn.nFilterIndex = 1;
    ofn.lpstrFile = buf.as_mut_ptr();
    ofn.nMaxFile = buf.len() as u32;
    ofn.lpstrTitle = title.as_ptr();
    ofn.Flags =
        OFN_EXPLORER | OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_HIDEREADONLY | OFN_NOCHANGEDIR;

    if unsafe { GetOpenFileNameW(&mut ofn) } == 0 {
        let code = unsafe { CommDlgExtendedError() };
        return if code == 0 {
            Ok(None)
        } else {
            Err(format!("Open dialog failed to open (error {})", code))
        };
    }

    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    let path_str = String::from_utf16_lossy(&buf[..len]);
    let trimmed = path_str.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    Ok(Some(PathBuf::from(trimmed)))
}

#[cfg(not(windows))]
pub fn pick_backup_save_path() -> Result<Option<PathBuf>, String> {
    let default_name = format!("vxray-backup-{}.vxray", utc_ymd_stamp());
    let base = dirs::download_dir()
        .or_else(dirs::home_dir)
        .unwrap_or_else(|| PathBuf::from("."));
    Ok(Some(base.join(default_name)))
}

#[cfg(not(windows))]
pub fn pick_backup_open_path() -> Result<Option<PathBuf>, String> {
    Err("File picker is currently supported on Windows".to_string())
}

pub fn export_to_path(
    settings: &Settings,
    dest: &Path,
    app_version: &str,
) -> Result<BackupResult, String> {
    let bytes = build_backup_bytes(settings, app_version)?;
    write_file_safely(dest, &bytes)?;
    let (servers_count, subscriptions_count, rules_count) = count_settings_items(settings);
    Ok(BackupResult {
        cancelled: false,
        path: dest.to_string_lossy().to_string(),
        servers_count,
        subscriptions_count,
        rules_count,
        theme: settings.ui.theme.clone(),
        server_layout: settings.ui.server_layout.clone(),
        language: settings.ui.language.clone(),
        safety_backup_path: None,
    })
}

pub fn apply_backup_from_path(
    mgr: &mut SettingsManager,
    src: &Path,
) -> Result<BackupResult, String> {
    let bytes = fs::read(src).map_err(|e| format!("Failed to read backup file: {}", e))?;
    let mut restored = parse_backup_bytes(&bytes)?;

    // Save an automatic pre-restore safety snapshot of the user's current settings first.
    let mut safety_path_str = None;
    if let Some(base_dir) = mgr.file_path.parent() {
        let backups_dir = base_dir.join("backups");
        let _ = fs::create_dir_all(&backups_dir);
        let snap = backups_dir.join(format!("settings.pre-restore-{}.json", unix_secs_now()));
        if let Ok(current_bytes) = serde_json::to_vec_pretty(&mgr.settings) {
            if write_file_safely(&snap, &current_bytes).is_ok() {
                safety_path_str = Some(snap.to_string_lossy().to_string());
            }
        }
    }

    // Preserve local bandwidth stats history (stored separately in stats.json)
    restored.stats = std::mem::take(&mut mgr.settings.stats);
    let (servers_count, subscriptions_count, rules_count) = count_settings_items(&restored);
    let theme = restored.ui.theme.clone();
    let server_layout = restored.ui.server_layout.clone();
    let language = restored.ui.language.clone();

    mgr.settings = restored;
    mgr.save()?;

    Ok(BackupResult {
        cancelled: false,
        path: src.to_string_lossy().to_string(),
        servers_count,
        subscriptions_count,
        rules_count,
        theme,
        server_layout,
        language,
        safety_backup_path: safety_path_str,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::settings::RoutingRule;
    use serde_json::json;

    #[test]
    fn backup_round_trips_full_settings_and_preserves_stats() {
        let tmp = std::env::temp_dir().join(format!("vxray_backup_test_{}", unix_secs_now()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();

        let mut mgr = SettingsManager::new_in_dir(tmp.clone());
        mgr.settings.ui.theme = "phthalo".to_string();
        mgr.settings.ui.server_layout = "list".to_string();
        mgr.settings.ui.language = "fa".to_string();
        mgr.settings.bypass_iran = false;
        mgr.settings.block_ads = true;
        mgr.settings.remote_dns = "https://9.9.9.9/dns-query".to_string();
        mgr.settings.subscriptions.push(json!({
            "name": "Main Sub",
            "url": "https://example.com/sub"
        }));
        mgr.settings.routing_rules.push(RoutingRule {
            id: "r1".to_string(),
            pattern: "example.org".to_string(),
            action: "direct".to_string(),
            kind: "domain".to_string(),
            enabled: true,
        });
        mgr.settings
            .servers
            .get_mut("manual")
            .unwrap()
            .servers
            .push(json!({"name": "DE-1", "link": "vless://test@1.2.3.4:443"}));
        mgr.save().unwrap();

        let backup_file = tmp.join("export.vxray");
        let exp = export_to_path(&mgr.settings, &backup_file, "2.3").unwrap();
        assert!(!exp.cancelled);
        assert_eq!(exp.servers_count, 1);
        assert_eq!(exp.subscriptions_count, 1);
        assert_eq!(exp.rules_count, 1);

        // Restore into a fresh manager with existing stats and different settings
        let tmp2 = tmp.join("restored_env");
        let mut mgr2 = SettingsManager::new_in_dir(tmp2);
        mgr2.settings.stats.insert(
            "vless://existing".to_string(),
            crate::core::settings::ServerStats {
                total_used: 42_000,
                ..Default::default()
            },
        );
        mgr2.settings.ui.theme = "dark".to_string();

        let imp = apply_backup_from_path(&mut mgr2, &backup_file).unwrap();
        assert_eq!(imp.theme, "phthalo");
        assert_eq!(imp.server_layout, "list");
        assert_eq!(imp.language, "fa");
        assert_eq!(imp.servers_count, 1);
        assert_eq!(imp.subscriptions_count, 1);
        assert_eq!(imp.rules_count, 1);
        assert!(imp.safety_backup_path.is_some());
        assert_eq!(mgr2.settings.remote_dns, "https://9.9.9.9/dns-query");
        assert!(mgr2.settings.block_ads);
        assert!(!mgr2.settings.bypass_iran);
        // Existing local stats preserved!
        assert_eq!(
            mgr2.settings
                .stats
                .get("vless://existing")
                .map(|s| s.total_used),
            Some(42_000)
        );

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn parse_backup_rejects_unrelated_or_future_version_json() {
        assert!(parse_backup_bytes(b"").is_err());
        assert!(parse_backup_bytes(b"not json").is_err());
        assert!(parse_backup_bytes(b"{}").is_err());
        assert!(parse_backup_bytes(br#"{"hello":"world"}"#).is_err());
        assert!(parse_backup_bytes(
            br#"{"format":"vxray-backup","version":99,"app_version":"9.0","exported_at_unix":0,"settings":{}}"#
        )
        .is_err());
        assert!(parse_backup_bytes(
            br#"{"format":"other-app","version":1,"settings":{}}"#
        )
        .is_err());
    }

    #[test]
    fn parse_backup_accepts_raw_settings_json_and_sanitizes_fields() {
        let raw = br#"{
            "bypass_iran": true,
            "core_choice": "invalid-core",
            "ui": {
                "theme": "nonexistent-theme",
                "server_layout": "mega-wide",
                "language": "xx"
            }
        }"#;
        let parsed = parse_backup_bytes(raw).unwrap();
        assert_eq!(parsed.core_choice, "auto");
        assert_eq!(parsed.ui.theme, "dark");
        assert_eq!(parsed.ui.server_layout, "comfortable");
        assert_eq!(parsed.ui.language, "en");
        assert!(parsed.servers.contains_key("manual"));
    }
}
