use serde_json::{json, Value};
use url::Url;

use super::network::{
    get_physical_gateway_for_dns, resolve_server_host_ip, sanitize_local_dns, sanitize_remote_dns,
};
use super::parser::{
    apply_insecure_policy, clean_singbox_proxy, extract_host_and_port,
    link_transport_requires_xray, parse_link,
};
use super::routing::{build_singbox_routing_rules, build_singbox_rule_sets, has_rule_set};
use super::tun::{build_route_exclude_addresses, build_tun_inbound, ipv6_mode};
use crate::core::settings::Settings;

/// Converts a user-facing DNS URL into a Sing-box 1.12 typed `dns.servers` entry.
/// IMPORTANT (Sing-box 1.12+): Never emit `"detour": "direct"` for a direct DNS server;
/// Sing-box 1.12 rejects `detour` pointing to an empty `direct` outbound at runtime with
/// `FATAL start dns/...: detour to an empty direct outbound makes no sense`.
pub fn build_dns_server_entry(tag: &str, dns: &str, detour: &str) -> Value {
    let attach_detour = |obj: &mut Value| {
        if !detour.is_empty() && detour != "direct" {
            obj["detour"] = json!(detour);
        }
    };
    let attach_domain_resolver = |obj: &mut Value, server: &str| {
        if tag != "dns_local" && server.parse::<std::net::IpAddr>().is_err() {
            obj["domain_resolver"] = json!("dns_local");
        }
    };

    let trimmed = dns.trim();
    if let Ok(u) = Url::parse(trimmed) {
        if u.scheme() == "https" {
            let server = u.host_str().unwrap_or("8.8.8.8");
            let port = u.port().unwrap_or(443);
            let path = u.path();
            let mut entry = json!({
                "tag": tag,
                "type": "https",
                "server": server,
                "server_port": port,
                "path": if path.is_empty() { "/dns-query" } else { path }
            });
            attach_detour(&mut entry);
            attach_domain_resolver(&mut entry, server);
            return entry;
        }
        if matches!(u.scheme(), "tls" | "tcp" | "udp") {
            let scheme = u.scheme();
            let default_port = if scheme == "tls" { 853 } else { 53 };
            let server = u.host_str().unwrap_or("8.8.8.8");
            let mut entry = json!({
                "tag": tag,
                "type": scheme,
                "server": server,
                "server_port": u.port().unwrap_or(default_port)
            });
            attach_detour(&mut entry);
            attach_domain_resolver(&mut entry, server);
            return entry;
        }
    }
    // Bare IPv4/IPv6 -> UDP DNS on port 53
    let server = trimmed.trim_matches(['[', ']']);
    let mut entry = json!({
        "tag": tag,
        "type": "udp",
        "server": server,
        "server_port": 53
    });
    attach_detour(&mut entry);
    attach_domain_resolver(&mut entry, server);
    entry
}

