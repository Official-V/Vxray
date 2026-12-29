use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const STATS_FLUSH_INTERVAL: Duration = Duration::from_secs(15);
const MAX_DAILY_BACKUPS: usize = 7;
const MAX_CORRUPT_QUARANTINE: usize = 5;

#[derive(Clone, Serialize, Deserialize, Debug, Default)]
pub struct ServerStats {
    #[serde(default)]
    pub usage_history: Vec<(u64, u64)>, // Keeping for backwards compatibility
    #[serde(default)]
    pub daily_usage: std::collections::HashMap<String, u64>,
    #[serde(default)]
    pub hourly_usage: std::collections::HashMap<String, u64>,
    #[serde(default)]
    pub ping_history: Vec<u64>,
    #[serde(default)]
    pub total_used: u64,
    // The traffic stream reports up and down separately; total_used folds them together, so this
    // is the half that used to be discarded at the single call site that reads it.
    #[serde(default)]
    pub total_upload: u64,
}

const MAX_HOURLY_BUCKETS: usize = 336; // 14 days of hourly granularity

impl ServerStats {
    pub fn record_hourly(&mut self, hour_key: &str, bytes: u64) {
        if hour_key.is_empty() || bytes == 0 {
            return;
        }
        *self.hourly_usage.entry(hour_key.to_string()).or_insert(0) += bytes;
        if self.hourly_usage.len() > MAX_HOURLY_BUCKETS {
            let mut keys: Vec<String> = self.hourly_usage.keys().cloned().collect();
            keys.sort();
            let to_remove = keys.len().saturating_sub(MAX_HOURLY_BUCKETS);
            for old_key in keys.into_iter().take(to_remove) {
                self.hourly_usage.remove(&old_key);
            }
        }
    }
}

#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct ServerGroup {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub servers: Vec<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub upload: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub download: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expire: Option<u64>,
    #[serde(default = "default_true")]
    pub auto_update: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub update_interval: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub announcement: Option<String>,
}

impl Default for ServerGroup {
    fn default() -> Self {
        Self {
            name: String::new(),
            servers: Vec::new(),
            upload: None,
            download: None,
            total: None,
            expire: None,
            auto_update: true,
            update_interval: None,
            announcement: None,
        }
    }
}

fn default_true() -> bool {
    true
}

fn default_rule_kind() -> String {
    "domain".to_string()
}

#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct RoutingRule {
    // One malformed entry in the array used to fail the whole Settings parse, which resets
    // everything above to defaults -- subscriptions included -- on the next launch. Defaulting
    // the three keys drops only the broken row.
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub pattern: String,
    #[serde(default)]
    pub action: String, // "direct", "block", "proxy"
    /// "domain" or "process". A process rule matches sing-box's `process_name`, i.e.
    /// split tunneling per .exe; a domain rule is the ordinary domain/IP kind. The
    /// default keeps settings.json written before this field existed loading as domain
    /// rules, which is what every such rule actually was.
    #[serde(default = "default_rule_kind")]
    pub kind: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// Optional destination port or port range (e.g. "443" or "8000:8100") applied
    /// alongside the rule pattern. Pure port rules use kind == "port".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<String>,
}

impl Default for RoutingRule {
    fn default() -> Self {
        Self {
            id: String::new(),
            pattern: String::new(),
            action: String::new(),
            kind: default_rule_kind(),
            enabled: true,
            port: None,
        }
    }
}

// Google DoH, not Cloudflare: 1.1.1.1 is intercepted by Iranian ISPs (see
// config::sanitize_remote_dns) so it must never be the shipped default.
fn default_remote_dns() -> String {
    "https://8.8.8.8/dns-query".to_string()
}

fn default_local_dns() -> String {
    "local".to_string()
}

fn default_core() -> String {
    "auto".to_string()
}

fn default_language() -> String {
    "en".to_string()
}

// The stylesheet keys the whole palette off html[data-theme], so the persisted value is
// just that attribute. Anything stored before the toggle existed has no field and lands
// here on "dark", which is what the app already looked like.
fn default_theme() -> String {
    "dark".to_string()
}

#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct UiState {
    #[serde(default)]
    pub last_selected: Option<String>,
    #[serde(default)]
    pub tun_enabled: bool,
    #[serde(default = "default_language")]
    pub language: String,
    #[serde(default)]
    pub auto_reconnect: bool,
    #[serde(default)]
    pub auto_start: bool,
    #[serde(default)]
    pub start_minimized: bool,
    #[serde(default = "default_true")]
    pub live_ping_enabled: bool,
    #[serde(default)]
    pub last_connection_link: Option<String>,
    #[serde(default)]
    pub last_connection_tun: bool,
    #[serde(default)]
    pub pinned_subscriptions: Vec<String>,
    #[serde(default)]
    pub subscription_order: Vec<String>,
    #[serde(default = "default_true")]
    pub auto_update_subs: bool,
    #[serde(default = "default_theme")]
    pub theme: String,
}

