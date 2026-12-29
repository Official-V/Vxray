use serde_json::{json, Value};

use super::network::{
    ip_to_cidr, is_ip_address, resolve_server_host_ips, sanitize_local_dns, sanitize_remote_dns,
};
use super::routing::{build_singbox_routing_rules, build_singbox_rule_sets};
use super::singbox::{build_singbox_dns, build_tun_route_rules};
use crate::core::settings::Settings;

/// Verifies that the "Vxray" Wintun adapter actually exists, is up, and has kernel routes.
/// Previously this was a stub returning `true`, which made TUN recovery fire immediately on
/// half-initialized adapters.
pub fn tun_adapter_ready() -> bool {
    #[cfg(target_os = "windows")]
    {
        use windows_sys::Win32::NetworkManagement::IpHelper::{
            FreeMibTable, GetIfTable2, GetIpForwardTable2, MIB_IF_TABLE2, MIB_IPFORWARD_TABLE2,
        };
        use windows_sys::Win32::NetworkManagement::Ndis::IfOperStatusUp;
        use windows_sys::Win32::Networking::WinSock::AF_INET;

        unsafe {
            let mut if_table: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
            if GetIfTable2(&mut if_table) != 0 || if_table.is_null() {
                return false;
            }
            let mut matched_ifaces: Vec<u32> = Vec::new();
            let count = (*if_table).NumEntries as usize;
            let rows = std::slice::from_raw_parts((*if_table).Table.as_ptr(), count);
            for row in rows {
                let alias_len = row
                    .Alias
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(row.Alias.len());
                let desc_len = row
                    .Description
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(row.Description.len());
                let alias = String::from_utf16_lossy(&row.Alias[..alias_len]).to_ascii_lowercase();
                let desc =
                    String::from_utf16_lossy(&row.Description[..desc_len]).to_ascii_lowercase();
                let is_vxray = alias.contains("vxray") || desc.contains("vxray");
                if is_vxray && row.OperStatus == IfOperStatusUp {
                    matched_ifaces.push(row.InterfaceIndex);
                }
            }
            FreeMibTable(if_table as *const _);
            if matched_ifaces.is_empty() {
                return false;
            }

            let mut fwd: *mut MIB_IPFORWARD_TABLE2 = std::ptr::null_mut();
            if GetIpForwardTable2(AF_INET, &mut fwd) != 0 || fwd.is_null() {
                return false;
            }
            let mut has_route = false;
            let n = (*fwd).NumEntries as usize;
            let frows = std::slice::from_raw_parts((*fwd).Table.as_ptr(), n);
            for r in frows {
                if matched_ifaces.contains(&r.InterfaceIndex) {
                    // Either our 172.19.0.0/30 connected route or a default route on the adapter
                    // (sing-box auto_route may publish /0 or /1 pair 0.0.0.0/1 + 128.0.0.0/1).
                    if r.DestinationPrefix.PrefixLength == 30
                        || r.DestinationPrefix.PrefixLength == 0
                        || r.DestinationPrefix.PrefixLength == 1
                    {
                        has_route = true;
                        break;
                    }
                }
            }
            FreeMibTable(fwd as *const _);
            has_route
        }
    }
    #[cfg(target_os = "linux")]
    {
        let sys = std::path::Path::new("/sys/class/net/Vxray");
        if !sys.is_dir() {
            return false;
        }
        let state = std::fs::read_to_string(sys.join("operstate")).unwrap_or_default();
        if state.trim() == "down" {
            return false;
        }
        if let Ok(routes) = std::fs::read_to_string("/proc/net/route") {
            return routes
                .lines()
                .skip(1)
                .any(|l| l.split_whitespace().next() == Some("Vxray"));
        }
        false
    }
    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    {
        false
    }
}

pub fn tun_stack(settings: Option<&Settings>) -> &'static str {
    match settings.map(|s| s.tun_stack.as_str()).unwrap_or("mixed") {
        "system" => "system",
        "gvisor" => "gvisor",
        _ => "mixed",
    }
}

pub fn tun_mtu(settings: Option<&Settings>) -> u16 {
    let raw = settings.map(|s| s.tun_mtu).unwrap_or(1500);
    raw.clamp(1280, 9000)
}

pub fn ipv6_mode(settings: Option<&Settings>) -> &'static str {
    match settings.map(|s| s.ipv6_mode.as_str()).unwrap_or("block") {
        "tunnel" => "tunnel",
        "auto" => "auto",
        _ => "block",
    }
}

pub fn build_route_exclude_addresses(
    settings: Option<&Settings>,
    link: &str,
    extra_ip: Option<&str>,
) -> Vec<String> {
    let mut set: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    for cidr in ["127.0.0.0/8", "::1/128"] {
        set.insert(cidr.to_string());
    }
    let bypass_lan = settings.map(|s| s.bypass_lan).unwrap_or(true);
    if bypass_lan {
        // NOTE: Do NOT exclude `172.16.0.0/12` or `fc00::/7` here!
        // The TUN adapter itself uses `172.19.0.1/30` (DNS peer `172.19.0.2`) and
        // `fdfe:dcba:9876::1/126` (DNS peer `fdfe:dcba:9876::2`), and FakeIP uses `fc00::/18`.
        // Excluding `172.16.0.0/12` or `fc00::/7` carves out the TUN DNS peer on Windows
        // and breaks all DNS resolution in TUN mode. Private `172.16/12` LAN hosts are
        // still bypassed cleanly by the `ip_is_private: true -> direct` routing rule.
        for cidr in [
            "10.0.0.0/8",
            "192.168.0.0/16",
            "100.64.0.0/10",
            "169.254.0.0/16",
            "fe80::/10",
        ] {
            set.insert(cidr.to_string());
        }
    }
    if let Some(ip) = extra_ip {
        if !ip.is_empty() {
            set.insert(ip_to_cidr(ip));
        }
    }
    if let Some((host, port)) = super::parser::extract_host_and_port(link) {
        if is_ip_address(&host) {
            set.insert(ip_to_cidr(&host));
        } else {
            for ip in resolve_server_host_ips(&host, port) {
                set.insert(ip_to_cidr(&ip));
            }
        }
    }
    set.into_iter().collect()
}