pub fn build_singbox_dns(
    remote_dns: &str,
    local_dns: &str,
    tun_mode: bool,
    settings: Option<&Settings>,
    server_domain: Option<&str>,
) -> Value {
    let sb_remote = sanitize_remote_dns(if remote_dns.is_empty() {
        "https://8.8.8.8/dns-query"
    } else {
        remote_dns
    });
    let raw_local = if local_dns.trim().is_empty() {
        "local"
    } else {
        local_dns
    };
    // In TUN mode "local" must resolve to the physical gateway DNS IP, never the OS stub
    // resolver (which TUN would recapture into a loop).
    let sb_local = sanitize_local_dns(raw_local);

    let mut servers = vec![
        build_dns_server_entry("dns_remote", &sb_remote, "proxy"),
        build_dns_server_entry("dns_local", &sb_local, "direct"),
    ];

    let fakeip = settings.map(|s| s.fakeip_enabled).unwrap_or(false) && tun_mode;
    if fakeip {
        servers.push(json!({
            "tag": "dns_fakeip",
            "type": "fakeip",
            "inet4_range": "198.18.0.0/15",
            "inet6_range": "fc00::/18"
        }));
    }

    let mut rules: Vec<Value> = Vec::new();
    // Core's own outbound resolution uses local direct DNS (never loops back into proxy).
    rules.push(json!({
        "domain": server_domain.map(|d| vec![d.to_string()]).unwrap_or_else(|| vec!["__never-match.invalid__".to_string()]),
        "server": "dns_local"
    }));
    rules.retain(|r| r["domain"][0] != "__never-match.invalid__");
    if let Ok(u) = Url::parse(&sb_remote) {
        if let Some(host) = u.host_str() {
            if host.parse::<std::net::IpAddr>().is_err() {
                rules.push(json!({"domain": [host], "server": "dns_local"}));
            }
        }
    }
    if let Some(s) = settings {
        if s.bypass_iran {
            if has_rule_set("geosite-ir") {
                rules.push(json!({
                    "rule_set": ["geosite-ir"],
                    "action": "route",
                    "server": "dns_local"
                }));
            } else {
                let domains: Vec<String> = super::geo_fallback::iran_domains()
                    .iter()
                    .map(|d| d.to_string())
                    .collect();
                rules.push(json!({
                    "domain_suffix": domains,
                    "action": "route",
                    "server": "dns_local"
                }));
            }
        }
    }
    if fakeip {
        let query_types: Vec<&str> = if ipv6_mode(settings) == "tunnel" {
            vec!["A", "AAAA"]
        } else {
            vec!["A"]
        };
        rules.push(json!({
            "query_type": query_types,
            "action": "route",
            "server": "dns_fakeip",
            "rewrite_ttl": 1
        }));
    }

    json!({
        "servers": servers,
        "rules": rules,
        "final": "dns_remote",
        "strategy": if ipv6_mode(settings) == "tunnel" { "prefer_ipv4" } else { "ipv4_only" },
        "independent_cache": true
    })
}

/// Builds the TUN-specific base route rules (sniff, core process bypass, DNS hijack,
/// server IP exclusion, IPv6 leak block, multicast block).
pub fn build_tun_route_rules(
    settings: Option<&Settings>,
    link: &str,
    exact_ip: Option<&str>,
    server_domain: Option<&str>,
) -> Vec<Value> {
    let mut rules: Vec<Value> = vec![json!({ "action": "sniff" })];

    rules.push(json!({
        "process_name": super::tun::core_process_names(),
        "outbound": "direct"
    }));

    rules.push(json!({ "protocol": "dns", "action": "hijack-dns" }));

    // Server IP exclusions must come before the IPv6 block rule so an IPv6 literal server
    // is still reachable directly.
    let mut server_cidrs: Vec<String> = Vec::new();
    if let Some(ip) = exact_ip {
        if ip.parse::<std::net::IpAddr>().is_ok() {
            server_cidrs.push(super::network::ip_to_cidr(ip));
        }
    }
    if let Some((host, _)) = extract_host_and_port(link) {
        if is_ip(&host) {
            let cidr = super::network::ip_to_cidr(&host);
            if !server_cidrs.contains(&cidr) {
                server_cidrs.push(cidr);
            }
        }
    }
    if !server_cidrs.is_empty() {
        rules.push(json!({ "ip_cidr": server_cidrs, "outbound": "direct" }));
    }
    if let Some(domain) = server_domain {
        rules.push(json!({ "domain": [domain], "outbound": "direct" }));
    }

    if ipv6_mode(settings) == "block" {
        rules.push(json!({ "ip_version": 6, "action": "reject" }));
    }

    rules.push(json!({
        "ip_cidr": ["224.0.0.0/4", "255.255.255.255/32"],
        "action": "reject"
    }));

    rules
}

fn is_ip(s: &str) -> bool {
    super::network::is_ip_address(s)
}

pub(super) fn proxy_only_health_rules() -> Vec<Value> {
    vec![
        json!({
            "domain_suffix": [
                "ip-api.com", "ipwho.is", "freeipapi.com", "myip.com", "ipify.org", "cp.cloudflare.com"
            ],
            "outbound": "proxy"
        }),
        json!({
            "ip_cidr": ["1.1.1.1/32", "1.0.0.1/32"],
            "outbound": "proxy"
        }),
    ]
}