impl Default for UiState {
    fn default() -> Self {
        Self {
            last_selected: None,
            tun_enabled: false,
            language: default_language(),
            auto_reconnect: false,
            auto_start: false,
            start_minimized: false,
            live_ping_enabled: true,
            last_connection_link: None,
            last_connection_tun: false,
            pinned_subscriptions: vec![],
            subscription_order: vec![],
            auto_update_subs: true,
            theme: default_theme(),
        }
    }
}

fn default_manual_servers() -> std::collections::HashMap<String, ServerGroup> {
    let mut servers = std::collections::HashMap::new();
    servers.insert(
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
    servers
}

#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct Settings {
    /// Stored on disk in `stats.json` so high-frequency traffic/ping ticks never rewrite
    /// `settings.json`. Still deserialized on read so legacy single-file configs migrate cleanly.
    #[serde(default, skip_serializing)]
    pub stats: std::collections::HashMap<String, ServerStats>,
    #[serde(default)]
    pub routing_rules: Vec<RoutingRule>,
    #[serde(default = "default_true")]
    pub bypass_iran: bool,
    #[serde(default = "default_true")]
    pub bypass_lan: bool,
    #[serde(default)]
    pub block_ads: bool,
    // Inverts the default route: everything goes direct and only rules with the
    // "proxy" action use the VPN. Without it there is no way to say "I only want the
    // VPN for this one site".
    #[serde(default)]
    pub proxy_only_mode: bool,
    #[serde(default = "default_remote_dns")]
    pub remote_dns: String,
    #[serde(default = "default_local_dns")]
    pub local_dns: String,
    #[serde(default)]
    pub tls_fragment: bool,
    // strict_route installs WFP filters that force every destination not listed in the TUN's
    // route_exclude_address back into the tunnel. It did exactly that to the main core's own
    // connection to the tunnel server: the adapter reported internet access while nothing proxied
    // could load. Off is the shape 2.0.1 shipped and the one v2rayN's template ships; on stays
    // selectable now that the server addresses are excluded, it is just not the default.
    #[serde(default)]
    pub strict_route: bool,
    #[serde(default = "default_core")]
    pub core_choice: String,
    #[serde(default)]
    pub subscriptions: Vec<Value>,
    #[serde(default = "default_manual_servers")]
    pub servers: std::collections::HashMap<String, ServerGroup>,
    #[serde(default)]
    pub ui: UiState,
    // Local mixed HTTP/SOCKS listener port. Default stays 2080 so existing setups and
    // NSIS proxy-reset checks keep working; runtime picks a free fallback if occupied.
    #[serde(default = "default_local_port")]
    pub local_port: u16,
    #[serde(default = "default_clash_port")]
    pub clash_api_port: u16,
    /// Opt-in global override to disable TLS certificate verification. Off by default:
    /// links must explicitly carry allowInsecure=1 / insecure=1 unless this is enabled.
    #[serde(default)]
    pub allow_insecure_tls: bool,
    /// "block" (drop IPv6 cleanly inside TUN so nothing leaks), "tunnel" (route IPv6 via proxy),
    /// or "auto" (IPv4-preferred dual stack).
    #[serde(default = "default_ipv6_mode")]
    pub ipv6_mode: String,
    /// "mixed" (system TCP + gVisor UDP) is the fast default; "system" and "gvisor" selectable.
    #[serde(default = "default_tun_stack")]
    pub tun_stack: String,
    #[serde(default = "default_tun_mtu")]
    pub tun_mtu: u16,
    #[serde(default)]
    pub fakeip_enabled: bool,
    /// Reject UDP/443 (QUIC) so clients fall back to TCP where QUIC is throttled/stalled.
    #[serde(default)]
    pub block_quic: bool,
    /// Bind mixed-in on 0.0.0.0 so LAN devices can use this machine's proxy.
    #[serde(default)]
    pub allow_lan: bool,
    /// Automatically switch to the fastest healthy node on repeated core/proxy failure.
    #[serde(default)]
    pub auto_failover: bool,
    #[serde(default = "default_fragment_length")]
    pub fragment_length: String,
    #[serde(default = "default_fragment_interval")]
    pub fragment_interval: String,
}

pub fn default_local_port() -> u16 {
    2080
}
pub fn default_clash_port() -> u16 {
    9090
}
fn default_ipv6_mode() -> String {
    "block".to_string()
}
fn default_tun_stack() -> String {
    "mixed".to_string()
}
fn default_tun_mtu() -> u16 {
    1500
}
fn default_fragment_length() -> String {
    "10-20".to_string()
}
fn default_fragment_interval() -> String {
    "10-20".to_string()
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            stats: std::collections::HashMap::new(),
            routing_rules: vec![],
            bypass_iran: true,
            bypass_lan: true,
            block_ads: false,
            proxy_only_mode: false,
            remote_dns: default_remote_dns(),
            local_dns: "local".to_string(),
            tls_fragment: false,
            strict_route: false,
            core_choice: "auto".to_string(),
            subscriptions: vec![],
            servers: default_manual_servers(),
            ui: UiState::default(),
            local_port: default_local_port(),
            clash_api_port: default_clash_port(),
            allow_insecure_tls: false,
            ipv6_mode: default_ipv6_mode(),
            tun_stack: default_tun_stack(),
            tun_mtu: default_tun_mtu(),
            fakeip_enabled: false,
            block_quic: false,
            allow_lan: false,
            auto_failover: false,
            fragment_length: default_fragment_length(),
            fragment_interval: default_fragment_interval(),
        }
    }
}