/// Modern TUN inbound shared by unified sing-box sessions and the Xray+TUN sidecar.
pub fn build_tun_inbound(
    settings: Option<&Settings>,
    strict_route: bool,
    exclude: Vec<String>,
) -> Value {
    json!({
        "type": "tun",
        "tag": "tun-in",
        "interface_name": "Vxray",
        "address": ["172.19.0.1/30", "fdfe:dcba:9876::1/126"],
        "mtu": tun_mtu(settings),
        "auto_route": true,
        "strict_route": strict_route,
        "route_exclude_address": exclude,
        "endpoint_independent_nat": true,
        "stack": tun_stack(settings),
        "udp_timeout": "5m"
    })
}

/// Generates the Sing-box TUN sidecar config used when Xray-core is the main proxy core.
/// Also used as a fallback by legacy callers; unified Sing-box TUN embeds `tun-in` directly.
#[allow(clippy::too_many_arguments)]
pub fn generate_tun_config(
    port: u16,
    link: &str,
    exact_ip: Option<String>,
    is_xray: bool,
    strict_route: bool,
    remote_dns: String,
    local_dns: String,
    settings: Option<&Settings>,
) -> Value {
    generate_tun_config_with_clash(
        port,
        link,
        exact_ip,
        is_xray,
        strict_route,
        remote_dns,
        local_dns,
        settings,
        9090,
        "",
    )
}

#[allow(clippy::too_many_arguments)]
pub fn generate_tun_config_with_clash(
    port: u16,
    link: &str,
    exact_ip: Option<String>,
    _is_xray: bool,
    strict_route: bool,
    remote_dns: String,
    local_dns: String,
    settings: Option<&Settings>,
    clash_port: u16,
    clash_secret: &str,
) -> Value {
    let remote_dns = sanitize_remote_dns(&remote_dns);
    let local_dns = sanitize_local_dns(&local_dns);
    let exclude = build_route_exclude_addresses(settings, link, exact_ip.as_deref());
    let server_domain = super::parser::extract_host_and_port(link).and_then(|(h, _)| {
        if is_ip_address(&h) {
            None
        } else {
            Some(h)
        }
    });

    // Forward everything non-bypassed to the local Xray SOCKS inbound on port + 1 for Xray,
    // or port (backwards compat for direct callers passing a main-core mixed port).
    let target_socks_port = if _is_xray {
        port.saturating_add(1)
    } else {
        port
    };

    let mut rules = build_tun_route_rules(
        settings,
        link,
        exact_ip.as_deref(),
        server_domain.as_deref(),
    );
    if let Some(s) = settings {
        if s.proxy_only_mode {
            rules.extend(super::singbox::proxy_only_health_rules());
        }
        rules.extend(build_singbox_routing_rules(s));
    }

    let dns = build_singbox_dns(
        &remote_dns,
        &local_dns,
        true,
        settings,
        server_domain.as_deref(),
    );

    let mut clash_api = json!({
        "external_controller": format!("127.0.0.1:{}", clash_port)
    });
    if !clash_secret.is_empty() {
        clash_api["secret"] = json!(clash_secret);
    }

    json!({
        "log": { "level": "warn", "timestamp": true },
        "experimental": { "clash_api": clash_api },
        "dns": dns,
        "inbounds": [
            build_tun_inbound(settings, strict_route, exclude)
        ],
        "outbounds": [
            {
                "type": "socks",
                "tag": "proxy",
                "server": "127.0.0.1",
                "server_port": target_socks_port,
                "version": "5"
            },
            { "type": "direct", "tag": "direct" }
        ],
        "route": {
            "rules": rules,
            "rule_set": build_singbox_rule_sets_opt(settings),
            "default_domain_resolver": { "server": "dns_local" },
            "auto_detect_interface": true,
            "final": if settings.map(|s| s.proxy_only_mode).unwrap_or(false) { "direct" } else { "proxy" }
        }
    })
}

fn build_singbox_rule_sets_opt(settings: Option<&Settings>) -> Vec<Value> {
    settings.map(build_singbox_rule_sets).unwrap_or_default()
}

/// Binary names excluded from TUN capture so cores can never route into their own tunnel.
/// Includes Linux binary names (without `.exe`) and legacy helper names for upgrades from 2.2.
pub fn core_process_names() -> Vec<&'static str> {
    vec![
        "xray.exe",
        "sing-box.exe",
        "vxray-rust.exe",
        "xray",
        "sing-box",
        "vxray-rust",
    ]
}