/// Converts the protocol-neutral WireGuard model from `parse_wireguard` into a modern
/// Sing-box `endpoints` entry (`type: "wireguard"`).
pub fn wireguard_endpoint_from_proxy(proxy: &Value) -> Value {
    let mut peer = json!({
        "address": proxy.get("server").cloned().unwrap_or_else(|| json!("")),
        "port": proxy.get("server_port").cloned().unwrap_or_else(|| json!(51820)),
        "public_key": proxy.get("peer_public_key").cloned().unwrap_or_else(|| json!("")),
        "allowed_ips": proxy.get("allowed_ips").cloned().unwrap_or_else(|| json!(["0.0.0.0/0", "::/0"]))
    });
    if let Some(psk) = proxy.get("pre_shared_key") {
        peer["pre_shared_key"] = psk.clone();
    }
    if let Some(res) = proxy.get("reserved") {
        peer["reserved"] = res.clone();
    }
    let mut ep = json!({
        "type": "wireguard",
        "tag": proxy.get("tag").cloned().unwrap_or_else(|| json!("proxy")),
        "address": proxy.get("local_address").cloned().unwrap_or_else(|| json!(["10.0.0.2/32"])),
        "private_key": proxy.get("private_key").cloned().unwrap_or_else(|| json!("")),
        "peers": [peer],
        "mtu": proxy.get("mtu").cloned().unwrap_or_else(|| json!(1280))
    });
    if let Some(iface) = super::network::get_physical_interface_name() {
        ep["bind_interface"] = json!(iface);
    }
    ep
}

/// Generates a Sing-box config for a session. In TUN mode with Sing-box this is a **single
/// unified process** containing both `tun-in` and `mixed-in` plus `clash_api` (no sidecar).
pub fn generate_singbox_session(
    link: &str,
    local_port: u16,
    settings: &Settings,
    tun_mode: bool,
    clash_port: u16,
    secret: &str,
) -> Result<(Value, Option<String>), String> {
    let mut parsed =
        parse_link(link).ok_or_else(|| "Invalid or unsupported proxy link".to_string())?;
    if link_transport_requires_xray(&parsed) {
        return Err("Link transport requires Xray-core".to_string());
    }
    apply_insecure_policy(&mut parsed, settings.allow_insecure_tls);

    // Native Sing-box TLS ClientHello fragmentation (non-Reality TLS only).
    if settings.tls_fragment {
        if let Some(tls) = parsed.get_mut("tls").and_then(|t| t.as_object_mut()) {
            let is_reality = tls
                .get("reality")
                .and_then(|r| r.get("enabled"))
                .and_then(|b| b.as_bool())
                .unwrap_or(false);
            let enabled = tls
                .get("enabled")
                .and_then(|b| b.as_bool())
                .unwrap_or(false);
            if enabled && !is_reality {
                tls.insert("fragment".to_string(), json!(true));
                tls.insert("fragment_fallback_delay".to_string(), json!("500ms"));
            }
        }
    }

    let server_host = parsed
        .get("server")
        .and_then(|s| s.as_str())
        .unwrap_or("")
        .to_string();
    let server_port = parsed
        .get("server_port")
        .and_then(|p| p.as_u64())
        .unwrap_or(443) as u16;
    let is_wg = parsed.get("type").and_then(|t| t.as_str()) == Some("wireguard");
    let server_domain = if !server_host.is_empty() && !is_ip(&server_host) {
        Some(server_host.clone())
    } else {
        None
    };

    let mut proxy = clean_singbox_proxy(parsed);
    proxy["tag"] = json!("proxy");
    if let Some(domain) = &server_domain {
        // Ensure sing-box resolves the server domain via dns_local rather than looping via remote DNS.
        let _ = domain;
    }

    let listen_host = if settings.allow_lan {
        "0.0.0.0"
    } else {
        "127.0.0.1"
    };
    let mut inbounds = vec![json!({
        "type": "mixed",
        "tag": "mixed-in",
        "listen": listen_host,
        "listen_port": local_port
    })];

    let exclude = if tun_mode {
        Some(build_route_exclude_addresses(Some(settings), link, None))
    } else {
        None
    };

    let mut route_rules: Vec<Value>;
    if let Some(ex) = exclude {
        inbounds.push(build_tun_inbound(Some(settings), settings.strict_route, ex));
        route_rules = build_tun_route_rules(Some(settings), link, None, server_domain.as_deref());
        if settings.proxy_only_mode {
            route_rules.extend(proxy_only_health_rules());
        }
    } else {
        route_rules = vec![
            json!({ "action": "sniff" }),
            json!({ "protocol": "dns", "action": "hijack-dns" }),
        ];
        if settings.proxy_only_mode {
            route_rules.extend(proxy_only_health_rules());
        }
    }
    route_rules.extend(build_singbox_routing_rules(settings));

    let mut outbounds = vec![json!({ "type": "direct", "tag": "direct" })];
    let mut endpoints = Vec::new();
    if is_wg {
        endpoints.push(wireguard_endpoint_from_proxy(&proxy));
    } else {
        outbounds.insert(0, proxy);
    }

    let mut clash_api = json!({
        "external_controller": format!("127.0.0.1:{}", clash_port)
    });
    if !secret.is_empty() {
        clash_api["secret"] = json!(secret);
    }

    let remote = settings.remote_dns.clone();
    let local = settings.local_dns.clone();
    let proxy_ip = if server_host.is_empty() {
        None
    } else {
        Some(resolve_server_host_ip(&server_host, server_port, tun_mode))
    };

    let mut cfg = json!({
        "log": { "level": "info", "timestamp": true },
        "experimental": { "clash_api": clash_api },
        "dns": build_singbox_dns(&remote, &local, tun_mode, Some(settings), server_domain.as_deref()),
        "inbounds": inbounds,
        "outbounds": outbounds,
        "route": {
            "rules": route_rules,
            "rule_set": build_singbox_rule_sets(settings),
            "default_domain_resolver": { "server": "dns_local" },
            "auto_detect_interface": true,
            "final": if settings.proxy_only_mode { "direct" } else { "proxy" }
        }
    });
    if !endpoints.is_empty() {
        cfg["endpoints"] = json!(endpoints);
    }

    Ok((cfg, proxy_ip))
}