impl Settings {
    /// Collapses the process rules to one entry per image name.
    ///
    /// sing-box is first-match-wins, so a second rule for the same application never applied --
    /// it sat beneath the first one and the toggle above it read as broken, which is how a user
    /// ends up with one app listed under both Bypass and Proxy. The rule actually in force is the
    /// first *enabled* one for that image (a disabled rule is not emitted at all), falling back to
    /// the first one when none of them is enabled, so dropping the rest changes no routing.
    /// Returns whether anything was removed, so the caller can persist the repair.
    pub fn reconcile_process_rules(&mut self) -> bool {
        let mut first_enabled = std::collections::HashMap::<String, usize>::new();
        let mut first_any = std::collections::HashMap::<String, usize>::new();
        for (i, rule) in self.routing_rules.iter().enumerate() {
            if rule.kind != "process" {
                continue;
            }
            let image = rule
                .pattern
                .rsplit(['\\', '/'])
                .next()
                .unwrap_or(&rule.pattern)
                .to_ascii_lowercase();
            first_any.entry(image.clone()).or_insert(i);
            if rule.enabled {
                first_enabled.entry(image).or_insert(i);
            }
        }

        // One surviving index per image: the first enabled rule is the one actually in force,
        // because a disabled rule is never written into the core's config; only when none of a
        // image's rules is enabled does the first one stand in for the group.
        let keep: std::collections::HashSet<usize> = first_any
            .keys()
            .map(|image| {
                first_enabled
                    .get(image)
                    .copied()
                    .unwrap_or(first_any[image])
            })
            .collect();

        let before = self.routing_rules.len();
        let mut kept = Vec::with_capacity(keep.len());
        for (i, rule) in self.routing_rules.drain(..).enumerate() {
            if rule.kind != "process" || keep.contains(&i) {
                kept.push(rule);
            }
        }
        self.routing_rules = kept;
        self.routing_rules.len() != before
    }
}

#[derive(Debug)]
struct PersistenceState {
    stats_dirty: bool,
    last_stats_flush: Instant,
    last_snapshot_sig: String,
}

impl Default for PersistenceState {
    fn default() -> Self {
        Self {
            stats_dirty: false,
            last_stats_flush: Instant::now(),
            last_snapshot_sig: String::new(),
        }
    }
}

pub struct SettingsManager {
    pub file_path: PathBuf,
    pub stats_path: PathBuf,
    pub settings: Settings,
    persistence: Mutex<PersistenceState>,
}

fn strip_bom_and_nul(bytes: &[u8]) -> &[u8] {
    let mut s = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    // NTFS crashes before cluster commit can leave trailing NULs or whitespace.
    while let Some((&last, rest)) = s.split_last() {
        if last == 0 || last.is_ascii_whitespace() {
            s = rest;
        } else {
            break;
        }
    }
    while let Some((&first, rest)) = s.split_first() {
        if first == 0 || first.is_ascii_whitespace() {
            s = rest;
        } else {
            break;
        }
    }
    s
}

fn parse_settings_bytes(bytes: &[u8]) -> Result<Settings, String> {
    let trimmed = strip_bom_and_nul(bytes);
    if trimmed.is_empty() {
        return Err("empty settings file".to_string());
    }
    let mut parsed: Settings = serde_json::from_slice(trimmed).map_err(|e| e.to_string())?;
    if !parsed.servers.contains_key("manual") {
        parsed.servers.insert(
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
    Ok(parsed)
}

fn parse_stats_bytes(
    bytes: &[u8],
) -> Result<std::collections::HashMap<String, ServerStats>, String> {
    let trimmed = strip_bom_and_nul(bytes);
    if trimmed.is_empty() {
        return Err("empty stats file".to_string());
    }
    serde_json::from_slice(trimmed).map_err(|e| e.to_string())
}

fn atomic_write_flushed(target: &Path, data: &[u8]) -> Result<(), String> {
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("Failed to create directory: {}", e))?;
    }
    let file_name = target
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("data.json");
    let tmp = target.with_file_name(format!("{}.tmp", file_name));

    {
        let mut f = File::create(&tmp).map_err(|e| format!("Failed to create temp file: {}", e))?;
        f.write_all(data)
            .map_err(|e| format!("Failed to write temp file: {}", e))?;
        f.flush()
            .map_err(|e| format!("Failed to flush temp file: {}", e))?;
        // Force physical flush before rename so a BSOD/power loss cannot leave zeroed clusters.
        f.sync_all()
            .map_err(|e| format!("Failed to sync temp file: {}", e))?;
    }

    // Retry rename briefly in case AV scanners (ESET/Defender) hold a transient scan handle.
    let mut last_err = None;
    for attempt in 0..8 {
        match fs::rename(&tmp, target) {
            Ok(()) => return Ok(()),
            Err(e) => {
                last_err = Some(e);
                if attempt < 7 {
                    std::thread::sleep(Duration::from_millis(25));
                }
            }
        }
    }

    let _ = fs::remove_file(&tmp);
    Err(format!(
        "Failed to save {}: {}",
        target.display(),
        last_err.map(|e| e.to_string()).unwrap_or_default()
    ))
}

