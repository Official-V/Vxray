use serde_json::{json, Value};
use std::path::{Path, PathBuf};

use super::geo_fallback::{ad_domains, iran_domains, iran_ip_cidrs};
use super::network::is_ip_or_cidr;
use crate::core::settings::{RoutingRule, Settings};

/// Directory where the user-initiated "Update Geo Rules" action stores downloaded `.srs` files.
/// User-updated rules take precedence over bundled binaries in `<app>/bin/`.
pub fn user_rule_sets_dir() -> Option<PathBuf> {
    dirs::config_dir().map(|d| d.join("Vxray").join("data").join("rule_sets"))
}

fn normalize_rule_set_path(p: PathBuf) -> PathBuf {
    let resolved = p.canonicalize().unwrap_or(p);
    let s = resolved.to_string_lossy();
    if let Some(stripped) = s.strip_prefix(r"\\?\") {
        PathBuf::from(stripped)
    } else {
        resolved
    }
}

pub fn resolve_rule_set_path(tag: &str, bin_dir: Option<&Path>) -> Option<PathBuf> {
    let fname = format!("{}.srs", tag);
    if let Some(dir) = user_rule_sets_dir() {
        let p = dir.join(&fname);
        if p.is_file() {
            return Some(normalize_rule_set_path(p));
        }
    }
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(b) = bin_dir {
        candidates.push(b.join(&fname));
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(parent) = exe.parent() {
            candidates.push(parent.join("bin").join(&fname));
            candidates.push(parent.join("_up_").join("bin").join(&fname));
            candidates.push(parent.join(&fname));
        }
    }
    candidates.push(PathBuf::from("bin").join(&fname));
    candidates.push(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../bin")
            .join(&fname),
    );
    candidates
        .into_iter()
        .find(|p| p.is_file())
        .map(normalize_rule_set_path)
}

pub fn has_rule_set(tag: &str) -> bool {
    resolve_rule_set_path(tag, None).is_some()
}

/// Builds modern sing-box local binary `.srs` rule_set definitions for enabled presets.
pub fn build_singbox_rule_sets(settings: &Settings) -> Vec<Value> {
    let mut specs: Vec<(&str, bool)> = vec![
        ("geosite-ir", settings.bypass_iran),
        ("geoip-ir", settings.bypass_iran),
        ("geosite-category-ads-all", settings.block_ads),
    ];
    // Include any explicitly referenced rule_set tags from custom rules (e.g. geosite-ads).
    for r in &settings.routing_rules {
        if !r.enabled {
            continue;
        }
        if let Some(tag) = r.kind.strip_prefix("rule_set:") {
            if !tag.is_empty() {
                specs.push(("custom", true));
                let _ = tag;
            }
        }
    }
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for (tag, enabled) in specs {
        if !enabled || !seen.insert(tag.to_string()) {
            continue;
        }
        let tag = if tag == "custom" { "" } else { tag };
        if tag.is_empty() {
            continue;
        }
        if let Some(path) = resolve_rule_set_path(tag, None) {
            let path_str = path.to_string_lossy().replace('\\', "/");
            out.push(json!({
                "type": "local",
                "tag": tag,
                "format": "binary",
                "path": path_str
            }));
        }
    }
    for r in &settings.routing_rules {
        if r.enabled {
            if let Some(tag) = r
                .kind
                .strip_prefix("rule_set:")
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                if seen.insert(tag.to_string()) {
                    if let Some(path) = resolve_rule_set_path(tag, None) {
                        out.push(json!({
                            "type": "local",
                            "tag": tag,
                            "format": "binary",
                            "path": path.to_string_lossy().replace('\\', "/")
                        }));
                    }
                }
            }
        }
    }
    out
}

fn sb_action_target(action: &str) -> Option<(&'static str, Value)> {
    match action {
        "bypass" | "direct" => Some(("outbound", json!("direct"))),
        "block" => Some(("action", json!("reject"))),
        "proxy" => Some(("outbound", json!("proxy"))),
        _ => None,
    }
}