pub fn generate_mass_test_config(links: Vec<String>, start_port: u16) -> Value {
    generate_mass_test_config_with_core(links, start_port, false)
}

pub fn generate_mass_test_config_with_core(
    links: Vec<String>,
    start_port: u16,
    force_xray: bool,
) -> Value {
    if force_xray {
        return super::xray::generate_mass_xray_test_config(links, start_port);
    }
    let mut inbounds = vec![];
    let mut outbounds = vec![json!({"type": "direct", "tag": "direct"})];
    let mut rules = vec![json!({ "action": "sniff" })];
    let mut endpoints = Vec::new();

    for (i, link) in links.iter().enumerate() {
        let tag = format!("proxy-{}", i);
        if let Some(parsed) = parse_link(link) {
            let cleaned = clean_singbox_proxy(parsed);
            let is_wg = cleaned.get("type").and_then(|t| t.as_str()) == Some("wireguard");
            if is_wg {
                let mut ep = wireguard_endpoint_from_proxy(&cleaned);
                ep["tag"] = json!(tag.clone());
                endpoints.push(ep);
            } else {
                let mut proxy = cleaned;
                proxy["tag"] = json!(tag.clone());
                outbounds.push(proxy);
            }
            let port = start_port.saturating_add(i as u16);
            inbounds.push(json!({
                "type": "mixed",
                "tag": format!("in-{}", i),
                "listen": "127.0.0.1",
                "listen_port": port
            }));
            rules.push(json!({
                "inbound": format!("in-{}", i),
                "outbound": tag
            }));
        }
    }

    let local_dns = get_physical_gateway_for_dns().unwrap_or_else(|| "8.8.8.8".to_string());
    let mut cfg = json!({
        "log": {"level": "fatal"},
        "dns": {
            "servers": [
                {"tag": "dns_local", "type": "udp", "server": local_dns, "server_port": 53}
            ],
            "final": "dns_local",
            "strategy": "ipv4_only"
        },
        "inbounds": inbounds,
        "outbounds": outbounds,
        "route": {
            "rules": rules,
            "default_domain_resolver": { "server": "dns_local" },
            "auto_detect_interface": true
        }
    });
    if !endpoints.is_empty() {
        cfg["endpoints"] = json!(endpoints);
    }
    cfg
}

pub fn generate_single_test_config(link: &str, port: u16) -> Value {
    generate_single_test_config_with_core(link, port, false)
}

pub fn generate_single_test_config_with_core(link: &str, port: u16, force_xray: bool) -> Value {
    if let Some(parsed) = parse_link(link) {
        if force_xray || link_transport_requires_xray(&parsed) {
            if let Some((mut cfg, _)) = super::xray::generate_xray_config(link, port, None, false) {
                cfg["__core__"] = json!("xray");
                return cfg;
            }
        }
    }
    generate_mass_test_config(vec![link.to_string()], port)
}