fn backup_path(target: &Path, gen: u8) -> PathBuf {
    let file_name = target
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("settings.json");
    if gen == 1 {
        target.with_file_name(format!("{}.bak", file_name))
    } else {
        target.with_file_name(format!("{}.bak{}", file_name, gen))
    }
}

fn rotate_valid_backups(target: &Path, is_valid: &dyn Fn(&[u8]) -> bool) {
    let Ok(existing) = fs::read(target) else {
        return;
    };
    if !is_valid(&existing) {
        return;
    }

    let bak1 = backup_path(target, 1);
    let bak2 = backup_path(target, 2);

    if let Ok(existing_bak1) = fs::read(&bak1) {
        if existing_bak1 == existing {
            return;
        }
        if is_valid(&existing_bak1) {
            let _ = atomic_write_flushed(&bak2, &existing_bak1);
        }
    }
    let _ = atomic_write_flushed(&bak1, &existing);
}

fn unix_secs_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn epoch_day_ymd() -> String {
    // Howard Hinnant civil-from-days algorithm in UTC; avoids external date crates.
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

fn has_meaningful_user_data(s: &Settings) -> bool {
    !s.subscriptions.is_empty()
        || !s.routing_rules.is_empty()
        || s.servers
            .iter()
            .any(|(k, g)| k != "manual" || !g.servers.is_empty())
}

fn prune_matching_files(dir: &Path, prefix: &str, max_keep: usize) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut matches: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.is_file()
                && p.file_name()
                    .and_then(|n| n.to_str())
                    .map(|n| n.starts_with(prefix) && n.ends_with(".json"))
                    .unwrap_or(false)
        })
        .collect();
    matches.sort();
    if matches.len() > max_keep {
        for old in &matches[..matches.len() - max_keep] {
            let _ = fs::remove_file(old);
        }
    }
}

fn quarantine_corrupt_file(path: &Path, backups_dir: &Path) {
    let Ok(bytes) = fs::read(path) else {
        return;
    };
    if bytes.is_empty() {
        return;
    }
    let _ = fs::create_dir_all(backups_dir);
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let dst = backups_dir.join(format!("settings.corrupt-{}.json", stamp));
    let _ = fs::write(&dst, &bytes);
    prune_matching_files(backups_dir, "settings.corrupt-", MAX_CORRUPT_QUARANTINE);
}

impl SettingsManager {
    pub fn new() -> Self {
        let mut custom_dir = None;
        let args: Vec<String> = std::env::args().collect();
        if let Some(idx) = args.iter().position(|a| a == "--config-dir") {
            if idx + 1 < args.len() {
                custom_dir = Some(std::path::PathBuf::from(&args[idx + 1]));
            }
        }

        let base_dir = custom_dir.unwrap_or_else(|| {
            let mut p = dirs::config_dir().unwrap_or_else(|| {
                std::env::current_exe()
                    .unwrap_or_default()
                    .parent()
                    .unwrap()
                    .to_path_buf()
            });
            p.push("Vxray");
            p
        });

        Self::new_in_dir(base_dir)
    }