/// Returns `(single_ports, port_ranges)` because sing-box distinguishes `port: [uint16]` from
/// `port_range: ["start:end"]`.
fn parse_ports_spec(spec: &str) -> (Vec<Value>, Vec<Value>) {
    let mut singles = Vec::new();
    let mut ranges = Vec::new();
    for part in spec.split(',').map(|s| s.trim()).filter(|s| !s.is_empty()) {
        let norm = part.replace('-', ":");
        if let Some((a, b)) = norm.split_once(':') {
            if let (Ok(p1), Ok(p2)) = (a.parse::<u16>(), b.parse::<u16>()) {
                if p1 > 0 && p2 >= p1 {
                    ranges.push(json!(format!("{}:{}", p1, p2)));
                }
            }
        } else if let Ok(p) = part.parse::<u16>() {
            if p > 0 {
                singles.push(json!(p));
            }
        }
    }
    (singles, ranges)
}

fn apply_ports_to_rule(r: &mut Value, spec: &str) -> bool {
    let (singles, ranges) = parse_ports_spec(spec);
    if singles.is_empty() && ranges.is_empty() {
        return false;
    }
    if !singles.is_empty() {
        r["port"] = json!(singles);
    }
    if !ranges.is_empty() {
        r["port_range"] = json!(ranges);
    }
    true
}

fn push_singbox_action(rule: &mut Value, action: &str) {
    if let Some((k, v)) = sb_action_target(action) {
        rule[k] = v;
    }
}

fn build_single_singbox_custom_rule(rule: &RoutingRule) -> Option<Value> {
    if !rule.enabled {
        return None;
    }
    if let Some(tag) = rule
        .kind
        .strip_prefix("rule_set:")
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        resolve_rule_set_path(tag, None)?;
        let mut r = json!({ "rule_set": [tag] });
        push_singbox_action(&mut r, &rule.action);
        return Some(r);
    }

    let target = sb_action_target(&rule.action)?;
    let pattern = rule.pattern.trim();
    let ports_spec = rule.port.as_deref().unwrap_or("").to_string();
    let has_extra_ports = !ports_spec.trim().is_empty();

    let mut r = json!({});
    match rule.kind.as_str() {
        "process" | "process_path" if !pattern.is_empty() => {
            // Sing-box matches process_name against the bare image name on Windows, while
            // process_path matches full paths on platforms with stable executable paths.
            if rule.kind == "process_path" {
                r["process_path"] = json!([pattern]);
            } else {
                let image_name = Path::new(pattern)
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or(pattern);
                let mut names = vec![image_name.to_string()];
                let lower = image_name.to_lowercase();
                if lower != image_name {
                    names.push(lower);
                }
                r["process_name"] = json!(names);
            }
        }
        "port" => {
            let spec = if ports_spec.is_empty() {
                pattern
            } else {
                ports_spec.as_str()
            };
            if !apply_ports_to_rule(&mut r, spec) {
                return None;
            }
        }
        "domain_keyword" if !pattern.is_empty() => {
            r["domain_keyword"] = json!([pattern]);
        }
        "domain_regex" if !pattern.is_empty() => {
            r["domain_regex"] = json!([pattern]);
        }
        _ if !pattern.is_empty() => {
            let cleaned = super::parser::clean_routing_pattern(pattern);
            if is_ip_or_cidr(&cleaned) {
                r["ip_cidr"] = json!([cleaned]);
            } else {
                r["domain_suffix"] = json!([cleaned.trim_start_matches("*.")]);
            }
        }
        _ if has_extra_ports => {
            if !apply_ports_to_rule(&mut r, &ports_spec) {
                return None;
            }
        }
        _ => return None,
    }
    if has_extra_ports && rule.kind != "port" && !apply_ports_to_rule(&mut r, &ports_spec) {
        return None;
    }
    r[target.0] = target.1;
    Some(r)
}