    pub fn new_in_dir(base_dir: PathBuf) -> Self {
        let _ = fs::create_dir_all(&base_dir);
        let file_path = base_dir.join("settings.json");
        let stats_path = base_dir.join("stats.json");
        let backups_dir = base_dir.join("backups");

        let mut recovered = false;
        let mut primary_failed = false;

        let mut settings = if file_path.exists() {
            match fs::read(&file_path) {
                Ok(bytes) => match parse_settings_bytes(&bytes) {
                    Ok(s) => Some(s),
                    Err(e) => {
                        eprintln!(
                            "settings.json at {} was unreadable ({}); quarantining and checking backups",
                            file_path.display(),
                            e
                        );
                        quarantine_corrupt_file(&file_path, &backups_dir);
                        primary_failed = true;
                        None
                    }
                },
                Err(e) => {
                    eprintln!(
                        "Failed to read settings.json at {} ({}); checking backups",
                        file_path.display(),
                        e
                    );
                    primary_failed = true;
                    None
                }
            }
        } else {
            None
        };

        // Try .bak, .bak2, then rolling daily snapshots in backups/.
        if settings.is_none() {
            let mut candidates = vec![backup_path(&file_path, 1), backup_path(&file_path, 2)];
            if let Ok(entries) = fs::read_dir(&backups_dir) {
                let mut snaps: Vec<PathBuf> = entries
                    .flatten()
                    .map(|e| e.path())
                    .filter(|p| {
                        p.is_file()
                            && p.file_name()
                                .and_then(|n| n.to_str())
                                .map(|n| n.starts_with("settings-") && n.ends_with(".json"))
                                .unwrap_or(false)
                    })
                    .collect();
                // Prefer the most recent daily snapshot first.
                snaps.sort();
                snaps.reverse();
                candidates.extend(snaps);
            }

            for cand in candidates {
                if let Ok(bytes) = fs::read(&cand) {
                    if let Ok(s) = parse_settings_bytes(&bytes) {
                        eprintln!("Recovered Vxray settings from {}", cand.display());
                        settings = Some(s);
                        recovered = true;
                        break;
                    }
                }
            }

            if settings.is_none() && primary_failed {
                eprintln!(
                    "No valid backup found alongside corrupted settings.json; starting with defaults \
                     (corrupt copy preserved in {})",
                    backups_dir.display()
                );
            }
        }

        let mut settings = settings.unwrap_or_default();

        // Load separate stats.json (with .bak/.bak2 fallback), preserving any legacy
        // stats embedded inside an older settings.json on first upgrade.
        let mut legacy_stats = std::mem::take(&mut settings.stats);
        let mut loaded_stats = None;
        for cand in [
            stats_path.clone(),
            backup_path(&stats_path, 1),
            backup_path(&stats_path, 2),
        ] {
            if let Ok(bytes) = fs::read(&cand) {
                if let Ok(st) = parse_stats_bytes(&bytes) {
                    loaded_stats = Some(st);
                    break;
                }
            }
        }
        let need_stats_migration = loaded_stats.is_none() && !legacy_stats.is_empty();
        if let Some(mut st) = loaded_stats {
            for (k, v) in legacy_stats.drain() {
                st.entry(k).or_insert(v);
            }
            settings.stats = st;
        } else {
            settings.stats = legacy_stats;
        }

        let rules_repaired = settings.reconcile_process_rules();

        let mgr = Self {
            file_path,
            stats_path,
            settings,
            persistence: Mutex::new(PersistenceState::default()),
        };

        // Run before anything else reads the rules, using atomic flushed save so startup
        // repair or backup restoration is itself crash-safe.
        if rules_repaired || recovered {
            let _ = mgr.save();
        }
        if need_stats_migration {
            let _ = mgr.save_stats();
        }

        mgr
    }

    fn maybe_save_daily_snapshot(&self, json_bytes: &[u8]) {
        if !has_meaningful_user_data(&self.settings) {
            return;
        }
        let server_count: usize = self
            .settings
            .servers
            .values()
            .map(|g| g.servers.len())
            .sum();
        let day = epoch_day_ymd();
        let sig = format!(
            "{}:{}:{}:{}:{}",
            day,
            self.settings.subscriptions.len(),
            self.settings.servers.len(),
            server_count,
            self.settings.routing_rules.len()
        );

        {
            let mut p = crate::core::lock_unpoisoned(&self.persistence);
            if p.last_snapshot_sig == sig {
                return;
            }
            p.last_snapshot_sig = sig;
        }

        if let Some(base_dir) = self.file_path.parent() {
            let backups_dir = base_dir.join("backups");
            let snap_path = backups_dir.join(format!("settings-{}.json", day));
            let _ = atomic_write_flushed(&snap_path, json_bytes);
            prune_matching_files(&backups_dir, "settings-", MAX_DAILY_BACKUPS);
        }
    }

    /// Writes `settings.json` atomically via a flushed temp file after rotating verified backups.
    pub fn save(&self) -> Result<(), String> {
        let content = serde_json::to_string_pretty(&self.settings)
            .map_err(|e| format!("Serialization error: {}", e))?;
        let bytes = content.as_bytes();
        // Verify round-trip before touching disk backups or live config.
        parse_settings_bytes(bytes).map_err(|e| format!("Settings self-check failed: {}", e))?;

        rotate_valid_backups(&self.file_path, &|b| parse_settings_bytes(b).is_ok());
        atomic_write_flushed(&self.file_path, bytes)?;
        self.maybe_save_daily_snapshot(bytes);
        Ok(())
    }

    /// Writes `stats.json` atomically via a flushed temp file.
    pub fn save_stats(&self) -> Result<(), String> {
        let content = serde_json::to_string(&self.settings.stats)
            .map_err(|e| format!("Stats serialization error: {}", e))?;
        let bytes = content.as_bytes();
        rotate_valid_backups(&self.stats_path, &|b| parse_stats_bytes(b).is_ok());
        atomic_write_flushed(&self.stats_path, bytes)?;
        if let Ok(mut p) = self.persistence.lock() {
            p.stats_dirty = false;
            p.last_stats_flush = Instant::now();
        }
        Ok(())
    }

    /// Records that in-memory stats changed and flushes to `stats.json` at most once per
    /// `STATS_FLUSH_INTERVAL`, keeping `settings.json` completely untouched during live traffic.
    pub fn mark_stats_dirty_and_maybe_save(&self) {
        let should_flush = {
            let mut p = crate::core::lock_unpoisoned(&self.persistence);
            p.stats_dirty = true;
            p.last_stats_flush.elapsed() >= STATS_FLUSH_INTERVAL
        };
        if should_flush {
            let _ = self.save_stats();
        }
    }

    pub fn flush_stats_if_dirty(&self) {
        let dirty = self
            .persistence
            .lock()
            .map(|p| p.stats_dirty)
            .unwrap_or(false);
        if dirty {
            let _ = self.save_stats();
        }
    }

    pub fn get_server_groups(&self) -> Value {
        json!({
            "groups": &self.settings.servers,
            "pinned": &self.settings.ui.pinned_subscriptions,
            "order": &self.settings.ui.subscription_order,
        })
    }

    pub fn toggle_pin_subscription(&mut self, group_key: &str) -> Vec<String> {
        if self
            .settings
            .ui
            .pinned_subscriptions
            .contains(&group_key.to_string())
        {
            self.settings
                .ui
                .pinned_subscriptions
                .retain(|k| k != group_key);
        } else {
            self.settings
                .ui
                .pinned_subscriptions
                .push(group_key.to_string());
        }
        let _ = self.save();
        self.settings.ui.pinned_subscriptions.clone()
    }

    pub fn save_subscription_order(&mut self, order: Vec<String>) {
        self.settings.ui.subscription_order = order;
        let _ = self.save();
    }

    pub fn set_server_groups(&mut self, groups: std::collections::HashMap<String, ServerGroup>) {
        self.settings.servers = groups;
        let _ = self.save();
    }