/// Modern Sing-box 1.12 route rules (no deprecated `block`/`dns` outbounds; uses `action: "reject"`).
pub fn build_singbox_routing_rules(settings: &Settings) -> Vec<Value> {
    let mut rules: Vec<Value> = Vec::new();

    // Windows network connectivity check must go direct so NCSI never probes through the tunnel.
    rules.push(json!({
        "domain_suffix": ["msftconnecttest.com", "msftncsi.com"],
        "outbound": "direct"
    }));

    if settings.bypass_lan {
        rules.push(json!({
            "ip_is_private": true,
            "outbound": "direct"
        }));
    }

    if settings.block_quic {
        rules.push(json!({
            "network": "udp",
            "port": [443],
            "action": "reject"
        }));
    }

    if settings.bypass_iran {
        if has_rule_set("geosite-ir") && has_rule_set("geoip-ir") {
            rules.push(json!({
                "rule_set": ["geosite-ir"],
                "outbound": "direct"
            }));
            rules.push(json!({
                "rule_set": ["geoip-ir"],
                "outbound": "direct"
            }));
        } else {
            let domains: Vec<String> = iran_domains().iter().map(|d| d.to_string()).collect();
            let ips: Vec<String> = iran_ip_cidrs().iter().map(|ip| ip.to_string()).collect();
            rules.push(json!({"domain_suffix": domains, "outbound": "direct"}));
            rules.push(json!({"ip_cidr": ips, "outbound": "direct"}));
        }
    }

    if settings.block_ads {
        if has_rule_set("geosite-category-ads-all") {
            rules.push(json!({
                "rule_set": ["geosite-category-ads-all"],
                "action": "reject"
            }));
        } else {
            let domains: Vec<String> = ad_domains().iter().map(|d| d.to_string()).collect();
            rules.push(json!({"domain_suffix": domains, "action": "reject"}));
        }
    }

    for rule in &settings.routing_rules {
        if let Some(r) = build_single_singbox_custom_rule(rule) {
            rules.push(r);
        }
    }

    rules
}

fn build_xray_single_custom_rule(rule: &RoutingRule) -> Option<Value> {
    if !rule.enabled {
        return None;
    }
    // Process-name rules cannot be enforced by xray-core itself (they are enforced by the
    // sing-box TUN sidecar when running in TUN mode).
    if matches!(
        rule.kind.as_str(),
        "process" | "process_path" | "process_name"
    ) {
        return None;
    }
    let tag = match rule.action.as_str() {
        "bypass" | "direct" => "direct",
        "block" => "block",
        "proxy" => "proxy",
        _ => return None,
    };
    let pattern = rule.pattern.trim();
    let ports = rule
        .port
        .as_deref()
        .map(|s| s.replace(',', " "))
        .unwrap_or_default();

    let mut r = json!({ "type": "field", "outboundTag": tag });
    let has_port = !ports.trim().is_empty();
    match rule.kind.as_str() {
        "port" => {
            let spec = if has_port {
                ports.trim().to_string()
            } else {
                pattern.to_string()
            };
            let xports: Vec<String> = spec
                .split_whitespace()
                .map(|p| p.replace(':', "-"))
                .collect();
            if xports.is_empty() {
                return None;
            }
            r["port"] = json!(xports.join(","));
        }
        "domain_keyword" if !pattern.is_empty() => {
            r["domain"] = json!([format!("keyword:{}", pattern)]);
        }
        "domain_regex" if !pattern.is_empty() => {
            r["domain"] = json!([format!("regexp:{}", pattern)]);
        }
        _ if !pattern.is_empty() => {
            let cleaned = super::parser::clean_routing_pattern(pattern);
            if is_ip_or_cidr(&cleaned) {
                r["ip"] = json!([cleaned]);
            } else {
                r["domain"] = json!([format!("domain:{}", cleaned.trim_start_matches("*."))]);
            }
            if has_port && rule.kind != "port" {
                let xports: Vec<String> = ports
                    .split_whitespace()
                    .map(|p| p.replace(':', "-"))
                    .collect();
                r["port"] = json!(xports.join(","));
            }
        }
        _ if has_port => {
            let xports: Vec<String> = ports
                .split_whitespace()
                .map(|p| p.replace(':', "-"))
                .collect();
            r["port"] = json!(xports.join(","));
        }
        _ => return None,
    }
    Some(r)
}