    pub fn add_manual_server(&mut self, link: String, remark: String) {
        if !self.settings.servers.contains_key("manual") {
            self.settings.servers.insert(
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
        if let Some(group) = self.settings.servers.get_mut("manual") {
            let server_obj = json!({
                "link": link,
                "remark": remark,
            });
            group.servers.push(server_obj);
            let _ = self.save();
        }
    }

    pub fn get_subscriptions(&self) -> Value {
        let mut list = Vec::new();
        for (url, group) in &self.settings.servers {
            if url == "manual" {
                continue;
            }
            let is_pinned = self.settings.ui.pinned_subscriptions.contains(url);
            let mut stats = self.settings.stats.get(url).cloned().unwrap_or_default();

            let mut all_pings = Vec::new();
            for server in &group.servers {
                if let Some(link) = server.get("link").and_then(|v| v.as_str()) {
                    if let Some(server_stat) = self.settings.stats.get(link) {
                        all_pings.extend(server_stat.ping_history.clone());
                    }
                }
            }
            if !all_pings.is_empty() {
                stats.ping_history = all_pings;
            }

            list.push(json!({
                "url": url,
                "name": group.name,
                "servers_count": group.servers.len(),
                "upload": group.upload,
                "download": group.download,
                "total": group.total,
                "expire": group.expire,
                "auto_update": group.auto_update,
                "update_interval": group.update_interval.unwrap_or(24),
                "pinned": is_pinned,
                "stats": stats,
                "announcement": &group.announcement,
            }));
        }
        json!(list)
    }

    pub fn add_subscription(&mut self, url: String) {
        let trimmed = url.trim().to_string();
        if trimmed.is_empty() {
            return;
        }
        let exists = self
            .settings
            .subscriptions
            .iter()
            .any(|s| s.get("url").and_then(|v| v.as_str()) == Some(trimmed.as_str()));
        if !exists {
            self.settings.subscriptions.push(json!({"url": trimmed}));
            let _ = self.save();
        }
    }

    pub fn delete_subscription(&mut self, group_key: &str) {
        // Remove from subscriptions list
        self.settings.subscriptions.retain(|sub| {
            if let Some(url) = sub.get("url").and_then(|v| v.as_str()) {
                url != group_key
            } else {
                true
            }
        });
        // Remove server group
        self.settings.servers.remove(group_key);

        // Drop every other place the url is still referenced, otherwise pins, ordering and
        // stats keep pointing at a group that no longer exists. Same fields
        // edit_subscription migrates when a url changes.
        self.settings
            .ui
            .pinned_subscriptions
            .retain(|p| p != group_key);
        self.settings
            .ui
            .subscription_order
            .retain(|o| o != group_key);
        self.settings.stats.remove(group_key);

        let _ = self.save();
        let _ = self.save_stats();
    }

    pub fn update_ui_state(&mut self, last_selected: Option<String>, tun_enabled: Option<bool>) {
        if let Some(ls) = last_selected {
            self.settings.ui.last_selected = Some(ls);
        }
        if let Some(te) = tun_enabled {
            self.settings.ui.tun_enabled = te;
        }
        let _ = self.save();
    }
}

impl Default for SettingsManager {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app_rule(id: &str, path: &str, action: &str, enabled: bool) -> RoutingRule {
        RoutingRule {
            id: id.into(),
            pattern: path.into(),
            action: action.into(),
            kind: "process".into(),
            enabled,
            port: None,
        }
    }

    fn domain_rule(id: &str) -> RoutingRule {
        RoutingRule {
            id: id.into(),
            pattern: "example.com".into(),
            action: "direct".into(),
            kind: "domain".into(),
            enabled: true,
            port: None,
        }
    }

    #[test]
    fn legacy_v22_settings_without_new_fields_loads_with_safe_defaults() {
        let legacy = json!({
            "remote_dns": "https://8.8.8.8/dns-query",
            "local_dns": "local",
            "tls_fragment": false,
            "strict_route": false,
            "core_choice": "auto",
            "routing_rules": [{"id":"r1","pattern":"Discord.exe","action":"bypass","kind":"process","enabled":true}],
            "ui": {"language": "fa", "tun_enabled": true}
        });
        let s: Settings = serde_json::from_value(legacy).unwrap();
        assert_eq!(s.ui.language, "fa");
        assert!(s.ui.tun_enabled);
        assert_eq!(s.local_port, 2080);
        assert_eq!(s.clash_api_port, 9090);
        assert!(!s.allow_insecure_tls);
        assert_eq!(s.ipv6_mode, "block");
        assert_eq!(s.tun_stack, "mixed");
        assert_eq!(s.tun_mtu, 1500);
        assert!(!s.fakeip_enabled);
        assert!(!s.block_quic);
        assert!(!s.allow_lan);
        assert_eq!(s.routing_rules[0].port, None);
    }

    fn settings_with(rules: Vec<RoutingRule>) -> Settings {
        Settings {
            routing_rules: rules,
            ..Default::default()
        }
    }

    #[test]
    fn reconcile_keeps_one_rule_per_application() {
        // The exact shape the user ended up with: the same Discord binary under both Bypass and
        // Proxy, both enabled. Bypass came first, so it is the rule that is actually in force.
        let mut s = settings_with(vec![
            app_rule("1", "C:\\AppData\\Discord.exe", "bypass", true),
            app_rule("2", "C:\\AppData\\Discord.exe", "proxy", true),
        ]);

        assert!(s.reconcile_process_rules());
        assert_eq!(s.routing_rules.len(), 1);
        assert_eq!(s.routing_rules[0].id, "1");
        assert_eq!(s.routing_rules[0].action, "bypass");
    }

    #[test]
    fn reconcile_matches_image_name_not_full_path() {
        // sing-box keys a process rule on the bare image name, so these two are the same
        // application written two ways and must collapse -- casing included.
        let mut s = settings_with(vec![
            app_rule("1", "C:\\Users\\me\\Spotify.exe", "bypass", true),
            app_rule("2", "D:\\spotify.exe", "proxy", true),
        ]);

        assert!(s.reconcile_process_rules());
        assert_eq!(s.routing_rules.len(), 1);
        assert_eq!(s.routing_rules[0].id, "1");
    }

    #[test]
    fn reconcile_prefers_the_enabled_rule() {
        // A disabled rule is not emitted, so it is not in force: dropping the enabled copy beneath
        // it would change the routing, not just tidy it up.
        let mut s = settings_with(vec![
            app_rule("1", "Telegram.exe", "bypass", false),
            app_rule("2", "Telegram.exe", "proxy", true),
        ]);

        assert!(s.reconcile_process_rules());
        assert_eq!(s.routing_rules.len(), 1);
        assert_eq!(s.routing_rules[0].id, "2");
        assert!(s.routing_rules[0].enabled);
    }

    #[test]
    fn reconcile_leaves_domain_rules_alone() {
        // Domains are not keyed on an image name, so duplicates there are a user's deliberate
        // choice and none of this function's business.
        let mut s = settings_with(vec![
            app_rule("1", "Spotify.exe", "bypass", true),
            app_rule("2", "Spotify.exe", "proxy", true),
            domain_rule("3"),
            domain_rule("4"), // same pattern as 3 -- a process dedup would have eaten it
        ]);

        assert!(s.reconcile_process_rules());
        assert_eq!(s.routing_rules.len(), 3);
        assert_eq!(
            s.routing_rules
                .iter()
                .filter(|r| r.kind == "domain")
                .count(),
            2
        );
        assert_eq!(s.routing_rules[0].id, "1");
    }

    #[test]
    fn reconcile_reports_nothing_to_do_when_clean() {
        let mut s = settings_with(vec![
            app_rule("1", "Spotify.exe", "bypass", true),
            app_rule("2", "Discord.exe", "bypass", true),
        ]);

        assert!(!s.reconcile_process_rules());
        assert_eq!(s.routing_rules.len(), 2);
    }

    #[test]
    fn corrupt_settings_recovers_from_backup_and_quarantines() {
        let dir = std::env::temp_dir().join(format!("vxray_test_recover_{}", unix_secs_now()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let mut mgr = SettingsManager::new_in_dir(dir.clone());
        mgr.add_subscription("https://example.com/sub".into());
        mgr.add_manual_server("vless://uuid@example.com:443#Test".into(), "Test".into());
        mgr.settings.ui.auto_start = true;
        mgr.save().unwrap();
        // Second save ensures .bak holds the populated snapshot too
        mgr.settings.ui.start_minimized = true;
        mgr.save().unwrap();

        // Simulate BSOD corrupting primary settings.json with NUL bytes / truncated JSON
        fs::write(dir.join("settings.json"), b"\0\0\0{\"ui\":{\"auto_").unwrap();

        let recovered = SettingsManager::new_in_dir(dir.clone());
        assert!(recovered.settings.ui.auto_start);
        assert!(recovered.settings.servers.contains_key("manual"));
        assert_eq!(recovered.settings.servers["manual"].servers.len(), 1);
        assert_eq!(recovered.settings.subscriptions.len(), 1);

        // Corrupt copy must be quarantined rather than silently discarded
        let backups_dir = dir.join("backups");
        let corrupt_files: Vec<_> = fs::read_dir(&backups_dir)
            .unwrap()
            .flatten()
            .filter(|e| {
                e.file_name()
                    .to_string_lossy()
                    .starts_with("settings.corrupt-")
            })
            .collect();
        assert!(!corrupt_files.is_empty());

        // Primary settings.json should also now be restored cleanly on disk
        let disk_bytes = fs::read(dir.join("settings.json")).unwrap();
        assert!(parse_settings_bytes(&disk_bytes).is_ok());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn corrupt_primary_and_bak_falls_back_to_daily_snapshot() {
        let dir = std::env::temp_dir().join(format!("vxray_test_snap_{}", unix_secs_now()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let mut mgr = SettingsManager::new_in_dir(dir.clone());
        mgr.add_manual_server("vless://uuid@example.com:443#Snap".into(), "Snap".into());

        // Wipe primary and both .bak/.bak2 files cleanly, leaving only daily backup
        fs::write(dir.join("settings.json"), b"").unwrap();
        fs::write(dir.join("settings.json.bak"), b"corrupt").unwrap();
        let _ = fs::remove_file(dir.join("settings.json.bak2"));

        let recovered = SettingsManager::new_in_dir(dir.clone());
        assert_eq!(recovered.settings.servers["manual"].servers.len(), 1);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn stats_separate_from_settings_and_migrate_from_legacy() {
        let dir = std::env::temp_dir().join(format!("vxray_test_stats_{}", unix_secs_now()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        // Simulate legacy single-file settings.json containing embedded stats + missing newer UI keys
        let legacy = json!({
            "stats": {
                "vless://node": {
                    "total_used": 4096,
                    "total_upload": 1024,
                    "ping_history": [120]
                }
            },
            "servers": {
                "manual": { "name": "Manually Added", "servers": [{"link": "vless://node", "remark": "Node"}] }
            },
            "ui": {
                "tun_enabled": true
            }
        });
        fs::write(dir.join("settings.json"), legacy.to_string()).unwrap();

        let mgr = SettingsManager::new_in_dir(dir.clone());
        assert!(mgr.settings.ui.tun_enabled);
        assert_eq!(mgr.settings.stats["vless://node"].total_used, 4096);
        assert_eq!(mgr.settings.stats["vless://node"].total_upload, 1024);
        assert!(
            dir.join("stats.json").exists(),
            "stats must migrate into stats.json"
        );

        // Saving settings.json must NOT re-embed stats in settings.json
        mgr.save().unwrap();
        let raw_settings = fs::read_to_string(dir.join("settings.json")).unwrap();
        assert!(!raw_settings.contains("\"stats\""));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn hourly_usage_accumulates_and_prunes_oldest_buckets() {
        let mut stats = ServerStats::default();
        for i in 0..350 {
            let day = 1 + (i / 24);
            let hour = i % 24;
            let key = format!("2026-12-{:02} {:02}:00", day, hour);
            stats.record_hourly(&key, 1024);
        }
        assert_eq!(stats.hourly_usage.len(), MAX_HOURLY_BUCKETS);
        assert!(!stats.hourly_usage.contains_key("2026-12-01 00:00"));
        assert_eq!(stats.hourly_usage.get("2026-12-15 13:00"), Some(&1024));
        stats.record_hourly("2026-12-15 13:00", 512);
        assert_eq!(stats.hourly_usage.get("2026-12-15 13:00"), Some(&1536));
    }
}