/// Xray routing rules using the bundled geoip.dat / geosite.dat codes that we verified exist
/// (`geoip:ir`, `geosite:category-ir`, `geosite:category-ads-all`, `geoip:private`).
pub fn build_xray_routing_rules(settings: &Settings) -> Vec<Value> {
    let mut rules = Vec::new();
    if settings.bypass_lan {
        rules.push(json!({
            "type": "field",
            "ip": ["geoip:private", "0.0.0.0/8", "127.0.0.0/8", "169.254.0.0/16", "198.18.0.0/15", "::1/128", "fe80::/10"],
            "outboundTag": "direct"
        }));
    }
    if settings.block_quic {
        rules.push(json!({
            "type": "field",
            "network": "udp",
            "port": "443",
            "outboundTag": "block"
        }));
    }
    if settings.bypass_iran {
        rules.push(json!({
            "type": "field",
            "domain": ["geosite:category-ir"],
            "outboundTag": "direct"
        }));
        rules.push(json!({
            "type": "field",
            "ip": ["geoip:ir"],
            "outboundTag": "direct"
        }));
    }
    if settings.block_ads {
        rules.push(json!({
            "type": "field",
            "domain": ["geosite:category-ads-all"],
            "outboundTag": "block"
        }));
    }
    for rule in &settings.routing_rules {
        if let Some(r) = build_xray_single_custom_rule(rule) {
            rules.push(r);
        }
    }
    rules
}

/// Returns `Some(reason)` when enabled per-app process rules will not be enforced under the
/// given connection parameters. Process rules require the sing-box TUN sidecar or TUN stack:
/// in System Proxy mode applications connect directly to 127.0.0.1 and process attribution is
/// lost before traffic reaches the proxy.
pub fn process_rule_conflict(rules: &[RoutingRule], _link: &str, tun_mode: bool) -> Option<String> {
    let has_enabled_process_rule = rules.iter().any(|r| {
        r.enabled
            && (r.kind == "process" || r.kind == "process_path")
            && !r.pattern.trim().is_empty()
    });
    if has_enabled_process_rule && !tun_mode {
        return Some("rule_inert_system_proxy".to_string());
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn process_rule_conflict_requires_tun() {
        let mut rule = RoutingRule {
            id: "r1".into(),
            pattern: "C:\\Games\\game.exe".into(),
            action: "proxy".into(),
            kind: "process".into(),
            enabled: true,
            port: None,
        };
        assert_eq!(
            process_rule_conflict(std::slice::from_ref(&rule), "vless://x", false),
            Some("rule_inert_system_proxy".to_string())
        );
        assert_eq!(
            process_rule_conflict(std::slice::from_ref(&rule), "vless://x", true),
            None
        );
        rule.enabled = false;
        assert_eq!(
            process_rule_conflict(std::slice::from_ref(&rule), "vless://x", false),
            None
        );
    }

    #[test]
    fn port_keyword_and_process_rules_render_modern_actions() {
        let s = Settings {
            block_quic: true,
            routing_rules: vec![
                RoutingRule {
                    id: "1".into(),
                    pattern: "ads-tracker".into(),
                    action: "block".into(),
                    kind: "domain_keyword".into(),
                    enabled: true,
                    port: None,
                },
                RoutingRule {
                    id: "2".into(),
                    pattern: "".into(),
                    action: "proxy".into(),
                    kind: "port".into(),
                    enabled: true,
                    port: Some("8443".into()),
                },
                RoutingRule {
                    id: "3".into(),
                    pattern: "telegram.exe".into(),
                    action: "proxy".into(),
                    kind: "process".into(),
                    enabled: true,
                    port: Some("443".into()),
                },
            ],
            ..Default::default()
        };
        let rules = build_singbox_routing_rules(&s);
        assert!(rules
            .iter()
            .any(|r| r["action"] == "reject" && r["network"] == "udp"));
        assert!(rules
            .iter()
            .any(|r| r["domain_keyword"] == json!(["ads-tracker"]) && r["action"] == "reject"));
        assert!(rules
            .iter()
            .any(|r| r["port"] == json!([8443]) && r["outbound"] == "proxy"));
        assert!(rules
            .iter()
            .any(|r| r["process_name"].is_array() && r["port"] == json!([443])));
    }
}
