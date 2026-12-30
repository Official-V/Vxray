use base64::{engine::general_purpose, Engine as _};

use serde_json::{json, Value};
use url::Url;

/// Sanitize remote DNS: reject Cloudflare 1.1.1.1 (intercepted by Iranian ISPs with HTTP 301)
/// and "local" (causes TUN DNS loop). Falls back to Google DoH.
fn sanitize_remote_dns(dns: &str) -> String {
    let dns = dns.trim();
    if dns.is_empty() || dns == "local" || dns.contains("8.8.8.8") {
        return "https://1.1.1.1/dns-query".to_string();
    }
    if !dns.starts_with("http") && !dns.starts_with("tcp") && !dns.starts_with("tls") && dns.parse::<std::net::IpAddr>().is_ok() {
        return format!("https://{}/dns-query", dns);
    }
    dns.to_string()
}

/// Well-known global public DNS IPs that must NOT be auto-bypassed as anti-sanction
/// SNI-proxy targets (e.g. 1.1.1.1 is also used for Proxy-Only health checks).
fn is_well_known_global_dns(ip: &str) -> bool {
    matches!(
        ip,
        "1.1.1.1" | "1.0.0.1" | "8.8.8.8" | "8.8.4.4" | "9.9.9.9" | "149.112.112.112"
    )
}

/// Extract a non-IP hostname from a DNS URL (e.g. `https://free.shecan.ir/dns-query` -> `free.shecan.ir`).
fn extract_dns_host_if_domain(dns: &str) -> Option<String> {
    let url = url::Url::parse(dns.trim()).ok()?;
    let host = url.host_str()?;
    if host.parse::<std::net::IpAddr>().is_err() && !host.is_empty() {
        Some(host.to_string())
    } else {
        None
    }
}

/// Format a DNS server string for Xray-core (`udp://1.2.3.4` -> `1.2.3.4`).
fn format_dns_for_xray(dns: &str) -> String {
    let trimmed = dns.trim();
    if let Some(rest) = trimmed.strip_prefix("udp://") {
        rest.trim_end_matches('/').to_string()
    } else {
        trimmed.to_string()
    }
}

/// Bootstrap DNS used solely for resolving the VPN server's own domain, DoH hostnames,
/// and Windows NCSI. Prefers the active physical LAN gateway (1ms, never blocked by
/// ISP UDP-53 filtering and independent of custom anti-sanction DNS), falling back to
/// the physical adapter's DNS or 8.8.8.8.
fn resolve_bootstrap_dns() -> String {
    if let Some(info) = get_physical_network_info() {
        if let Some(gw) = info.gateway_ip {
            return gw;
        }
        if let Some(first_dns) = info.dns_servers.into_iter().next() {
            return first_dns;
        }
    }
    "8.8.8.8".to_string()
}

/// Resolve the user's Direct/Local DNS server list (in priority order).
/// - When `raw_dns` is empty or `"local"` (the default), reads the actual DNS servers
///   configured on the active physical Windows/OS network adapter (e.g. Shecan, Electro,
///   Radar, 403, or DHCP/router DNS), falling back to the physical LAN gateway or 8.8.8.8.
/// - When `raw_dns` is an explicit custom server (or comma/space-separated list), respects it.
pub fn resolve_local_dns_servers(raw_dns: &str) -> Vec<String> {
    let trimmed = raw_dns.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("local") {
        if let Some(info) = get_physical_network_info() {
            if !info.dns_servers.is_empty() {
                return info.dns_servers;
            }
            if let Some(gw) = info.gateway_ip {
                return vec![gw];
            }
        }
        return vec!["8.8.8.8".to_string()];
    }

    let mut out = Vec::new();
    for token in trimmed.split(|c: char| c == ',' || c == ';' || c.is_ascii_whitespace()) {
        let t = token.trim();
        if !t.is_empty() && !t.eq_ignore_ascii_case("local") && !out.iter().any(|x| x == t) {
            out.push(t.to_string());
        }
    }
    if out.is_empty() {
        resolve_local_dns_servers("local")
    } else {
        out
    }
}

/// Collect `/32` CIDRs for custom non-private, non-global IPv4 DNS servers (such as
/// anti-sanction DNS/SNI-proxy IPs). Routing these directly ensures even non-SNI traffic
/// (raw UDP/TCP/ICMP) to an anti-sanction proxy IP returned by the user's PC DNS goes direct.
fn collect_custom_local_dns_ipv4_cidrs(local_servers: &[String]) -> Vec<String> {
    let mut cidrs = Vec::new();
    for entry in local_servers {
        let candidate = entry
            .trim()
            .strip_prefix("udp://")
            .unwrap_or(entry.trim())
            .split(':')
            .next()
            .unwrap_or("")
            .trim();
        if let Ok(ip) = candidate.parse::<std::net::Ipv4Addr>() {
            let ip_str = ip.to_string();
            if !ip.is_private()
                && !ip.is_loopback()
                && !ip.is_unspecified()
                && !ip.is_link_local()
                && !is_well_known_global_dns(&ip_str)
            {
                let cidr = format!("{}/32", ip_str);
                if !cidrs.contains(&cidr) {
                    cidrs.push(cidr);
                }
            }
        }
    }
    cidrs
}


pub fn decode_base64_content(content: &str) -> String {
    let cleaned: String = content
        .trim_start_matches('\u{feff}')
        .chars()
        .filter(|c| !c.is_ascii_whitespace())
        .collect();
    if cleaned.is_empty() {
        return String::new();
    }
    let mut padded = cleaned.replace('-', "+").replace('_', "/");
    match padded.len() % 4 {
        2 => padded.push_str("=="),
        3 => padded.push_str("="),
        _ => {}
    }

    if let Ok(decoded) = general_purpose::STANDARD.decode(&padded) {
        if let Ok(s) = String::from_utf8(decoded) {
            return s;
        }
    }

    if let Ok(decoded) = general_purpose::URL_SAFE.decode(&cleaned) {
        if let Ok(s) = String::from_utf8(decoded) {
            return s;
        }
    }
    if let Ok(decoded) = general_purpose::URL_SAFE_NO_PAD.decode(&cleaned.trim_end_matches('=')) {
        if let Ok(s) = String::from_utf8(decoded) {
            return s;
        }
    }
    String::new()
}

pub fn is_supported_proxy_link(link: &str) -> bool {
    let lower = link.trim().to_ascii_lowercase();
    lower.starts_with("vless://")
        || lower.starts_with("vmess://")
        || lower.starts_with("ss://")
        || lower.starts_with("trojan://")
        || lower.starts_with("hysteria2://")
        || lower.starts_with("hy2://")
        || lower.starts_with("tuic://")
}

/// Extracts proxy URI links from raw subscription text (plain lines, base64,
/// URL-safe base64 with/without newlines, or Xray JSON array / single object).
pub fn extract_subscription_links(content: &str) -> Vec<String> {
    let trimmed = content.trim_start_matches('\u{feff}').trim();
    if trimmed.is_empty() {
        return Vec::new();
    }

    fn links_from_text(text: &str) -> Vec<String> {
        let t = text.trim_start_matches('\u{feff}').trim();
        if t.is_empty() {
            return Vec::new();
        }
        // JSON array of Xray configs or a single Xray config object
        if t.starts_with('[') {
            if let Ok(arr) = serde_json::from_str::<Vec<Value>>(t) {
                let converted: Vec<String> = arr.iter().filter_map(xray_config_to_link).collect();
                if !converted.is_empty() {
                    return converted;
                }
            }
        } else if t.starts_with('{') {
            if let Ok(obj) = serde_json::from_str::<Value>(t) {
                if let Some(link) = xray_config_to_link(&obj) {
                    return vec![link];
                }
            }
        }

        t.lines()
            .map(|l| l.trim())
            .filter(|l| is_supported_proxy_link(l))
            .map(|l| l.to_string())
            .collect()
    }

    // 1. Try decoding base64 first (most standard V2Ray/Marzban/PasarGuard/3x-ui subs)
    let decoded = decode_base64_content(trimmed);
    if !decoded.is_empty() {
        let from_decoded = links_from_text(&decoded);
        if !from_decoded.is_empty() {
            return from_decoded;
        }
    }

    // 2. Fall back to parsing the raw text (plain URI lines or Xray JSON)
    links_from_text(trimmed)
}

fn build_dns_a_query(host: &str, txid: u16) -> Option<Vec<u8>> {
    let host = host.trim().trim_end_matches('.');
    if host.is_empty() || host.len() > 253 {
        return None;
    }
    let mut pkt = Vec::with_capacity(64);
    pkt.extend_from_slice(&txid.to_be_bytes());
    pkt.extend_from_slice(&[0x01, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00]);
    for label in host.split('.') {
        if label.is_empty() || label.len() > 63 {
            return None;
        }
        pkt.push(label.len() as u8);
        pkt.extend_from_slice(label.as_bytes());
    }
    pkt.push(0x00);
    pkt.extend_from_slice(&[0x00, 0x01, 0x00, 0x01]); // QTYPE=A, QCLASS=IN
    Some(pkt)
}

fn skip_dns_name(buf: &[u8], mut pos: usize) -> Option<usize> {
    let mut hops = 0usize;
    while pos < buf.len() {
        let len = buf[pos];
        if len == 0 {
            return Some(pos + 1);
        }
        if (len & 0xC0) == 0xC0 {
            if pos + 2 > buf.len() {
                return None;
            }
            return Some(pos + 2);
        }
        pos += 1 + (len as usize);
        hops += 1;
        if hops > 128 {
            return None;
        }
    }
    None
}

fn parse_dns_a_response(buf: &[u8], expected_txid: u16) -> Option<String> {
    if buf.len() < 12 {
        return None;
    }
    if u16::from_be_bytes([buf[0], buf[1]]) != expected_txid {
        return None;
    }
    // Must be a response (QR=1) with RCODE=0
    if (buf[2] & 0x80) == 0 || (buf[3] & 0x0F) != 0 {
        return None;
    }
    let qdcount = u16::from_be_bytes([buf[4], buf[5]]) as usize;
    let ancount = u16::from_be_bytes([buf[6], buf[7]]) as usize;
    let mut pos = 12usize;
    for _ in 0..qdcount {
        pos = skip_dns_name(buf, pos)?;
        if pos + 4 > buf.len() {
            return None;
        }
        pos += 4;
    }
    for _ in 0..ancount {
        pos = skip_dns_name(buf, pos)?;
        if pos + 10 > buf.len() {
            return None;
        }
        let rtype = u16::from_be_bytes([buf[pos], buf[pos + 1]]);
        let rclass = u16::from_be_bytes([buf[pos + 2], buf[pos + 3]]);
        let rdlength = u16::from_be_bytes([buf[pos + 8], buf[pos + 9]]) as usize;
        pos += 10;
        if pos + rdlength > buf.len() {
            return None;
        }
        if rtype == 1 && rclass == 1 && rdlength == 4 {
            return Some(format!(
                "{}.{}.{}.{}",
                buf[pos],
                buf[pos + 1],
                buf[pos + 2],
                buf[pos + 3]
            ));
        }
        pos += rdlength;
    }
    None
}

#[derive(Debug, Clone)]
pub struct PhysicalNetworkInfo {
    pub interface_alias: String,
    pub gateway_ip: Option<String>,
    pub dns_servers: Vec<String>,
}

fn is_usable_adapter_dns_ipv4(ip: std::net::Ipv4Addr) -> bool {
    let oct = ip.octets();
    // Skip unspecified, loopback (fails when bound to a physical NIC), APIPA link-local,
    // and Vxray's own Wintun subnet (172.19.0.0/24).
    !ip.is_unspecified()
        && !ip.is_loopback()
        && !ip.is_link_local()
        && !(oct[0] == 172 && oct[1] == 19 && oct[2] == 0)
}

#[cfg(target_os = "windows")]
fn get_adapter_ipv4_dns_servers(target_luid_value: u64, target_if_index: u32) -> Vec<String> {
    use windows_sys::Win32::Foundation::ERROR_BUFFER_OVERFLOW;
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        GetAdaptersAddresses, GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_FRIENDLY_NAME,
        GAA_FLAG_SKIP_MULTICAST, GAA_FLAG_SKIP_UNICAST, IP_ADAPTER_ADDRESSES_LH,
    };
    use windows_sys::Win32::Networking::WinSock::{AF_INET, SOCKADDR_IN};

    let flags = GAA_FLAG_SKIP_UNICAST
        | GAA_FLAG_SKIP_ANYCAST
        | GAA_FLAG_SKIP_MULTICAST
        | GAA_FLAG_SKIP_FRIENDLY_NAME;

    let mut buf_len: u32 = 16384;
    let mut buf: Vec<u64> = vec![0u64; (buf_len as usize + 7) / 8];

    let mut ret = unsafe {
        GetAdaptersAddresses(
            AF_INET as u32,
            flags,
            std::ptr::null(),
            buf.as_mut_ptr() as *mut IP_ADAPTER_ADDRESSES_LH,
            &mut buf_len,
        )
    };
    if ret == ERROR_BUFFER_OVERFLOW && buf_len > 0 && buf_len <= 1024 * 1024 {
        buf = vec![0u64; (buf_len as usize + 7) / 8];
        ret = unsafe {
            GetAdaptersAddresses(
                AF_INET as u32,
                flags,
                std::ptr::null(),
                buf.as_mut_ptr() as *mut IP_ADAPTER_ADDRESSES_LH,
                &mut buf_len,
            )
        };
    }
    if ret != 0 {
        return Vec::new();
    }

    let mut servers = Vec::new();
    unsafe {
        let mut cur = buf.as_ptr() as *const IP_ADAPTER_ADDRESSES_LH;
        while !cur.is_null() {
            let luid_match = (*cur).Luid.Value == target_luid_value && target_luid_value != 0;
            let idx_match = (*cur).Anonymous1.Anonymous.IfIndex == target_if_index
                && target_if_index != 0;
            if luid_match || idx_match {
                let mut dns_ptr = (*cur).FirstDnsServerAddress;
                while !dns_ptr.is_null() {
                    let sa = (*dns_ptr).Address.lpSockaddr;
                    let sa_len = (*dns_ptr).Address.iSockaddrLength as usize;
                    if !sa.is_null()
                        && sa_len >= std::mem::size_of::<SOCKADDR_IN>()
                        && (*sa).sa_family == AF_INET as u16
                    {
                        let sin = &*(sa as *const SOCKADDR_IN);
                        let ip = std::net::Ipv4Addr::from(sin.sin_addr.S_un.S_addr.to_ne_bytes());
                        if is_usable_adapter_dns_ipv4(ip) {
                            let s = ip.to_string();
                            if !servers.contains(&s) {
                                servers.push(s);
                            }
                        }
                    }
                    dns_ptr = (*dns_ptr).Next;
                }
                break;
            }
            cur = (*cur).Next;
        }
    }
    servers
}

#[cfg(target_os = "windows")]
fn utf16_cstr_to_string(buf: &[u16]) -> String {
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..len]).trim().to_string()
}

#[cfg(target_os = "windows")]
fn is_virtual_or_vpn_interface(alias: &str, desc: &str) -> bool {
    let a = alias.to_ascii_lowercase();
    let d = desc.to_ascii_lowercase();
    const SKIP: &[&str] = &[
        "vxray",
        "wintun",
        "wireguard",
        "tailscale",
        "zerotier",
        "openvpn",
        "tap-windows",
        "loopback",
        "vethernet",
        "hyper-v",
        "vmware",
        "virtualbox",
        "sing-box",
        "mihomo",
        "clash",
        "nekobox",
        "v2ray",
    ];
    SKIP.iter().any(|k| a.contains(k) || d.contains(k))
}

/// Fast (<1ms, zero-subprocess) Win32 kernel routing table lookup for the active physical
/// default IPv4 network interface (e.g. "Wi-Fi" / "Ethernet") and its LAN gateway IP.
/// Used by Xray (`sockopt.interface`) to bypass Wintun cleanly like sing-box's
/// `auto_detect_interface: true`, and by DNS resolution to avoid ISP UDP-53 drops to 8.8.8.8.
#[cfg(target_os = "windows")]
pub fn get_physical_network_info() -> Option<PhysicalNetworkInfo> {
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        FreeMibTable, GetIfEntry2, GetIpForwardTable2, MIB_IF_ROW2, MIB_IPFORWARD_TABLE2,
    };
    use windows_sys::Win32::NetworkManagement::Ndis::IfOperStatusUp;
    use windows_sys::Win32::Networking::WinSock::AF_INET;

    let mut table_ptr: *mut MIB_IPFORWARD_TABLE2 = std::ptr::null_mut();
    let status = unsafe { GetIpForwardTable2(AF_INET as u16, &mut table_ptr) };
    if status != 0 || table_ptr.is_null() {
        return None;
    }

    let mut best: Option<(u8, u32, u64, u32, PhysicalNetworkInfo)> = None;
    unsafe {
        let count = (*table_ptr).NumEntries as usize;
        let rows = std::slice::from_raw_parts((*table_ptr).Table.as_ptr(), count);
        for row in rows {
            if row.DestinationPrefix.PrefixLength != 0 {
                continue;
            }
            let dst_raw = row.DestinationPrefix.Prefix.Ipv4.sin_addr.S_un.S_addr;
            if dst_raw != 0 {
                continue;
            }
            let nh_raw = row.NextHop.Ipv4.sin_addr.S_un.S_addr;
            let gw = std::net::Ipv4Addr::from(nh_raw.to_ne_bytes());
            if gw.is_loopback() || gw == std::net::Ipv4Addr::new(172, 19, 0, 1) {
                continue;
            }

            let mut if_row: MIB_IF_ROW2 = std::mem::zeroed();
            if_row.InterfaceLuid = row.InterfaceLuid;
            if GetIfEntry2(&mut if_row) != 0 {
                continue;
            }
            if if_row.OperStatus != IfOperStatusUp {
                continue;
            }
            // Skip software loopback (24) and tunnel interfaces (131)
            if if_row.Type == 24 || if_row.Type == 131 {
                continue;
            }

            let alias = utf16_cstr_to_string(&if_row.Alias);
            let desc = utf16_cstr_to_string(&if_row.Description);
            if alias.is_empty() || is_virtual_or_vpn_interface(&alias, &desc) {
                continue;
            }

            let gw_opt = if gw.is_unspecified() {
                None
            } else {
                Some(gw.to_string())
            };
            // Prefer routes with an explicit IPv4 gateway (tier 0) over On-link routes (tier 1),
            // then lowest route metric.
            let tier = if gw_opt.is_some() { 0u8 } else { 1u8 };
            let metric = row.Metric;
            let luid_val = if_row.InterfaceLuid.Value;
            let if_index = if_row.InterfaceIndex;
            let candidate = PhysicalNetworkInfo {
                interface_alias: alias,
                gateway_ip: gw_opt,
                dns_servers: Vec::new(),
            };
            match &best {
                Some((best_tier, best_metric, _, _, _))
                    if (tier, metric) >= (*best_tier, *best_metric) => {}
                _ => best = Some((tier, metric, luid_val, if_index, candidate)),
            }
        }
        FreeMibTable(table_ptr as *const _);
    }

    best.map(|(_, _, luid_val, if_index, mut info)| {
        info.dns_servers = get_adapter_ipv4_dns_servers(luid_val, if_index);
        info
    })
}

#[cfg(not(target_os = "windows"))]
pub fn get_physical_network_info() -> Option<PhysicalNetworkInfo> {
    let content = std::fs::read_to_string("/etc/resolv.conf").ok()?;
    let mut dns_servers = Vec::new();
    for line in content.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("nameserver") {
            if let Some(tok) = rest.split_whitespace().next() {
                if let Ok(ip) = tok.parse::<std::net::Ipv4Addr>() {
                    if is_usable_adapter_dns_ipv4(ip) {
                        let s = ip.to_string();
                        if !dns_servers.contains(&s) {
                            dns_servers.push(s);
                        }
                    }
                }
            }
        }
    }
    if dns_servers.is_empty() {
        None
    } else {
        Some(PhysicalNetworkInfo {
            interface_alias: String::new(),
            gateway_ip: None,
            dns_servers,
        })
    }
}

fn get_physical_gateway_for_dns() -> Option<String> {
    get_physical_network_info().and_then(|info| info.gateway_ip)
}

/// Returns true if any active physical (non-TUN, non-virtual) network adapter currently carries
/// a global IPv6 default route (`::/0`). Used so IPv4-only PCs never get a synthetic IPv6
/// Wintun address or 100+ split IPv6 routes that trigger Happy Eyeballs stalls.
#[cfg(target_os = "windows")]
pub fn has_physical_global_ipv6_route() -> bool {
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        FreeMibTable, GetIfEntry2, GetIpForwardTable2, MIB_IF_ROW2, MIB_IPFORWARD_TABLE2,
    };
    use windows_sys::Win32::NetworkManagement::Ndis::IfOperStatusUp;
    use windows_sys::Win32::Networking::WinSock::AF_INET6;

    let mut table_ptr: *mut MIB_IPFORWARD_TABLE2 = std::ptr::null_mut();
    let status = unsafe { GetIpForwardTable2(AF_INET6 as u16, &mut table_ptr) };
    if status != 0 || table_ptr.is_null() {
        return false;
    }

    let mut found = false;
    unsafe {
        let count = (*table_ptr).NumEntries as usize;
        let rows = std::slice::from_raw_parts((*table_ptr).Table.as_ptr(), count);
        for row in rows {
            if row.DestinationPrefix.PrefixLength != 0 {
                continue;
            }
            let mut if_row: MIB_IF_ROW2 = std::mem::zeroed();
            if_row.InterfaceLuid = row.InterfaceLuid;
            if GetIfEntry2(&mut if_row) != 0 {
                continue;
            }
            if if_row.OperStatus != IfOperStatusUp {
                continue;
            }
            if if_row.Type == 24 || if_row.Type == 131 {
                continue;
            }
            let alias = utf16_cstr_to_string(&if_row.Alias);
            let desc = utf16_cstr_to_string(&if_row.Description);
            if alias.is_empty() || is_virtual_or_vpn_interface(&alias, &desc) {
                continue;
            }
            found = true;
            break;
        }
        FreeMibTable(table_ptr as *const _);
    }
    found
}

#[cfg(not(target_os = "windows"))]
pub fn has_physical_global_ipv6_route() -> bool {
    true
}

static SERVER_IP_CACHE: once_cell::sync::Lazy<
    std::sync::Mutex<std::collections::HashMap<String, (String, std::time::Instant)>>,
> = once_cell::sync::Lazy::new(|| std::sync::Mutex::new(std::collections::HashMap::new()));

const SERVER_IP_CACHE_TTL: std::time::Duration = std::time::Duration::from_secs(300);

fn get_cached_server_ip(host: &str) -> Option<String> {
    let key = host.trim().to_ascii_lowercase();
    let cache = SERVER_IP_CACHE.lock().ok()?;
    let (ip, ts) = cache.get(&key)?;
    if ts.elapsed() < SERVER_IP_CACHE_TTL {
        Some(ip.clone())
    } else {
        None
    }
}

fn cache_server_ip(host: &str, ip: &str) {
    if host.trim().is_empty() || !is_ip_address(ip) {
        return;
    }
    if let Ok(mut cache) = SERVER_IP_CACHE.lock() {
        if cache.len() > 512 {
            let cutoff = SERVER_IP_CACHE_TTL;
            cache.retain(|_, (_, ts)| ts.elapsed() < cutoff);
        }
        cache.insert(
            host.trim().to_ascii_lowercase(),
            (ip.to_string(), std::time::Instant::now()),
        );
    }
}

pub fn get_physical_interface_name() -> Option<String> {
    get_physical_network_info().map(|info| info.interface_alias)
}

fn resolve_host_ipv4_via_udp(host: &str, dns_ip: &str) -> Option<String> {
    let txid: u16 = 0x5678;
    let query = build_dns_a_query(host, txid)?;
    let sock = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    let _ = sock.set_read_timeout(Some(std::time::Duration::from_millis(900)));
    let _ = sock.set_write_timeout(Some(std::time::Duration::from_millis(900)));
    sock.send_to(&query, (dns_ip, 53)).ok()?;
    let mut buf = [0u8; 512];
    let (n, _) = sock.recv_from(&mut buf).ok()?;
    parse_dns_a_response(&buf[..n], txid)
}

/// Resolves a proxy server hostname to an IPv4 address quickly and safely.
/// - Returns instantly from the in-memory 5-minute cache when already resolved (e.g. via latency tests).
/// - In TUN mode, races LAN gateway UDP/53 and OS `ToSocketAddrs` in parallel so switching servers
///   while `vxray-tun.exe` (`strict_route: true`) blocks non-TUN UDP/53 via Windows WFP never stalls
///   for 900 ms before falling back.
/// - Outside TUN mode, queries the physical LAN gateway over UDP/53 first (~5 ms).
fn resolve_server_host_ip(host: &str, port: u16, tun_mode: bool) -> String {
    if is_ip_address(host) {
        return host.to_string();
    }
    if let Some(cached) = get_cached_server_ip(host) {
        return cached;
    }

    let gw = get_physical_gateway_for_dns();
    if !tun_mode {
        if let Some(gw_ip) = gw.as_deref() {
            if let Some(ip) = resolve_host_ipv4_via_udp(host, gw_ip) {
                cache_server_ip(host, &ip);
                return ip;
            }
        }
    }

    let (tx, rx) = std::sync::mpsc::channel::<Option<String>>();

    // In TUN mode, race direct LAN UDP/53 against OS resolver in parallel.
    // On cold TUN start (WFP not active yet) UDP/53 wins in ~5ms; on warm TUN switch
    // (WFP blocks UDP/53 for non-tun processes) OS resolver wins via the live tunnel in ~50ms.
    let mut pending = 1usize;
    if tun_mode {
        if let Some(gw_ip) = gw {
            let host_udp = host.to_string();
            let tx_udp = tx.clone();
            pending += 1;
            std::thread::spawn(move || {
                let _ = tx_udp.send(resolve_host_ipv4_via_udp(&host_udp, &gw_ip));
            });
        }
    }

    let host_os = host.to_string();
    std::thread::spawn(move || {
        use std::net::ToSocketAddrs;
        let resolved = (host_os.as_str(), port).to_socket_addrs().ok().and_then(|iter| {
            let addrs: Vec<std::net::SocketAddr> = iter.collect();
            addrs
                .iter()
                .find(|a| a.is_ipv4())
                .or_else(|| addrs.first())
                .map(|a| a.ip().to_string())
        });
        let _ = tx.send(resolved);
    });

    let deadline = std::time::Instant::now()
        + if tun_mode {
            std::time::Duration::from_millis(1800)
        } else {
            std::time::Duration::from_millis(3000)
        };

    for _ in 0..pending {
        let Some(rem) = deadline.checked_duration_since(std::time::Instant::now()) else {
            break;
        };
        match rx.recv_timeout(rem) {
            Ok(Some(ip)) if is_ip_address(&ip) => {
                cache_server_ip(host, &ip);
                return ip;
            }
            Ok(_) => continue,
            Err(_) => break,
        }
    }

    host.to_string()
}

pub fn is_ip_address(addr: &str) -> bool {
    addr.parse::<std::net::IpAddr>().is_ok()
}

pub fn is_ip_or_cidr(pat: &str) -> bool {
    if let Some((ip, mask)) = pat.split_once('/') {
        ip.parse::<std::net::IpAddr>().is_ok() && mask.parse::<u8>().is_ok()
    } else {
        is_ip_address(pat)
    }
}

pub fn clean_routing_pattern(pat: &str) -> String {
    let mut cleaned = pat.trim_start_matches("http://").trim_start_matches("https://");
    if let Some(idx) = cleaned.find('/') {
        if !is_ip_or_cidr(pat) {
            cleaned = &cleaned[..idx];
        }
    }
    cleaned.to_string()
}

fn parse_query(url: &Url) -> std::collections::HashMap<String, String> {
    url.query_pairs().into_owned().collect()
}

pub fn parse_vless(link: &str) -> Option<Value> {
    let url = Url::parse(link).ok()?;
    let uuid = percent_encoding::percent_decode_str(url.username()).decode_utf8_lossy().to_string();
    let host = url.host_str()?;
    let port = url.port().unwrap_or(443);
    let params = parse_query(&url);

    let mut out = json!({
        "type": "vless",
        "tag": "proxy",
        "server": host,
        "server_port": port,
        "uuid": uuid,
        "packet_encoding": "xudp"
    });

    let transport = params.get("type").map(|s| s.as_str()).unwrap_or("tcp");
    // XTLS Vision flow is only valid on raw/TCP transports (strip if a provider adds it to ws/xhttp/grpc)
    if let Some(flow) = params.get("flow") {
        if !flow.is_empty() && (transport == "tcp" || transport == "raw" || transport.is_empty()) {
            out["flow"] = json!(flow);
        }
    }

    // Preserve VLESS encryption parameter (e.g. mlkem768x25519plus.native.0rtt.xxx)
    if let Some(enc) = params.get("encryption") {
        if !enc.is_empty() {
            out["encryption"] = json!(enc);
        }
    }

    let security = params.get("security").map(|s| s.as_str()).unwrap_or("");
    if security == "tls" {
        let pin_sha = params
            .get("pcs")
            .or_else(|| params.get("pinSHA256"))
            .or_else(|| params.get("pinsha256"))
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let verify_by_name = params
            .get("vcn")
            .or_else(|| params.get("verifyPeerCertByName"))
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let explicit_insecure = params
            .get("allowInsecure")
            .or_else(|| params.get("insecure"))
            .or_else(|| params.get("allow_insecure"))
            .map(|s| s.trim().to_ascii_lowercase());
        // Match V2RayN default and our Trojan/VMess/Hy2/TUIC parsers: allow mismatched CDN/relay
        // certificates unless the link explicitly sets allowInsecure=0 or pins a SHA-256 cert.
        let insecure = if pin_sha.is_some() {
            false
        } else {
            match explicit_insecure.as_deref() {
                Some("0") | Some("false") => false,
                Some("1") | Some("true") => true,
                _ => true,
            }
        };

        let mut tls = json!({
            "enabled": true,
            "server_name": params.get("sni").filter(|s| !s.is_empty()).unwrap_or(&host.to_string()),
            "insecure": insecure,
        });
        if let Some(pin) = pin_sha {
            tls["pinned_cert_sha256"] = json!(pin);
        }
        if let Some(vcn) = verify_by_name {
            tls["verify_peer_cert_by_name"] = json!(vcn);
        }
        if let Some(alpn) = params.get("alpn") {
            let alpns: Vec<&str> = alpn.split(',').map(|s| s.trim()).filter(|s| !s.is_empty()).collect();
            if !alpns.is_empty() {
                tls["alpn"] = json!(alpns);
            }
        } else {
            let transport = params.get("type").map(|s| s.as_str()).unwrap_or("tcp");
            if transport == "ws" {
                tls["alpn"] = json!(["http/1.1"]);
            } else if transport == "grpc" || transport == "httpupgrade" || transport == "xhttp" || transport == "splithttp" || transport == "h2" || transport == "http" {
                tls["alpn"] = json!(["h2"]);
            }
        }
        if let Some(fp) = params.get("fp") {
            if !fp.is_empty() {
                tls["utls"] = json!({
                    "enabled": true,
                    "fingerprint": fp
                });
            }
        }
        out["tls"] = tls;
    } else if security == "reality" {
        let mut reality = json!({
            "enabled": true,
            "public_key": params.get("pbk").unwrap_or(&"".to_string()),
            "short_id": params.get("sid").unwrap_or(&"".to_string())
        });
        if let Some(spx) = params.get("spx") {
            if !spx.is_empty() {
                reality["spider_x"] = json!(spx);
            }
        }
        if let Some(pqv) = params.get("pqv") {
            if !pqv.is_empty() {
                reality["mldsa65_verify"] = json!(pqv);
            }
        }
        let mut tls = json!({
            "enabled": true,
            "server_name": params.get("sni").filter(|s| !s.is_empty()).unwrap_or(&host.to_string()),
            "reality": reality
        });
        let fp = params.get("fp").map(|s| s.as_str()).unwrap_or("chrome");
        if !fp.is_empty() {
            tls["utls"] = json!({
                "enabled": true,
                "fingerprint": fp
            });
        }
        if let Some(alpn) = params.get("alpn") {
            let alpns: Vec<&str> = alpn.split(',').map(|s| s.trim()).filter(|s| !s.is_empty()).collect();
            if !alpns.is_empty() {
                tls["alpn"] = json!(alpns);
            }
        } else {
            let transport = params.get("type").map(|s| s.as_str()).unwrap_or("tcp");
            if transport == "ws" {
                tls["alpn"] = json!(["http/1.1"]);
            } else if transport == "grpc" || transport == "httpupgrade" || transport == "xhttp" || transport == "splithttp" || transport == "h2" || transport == "http" {
                tls["alpn"] = json!(["h2"]);
            }
        }
        out["tls"] = tls;
    }

    let transport = params.get("type").map(|s| s.as_str()).unwrap_or("tcp");
    let host_string = host.to_string();
    let effective_http_host = params
        .get("host")
        .filter(|s| !s.is_empty())
        .or_else(|| params.get("sni").filter(|s| !s.is_empty()))
        .unwrap_or(&host_string);
    match transport {
        "ws" => {
            out["transport"] = json!({
                "type": "ws",
                "path": params.get("path").unwrap_or(&"/".to_string()),
                "headers": {
                    "Host": effective_http_host
                }
            });
        }
        "grpc" => {
            out["transport"] = json!({
                "type": "grpc",
                "service_name": params.get("serviceName").unwrap_or(&"".to_string())
            });
        }
        "httpupgrade" => {
            out["transport"] = json!({
                "type": "httpupgrade",
                "path": params.get("path").unwrap_or(&"/".to_string()),
                "host": effective_http_host
            });
        }
        "xhttp" | "splithttp" => {
            let mut xhttp = json!({
                "type": "xhttp",
                "path": params.get("path").unwrap_or(&"/".to_string()),
                "host": effective_http_host
            });
            if let Some(mode) = params.get("mode") {
                if !mode.is_empty() {
                    xhttp["mode"] = json!(mode);
                }
            }
            if let Some(extra_raw) = params.get("extra") {
                if !extra_raw.is_empty() {
                    if let Ok(extra_json) = serde_json::from_str::<Value>(extra_raw) {
                        xhttp["extra"] = extra_json;
                    }
                }
            }
            out["transport"] = xhttp;
        }
        "h2" | "http" => {
            out["transport"] = json!({
                "type": "http",
                "host": [effective_http_host],
                "path": params.get("path").unwrap_or(&"/".to_string())
            });
        }
        "tcp" | _ => {
            let mut t = json!({
                "type": "tcp"
            });
            if let Some(header) = params.get("headerType") {
                if header == "http" {
                    t["header_type"] = json!("http");
                    let mut host_arr = vec![host.to_string()];
                    if let Some(h) = params.get("host") {
                        if !h.is_empty() {
                            host_arr = vec![h.to_string()];
                        }
                    }
                    t["host"] = json!(host_arr);
                    t["path"] = json!(params.get("path").unwrap_or(&"/".to_string()));
                }
            }
            out["transport"] = t;
        }
    }

    Some(out)
}

pub fn parse_vmess(link: &str) -> Option<Value> {
    let b64 = link.strip_prefix("vmess://")?;
    let decoded = decode_base64_content(b64);
    let v: Value = serde_json::from_str(&decoded).ok()?;

    let host = v.get("add")?.as_str()?;
    let port = v.get("port")?;
    // port could be int or string
    let port_num = if port.is_string() {
        port.as_str().unwrap().parse::<u16>().ok()?
    } else {
        port.as_u64()? as u16
    };

    let mut out = json!({
        "type": "vmess",
        "tag": "proxy",
        "server": host,
        "server_port": port_num,
        "uuid": v.get("id").and_then(|v| v.as_str()).unwrap_or(""),
        "security": "auto",
        "alter_id": v.get("aid").and_then(|v| if v.is_string() { v.as_str().unwrap().parse::<u16>().ok() } else { Some(v.as_u64().unwrap_or(0) as u16) }).unwrap_or(0)
    });

    let tls = v.get("tls").and_then(|v| v.as_str()).unwrap_or("");
    let vmess_sni = v
        .get("sni")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .unwrap_or(host);
    if tls == "tls" {
        out["tls"] = json!({
            "enabled": true,
            "server_name": vmess_sni,
            "insecure": true
        });
    }

    let vmess_host_fallback = v
        .get("host")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .or_else(|| v.get("sni").and_then(|v| v.as_str()).filter(|s| !s.is_empty()))
        .unwrap_or(host);

    let net = v.get("net").and_then(|v| v.as_str()).unwrap_or("tcp");
    match net {
        "ws" => {
            let path = v.get("path").and_then(|v| v.as_str()).filter(|s| !s.is_empty()).unwrap_or("/");
            out["transport"] = json!({
                "type": "ws",
                "path": path,
                "headers": { "Host": vmess_host_fallback }
            });
        }
        "grpc" => {
            let service_name = v.get("path").and_then(|v| v.as_str()).unwrap_or("");
            out["transport"] = json!({
                "type": "grpc",
                "service_name": service_name
            });
        }
        "httpupgrade" => {
            let path = v.get("path").and_then(|v| v.as_str()).filter(|s| !s.is_empty()).unwrap_or("/");
            out["transport"] = json!({
                "type": "httpupgrade",
                "path": path,
                "host": vmess_host_fallback
            });
        }
        "xhttp" | "splithttp" => {
            let path = v.get("path").and_then(|v| v.as_str()).filter(|s| !s.is_empty()).unwrap_or("/");
            let mut xhttp = json!({
                "type": "xhttp",
                "path": path,
                "host": vmess_host_fallback
            });
            if let Some(mode) = v.get("mode") {
                if let Some(m_str) = mode.as_str() {
                    if !m_str.is_empty() {
                        xhttp["mode"] = json!(m_str);
                    }
                }
            }
            out["transport"] = xhttp;
        }
        "h2" | "http" => {
            let path = v.get("path").and_then(|v| v.as_str()).filter(|s| !s.is_empty()).unwrap_or("/");
            out["transport"] = json!({
                "type": "http",
                "host": [vmess_host_fallback],
                "path": path
            });
        }
        "tcp" | _ => {
            let header_type = v.get("type").and_then(|v| v.as_str()).unwrap_or("none");
            let mut t = json!({ "type": "tcp" });
            if header_type == "http" {
                t["header_type"] = json!("http");
                let path = v.get("path").and_then(|v| v.as_str()).filter(|s| !s.is_empty()).unwrap_or("/");
                t["host"] = json!(vec![vmess_host_fallback]);
                t["path"] = json!(path);
            }
            out["transport"] = t;
        }
    }

    Some(out)
}

pub fn parse_ss(link: &str) -> Option<Value> {
    let url = Url::parse(link).ok()?;

    let (method, password, host, port) = if let Some(host) = url.host_str() {
        // SIP002 format: ss://base64(method:password)@host:port or plaintext ss://method:password@host:port
        if let Some(raw_pass) = url.password() {
            let m = percent_encoding::percent_decode_str(url.username()).decode_utf8_lossy().to_string();
            let p = percent_encoding::percent_decode_str(raw_pass).decode_utf8_lossy().to_string();
            (m, p, host.to_string(), url.port()?)
        } else {
            let raw_user = percent_encoding::percent_decode_str(url.username()).decode_utf8_lossy();
            let decoded_user = decode_base64_content(&raw_user);
            let (m, p) = decoded_user.split_once(':')?;
            (m.to_string(), p.to_string(), host.to_string(), url.port()?)
        }
    } else {
        // Legacy format: ss://base64(method:password@host:port)
        let b64 = link.strip_prefix("ss://")?.split('#').next()?;
        let decoded = decode_base64_content(b64);
        let (auth, addr) = decoded.rsplit_once('@')?;
        let (m, p) = auth.split_once(':')?;
        let (h, port_str) = addr.rsplit_once(':')?;
        (
            m.to_string(),
            p.to_string(),
            h.trim_matches(|c| c == '[' || c == ']').to_string(),
            port_str.parse().ok()?,
        )
    };

    Some(json!({
        "type": "shadowsocks",
        "tag": "proxy",
        "server": host,
        "server_port": port,
        "method": method,
        "password": password
    }))
}

pub fn parse_trojan(link: &str) -> Option<Value> {
    let url = Url::parse(link).ok()?;
    let password = percent_encoding::percent_decode_str(url.username()).decode_utf8_lossy().to_string();
    let host = url.host_str()?;
    let port = url.port().unwrap_or(443);
    let params = parse_query(&url);

    let mut out = json!({
        "type": "trojan",
        "tag": "proxy",
        "server": host,
        "server_port": port,
        "password": password
    });

    let security = params.get("security").map(|s| s.as_str()).unwrap_or("tls");
    if security == "tls" {
        let pin_sha = params
            .get("pcs")
            .or_else(|| params.get("pinSHA256"))
            .or_else(|| params.get("pinsha256"))
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let verify_by_name = params
            .get("vcn")
            .or_else(|| params.get("verifyPeerCertByName"))
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let explicit_insecure = params
            .get("allowInsecure")
            .or_else(|| params.get("insecure"))
            .or_else(|| params.get("allow_insecure"))
            .map(|s| s.trim().to_ascii_lowercase());
        let insecure = if pin_sha.is_some() {
            false
        } else {
            match explicit_insecure.as_deref() {
                Some("0") | Some("false") => false,
                _ => true,
            }
        };

        let mut tls = json!({
            "enabled": true,
            "server_name": params.get("sni").filter(|s| !s.is_empty()).unwrap_or(&host.to_string()),
            "insecure": insecure
        });
        if let Some(pin) = pin_sha {
            tls["pinned_cert_sha256"] = json!(pin);
        }
        if let Some(vcn) = verify_by_name {
            tls["verify_peer_cert_by_name"] = json!(vcn);
        }
        if let Some(alpn) = params.get("alpn") {
            let alpns: Vec<&str> = alpn.split(',').map(|s| s.trim()).filter(|s| !s.is_empty()).collect();
            if !alpns.is_empty() {
                tls["alpn"] = json!(alpns);
            }
        } else {
            let transport = params.get("type").map(|s| s.as_str()).unwrap_or("tcp");
            if transport == "ws" {
                tls["alpn"] = json!(["http/1.1"]);
            } else if transport == "grpc" || transport == "httpupgrade" || transport == "xhttp" || transport == "splithttp" || transport == "h2" || transport == "http" {
                tls["alpn"] = json!(["h2"]);
            }
        }
        if let Some(fp) = params.get("fp") {
            if !fp.is_empty() {
                tls["utls"] = json!({
                    "enabled": true,
                    "fingerprint": fp
                });
            }
        }
        out["tls"] = tls;
    } else if security == "reality" {
        let mut tls = json!({
            "enabled": true,
            "server_name": params.get("sni").filter(|s| !s.is_empty()).map(|s| s.as_str()).unwrap_or(host),
            "reality": {
                "enabled": true,
                "public_key": params.get("pbk").unwrap_or(&"".to_string()),
                "short_id": params.get("sid").unwrap_or(&"".to_string())
            }
        });
        let fp = params.get("fp").map(|s| s.as_str()).unwrap_or("chrome");
        if !fp.is_empty() {
            tls["utls"] = json!({
                "enabled": true,
                "fingerprint": fp
            });
        }
        out["tls"] = tls;
    } else if security == "none" || security.is_empty() {
        // No TLS — nothing to add
    } else if security != "" {
        // Default: treat as TLS for unrecognized security values
        out["tls"] = json!({
            "enabled": true,
            "server_name": params.get("sni").filter(|s| !s.is_empty()).map(|s| s.as_str()).unwrap_or(host),
            "insecure": true
        });
    }

    let transport = params.get("type").map(|s| s.as_str()).unwrap_or("tcp");
    let host_string = host.to_string();
    let effective_http_host = params
        .get("host")
        .filter(|s| !s.is_empty())
        .or_else(|| params.get("sni").filter(|s| !s.is_empty()))
        .unwrap_or(&host_string);
    match transport {
        "ws" => {
            out["transport"] = json!({
                "type": "ws",
                "path": params.get("path").unwrap_or(&"/".to_string()),
                "headers": {
                    "Host": effective_http_host
                }
            });
        }
        "grpc" => {
            out["transport"] = json!({
                "type": "grpc",
                "service_name": params.get("serviceName").unwrap_or(&"".to_string())
            });
        }
        "httpupgrade" => {
            out["transport"] = json!({
                "type": "httpupgrade",
                "path": params.get("path").unwrap_or(&"/".to_string()),
                "host": effective_http_host
            });
        }
        "xhttp" | "splithttp" => {
            let mut xhttp = json!({
                "type": "xhttp",
                "path": params.get("path").unwrap_or(&"/".to_string()),
                "host": effective_http_host
            });
            if let Some(mode) = params.get("mode") {
                if !mode.is_empty() {
                    xhttp["mode"] = json!(mode);
                }
            }
            if let Some(extra_raw) = params.get("extra") {
                if !extra_raw.is_empty() {
                    if let Ok(extra_json) = serde_json::from_str::<Value>(extra_raw) {
                        xhttp["extra"] = extra_json;
                    }
                }
            }
            out["transport"] = xhttp;
        }
        "h2" | "http" => {
            out["transport"] = json!({
                "type": "http",
                "host": [effective_http_host],
                "path": params.get("path").unwrap_or(&"/".to_string())
            });
        }
        "tcp" | _ => {
            if let Some(header) = params.get("headerType") {
                if header == "http" {
                    let mut host_arr = vec![host.to_string()];
                    if let Some(h) = params.get("host") {
                        if !h.is_empty() {
                            host_arr = vec![h.to_string()];
                        }
                    }
                    out["transport"] = json!({
                        "type": "tcp",
                        "header_type": "http",
                        "host": host_arr,
                        "path": params.get("path").unwrap_or(&"/".to_string())
                    });
                }
            }
        }
    }

    Some(out)
}

pub fn parse_hysteria2(link: &str) -> Option<Value> {
    let url = Url::parse(link).ok()?;
    let password = url.username();
    let host = url.host_str()?;
    let port = url.port().unwrap_or(443);
    let params = parse_query(&url);

    Some(json!({
        "type": "hysteria2",
        "tag": "proxy",
        "server": host,
        "server_port": port,
        "password": password,
        "tls": {
            "enabled": true,
            "server_name": params.get("sni").filter(|s| !s.is_empty()).map(|s| s.as_str()).unwrap_or(host),
            "insecure": true
        }
    }))
}

pub fn parse_tuic(link: &str) -> Option<Value> {
    let url = Url::parse(link).ok()?;
    let uuid = url.username();
    let password = url.password().unwrap_or("");
    let host = url.host_str()?;
    let port = url.port().unwrap_or(443);
    let params = parse_query(&url);

    Some(json!({
        "type": "tuic",
        "tag": "proxy",
        "server": host,
        "server_port": port,
        "uuid": uuid,
        "password": password,
        "congestion_control": "bbr",
        "tls": {
            "enabled": true,
            "server_name": params.get("sni").filter(|s| !s.is_empty()).map(|s| s.as_str()).unwrap_or(host),
            "insecure": true
        }
    }))
}

pub fn clean_singbox_proxy(mut proxy: Value) -> Value {
    let mut remove_transport = false;
    let mut transport_type = String::new();
    if let Some(transport) = proxy.get_mut("transport").and_then(|t| t.as_object_mut()) {
        let t_type = transport.get("type").and_then(|t| t.as_str()).unwrap_or("").to_string();
        transport_type = t_type.clone();
        if t_type == "tcp" {
            // Plain TCP or TCP+http header: remove entirely for Sing-box
            remove_transport = true;
        } else if t_type == "ws" || t_type == "httpupgrade" {
            if let Some(path_val) = transport.get("path").and_then(|p| p.as_str()) {
                let path_str = path_val.to_string();
                let mut real_path = path_str.clone();
                let mut ed_val: Option<u32> = None;
                let mut eh_val: Option<String> = None;

                if let Some(q_idx) = path_str.find('?') {
                    let base = &path_str[..q_idx];
                    let query = &path_str[q_idx + 1..];
                    let mut kept_pairs: Vec<&str> = Vec::new();
                    for pair in query.split('&') {
                        if pair.is_empty() {
                            continue;
                        }
                        if let Some(v) = pair.strip_prefix("ed=") {
                            if let Ok(ed) = v.parse::<u32>() {
                                ed_val = Some(ed);
                                continue;
                            }
                        }
                        if let Some(v) = pair.strip_prefix("eh=") {
                            let decoded = percent_encoding::percent_decode_str(v).decode_utf8_lossy().to_string();
                            if !decoded.is_empty() {
                                eh_val = Some(decoded);
                                continue;
                            }
                        }
                        kept_pairs.push(pair);
                    }
                    let normalized_base = if base.is_empty() {
                        "/".to_string()
                    } else if base.starts_with('/') {
                        base.to_string()
                    } else {
                        format!("/{}", base)
                    };
                    real_path = if kept_pairs.is_empty() {
                        normalized_base
                    } else {
                        format!("{}?{}", normalized_base, kept_pairs.join("&"))
                    };
                } else if real_path.is_empty() {
                    real_path = "/".to_string();
                } else if !real_path.starts_with('/') {
                    real_path = format!("/{}", real_path);
                }

                transport.insert("path".to_string(), json!(real_path));
                if let Some(ed) = ed_val {
                    if ed > 0 && t_type == "ws" {
                        transport.insert("max_early_data".to_string(), json!(ed));
                        transport.insert(
                            "early_data_header_name".to_string(),
                            json!(eh_val.unwrap_or_else(|| "Sec-WebSocket-Protocol".to_string())),
                        );
                    }
                }
            }
        } else if t_type == "xhttp" {
            // Remove Xray-only xhttp fields unsupported by Sing-box
            transport.remove("mode");
            transport.remove("extra");
        }
    }
    if remove_transport {
        proxy.as_object_mut().unwrap().remove("transport");
    }

    // Strip Xray-only TLS fields and ensure WebSocket / HTTPUpgrade never negotiates pure h2 ALPN
    // (HTTP/1.1 Upgrade breaks over an h2-negotiated TLS stream in Sing-box -> HTTP 502 / EOF).
    if let Some(tls) = proxy.get_mut("tls").and_then(|t| t.as_object_mut()) {
        tls.remove("pinned_cert_sha256");
        tls.remove("verify_peer_cert_by_name");
        if let Some(reality) = tls.get_mut("reality").and_then(|r| r.as_object_mut()) {
            reality.remove("spider_x");
            reality.remove("mldsa65_verify");
        }
        if transport_type == "ws" || transport_type == "httpupgrade" {
            let needs_http11 = tls
                .get("alpn")
                .and_then(|a| a.as_array())
                .map(|arr| !arr.iter().any(|v| v.as_str() == Some("http/1.1")))
                .unwrap_or(false);
            if needs_http11 {
                tls.insert("alpn".to_string(), json!(["http/1.1"]));
            }
        }
    }

    // Remove the encryption field since it's Xray-only and Sing-box rejects it
    if let Some(obj) = proxy.as_object_mut() {
        obj.remove("encryption");
    }
    proxy
}

pub fn parse_link(link: &str) -> Option<Value> {
    let link = link.trim();
    if link.starts_with("vless://") {
        parse_vless(link)
    } else if link.starts_with("vmess://") {
        parse_vmess(link)
    } else if link.starts_with("ss://") {
        parse_ss(link)
    } else if link.starts_with("trojan://") {
        parse_trojan(link)
    } else if link.starts_with("hysteria2://") || link.starts_with("hy2://") {
        parse_hysteria2(link)
    } else if link.starts_with("tuic://") {
        parse_tuic(link)
    } else {
        None
    }
}

pub fn extract_host_and_port(link: &str) -> Option<(String, u16)> {
    if let Some(v) = parse_link(link) {
        if let (Some(server), Some(port)) = (
            v.get("server").and_then(|s| s.as_str()),
            v.get("server_port").and_then(|p| p.as_u64()),
        ) {
            return Some((server.to_string(), port as u16));
        }
    }
    None
}

// ===== Iran domains & IPs for bypass =====
fn iran_domains() -> Vec<&'static str> {
    vec![
        ".ir",
        "digikala.com",
        "snapp.ir",
        "shaparak.ir",
        "saman.ir",
        "ap.ir",
        "irancell.ir",
        "mci.ir",
        "rightel.ir",
        "bale.ai",
        "rubika.ir",
        "eitaa.com",
        "tebyan.net",
        "iribnews.ir",
        "varzesh3.com",
        "telewebion.com",
        "filimo.com",
        "aparat.com",
        "namasha.com",
        "tamasha.com",
        "divar.ir",
        "sheypoor.com",
        "torob.com",
        "emalls.ir",
        "tgju.org",
        "codal.ir",
        "irankhodro.ir",
        "saipacorp.com",
        "snapp.taxi",
        "tapsi.ir",
        "alibaba.ir",
        "flytoday.ir",
        "mrbilit.ir",
        "ghatreh.com",
        "khabaronline.ir",
        "tabnak.ir",
        "farsnews.ir",
        "isna.ir",
        "mehrnews.com",
        "tasnimnews.com",
        "yjc.ir",
        "irna.ir",
        "alef.ir",
        "entekhab.ir",
        "jamejamonline.ir",
        "eghtesadonline.com",
        "boursenews.ir",
        "sena.ir",
        "ifb.ir",
        "tsetmc.com",
        "fipiran.ir",
        "bmi.ir",
        "bankmellat.ir",
        "bpi.ir",
        "banksepah.ir",
        "bsi.ir",
        "tejaratbank.ir",
        "refah-bank.ir",
        "sb24.ir",
        "en-bank.ir",
        "bank-maskan.ir",
        "postbank.ir",
        "keshavarzi.ir",
        "bki.ir",
        "eghtesadnovin.com",
        "bankmelli-iran.com",
        "parsianbank.ir",
        "karafarinbank.ir",
        "sinabank.ir",
        "ghbi.ir",
        "shahr-bank.ir",
        "day24.ir",
        "hekmatbank.ir",
        "middleeastbank.ir",
        "tourismbank.ir",
        "ivbb.ir",
        "ansarbank.ir",
        "melatbank.org",
        "bim.ir",
        "emofid.com",
        "agah.com",
        "exir.io",
        "ramzinex.com",
        "nobitex.ir",
        "wallex.ir",
        "bitpin.ir",
        "aban-tether.com",
    ]
}

fn iran_ip_cidrs() -> Vec<&'static str> {
    vec![
        "2.144.0.0/14",
        "2.176.0.0/12",
        "5.1.43.0/24",
        "5.22.0.0/17",
        "5.22.192.0/21",
        "5.23.112.0/21",
        "5.34.192.0/20",
        "5.42.217.0/24",
        "5.42.223.0/24",
        "5.52.0.0/15",
        "5.56.128.0/22",
        "5.57.32.0/21",
        "5.62.160.0/19",
        "5.63.8.0/21",
        "5.72.0.0/13",
        "5.104.208.0/21",
        "5.106.0.0/16",
        "5.112.0.0/12",
        "5.134.128.0/18",
        "5.160.0.0/16",
        "5.190.0.0/16",
        "5.198.160.0/19",
        "5.200.64.0/18",
        "5.201.128.0/17",
        "5.202.0.0/16",
        "5.208.0.0/12",
        "31.2.0.0/17",
        "31.7.64.0/21",
        "31.14.80.0/20",
        "31.24.200.0/21",
        "31.40.0.0/18",
        "31.56.0.0/14",
        "37.10.64.0/22",
        "37.19.0.0/17",
        "37.32.0.0/14",
        "37.44.56.0/21",
        "37.63.128.0/17",
        "37.98.0.0/17",
        "37.114.192.0/18",
        "37.128.240.0/20",
        "37.129.0.0/16",
        "37.130.200.0/21",
        "37.137.0.0/16",
        "37.143.144.0/21",
        "37.148.0.0/17",
        "37.152.160.0/19",
        "37.153.128.0/22",
        "37.153.176.0/20",
        "37.156.0.0/16",
        "37.191.64.0/19",
        "37.202.0.0/16",
        "37.221.0.0/18",
        "37.228.131.0/24",
        "37.235.16.0/20",
        "37.254.0.0/16",
        "46.18.248.0/21",
        "46.21.80.0/20",
        "46.28.72.0/21",
        "46.32.0.0/19",
        "46.34.96.0/21",
        "46.36.96.0/20",
        "46.38.128.0/18",
        "46.41.192.0/18",
        "46.51.0.0/17",
        "46.62.128.0/17",
        "46.100.0.0/16",
        "46.102.120.0/21",
        "46.102.128.0/17",
        "46.143.0.0/17",
        "46.148.32.0/20",
        "46.164.0.0/16",
        "46.167.128.0/19",
        "46.182.32.0/21",
        "46.209.0.0/16",
        "46.224.0.0/15",
        "46.235.76.0/23",
        "46.245.0.0/17",
        "46.249.96.0/24",
        "46.251.224.0/24",
        "46.255.56.0/21",
        "62.3.14.0/24",
        "62.3.41.0/24",
        "62.3.42.0/24",
        "62.32.49.0/24",
        "62.32.53.0/24",
        "62.32.61.0/24",
        "62.60.128.0/17",
        "62.102.128.0/20",
        "62.133.46.0/24",
        "62.220.96.0/19",
        "63.243.185.0/24",
        "64.214.116.0/23",
        "66.79.96.0/19",
        "69.194.64.0/18",
        "77.36.128.0/17",
        "77.42.0.0/17",
        "77.77.64.0/18",
        "77.81.32.0/20",
        "77.81.76.0/24",
        "77.81.128.0/21",
        "77.81.192.0/20",
        "77.90.0.0/17",
        "77.95.220.0/24",
        "77.104.64.0/18",
        "77.237.64.0/19",
        "77.238.112.0/20",
        "77.245.224.0/20",
        "78.31.184.0/22",
        "78.38.0.0/15",
        "78.110.112.0/20",
        "78.111.0.0/20",
        "78.154.32.0/19",
        "78.157.32.0/19",
        "78.158.0.0/19",
        "79.127.0.0/17",
        "79.132.192.0/18",
        "79.143.84.0/22",
        "79.174.160.0/21",
        "79.175.128.0/18",
        "80.66.176.0/20",
        "80.71.112.0/20",
        "80.75.0.0/20",
        "80.191.0.0/16",
        "80.210.0.0/16",
        "80.235.0.0/17",
        "80.242.0.0/20",
        "80.249.112.0/22",
        "80.253.128.0/19",
        "81.12.0.0/17",
        "81.16.112.0/20",
        "81.28.32.0/19",
        "81.29.240.0/20",
        "81.31.160.0/22",
        "81.31.224.0/22",
        "81.31.248.0/22",
        "81.90.144.0/20",
        "81.91.128.0/19",
        "81.92.216.0/24",
        "82.99.192.0/18",
        "82.138.140.0/25",
        "82.180.192.0/18",
        "83.120.0.0/14",
        "83.147.192.0/23",
        "83.147.194.0/24",
        "83.149.208.0/22",
        "84.47.192.0/18",
        "84.241.0.0/18",
        "85.9.64.0/18",
        "85.15.0.0/18",
        "85.133.128.0/17",
        "85.185.0.0/16",
        "85.198.0.0/19",
        "85.204.80.0/20",
        "85.208.252.0/22",
        "85.239.192.0/19",
        "86.55.0.0/16",
        "86.57.0.0/17",
        "86.104.32.0/20",
        "86.104.80.0/20",
        "86.104.96.0/20",
        "86.104.232.0/21",
        "86.105.40.0/21",
        "86.105.128.0/20",
        "86.106.142.0/24",
        "86.106.186.0/24",
        "86.107.0.0/20",
        "86.107.80.0/20",
        "86.107.144.0/20",
        "86.107.172.0/22",
        "86.107.208.0/20",
        "87.107.0.0/16",
        "87.236.209.0/24",
        "87.236.210.0/23",
        "87.236.214.0/23",
        "87.247.168.0/21",
        "87.248.128.0/19",
        "87.248.141.0/24",
        "87.248.143.0/24",
        "87.248.150.0/24",
        "87.248.152.0/21",
        "87.248.155.0/24",
        "88.131.240.0/20",
        "88.135.32.0/20",
        "89.32.0.0/20",
        "89.33.18.0/23",
        "89.33.100.0/22",
        "89.33.204.0/23",
        "89.34.20.0/23",
        "89.34.88.0/21",
        "89.34.168.0/21",
        "89.34.176.0/23",
        "89.35.132.0/22",
        "89.36.16.0/23",
        "89.36.96.0/21",
        "89.36.176.0/20",
        "89.37.0.0/20",
        "89.37.144.0/20",
        "89.37.168.0/22",
        "89.37.208.0/22",
        "89.37.240.0/20",
        "89.38.80.0/20",
        "89.38.212.0/22",
        "89.39.8.0/22",
        "89.39.208.0/20",
        "89.40.78.0/23",
        "89.40.106.0/23",
        "89.40.110.0/23",
        "89.40.128.0/18",
        "89.41.8.0/21",
        "89.41.16.0/21",
        "89.41.32.0/23",
        "89.41.40.0/21",
        "89.42.32.0/22",
        "89.42.44.0/22",
        "89.42.56.0/22",
        "89.42.68.0/22",
        "89.42.96.0/21",
        "89.42.136.0/22",
        "89.42.196.0/22",
        "89.42.208.0/22",
        "89.42.228.0/22",
        "89.43.0.0/21",
        "89.43.36.0/22",
        "89.43.188.0/22",
        "89.43.204.0/22",
        "89.43.216.0/21",
        "89.44.112.0/22",
        "89.44.128.0/21",
        "89.44.146.0/23",
        "89.44.190.0/23",
        "89.44.202.0/23",
        "89.44.240.0/22",
        "89.45.48.0/20",
        "89.45.68.0/22",
        "89.45.80.0/21",
        "89.45.112.0/22",
        "89.45.126.0/23",
        "89.45.152.0/21",
        "89.46.44.0/22",
        "89.46.60.0/22",
        "89.46.94.0/23",
        "89.46.184.0/21",
        "89.47.64.0/20",
        "89.47.196.0/22",
        "89.47.232.0/22",
        "89.144.128.0/18",
        "89.165.0.0/17",
        "89.196.0.0/16",
        "89.219.64.0/18",
        "89.221.80.0/20",
        "89.235.64.0/18",
        "91.92.108.0/22",
        "91.92.114.0/24",
        "91.92.129.0/24",
        "91.98.0.0/16",
        "91.99.0.0/16",
        "91.106.64.0/19",
        "91.107.128.0/17",
        "91.108.128.0/19",
        "91.109.104.0/21",
        "91.133.128.0/17",
        "91.147.64.0/19",
        "91.184.64.0/19",
        "91.185.128.0/19",
        "91.186.192.0/23",
        "91.186.201.0/24",
        "91.186.216.0/23",
        "91.186.218.0/24",
        "91.190.88.0/21",
        "91.199.18.0/24",
        "91.199.27.0/24",
        "91.199.30.0/24",
        "91.208.165.0/24",
        "91.209.96.0/24",
        "91.209.179.0/24",
        "91.209.183.0/24",
        "91.210.104.0/24",
        "91.211.88.0/24",
        "91.212.16.0/24",
        "91.212.252.0/24",
        "91.213.151.0/24",
        "91.213.157.0/24",
        "91.213.172.0/24",
        "91.216.4.0/23",
        "91.217.64.0/23",
        "91.220.79.0/24",
        "91.220.113.0/24",
        "91.220.243.0/24",
        "91.221.240.0/23",
        "91.222.196.0/22",
        "91.223.16.0/24",
        "91.224.20.0/23",
        "91.224.110.0/23",
        "91.225.52.0/24",
        "91.226.2.0/23",
        "91.226.36.0/23",
        "91.227.84.0/22",
        "91.227.246.0/23",
        "91.228.22.0/23",
        "91.228.132.0/23",
        "91.228.189.0/24",
        "91.229.46.0/23",
        "91.229.214.0/23",
        "91.230.32.0/24",
        "91.232.64.0/22",
        "91.232.68.0/23",
        "91.233.56.0/22",
        "91.234.52.0/24",
        "91.236.168.0/23",
        "91.237.254.0/23",
        "91.238.0.0/24",
        "91.239.14.0/24",
        "91.239.108.0/22",
        "91.240.60.0/22",
        "91.240.116.0/24",
        "91.240.180.0/22",
        "91.241.20.0/23",
        "91.242.44.0/23",
        "91.243.126.0/24",
        "91.243.160.0/21",
        "91.244.120.0/22",
        "91.245.228.0/22",
        "91.246.44.0/24",
        "91.247.66.0/23",
        "91.247.171.0/24",
        "91.247.174.0/24",
        "91.248.0.0/21",
        "91.250.224.0/20",
        "91.251.0.0/16",
        "92.42.48.0/21",
        "92.43.160.0/22",
        "92.61.176.0/20",
        "92.114.16.0/20",
        "92.242.192.0/19",
        "92.246.144.0/22",
        "92.246.156.0/22",
        "93.110.0.0/16",
        "93.113.224.0/20",
        "93.114.16.0/20",
        "93.114.104.0/21",
        "93.115.120.0/21",
        "93.115.224.0/21",
        "93.117.0.0/16",
        "93.118.96.0/19",
        "93.118.180.0/22",
        "93.119.32.0/19",
        "93.126.0.0/18",
        "94.24.0.0/17",
        "94.74.128.0/18",
        "94.101.0.0/19",
        "94.101.128.0/20",
        "94.101.176.0/20",
        "94.101.240.0/20",
        "94.139.160.0/19",
        "94.176.8.0/21",
        "94.176.32.0/21",
        "94.177.0.0/20",
        "94.182.0.0/15",
        "94.184.0.0/16",
        "94.199.136.0/22",
        "94.232.168.0/21",
        "94.241.164.0/22",
        "95.38.0.0/16",
        "95.64.0.0/17",
        "95.80.128.0/18",
        "95.81.64.0/18",
        "95.130.56.0/21",
        "95.142.224.0/20",
        "95.156.220.0/22",
        "95.156.226.0/24",
        "95.156.232.0/21",
        "95.156.248.0/22",
        "95.156.252.0/23",
        "95.162.0.0/16",
        "188.0.240.0/20",
        "188.75.64.0/18",
        "188.94.188.0/24",
        "188.95.68.0/24",
        "188.118.64.0/18",
        "188.121.96.0/19",
        "188.122.96.0/19",
        "188.136.128.0/17",
        "188.158.0.0/15",
        "188.159.112.0/20",
        "188.173.0.0/16",
        "188.174.0.0/16",
        "188.175.0.0/17",
        "188.176.0.0/14",
        "188.191.176.0/21",
        "188.208.56.0/21",
        "188.208.64.0/19",
        "188.208.144.0/20",
        "188.208.176.0/20",
        "188.208.210.0/23",
        "188.209.8.0/21",
        "188.209.192.0/19",
        "188.210.64.0/20",
        "188.210.80.0/21",
        "188.210.96.0/19",
        "188.210.128.0/18",
        "188.210.192.0/20",
        "188.210.232.0/22",
        "188.211.0.0/20",
        "188.211.32.0/20",
        "188.211.48.0/21",
        "188.211.57.0/24",
        "188.211.58.0/24",
        "188.211.61.0/24",
        "188.211.96.0/19",
        "188.211.128.0/17",
        "188.212.22.0/24",
        "188.212.48.0/20",
        "188.212.64.0/19",
        "188.212.128.0/17",
        "188.213.64.0/20",
        "188.213.96.0/19",
        "188.213.192.0/18",
        "188.214.4.0/22",
        "188.214.84.0/22",
        "188.214.96.0/22",
        "188.214.160.0/19",
        "188.215.24.0/22",
        "188.215.88.0/22",
        "188.215.128.0/20",
        "188.215.160.0/19",
        "188.215.192.0/19",
        "188.215.235.0/24",
        "188.215.240.0/22",
        "188.229.0.0/17",
        "188.240.196.0/24",
        "188.240.212.0/22",
        "188.240.248.0/21",
        "188.253.2.0/23",
        "188.253.32.0/19",
        "188.253.64.0/18",
        "193.0.156.0/24",
        "193.3.31.0/24",
        "193.3.182.0/24",
        "193.8.139.0/24",
        "193.19.144.0/23",
        "193.22.20.0/24",
        "193.28.181.0/24",
        "193.29.24.0/24",
        "193.29.26.0/24",
        "193.32.80.0/22",
        "193.34.244.0/22",
        "193.35.62.0/24",
        "193.38.247.0/24",
        "193.39.9.0/24",
        "193.56.59.0/24",
        "193.56.61.0/24",
        "193.56.107.0/24",
        "193.56.118.0/24",
        "193.104.22.0/24",
        "193.104.29.0/24",
        "193.104.212.0/24",
        "193.105.2.0/24",
        "193.105.6.0/24",
        "193.105.234.0/24",
        "193.106.190.0/24",
        "193.107.48.0/22",
        "193.111.234.0/23",
        "193.141.64.0/23",
        "193.142.30.0/24",
        "193.142.232.0/23",
        "193.148.64.0/22",
        "193.150.66.0/24",
        "193.151.128.0/19",
        "193.162.129.0/24",
        "193.176.240.0/22",
        "193.178.200.0/22",
        "193.186.32.0/21",
        "193.189.122.0/23",
        "193.200.102.0/24",
        "193.200.148.0/24",
        "193.201.72.0/23",
        "193.222.51.0/24",
        "193.228.90.0/23",
        "193.228.136.0/24",
        "193.242.125.0/24",
        "193.242.194.0/23",
        "193.242.208.0/23",
        "194.5.40.0/22",
        "194.5.175.0/24",
        "194.5.176.0/22",
        "194.5.195.0/24",
        "194.5.205.0/24",
        "194.9.56.0/23",
        "194.9.80.0/23",
        "194.26.2.0/23",
        "194.26.20.0/23",
        "194.26.117.0/24",
        "194.26.195.0/24",
        "194.33.104.0/22",
        "194.33.122.0/23",
        "194.33.124.0/22",
        "194.36.0.0/24",
        "194.36.174.0/24",
        "194.50.204.0/24",
        "194.50.209.0/24",
        "194.50.216.0/24",
        "194.50.218.0/24",
        "194.53.118.0/23",
        "194.53.122.0/24",
        "194.56.148.0/22",
        "194.59.170.0/23",
        "194.60.208.0/22",
        "194.60.228.0/22",
        "194.62.17.0/24",
        "194.62.43.0/24",
        "194.143.140.0/24",
        "194.146.148.0/22",
        "194.147.164.0/22",
        "194.150.68.0/24",
        "195.2.234.0/24",
        "195.8.102.0/24",
        "195.13.104.0/24",
        "195.28.10.0/23",
        "195.28.168.0/23",
        "195.88.188.0/23",
        "195.110.32.0/23",
        "195.146.32.0/19",
        "195.181.0.0/19",
        "195.190.130.0/24",
        "195.191.22.0/23",
        "195.191.44.0/23",
        "195.211.44.0/22",
        "195.214.235.0/24",
        "195.225.232.0/24",
        "195.226.219.0/24",
        "195.230.105.0/24",
        "195.230.107.0/24",
        "195.230.124.0/24",
        "195.234.191.0/24",
        "196.3.91.0/24",
        "213.57.32.0/19",
        "213.108.240.0/23",
        "213.108.242.0/24",
        "213.109.192.0/18",
        "213.176.0.0/19",
        "213.176.64.0/18",
        "213.176.192.0/19",
        "213.195.0.0/20",
        "213.207.192.0/18",
        "213.217.32.0/19",
        "213.232.124.0/22",
        "213.233.160.0/19",
        "217.11.16.0/20",
        "217.24.17.0/24",
        "217.24.144.0/20",
        "217.25.48.0/20",
        "217.60.0.0/16",
        "217.66.192.0/19",
        "217.77.112.0/20",
        "217.144.104.0/22",
        "217.146.208.0/20",
        "217.170.240.0/20",
        "217.171.145.0/24",
        "217.172.98.0/23",
        "217.172.102.0/23",
        "217.172.104.0/21",
        "217.172.116.0/22",
        "217.172.120.0/21",
        "217.174.16.0/20",
        "217.218.0.0/15",
    ]
}

fn ad_domains() -> Vec<&'static str> {
    vec![
        "doubleclick.net",
        "adservice.google.com",
        "googlesyndication.com",
        "googleadservices.com",
        "google-analytics.com",
        "googletagmanager.com",
        "googletagservices.com",
        "pagead2.googlesyndication.com",
        "adnxs.com",
        "adsrvr.org",
        "adsymptotic.com",
        "adtechus.com",
        "advertising.com",
        "amazon-adsystem.com",
        "amgdgt.com",
        "app-measurement.com",
        "appsflyer.com",
        "aps.amazon.com",
        "bidswitch.net",
        "branch.io",
        "casalemedia.com",
        "chartbeat.com",
        "criteo.com",
        "criteo.net",
        "demdex.net",
        "everesttech.net",
        "exelator.com",
        "facebook.net",
        "fbcdn.net",
        "hotjar.com",
        "indexww.com",
        "intentiq.com",
        "krxd.net",
        "liadm.com",
        "lijit.com",
        "mathtag.com",
        "media.net",
        "mediavine.com",
        "moatads.com",
        "mookie1.com",
        "newrelic.com",
        "nr-data.net",
        "omtrdc.net",
        "openx.net",
        "outbrain.com",
        "pardot.com",
        "pubmatic.com",
        "quantserve.com",
        "rfihub.com",
        "rlcdn.com",
        "rubiconproject.com",
        "scorecardresearch.com",
        "segment.com",
        "segment.io",
        "serving-sys.com",
        "sharethrough.com",
        "smaato.net",
        "smartadserver.com",
        "taboola.com",
        "tapad.com",
        "tidaltv.com",
        "turn.com",
        "yieldmo.com",
        "ads.yahoo.com",
    ]
}

/// Build routing rules for Sing-box format from user settings
fn extract_process_names(pattern: &str) -> Vec<String> {
    let image_name = pattern
        .rsplit(|c| c == '\\' || c == '/')
        .next()
        .unwrap_or(pattern)
        .trim();
    if image_name.is_empty() {
        return Vec::new();
    }
    let mut names = Vec::new();
    let mut push_variants = |exe: &str| {
        if !names.iter().any(|x: &String| x == exe) {
            names.push(exe.to_string());
        }
        let lower = exe.to_lowercase();
        if !names.iter().any(|x| x == &lower) {
            names.push(lower);
        }
    };
    push_variants(image_name);

    // Multi-process desktop & Microsoft Store apps often send their actual API/network
    // traffic through sibling helper executables (e.g. Antigravity's `language_server.exe`,
    // Gemini's `GeminiConnector.exe`, Muse's `Muse.ChromeHost.exe`). Match them together so
    // split tunneling works reliably without ever touching shared system processes like
    // `msedgewebview2.exe`.
    match image_name.to_ascii_lowercase().as_str() {
        "antigravity.exe"
        | "language_server.exe"
        | "language_server_windows_x64.exe"
        | "agy-desktop-helper.exe"
        | "agy-desktop-rtc.exe" => {
            push_variants("Antigravity.exe");
            push_variants("language_server.exe");
            push_variants("language_server_windows_x64.exe");
            push_variants("agy-desktop-helper.exe");
            push_variants("agy-desktop-rtc.exe");
        }
        "gemini.exe" | "geminiconnector.exe" | "geminiapplauncher.exe" => {
            push_variants("Gemini.exe");
            push_variants("GeminiConnector.exe");
            push_variants("GeminiAppLauncher.exe");
        }
        "muse.root.exe" | "muse.exe" | "muse.chromehost.exe" => {
            push_variants("Muse.Root.exe");
            push_variants("Muse.ChromeHost.exe");
            push_variants("Muse.FileWorker.exe");
        }
        "whatsapp.root.exe" | "whatsapp.exe" => {
            push_variants("WhatsApp.Root.exe");
            push_variants("WhatsApp.exe");
        }
        _ => {}
    }

    names
}

/// Returns app-dedicated service domains for desktop apps that either delegate UI/API
/// network requests to a shared `msedgewebview2.exe` subprocess (like Microsoft Store Muse)
/// or rely on Windows `svchost.exe` DNS resolution in TUN mode (where `process_name` alone
/// cannot match the system DNS client). Domains here are strictly app-specific so they never
/// hijack unrelated browser traffic.
fn extract_process_companion_domains(pattern: &str) -> &'static [&'static str] {
    let image_name = pattern
        .rsplit(|c| c == '\\' || c == '/')
        .next()
        .unwrap_or(pattern)
        .trim();
    match image_name.to_ascii_lowercase().as_str() {
        "muse.root.exe" | "muse.exe" | "muse.chromehost.exe" => &[
            "metaaivm.com",
            "meta.ai",
            "muse.ai",
            "auth.meta.com",
            "accountscenter.meta.com",
            "graph.meta.com",
            "www.meta.com",
        ],
        "antigravity.exe"
        | "language_server.exe"
        | "language_server_windows_x64.exe"
        | "agy-desktop-helper.exe"
        | "agy-desktop-rtc.exe" => &[
            "cloudcode-pa.googleapis.com",
            "daily-cloudcode-pa.googleapis.com",
            "aicode.googleapis.com",
            "jetski-webchannel.googleapis.com",
            "antigravity.google",
            "antigravity-pa.googleapis.com",
            "generativelanguage.googleapis.com",
        ],
        "gemini.exe" | "geminiconnector.exe" | "geminiapplauncher.exe" => &[
            "gemini.google.com",
            "gemini.gstatic.com",
            "share.gemini.google",
            "geminiweb-pa.clients6.google.com",
            "generativelanguage.googleapis.com",
            "alkalimakersuite-pa.clients6.google.com",
            "aistudio.google.com",
            "scf.usercontent.goog",
        ],
        _ => &[],
    }
}

fn normalize_domain_rule_pattern(pattern: &str) -> String {
    let cleaned = clean_routing_pattern(pattern.trim());
    cleaned
        .trim_start_matches("*.")
        .trim_matches('.')
        .to_ascii_lowercase()
}

/// Build DNS routing rules for sing-box matching the user's bypassed/proxied websites,
/// bypassed/proxied apps (`process_name`), and Bypass Iran domains so bypassed traffic
/// resolves through the user's PC/local DNS instead of the VPN DNS.
pub fn build_singbox_dns_rules(
    settings: &crate::core::settings::Settings,
    local_server_tag: &str,
    remote_server_tag: &str,
    include_process_rules: bool,
) -> Vec<Value> {
    let mut dns_rules = Vec::new();

    // Custom user rules come first so explicit proxy/bypass choices take priority.
    // Emit explicit process_name and user domain rules before app companion domains so
    // an explicit app or domain rule always wins if two apps share an API host.
    let mut companion_dns_rules = Vec::new();
    for rule in &settings.routing_rules {
        if !rule.enabled {
            continue;
        }
        let server = match rule.action.as_str() {
            "bypass" | "direct" => local_server_tag,
            "proxy" => remote_server_tag,
            _ => continue,
        };

        let pattern = rule.pattern.trim();
        if pattern.is_empty() {
            continue;
        }

        if rule.kind == "process" {
            if include_process_rules {
                let names = extract_process_names(pattern);
                if !names.is_empty() {
                    dns_rules.push(json!({
                        "process_name": names,
                        "server": server
                    }));
                }
            }
            let companion = extract_process_companion_domains(pattern);
            if !companion.is_empty() {
                companion_dns_rules.push(json!({
                    "domain_suffix": companion,
                    "server": server
                }));
            }
            continue;
        }

        if !is_ip_or_cidr(pattern) {
            let domain = normalize_domain_rule_pattern(pattern);
            if !domain.is_empty() {
                dns_rules.push(json!({
                    "domain_suffix": [domain],
                    "server": server
                }));
            }
        }
    }
    dns_rules.extend(companion_dns_rules);

    if settings.bypass_iran {
        let domains: Vec<String> = iran_domains().iter().map(|d| d.to_string()).collect();
        dns_rules.push(json!({
            "domain_suffix": domains,
            "server": local_server_tag
        }));
    }

    dns_rules
}

pub fn build_singbox_routing_rules(settings: &crate::core::settings::Settings) -> Vec<Value> {
    let mut rules = vec![];

    // Bypass Windows NCSI
    rules.push(json!({
        "domain_suffix": [
            "msftconnecttest.com",
            "msftncsi.com"
        ],
        "outbound": "direct"
    }));

    // Bypass LAN (private IPs)
    if settings.bypass_lan {
        rules.push(json!({
            "ip_is_private": true,
            "outbound": "direct"
        }));
    }

    // Bypass Iran
    if settings.bypass_iran {
        // Domain rules
        let domains: Vec<String> = iran_domains().iter().map(|d| d.to_string()).collect();
        rules.push(json!({
            "domain_suffix": domains,
            "outbound": "direct"
        }));

        // IP rules
        let ips: Vec<String> = iran_ip_cidrs().iter().map(|ip| ip.to_string()).collect();
        rules.push(json!({
            "ip_cidr": ips,
            "outbound": "direct"
        }));
    }

    // Block Ads
    if settings.block_ads {
        let domains: Vec<String> = ad_domains().iter().map(|d| d.to_string()).collect();
        rules.push(json!({
            "domain_suffix": domains,
            "outbound": "block"
        }));
    }

    // Custom user rules (explicit process_name / domain / IP first, then app companion
    // domains so WebView2-hosted apps like Muse also follow the app rule without matching
    // unrelated msedgewebview2.exe apps like Vxray itself).
    let mut companion_route_rules = Vec::new();
    for rule in &settings.routing_rules {
        if !rule.enabled {
            continue;
        }
        let outbound = match rule.action.as_str() {
            "bypass" | "direct" => "direct",
            "block" => "block",
            "proxy" => "proxy",
            _ => continue,
        };

        let pattern = rule.pattern.trim();
        if pattern.is_empty() {
            continue;
        }

        // Process rules (per-app split tunneling) use sing-box's process_name matcher.
        // The pattern is an .exe path; sing-box matches on the bare image name only.
        if rule.kind == "process" {
            let names = extract_process_names(pattern);
            if !names.is_empty() {
                rules.push(json!({
                    "process_name": names,
                    "outbound": outbound
                }));
            }
            let companion = extract_process_companion_domains(pattern);
            if !companion.is_empty() {
                companion_route_rules.push(json!({
                    "domain_suffix": companion,
                    "outbound": outbound
                }));
            }
            continue;
        }

        if is_ip_or_cidr(pattern) {
            rules.push(json!({
                "ip_cidr": [pattern],
                "outbound": outbound
            }));
        } else {
            let domain = normalize_domain_rule_pattern(pattern);
            if !domain.is_empty() {
                // Domain pattern - use domain_suffix for bare domains (matches itself and subdomains)
                rules.push(json!({
                    "domain_suffix": [domain],
                    "outbound": outbound
                }));
            }
        }
    }
    rules.extend(companion_route_rules);

    rules
}

/// Build routing rules for Xray format from user settings
pub fn build_xray_routing_rules(settings: &crate::core::settings::Settings) -> Vec<Value> {
    let mut rules = vec![];

    // Bypass LAN
    if settings.bypass_lan {
        rules.push(json!({
            "type": "field",
            "ip": [
                "geoip:private",
                "0.0.0.0/8",
                "10.0.0.0/8",
                "100.64.0.0/10",
                "127.0.0.0/8",
                "169.254.0.0/16",
                "172.16.0.0/12",
                "192.0.0.0/24",
                "192.168.0.0/16",
                "198.18.0.0/15",
                "::1/128",
                "fe80::/10"
            ],
            "outboundTag": "direct"
        }));
    }

    // Bypass Iran
    if settings.bypass_iran {
        // Domain rules
        let domains: Vec<String> = iran_domains().iter().map(|d| format!("domain:{}", d)).collect();
        rules.push(json!({
            "type": "field",
            "domain": domains,
            "outboundTag": "direct"
        }));

        // IP rules
        let ips: Vec<String> = iran_ip_cidrs().iter().map(|ip| ip.to_string()).collect();
        rules.push(json!({
            "type": "field",
            "ip": ips,
            "outboundTag": "direct"
        }));
    }

    // Block Ads
    if settings.block_ads {
        let domains: Vec<String> = ad_domains().iter().map(|d| format!("domain:{}", d)).collect();
        rules.push(json!({
            "type": "field",
            "domain": domains,
            "outboundTag": "block"
        }));
    }

    // Custom user rules
    let mut companion_xray_rules = Vec::new();
    for rule in &settings.routing_rules {
        if !rule.enabled {
            continue;
        }

        let outbound_tag = match rule.action.as_str() {
            "bypass" | "direct" => "direct",
            "block" => "block",
            "proxy" => "proxy",
            _ => continue,
        };

        let pattern = rule.pattern.trim();
        if pattern.is_empty() {
            continue;
        }

        // Xray-core does not support process-name routing directly (process rules are
        // enforced by sing-box in TUN sidecar & stat-tracker proxy mode), but emit any
        // dedicated app companion domains as a clean fallback.
        if rule.kind == "process" {
            let companion = extract_process_companion_domains(pattern);
            if !companion.is_empty() {
                let domains: Vec<String> =
                    companion.iter().map(|d| format!("domain:{}", d)).collect();
                companion_xray_rules.push(json!({
                    "type": "field",
                    "domain": domains,
                    "outboundTag": outbound_tag
                }));
            }
            continue;
        }

        if is_ip_or_cidr(pattern) {
            rules.push(json!({
                "type": "field",
                "ip": [pattern],
                "outboundTag": outbound_tag
            }));
        } else {
            let domain = normalize_domain_rule_pattern(pattern);
            if !domain.is_empty() {
                rules.push(json!({
                    "type": "field",
                    "domain": [format!("domain:{}", domain)],
                    "outboundTag": outbound_tag
                }));
            }
        }
    }
    rules.extend(companion_xray_rules);

    rules
}

pub fn tracker_config(port: u16) -> Value {
    generate_tracker_config(port, None, true)
}

/// Generates the `stat-tracker` (sing-box) config that listens on `127.0.0.1:port` (2080)
/// in front of Xray.
///
/// - In TUN mode (`tun_mode = true`), `vxray-tun` is already the routing authority, so
///   `stat-tracker` stays a pure pass-through to Xray on `port + 1` (keeping zero-drop
///   TUN server switching untouched).
/// - In System Proxy mode (`tun_mode = false`), apps connect directly to `127.0.0.1:2080`.
///   Giving `stat-tracker` the full sing-box `process_name` + domain + PC local DNS rules
///   makes per-app split tunneling (Antigravity, Gemini, Muse, Discord, Telegram, Steam,
///   etc.) work identically on Xray servers (Reality/XHTTP) just like on Sing-Box servers.
pub fn generate_tracker_config(
    port: u16,
    settings: Option<&crate::core::settings::Settings>,
    tun_mode: bool,
) -> Value {
    let Some(s) = settings.filter(|_| !tun_mode) else {
        return json!({
            "log": { "level": "fatal" },
            "experimental": {
                "clash_api": {
                    "external_controller": "127.0.0.1:9090"
                }
            },
            "inbounds": [{
                "type": "mixed",
                "tag": "mixed-in",
                "listen": "127.0.0.1",
                "listen_port": port,
                "sniff": true,
                "sniff_override_destination": true
            }],
            "outbounds": [{
                "type": "socks",
                "tag": "proxy",
                "server": "127.0.0.1",
                "server_port": port + 1,
                "version": "5"
            }],
            "route": {
                "final": "proxy"
            }
        });
    };

    let is_proxy_only_sys = s.proxy_only_mode;
    // In Proxy-Only mode, Xray exposes a dedicated forced-proxy SOCKS inbound on `port + 2`
    // so per-app `proxy` matches (which Xray cannot match by process_name itself) are never
    // bounced back to Xray's `direct` default outbound.
    let xray_socks_port = if is_proxy_only_sys { port + 2 } else { port + 1 };

    let mut rules = vec![
        json!({"protocol": "dns", "outbound": "dns-out"}),
        // Fast-path dashboard IP & live-ping endpoints straight to `proxy` BEFORE `bypass_iran`
        // IP-CIDR rules so sing-box/stat-tracker never stalls doing a DoH lookup just to check
        // whether `ip-api.com` or `cp.cloudflare.com` is an Iranian IP.
        json!({
            "domain_suffix": [
                "ip-api.com",
                "ipwho.is",
                "freeipapi.com",
                "myip.com",
                "ipify.org",
                "cp.cloudflare.com",
                "www.gstatic.com"
            ],
            "outbound": "proxy"
        }),
        json!({
            "ip_cidr": [
                "1.1.1.1/32",
                "1.0.0.1/32"
            ],
            "outbound": "proxy"
        }),
    ];
    rules.extend(build_singbox_routing_rules(s));

    let sb_remote = sanitize_remote_dns(&s.remote_dns);
    let raw_sb_local = if s.local_dns.is_empty() {
        "local"
    } else {
        s.local_dns.as_str()
    };
    let local_dns_servers = resolve_local_dns_servers(raw_sb_local);
    let sb_local = local_dns_servers
        .first()
        .cloned()
        .unwrap_or_else(|| "8.8.8.8".to_string());
    let sb_bootstrap = resolve_bootstrap_dns();

    let custom_dns_cidrs = collect_custom_local_dns_ipv4_cidrs(&local_dns_servers);
    if !custom_dns_cidrs.is_empty() {
        rules.push(json!({
            "ip_cidr": custom_dns_cidrs,
            "outbound": "direct"
        }));
    }

    let mut dns_rules = vec![];
    if let Some(host) = extract_dns_host_if_domain(&sb_remote) {
        dns_rules.push(json!({"domain": [host], "server": "dns_bootstrap"}));
    }
    if let Some(host) = extract_dns_host_if_domain(&sb_local) {
        dns_rules.push(json!({"domain": [host], "server": "dns_bootstrap"}));
    }
    dns_rules.push(json!({
        "outbound": ["proxy"],
        "server": "dns_bootstrap"
    }));
    dns_rules.push(json!({
        "outbound": ["direct"],
        "server": "dns_local"
    }));
    dns_rules.push(json!({
        "outbound": ["any"],
        "server": "dns_bootstrap"
    }));
    dns_rules.push(json!({
        "domain_suffix": ["msftconnecttest.com", "msftncsi.com"],
        "server": "dns_bootstrap"
    }));
    if is_proxy_only_sys {
        dns_rules.push(json!({
            "domain_suffix": [
                "ip-api.com",
                "ipwho.is",
                "freeipapi.com",
                "myip.com",
                "ipify.org",
                "cp.cloudflare.com",
                "www.gstatic.com"
            ],
            "server": "dns_remote"
        }));
    }
    dns_rules.extend(build_singbox_dns_rules(s, "dns_local", "dns_remote", true));

    let mut dns_local_server = json!({"tag": "dns_local", "address": sb_local, "detour": "direct"});
    if extract_dns_host_if_domain(&sb_local).is_some() {
        dns_local_server["address_resolver"] = json!("dns_bootstrap");
    }

    json!({
        "log": { "level": "fatal" },
        "experimental": {
            "clash_api": {
                "external_controller": "127.0.0.1:9090"
            }
        },
        "dns": {
            "servers": [
                {"tag": "dns_remote", "address": sb_remote, "address_resolver": "dns_bootstrap", "detour": "proxy"},
                dns_local_server,
                {"tag": "dns_bootstrap", "address": sb_bootstrap, "detour": "direct"}
            ],
            "rules": dns_rules,
            "final": if is_proxy_only_sys { "dns_local" } else { "dns_remote" },
            "strategy": "ipv4_only",
            "independent_cache": true
        },
        "inbounds": [{
            "type": "mixed",
            "tag": "mixed-in",
            "listen": "127.0.0.1",
            "listen_port": port,
            "sniff": true,
            "sniff_override_destination": true
        }],
        "outbounds": [
            {
                "type": "socks",
                "tag": "proxy",
                "server": "127.0.0.1",
                "server_port": xray_socks_port,
                "version": "5"
            },
            {"type": "direct", "tag": "direct"},
            {"type": "block", "tag": "block"},
            {"type": "dns", "tag": "dns-out"}
        ],
        "route": {
            "rules": rules,
            "auto_detect_interface": true,
            "final": if is_proxy_only_sys { "direct" } else { "proxy" }
        }
    })
}

pub fn link_supported_by_xray(proxy: &Value) -> bool {
    matches!(
        proxy.get("type").and_then(|t| t.as_str()),
        Some("vless") | Some("vmess") | Some("trojan")
    )
}

pub fn link_transport_requires_xray(proxy: &Value) -> bool {
    // 1. VLESS post-quantum or custom encryption (e.g. mlkem768x25519plus...) is Xray-only
    if let Some(enc) = proxy.get("encryption").and_then(|e| e.as_str()) {
        if !enc.is_empty() && enc != "none" {
            return true;
        }
    }
    // 2. Transports exclusive to Xray
    if let Some(transport) = proxy.get("transport") {
        let t_type = transport.get("type").and_then(|t| t.as_str()).unwrap_or("");
        let h_type = transport.get("header_type").and_then(|h| h.as_str()).unwrap_or("");
        if t_type == "xhttp" || t_type == "splithttp" || h_type == "http" {
            return true;
        }
    }
    // 3. Xray-only TLS features & modern Reality (sing-box 1.10-alpha fails Xray 25/26 Reality
    //    verification while bundled Xray 26.3.27 handles Reality natively, matching V2RayN)
    if let Some(tls) = proxy.get("tls") {
        let has_pin = tls
            .get("pinned_cert_sha256")
            .and_then(|v| v.as_str())
            .map(|s| !s.is_empty())
            .unwrap_or(false);
        let has_vcn = tls
            .get("verify_peer_cert_by_name")
            .and_then(|v| v.as_str())
            .map(|s| !s.is_empty())
            .unwrap_or(false);
        let is_reality = tls
            .get("reality")
            .and_then(|r| r.get("enabled"))
            .and_then(|b| b.as_bool())
            .unwrap_or(false)
            && link_supported_by_xray(proxy);
        if has_pin || has_vcn || is_reality {
            return true;
        }
    }
    false
}

pub fn process_rule_conflict(
    _rules: &[crate::core::settings::RoutingRule],
    _link: &str,
    _tun_mode: bool,
) -> Option<String> {
    None
}

pub fn xray_config_to_link(config: &Value) -> Option<String> {
    let remark = config.get("remarks").and_then(|r| r.as_str()).unwrap_or("");
    let outbounds = config.get("outbounds").and_then(|o| o.as_array())?;
    let proxy = outbounds.iter().find(|o| {
        let tag = o.get("tag").and_then(|t| t.as_str()).unwrap_or("");
        let proto = o.get("protocol").and_then(|p| p.as_str()).unwrap_or("");
        tag == "proxy" || (proto != "freedom" && proto != "blackhole" && proto != "direct" && proto != "block")
    })?;

    let proto = proxy.get("protocol").and_then(|p| p.as_str())?;
    let settings = proxy.get("settings")?;
    let stream = proxy.get("streamSettings");

    let fragment = if remark.is_empty() { String::new() } else { format!("#{}", urlencoding::encode(remark)) };

    match proto {
        "vless" => {
            let vnext = settings.get("vnext")?.as_array()?.first()?;
            let addr = vnext.get("address")?.as_str()?;
            let port = vnext.get("port")?.as_u64()?;
            let user = vnext.get("users")?.as_array()?.first()?;
            let id = user.get("id")?.as_str()?;

            let mut query = vec![];
            if let Some(enc) = user.get("encryption").and_then(|v| v.as_str()) {
                if !enc.is_empty() {
                    query.push(format!("encryption={}", urlencoding::encode(enc)));
                }
            }
            if let Some(flow) = user.get("flow").and_then(|v| v.as_str()) {
                if !flow.is_empty() {
                    query.push(format!("flow={}", urlencoding::encode(flow)));
                }
            }
            append_xray_stream_query(stream, &mut query);
            let q_str = if query.is_empty() { String::new() } else { format!("?{}", query.join("&")) };
            Some(format!("vless://{}@{}:{}{}{}", id, addr, port, q_str, fragment))
        }
        "vmess" => {
            use base64::Engine;
            let vnext = settings.get("vnext")?.as_array()?.first()?;
            let addr = vnext.get("address")?.as_str()?;
            let port = vnext.get("port")?.as_u64()?;
            let user = vnext.get("users")?.as_array()?.first()?;
            let id = user.get("id")?.as_str()?;
            let aid = user.get("alterId").and_then(|v| v.as_u64()).unwrap_or(0);
            let scy = user.get("security").and_then(|v| v.as_str()).unwrap_or("auto");

            let net = stream.and_then(|s| s.get("network")).and_then(|v| v.as_str()).unwrap_or("tcp");
            let sec = stream.and_then(|s| s.get("security")).and_then(|v| v.as_str()).unwrap_or("none");
            let sni = stream
                .and_then(|s| s.get("tlsSettings"))
                .and_then(|t| t.get("serverName"))
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let fp = stream
                .and_then(|s| s.get("tlsSettings"))
                .and_then(|t| t.get("fingerprint"))
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let (host, path) = extract_xray_transport_host_path(stream, net);
            let header_type = if net == "tcp" {
                stream
                    .and_then(|s| s.get("tcpSettings"))
                    .and_then(|t| t.get("header"))
                    .and_then(|h| h.get("type"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("none")
            } else {
                "none"
            };

            let vmess_obj = json!({
                "v": "2",
                "ps": remark,
                "add": addr,
                "port": port.to_string(),
                "id": id,
                "aid": aid.to_string(),
                "scy": scy,
                "net": net,
                "type": header_type,
                "host": host,
                "path": path,
                "tls": if sec == "tls" { "tls" } else { "" },
                "sni": sni,
                "fp": fp
            });
            let b64 = base64::engine::general_purpose::STANDARD.encode(vmess_obj.to_string().as_bytes());
            Some(format!("vmess://{}", b64))
        }
        "trojan" => {
            let servers = settings.get("servers")?.as_array()?;
            let server = servers.first()?;
            let addr = server.get("address")?.as_str()?;
            let port = server.get("port")?.as_u64()?;
            let password = server
                .get("password")
                .and_then(|p| p.as_str())
                .or_else(|| {
                    server
                        .get("users")
                        .and_then(|u| u.as_array())
                        .and_then(|a| a.first())
                        .and_then(|u| u.get("password"))
                        .and_then(|p| p.as_str())
                })?;

            let mut query = vec![];
            append_xray_stream_query(stream, &mut query);
            let q_str = if query.is_empty() { String::new() } else { format!("?{}", query.join("&")) };
            Some(format!("trojan://{}@{}:{}{}{}", urlencoding::encode(password), addr, port, q_str, fragment))
        }
        "shadowsocks" => {
            use base64::Engine;
            let servers = settings.get("servers")?.as_array()?;
            let server = servers.first()?;
            let addr = server.get("address")?.as_str()?;
            let port = server.get("port")?.as_u64()?;
            let method = server.get("method")?.as_str()?;
            let password = server.get("password")?.as_str()?;
            let user_info = format!("{}:{}", method, password);
            let b64 = base64::engine::general_purpose::STANDARD.encode(user_info.as_bytes());
            Some(format!("ss://{}@{}:{}{}", b64, addr, port, fragment))
        }
        _ => None,
    }
}

fn extract_xray_transport_host_path(stream: Option<&Value>, net: &str) -> (String, String) {
    let Some(s) = stream else {
        return (String::new(), String::new());
    };
    match net {
        "ws" => {
            let ws = s.get("wsSettings");
            let path = ws.and_then(|w| w.get("path")).and_then(|v| v.as_str()).unwrap_or("").to_string();
            let host = ws
                .and_then(|w| w.get("host").and_then(|v| v.as_str()).or_else(|| w.get("headers").and_then(|h| h.get("Host")).and_then(|v| v.as_str())))
                .unwrap_or("")
                .to_string();
            (host, path)
        }
        "httpupgrade" => {
            let hu = s.get("httpupgradeSettings");
            let path = hu.and_then(|w| w.get("path")).and_then(|v| v.as_str()).unwrap_or("").to_string();
            let host = hu.and_then(|w| w.get("host")).and_then(|v| v.as_str()).unwrap_or("").to_string();
            (host, path)
        }
        "xhttp" | "splithttp" => {
            let xh = s.get("xhttpSettings").or_else(|| s.get("splithttpSettings"));
            let path = xh.and_then(|w| w.get("path")).and_then(|v| v.as_str()).unwrap_or("").to_string();
            let host = xh.and_then(|w| w.get("host")).and_then(|v| v.as_str()).unwrap_or("").to_string();
            (host, path)
        }
        "grpc" => {
            let grpc = s.get("grpcSettings");
            let sn = grpc.and_then(|g| g.get("serviceName")).and_then(|v| v.as_str()).unwrap_or("").to_string();
            (String::new(), sn)
        }
        "h2" | "http" => {
            let h2 = s.get("httpSettings");
            let path = h2.and_then(|w| w.get("path")).and_then(|v| v.as_str()).unwrap_or("").to_string();
            let host = h2
                .and_then(|w| w.get("host"))
                .and_then(|h| h.as_array().and_then(|a| a.first()).and_then(|v| v.as_str()).or_else(|| h.as_str()))
                .unwrap_or("")
                .to_string();
            (host, path)
        }
        _ => (String::new(), String::new()),
    }
}

fn append_xray_stream_query(stream: Option<&Value>, query: &mut Vec<String>) {
    let Some(stream) = stream else {
        return;
    };
    let net = stream.get("network").and_then(|n| n.as_str()).unwrap_or("tcp");
    query.push(format!("type={}", net));

    if let Some(sec) = stream.get("security").and_then(|s| s.as_str()) {
        if !sec.is_empty() {
            query.push(format!("security={}", sec));
        }
    }
    if let Some(tls) = stream.get("tlsSettings") {
        if let Some(sni) = tls.get("serverName").and_then(|s| s.as_str()) {
            if !sni.is_empty() {
                query.push(format!("sni={}", urlencoding::encode(sni)));
            }
        }
        if let Some(fp) = tls.get("fingerprint").and_then(|s| s.as_str()) {
            if !fp.is_empty() {
                query.push(format!("fp={}", urlencoding::encode(fp)));
            }
        }
        if let Some(alpn) = tls.get("alpn").and_then(|a| a.as_array()) {
            let joined: Vec<&str> = alpn.iter().filter_map(|v| v.as_str()).collect();
            if !joined.is_empty() {
                query.push(format!("alpn={}", urlencoding::encode(&joined.join(","))));
            }
        }
        if tls.get("allowInsecure").and_then(|v| v.as_bool()).unwrap_or(false) {
            query.push("allowInsecure=1".to_string());
        }
    }
    if let Some(reality) = stream.get("realitySettings") {
        if let Some(sni) = reality.get("serverName").and_then(|s| s.as_str()) {
            if !sni.is_empty() {
                query.push(format!("sni={}", urlencoding::encode(sni)));
            }
        }
        if let Some(pbk) = reality.get("publicKey").and_then(|s| s.as_str()) {
            if !pbk.is_empty() {
                query.push(format!("pbk={}", urlencoding::encode(pbk)));
            }
        }
        if let Some(sid) = reality.get("shortId").and_then(|s| s.as_str()) {
            if !sid.is_empty() {
                query.push(format!("sid={}", urlencoding::encode(sid)));
            }
        }
        if let Some(fp) = reality.get("fingerprint").and_then(|s| s.as_str()) {
            if !fp.is_empty() {
                query.push(format!("fp={}", urlencoding::encode(fp)));
            }
        }
    }
    let (host, path) = extract_xray_transport_host_path(Some(stream), net);
    if net == "grpc" {
        if !path.is_empty() {
            query.push(format!("serviceName={}", urlencoding::encode(&path)));
        }
    } else {
        if !path.is_empty() {
            query.push(format!("path={}", urlencoding::encode(&path)));
        }
        if !host.is_empty() {
            query.push(format!("host={}", urlencoding::encode(&host)));
        }
    }
    if net == "xhttp" || net == "splithttp" {
        if let Some(mode) = stream
            .get("xhttpSettings")
            .or_else(|| stream.get("splithttpSettings"))
            .and_then(|x| x.get("mode"))
            .and_then(|v| v.as_str())
        {
            if !mode.is_empty() {
                query.push(format!("mode={}", urlencoding::encode(mode)));
            }
        }
    }
}

pub fn generate_config(
    link: &str,
    port: u16,
    settings: Option<&crate::core::settings::Settings>,
    tun_mode: bool,
) -> Result<(Value, Option<String>, bool), String> {
    let parsed_proxy = parse_link(link).ok_or_else(|| "Invalid or unsupported proxy link".to_string())?;

    let mut use_xray = link_transport_requires_xray(&parsed_proxy);

    if let Some(s) = settings {
        if s.core_choice == "xray" {
            use_xray = true;
        }
    }

    if use_xray {
        if let Some((mut cfg, ip)) = generate_xray_config(link, port, settings, tun_mode) {
            cfg["__core__"] = json!("xray");
            return Ok((cfg, Some(ip), true));
        }
    }

    let mut proxy = clean_singbox_proxy(parsed_proxy);

    proxy["tag"] = json!("proxy");
    let mut rules = vec![json!({"protocol": "dns", "outbound": "dns-out"})];

    let is_proxy_only_sys = !tun_mode && settings.map_or(false, |s| s.proxy_only_mode);

    // Fast-path dashboard IP & live-ping endpoints straight to `proxy` BEFORE `bypass_iran`
    // IP-CIDR rules so sing-box forwards them immediately without a redundant local DoH lookup.
    rules.push(json!({
        "domain_suffix": [
            "ip-api.com",
            "ipwho.is",
            "freeipapi.com",
            "myip.com",
            "ipify.org",
            "cp.cloudflare.com"
        ],
        "outbound": "proxy"
    }));
    rules.push(json!({
        "ip_cidr": [
            "1.1.1.1/32",
            "1.0.0.1/32"
        ],
        "outbound": "proxy"
    }));

    // Inject user routing rules (bypass iran, bypass lan, block ads, custom rules)
    if let Some(s) = settings {
        rules.extend(build_singbox_routing_rules(s));
    }
    // Read the proxy server domain BEFORE any IP resolution (needed for DNS rules below)
    let proxy_server_domain = proxy
        .get("server")
        .and_then(|s| s.as_str())
        .unwrap_or("")
        .to_string();

    let server_port = proxy
        .get("server_port")
        .and_then(|p| p.as_u64())
        .map(|p| p as u16)
        .unwrap_or(443);
    let proxy_ip = proxy
        .get("server")
        .and_then(|s| s.as_str())
        .map(|s| resolve_server_host_ip(s, server_port, tun_mode));

    // In TUN mode, substitute the resolved IPv4 into `proxy["server"]` while preserving TLS SNI
    // and WS/HTTP Host headers as the original domain. When switching servers while `vxray-tun.exe`
    // stays alive (`reuse_tun = true`) with `strict_route: true`, Windows WFP drops outbound UDP/53
    // from non-TUN processes (`sing-box.exe`), which otherwise deadlocks domain-based server dials.
    if tun_mode && !proxy_server_domain.is_empty() && !is_ip_address(&proxy_server_domain) {
        if let Some(resolved_ip) = proxy_ip.as_deref().filter(|ip| is_ip_address(ip)) {
            if let Some(tls) = proxy.get_mut("tls").and_then(|v| v.as_object_mut()) {
                let tls_enabled = tls.get("enabled").and_then(|v| v.as_bool()).unwrap_or(false);
                let has_sni = tls
                    .get("server_name")
                    .and_then(|v| v.as_str())
                    .map(|s| !s.trim().is_empty())
                    .unwrap_or(false);
                if tls_enabled && !has_sni {
                    tls.insert("server_name".to_string(), json!(proxy_server_domain));
                }
            }
            if let Some(tr) = proxy.get_mut("transport").and_then(|v| v.as_object_mut()) {
                let t_type = tr.get("type").and_then(|v| v.as_str()).unwrap_or("");
                if matches!(t_type, "ws" | "http" | "httpupgrade") {
                    let headers = tr.entry("headers").or_insert_with(|| json!({}));
                    if let Some(hobj) = headers.as_object_mut() {
                        let has_host = hobj
                            .iter()
                            .any(|(k, v)| k.eq_ignore_ascii_case("host") && v.as_str().map(|s| !s.is_empty()).unwrap_or(false));
                        if !has_host {
                            hobj.insert("Host".to_string(), json!(proxy_server_domain));
                        }
                    }
                }
            }
            if let Some(obj) = proxy.as_object_mut() {
                obj.insert("server".to_string(), json!(resolved_ip));
            }
        }
    }

    let sb_remote = sanitize_remote_dns(settings.map(|s| s.remote_dns.as_str()).unwrap_or(""));
    let raw_sb_local = settings.map(|s| s.local_dns.as_str()).filter(|s| !s.is_empty()).unwrap_or("local");
    let local_dns_servers = resolve_local_dns_servers(raw_sb_local);
    // Always resolve `"local"` to the active physical adapter's actual DNS IP (never sing-box's
    // `"local"` / svchost resolver) so toggling TUN on in-place can never create an svchost loop
    // and bypassed websites immediately receive fresh answers from the user's PC DNS.
    let sb_local = local_dns_servers
        .first()
        .cloned()
        .unwrap_or_else(|| "8.8.8.8".to_string());
    let sb_bootstrap = resolve_bootstrap_dns();

    let custom_dns_cidrs = collect_custom_local_dns_ipv4_cidrs(&local_dns_servers);
    if !custom_dns_cidrs.is_empty() {
        rules.push(json!({
            "ip_cidr": custom_dns_cidrs,
            "outbound": "direct"
        }));
    }

    let mut dns_rules = vec![];
    // 1. Bootstrap the VPN proxy server domain and DoH hostnames via LAN gateway DNS.
    if !proxy_server_domain.is_empty() && !is_ip_address(&proxy_server_domain) {
        dns_rules.push(json!({"domain": [proxy_server_domain.clone()], "server": "dns_bootstrap"}));
    }
    if let Some(host) = extract_dns_host_if_domain(&sb_remote) {
        dns_rules.push(json!({"domain": [host], "server": "dns_bootstrap"}));
    }
    if let Some(host) = extract_dns_host_if_domain(&sb_local) {
        dns_rules.push(json!({"domain": [host], "server": "dns_bootstrap"}));
    }
    // 2. Internal outbound DNS queries: proxy/fragment use bootstrap, direct uses the user's PC/local DNS.
    dns_rules.push(json!({
        "outbound": ["proxy", "fragment"],
        "server": "dns_bootstrap"
    }));
    dns_rules.push(json!({
        "outbound": ["direct"],
        "server": "dns_local"
    }));
    dns_rules.push(json!({
        "outbound": ["any"],
        "server": "dns_bootstrap"
    }));
    // 3. Windows NCSI stays on bootstrap DNS.
    dns_rules.push(json!({
        "domain_suffix": ["msftconnecttest.com", "msftncsi.com"],
        "server": "dns_bootstrap"
    }));
    // 4. In Proxy-Only mode, keep health-check endpoints on remote DNS so IP/ping checks reflect the VPN.
    if is_proxy_only_sys {
        dns_rules.push(json!({
            "domain_suffix": [
                "ip-api.com",
                "ipwho.is",
                "freeipapi.com",
                "myip.com",
                "ipify.org",
                "cp.cloudflare.com",
                "www.gstatic.com"
            ],
            "server": "dns_remote"
        }));
    }
    // 5. User bypassed/proxied websites, apps, and Bypass Iran domains.
    if let Some(s) = settings {
        dns_rules.extend(build_singbox_dns_rules(s, "dns_local", "dns_remote", true));
    }

    let mut dns_local_server = json!({"tag": "dns_local", "address": sb_local, "detour": "direct"});
    if extract_dns_host_if_domain(&sb_local).is_some() {
        dns_local_server["address_resolver"] = json!("dns_bootstrap");
    }

    Ok((
        json!({
            "log": {
                "level": "info",
                "timestamp": true
            },
            "experimental": {
                "clash_api": {
                    "external_controller": "127.0.0.1:9090"
                }
            },
            "dns": {
                "servers": [
                    {"tag": "dns_remote", "address": sb_remote, "address_resolver": "dns_bootstrap", "detour": "proxy"},
                    dns_local_server,
                    {"tag": "dns_bootstrap", "address": sb_bootstrap, "detour": "direct"}
                ],
                "rules": dns_rules,
                "final": if is_proxy_only_sys { "dns_local" } else { "dns_remote" },
                "strategy": "ipv4_only",
                "independent_cache": true
            },
            "inbounds": [
                {
                    "type": "mixed",
                    "tag": "mixed-in",
                    "listen": "127.0.0.1",
                    "listen_port": port,
                    "sniff": true,
                    "sniff_override_destination": true
                }
            ],
            "outbounds": [
                proxy,
                {"type": "direct", "tag": "direct"},
                {"type": "block", "tag": "block"},
                {"type": "dns", "tag": "dns-out"}
            ],
            "route": {
                "rules": rules,
                "auto_detect_interface": true,
                "final": if is_proxy_only_sys { "direct" } else { "proxy" }
            }
        }),
        proxy_ip,
        false,
    ))
}

pub fn generate_tun_config(
    port: u16,
    link: &str,
    exact_ip: Option<String>,
    is_xray: bool,
    strict_route: bool,
    remote_dns: String,
    local_dns: String,
    settings: Option<&crate::core::settings::Settings>,
) -> Value {
    let enable_strict_ipv6 = strict_route && has_physical_global_ipv6_route();
    generate_tun_config_with_ipv6(
        port,
        link,
        exact_ip,
        is_xray,
        strict_route,
        enable_strict_ipv6,
        remote_dns,
        local_dns,
        settings,
    )
}

fn generate_tun_config_with_ipv6(
    port: u16,
    link: &str,
    exact_ip: Option<String>,
    is_xray: bool,
    strict_route: bool,
    enable_strict_ipv6: bool,
    remote_dns: String,
    local_dns: String,
    settings: Option<&crate::core::settings::Settings>,
) -> Value {
    // Sanitize DNS for TUN mode:
    // - remote_dns: used for proxied traffic (detour: proxy)
    // - local_dns_servers: the user's actual Windows/PC local DNS (or custom setting) for bypassed sites & apps
    // - bootstrap_dns: physical LAN gateway for VPN server & DoH hostnames so VPN never breaks
    let remote_dns = sanitize_remote_dns(&remote_dns);
    let local_dns_servers = resolve_local_dns_servers(&local_dns);
    let primary_local_dns = local_dns_servers
        .first()
        .cloned()
        .unwrap_or_else(|| "8.8.8.8".to_string());
    let bootstrap_dns = resolve_bootstrap_dns();
    let is_proxy_only = settings.map_or(false, |s| s.proxy_only_mode);

    let mut server_ips = vec![];
    let mut server_domain = None;

    if let Some(ip) = exact_ip {
        if let Ok(parsed_ip) = ip.parse::<std::net::IpAddr>() {
            let mask = if parsed_ip.is_ipv4() { "32" } else { "128" };
            server_ips.push(format!("{}/{}", ip, mask));
        }
    }

    if let Some((host, _)) = extract_host_and_port(link) {
        if is_ip_address(&host) {
            if let Ok(parsed_ip) = host.parse::<std::net::IpAddr>() {
                let mask = if parsed_ip.is_ipv4() { "32" } else { "128" };
                server_ips.push(format!("{}/{}", host, mask));
            }
        } else {
            server_domain = Some(host);
        }
    }

    server_ips.sort();
    server_ips.dedup();

    // Place core process bypass FIRST (above `protocol: dns`) so both data and DNS queries
    // from xray.exe / sing-box.exe always go direct out the physical NIC and can never loop
    // back into dns-out -> proxy, including when switching servers while TUN stays alive.
    let mut route_rules = vec![
        json!({
            "process_name": [
                "xray.exe",
                "sing-box.exe",
                "stat-tracker.exe",
                "vxray-tun.exe",
                "vx-sing-box.exe",
                "vx-xray.exe",
                "vx-stat-tracker.exe"
            ],
            "outbound": "direct"
        }),
        json!({"protocol": "dns", "outbound": "dns-out"}),
        json!({
            "ip_cidr": [
                "224.0.0.0/3"
            ],
            "outbound": "block",
            "source_ip_cidr": [
                "224.0.0.0/3"
            ]
        }),
    ];

    // All custom routing (ads, iran, user rules) is handled by the MAIN proxy core.
    // The TUN sidecar only needs to bypass private IPs, the proxy itself, and forward the rest.

    let mut private_cidrs = vec![
        "0.0.0.0/8",
        "10.0.0.0/8",
        "100.64.0.0/10",
        "127.0.0.0/8",
        "169.254.0.0/16",
        "172.16.0.0/12",
        "192.0.0.0/24",
        "192.0.2.0/24",
        "192.88.99.0/24",
        "192.168.0.0/16",
        "198.18.0.0/15",
        "198.51.100.0/24",
        "203.0.113.0/24",
        "224.0.0.0/4",
        "240.0.0.0/4",
        "255.255.255.255/32",
    ];
    if enable_strict_ipv6 {
        private_cidrs.extend(["::1/128", "fe80::/10", "fc00::/7"]);
    }
    route_rules.push(json!({
        "ip_cidr": private_cidrs,
        "outbound": "direct"
    }));

    let server_ips_clone = server_ips.clone();
    for ip in server_ips {
        route_rules.push(json!({"ip_cidr": [ip], "outbound": "direct"}));
    }
    if let Some(domain) = &server_domain {
        route_rules.push(json!({"domain": [domain.clone()], "outbound": "direct"}));
    }

    // When Strict Route is enabled on a host that actually has a physical IPv6 default route,
    // capture global IPv6 on Wintun and block egress so real IPv6 addresses cannot leak outside
    // the IPv4 VPN tunnel. On IPv4-only hosts, stay IPv4-only (exact v2.2 behavior) so Windows
    // never creates a synthetic IPv6 route or stalls Happy Eyeballs probes.
    if enable_strict_ipv6 {
        route_rules.push(json!({
            "ip_cidr": ["::/0"],
            "outbound": "block"
        }));
    }

    if let Some(s) = settings {
        // Fast-path health-check / IP probe domains straight to `proxy` before IP-CIDR rules
        route_rules.push(json!({
            "domain_suffix": [
                "ip-api.com",
                "ipwho.is",
                "freeipapi.com",
                "myip.com",
                "ipify.org",
                "cp.cloudflare.com",
                "www.gstatic.com"
            ],
            "outbound": "proxy"
        }));
        route_rules.push(json!({
            "ip_cidr": [
                "1.1.1.1/32",
                "1.0.0.1/32"
            ],
            "outbound": "proxy"
        }));
        route_rules.extend(build_singbox_routing_rules(s));
    }

    // Route traffic destined for custom non-global PC DNS IPs (e.g. anti-sanction DNS/SNI proxy IPs)
    // directly so even non-SNI connections (raw UDP/TCP/ICMP) to them never hit the VPN server.
    let custom_dns_cidrs = collect_custom_local_dns_ipv4_cidrs(&local_dns_servers);
    if !custom_dns_cidrs.is_empty() {
        route_rules.push(json!({
            "ip_cidr": custom_dns_cidrs,
            "outbound": "direct"
        }));
    }

    // Build route_exclude_address: must include loopback (127.0.0.0/8) so that
    // strict_route WFP filters don't intercept the SOCKS connection to the local main core,
    // plus Windows ICS Mobile Hotspot subnet (192.168.137.0/24) so Wi-Fi clients' DHCP/DNS
    // gateway traffic to 192.168.137.1 stays reachable when VPN Hotspot is active.
    // Never add `::1/128` here: sing-box expands a /128 exclusion into 128+ split IPv6 kernel
    // routes on Windows; loopback ::1 is never captured by Wintun and private_cidrs routes it direct.
    let exclude_addrs = vec![
        "127.0.0.0/8".to_string(),
        "192.168.137.0/24".to_string(),
    ];
    let mut tun_addrs = vec!["172.19.0.1/30".to_string()];
    if enable_strict_ipv6 {
        tun_addrs.push("fdfe:dcba:9876::1/126".to_string());
    }

    let inbounds = vec![json!({
        "type": "tun",
        "tag": "tun-in",
        "interface_name": "Vxray",
        "address": tun_addrs,
        "mtu": 9000,
        "auto_route": true,
        "strict_route": strict_route,
        "route_exclude_address": exclude_addrs,
        "endpoint_independent_nat": true,
        "stack": "gvisor",
        "sniff": true,
        "sniff_override_destination": true
    })];

    let mut dns_rules = vec![];
    // 1. Bootstrap VPN server domain & DoH hostnames via LAN gateway DNS (independent of custom PC DNS).
    if let Some(domain) = &server_domain {
        dns_rules.push(json!({"domain": [domain], "server": "dns-bootstrap"}));
    }
    if let Some(host) = extract_dns_host_if_domain(&remote_dns) {
        dns_rules.push(json!({"domain": [host], "server": "dns-bootstrap"}));
    }
    if let Some(host) = extract_dns_host_if_domain(&primary_local_dns) {
        dns_rules.push(json!({"domain": [host], "server": "dns-bootstrap"}));
    }
    // 2. When outbound `direct` resolves any sniffed domain (from bypassed websites OR bypassed
    //    apps, including apps that used Windows svchost.exe), always resolve via the user's PC DNS.
    dns_rules.push(json!({"outbound": ["direct"], "server": "dns-direct"}));
    // 3. Catch-all safety net so no internal outbound lookup can loop through dns-remote -> proxy.
    dns_rules.push(json!({"outbound": ["any"], "server": "dns-bootstrap"}));
    // 4. Windows NCSI stays on bootstrap DNS.
    dns_rules.push(json!({
        "domain_suffix": ["msftconnecttest.com", "msftncsi.com"],
        "server": "dns-bootstrap"
    }));
    // 5. In Proxy-Only mode, keep dashboard IP/ping check domains on remote DNS.
    if is_proxy_only {
        dns_rules.push(json!({
            "domain_suffix": [
                "ip-api.com",
                "ipwho.is",
                "freeipapi.com",
                "myip.com",
                "ipify.org",
                "cp.cloudflare.com",
                "www.gstatic.com"
            ],
            "server": "dns-remote"
        }));
    }
    // 6. User bypassed/proxied websites, bypassed/proxied apps (`process_name`), and Bypass Iran.
    if let Some(s) = settings {
        dns_rules.extend(build_singbox_dns_rules(s, "dns-direct", "dns-remote", true));
    }

    let mut dns_direct_server = json!({
        "tag": "dns-direct",
        "address": &primary_local_dns,
        "detour": "direct"
    });
    if extract_dns_host_if_domain(&primary_local_dns).is_some() {
        dns_direct_server["address_resolver"] = json!("dns-bootstrap");
    }

    let config = json!({
        "log": {
            "level": "warn",
            "timestamp": true
        },
        "experimental": {
            "clash_api": {
                "external_controller": "127.0.0.1:9091"
            }
        },
        "dns": {
            "servers": [
                {"tag": "dns-remote", "address": if remote_dns.is_empty() { "1.1.1.1" } else { &remote_dns }, "address_resolver": "dns-bootstrap", "detour": "proxy"},
                dns_direct_server,
                {"tag": "dns-bootstrap", "address": &bootstrap_dns, "detour": "direct"}
            ],
            "rules": dns_rules,
            "final": if is_proxy_only { "dns-direct" } else { "dns-remote" },
            "strategy": "ipv4_only",
            "independent_cache": true
        },
        "inbounds": inbounds,
        "outbounds": [
            {
                "type": "socks",
                "tag": "proxy",
                "server": "127.0.0.1",
                "server_port": port,
                "version": "5"
            },
            {"type": "direct", "tag": "direct"},
            {"type": "block", "tag": "block"},
            {"type": "dns", "tag": "dns-out"}
        ],
        "route": {
            "rules": route_rules,
            "auto_detect_interface": true,
            "final": if settings.map_or(false, |s| s.proxy_only_mode) { "direct" } else { "proxy" }
        }
    });

    config
}

pub fn generate_mass_test_config(links: Vec<String>, start_port: u16) -> Value {
    let entries: Vec<(String, u16)> = links
        .into_iter()
        .enumerate()
        .map(|(i, l)| (l, start_port.saturating_add(i as u16)))
        .collect();
    generate_mass_test_config_with_ports(&entries)
}

/// Pre-resolves all unique non-IP hostnames across a batch of proxy links in parallel via the
/// physical LAN gateway over UDP/53 so batch tests never depend on Windows `svchost.exe` DNS
/// (which gets captured by Wintun `strict_route` or loops through a dead VPN tunnel).
fn pre_resolve_unique_hosts(links: &[String]) -> std::collections::HashMap<String, String> {
    let Some(gw) = get_physical_gateway_for_dns() else {
        return std::collections::HashMap::new();
    };
    let mut unique_hosts = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for link in links {
        if let Some((host, _)) = extract_host_and_port(link) {
            let h = host.trim().to_string();
            if !h.is_empty() && !is_ip_address(&h) && seen.insert(h.to_ascii_lowercase()) {
                unique_hosts.push(h);
            }
        }
    }
    if unique_hosts.is_empty() {
        return std::collections::HashMap::new();
    }

    let mut resolved = std::collections::HashMap::with_capacity(unique_hosts.len());
    std::thread::scope(|s| {
        let mut handles = Vec::with_capacity(unique_hosts.len());
        for host in &unique_hosts {
            let gw_ref = gw.as_str();
            handles.push(s.spawn(move || {
                let ip = resolve_host_ipv4_via_udp(host, gw_ref);
                (host.to_ascii_lowercase(), ip)
            }));
        }
        for h in handles {
            if let Ok((key, Some(ip))) = h.join() {
                cache_server_ip(&key, &ip);
                resolved.insert(key, ip);
            }
        }
    });
    resolved
}

pub fn generate_mass_test_config_with_ports(entries: &[(String, u16)]) -> Value {
    let mut inbounds = vec![];
    let mut outbounds = vec![
        json!({"type": "direct", "tag": "direct"}),
        json!({"type": "block", "tag": "block"}),
        json!({"type": "dns", "tag": "dns-out"}),
    ];
    let mut rules = vec![json!({"protocol": "dns", "outbound": "dns-out"})];

    for (i, (link, port)) in entries.iter().enumerate() {
        let tag = format!("proxy-{}", i);
        if let Some(mut proxy) = parse_link(link).map(clean_singbox_proxy) {
            proxy["tag"] = json!(tag.clone());
            outbounds.push(proxy);

            inbounds.push(json!({
                "type": "mixed",
                "tag": format!("in-{}", i),
                "listen": "127.0.0.1",
                "listen_port": *port
            }));

            rules.push(json!({
                "inbound": format!("in-{}", i),
                "outbound": tag
            }));
        }
    }

    let net_info = get_physical_network_info();
    let physical_iface = net_info
        .as_ref()
        .map(|n| n.interface_alias.as_str())
        .filter(|s| !s.is_empty());
    let local_dns = net_info
        .as_ref()
        .and_then(|n| n.gateway_ip.clone())
        .unwrap_or_else(|| "8.8.8.8".to_string());

    // Pin the batch test process explicitly to the active physical NIC (e.g. "Wi-Fi") when
    // known so that running a batch ping while TUN mode is active cannot accidentally pick
    // the metric-0 Wintun adapter via auto_detect_interface.
    let route = if let Some(iface) = physical_iface {
        json!({
            "rules": rules,
            "default_interface": iface,
            "final": "direct"
        })
    } else {
        json!({
            "rules": rules,
            "auto_detect_interface": true,
            "final": "direct"
        })
    };

    json!({
        "log": {"level": "fatal"},
        "dns": {
            "servers": [
                {"tag": "dns_local", "address": local_dns, "detour": "direct"}
            ],
            "strategy": "ipv4_only"
        },
        "inbounds": inbounds,
        "outbounds": outbounds,
        "route": route
    })
}

pub fn generate_single_test_config(link: &str, port: u16) -> Value {
    generate_single_test_config_with_core(link, port, false)
}

pub fn generate_single_test_config_with_core(link: &str, port: u16, force_xray: bool) -> Value {
    if let Some(parsed) = parse_link(link) {
        if force_xray || link_transport_requires_xray(&parsed) {
            if let Some((mut cfg, _)) = generate_xray_config(link, port, None, false) {
                cfg["__core__"] = json!("xray");
                return cfg;
            }
        }
    }
    generate_mass_test_config(vec![link.to_string()], port)
}

fn build_xray_proxy_outbound(
    link: &str,
    tag: &str,
    resolve_ip: bool,
    tun_mode: bool,
    physical_iface: Option<&str>,
) -> Option<(Value, String)> {
    let sb = parse_link(link)?;

    let protocol = sb.get("type").and_then(|t| t.as_str())?;
    if protocol != "vless" && protocol != "vmess" && protocol != "trojan" {
        return None;
    }

    let host = sb.get("server").and_then(|s| s.as_str())?;
    if host.is_empty() {
        return None;
    }
    let server_port = sb
        .get("server_port")
        .and_then(|p| p.as_u64())
        .map(|p| p as u16)
        .unwrap_or(443);

    let target_addr = if resolve_ip {
        resolve_server_host_ip(host, server_port, tun_mode)
    } else {
        host.to_string()
    };

    let mut stream_settings = json!({
        "network": "tcp",
        "security": "none"
    });

    if let Some(transport) = sb.get("transport") {
        let net = transport
            .get("type")
            .and_then(|t| t.as_str())
            .unwrap_or("tcp");

        // Map transport types to Xray network names
        let xray_net = match net {
            "xhttp" | "splithttp" => "xhttp",
            "http" | "h2" => "h2",
            other => other, // httpupgrade, ws, grpc, tcp stay as-is
        };
        stream_settings["network"] = json!(xray_net);

        if xray_net == "tcp" {
            if let Some(header_type) = transport.get("header_type").and_then(|h| h.as_str()) {
                if header_type == "http" {
                    let mut t_host = transport.get("host").unwrap_or(&json!([host])).clone();
                    if !t_host.is_array() {
                        t_host = json!([t_host]);
                    }
                    stream_settings["tcpSettings"] = json!({
                        "header": {
                            "type": "http",
                            "request": {
                                "version": "1.1",
                                "method": "GET",
                                "path": [transport.get("path").unwrap_or(&json!("/"))],
                                "headers": {
                                    "Host": t_host,
                                    "User-Agent": ["Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/115.0.0.0 Safari/537.36"]
                                }
                            },
                            "response": {
                                "version": "1.1",
                                "status": "200",
                                "reason": "OK",
                                "headers": {
                                    "Content-Type": ["application/octet-stream", "application/x-msdownload", "text/html", "application/vnd.sputnik.interactive"],
                                    "Transfer-Encoding": ["chunked"],
                                    "Connection": ["keep-alive"],
                                    "Pragma": ["no-cache"]
                                }
                            }
                        }
                    });
                }
            }
        } else if xray_net == "ws" {
            let mut ws_host = transport
                .get("headers")
                .and_then(|h| h.get("Host"))
                .unwrap_or(&json!(host))
                .clone();
            if ws_host.is_array() {
                ws_host = ws_host[0].clone();
            }
            let raw_path = transport.get("path").and_then(|p| p.as_str()).unwrap_or("/");
            let ws_path = if raw_path.is_empty() {
                "/".to_string()
            } else if raw_path.starts_with('/') {
                raw_path.to_string()
            } else {
                format!("/{}", raw_path)
            };
            stream_settings["wsSettings"] = json!({
                "path": ws_path,
                "host": ws_host,
                "headers": {
                    "Host": ws_host
                }
            });
        } else if xray_net == "grpc" {
            stream_settings["grpcSettings"] = json!({
                "serviceName": transport.get("service_name").unwrap_or(&json!("")),
                "multiMode": false
            });
        } else if xray_net == "httpupgrade" {
            let mut hu_host = transport.get("host").unwrap_or(&json!(host)).clone();
            if hu_host.is_array() {
                hu_host = hu_host[0].clone();
            }
            stream_settings["httpupgradeSettings"] = json!({
                "host": hu_host,
                "path": transport.get("path").unwrap_or(&json!("/"))
            });
        } else if xray_net == "xhttp" {
            let mut t_host = transport.get("host").unwrap_or(&json!(host)).clone();
            if t_host.is_array() {
                t_host = t_host[0].clone();
            }
            let mode = transport
                .get("mode")
                .and_then(|m| m.as_str())
                .unwrap_or("auto");
            let mut xh = json!({
                "mode": mode,
                "host": t_host,
                "path": transport.get("path").unwrap_or(&json!("/"))
            });
            if let Some(extra) = transport.get("extra") {
                if !extra.is_null() {
                    xh["extra"] = extra.clone();
                }
            }
            stream_settings["xhttpSettings"] = xh;
        } else if xray_net == "h2" {
            let mut h2_host = transport.get("host").unwrap_or(&json!([host])).clone();
            if !h2_host.is_array() {
                h2_host = json!([h2_host]);
            }
            stream_settings["httpSettings"] = json!({
                "host": h2_host,
                "path": transport.get("path").unwrap_or(&json!("/"))
            });
        }
    }

    if let Some(tls) = sb.get("tls") {
        if tls.get("reality").is_some() {
            let reality = tls.get("reality").unwrap();
            stream_settings["security"] = json!("reality");
            let mut rs = json!({
                "serverName": tls.get("server_name").unwrap_or(&json!(host)),
                "publicKey": reality.get("public_key").unwrap_or(&json!("")),
                "shortId": reality.get("short_id").unwrap_or(&json!("")),
                "spiderX": reality.get("spider_x").unwrap_or(&json!("/")),
            });
            if let Some(pqv) = reality.get("mldsa65_verify") {
                if !pqv.as_str().unwrap_or("").is_empty() {
                    rs["mldsa65Verify"] = pqv.clone();
                }
            }
            if let Some(utls) = tls.get("utls") {
                rs["fingerprint"] = utls.get("fingerprint").unwrap_or(&json!("chrome")).clone();
            }
            stream_settings["realitySettings"] = rs;
        } else if tls
            .get("enabled")
            .and_then(|b| b.as_bool())
            .unwrap_or(false)
        {
            stream_settings["security"] = json!("tls");
            let mut tls_settings = json!({
                "serverName": tls.get("server_name").unwrap_or(&json!(host))
            });
            let is_ws_net = stream_settings.get("network").and_then(|n| n.as_str()) == Some("ws")
                || stream_settings.get("network").and_then(|n| n.as_str()) == Some("httpupgrade");
            if let Some(alpn) = tls.get("alpn") {
                if is_ws_net
                    && alpn
                        .as_array()
                        .map(|arr| !arr.iter().any(|v| v.as_str() == Some("http/1.1")))
                        .unwrap_or(false)
                {
                    tls_settings["alpn"] = json!(["http/1.1"]);
                } else {
                    tls_settings["alpn"] = alpn.clone();
                }
            }
            if let Some(utls) = tls.get("utls") {
                tls_settings["fingerprint"] =
                    utls.get("fingerprint").unwrap_or(&json!("chrome")).clone();
            }
            if let Some(pin) = tls.get("pinned_cert_sha256").and_then(|v| v.as_str()) {
                if !pin.is_empty() {
                    tls_settings["pinnedPeerCertSha256"] = json!(pin);
                }
            }
            // Note: Xray 26.3.27 removed `allowInsecure` outright and refuses to load any config
            // containing it ("The feature allowInsecure has been removed and migrated to
            // pinnedPeerCertSha256"), so we must never emit `allowInsecure` for Xray.
            if let Some(vcn) = tls.get("verify_peer_cert_by_name").and_then(|v| v.as_str()) {
                if !vcn.is_empty() {
                    tls_settings["verifyPeerCertByName"] = json!(vcn);
                }
            }
            stream_settings["tlsSettings"] = tls_settings;
        }
    }

    // Bind outbound sockets to the active physical adapter (e.g. "Wi-Fi") so Xray bypasses
    // Wintun identically to sing-box's auto_detect_interface — critical for both TUN connections
    // and pinging Xray servers while TUN mode is active.
    if let Some(iface) = physical_iface {
        if !iface.is_empty() {
            stream_settings["sockopt"] = json!({ "interface": iface });
        }
    }

    let outbound_settings = if protocol == "vless" {
        let vless_encryption = sb
            .get("encryption")
            .and_then(|e| e.as_str())
            .unwrap_or("none");
        let mut user = json!({
            "id": sb.get("uuid").unwrap_or(&json!("")),
            "encryption": vless_encryption,
            "packetEncoding": "xudp"
        });
        let is_tcp_net = stream_settings.get("network").and_then(|n| n.as_str()) == Some("tcp");
        if is_tcp_net {
            if let Some(flow) = sb.get("flow") {
                if flow.as_str().unwrap_or("") != "" {
                    user["flow"] = flow.clone();
                }
            }
        }
        json!({
            "vnext": [{
                "address": target_addr,
                "port": server_port,
                "users": [user]
            }]
        })
    } else if protocol == "vmess" {
        json!({
            "vnext": [{
                "address": target_addr,
                "port": server_port,
                "users": [{
                    "id": sb.get("uuid").unwrap_or(&json!("")),
                    "alterId": sb.get("alter_id").unwrap_or(&json!(0)),
                    "security": sb.get("security").unwrap_or(&json!("auto"))
                }]
            }]
        })
    } else {
        // trojan
        json!({
            "servers": [{
                "address": target_addr,
                "port": server_port,
                "password": sb.get("password").unwrap_or(&json!(""))
            }]
        })
    };

    Some((
        json!({
            "tag": tag,
            "protocol": protocol,
            "settings": outbound_settings,
            "streamSettings": stream_settings
        }),
        target_addr,
    ))
}

/// Builds a single multi-inbound Xray config (mirroring V2RayN's batch speedtest) so all Xray
/// servers in a group can be latency-tested concurrently inside one Xray process with physical
/// NIC binding and fast local LAN DNS.
pub fn generate_mass_xray_test_config(links: Vec<String>, start_port: u16) -> Value {
    let entries: Vec<(String, u16)> = links
        .into_iter()
        .enumerate()
        .map(|(i, l)| (l, start_port.saturating_add(i as u16)))
        .collect();
    generate_mass_xray_test_config_with_ports(&entries)
}

pub fn generate_mass_xray_test_config_with_ports(entries: &[(String, u16)]) -> Value {
    let net_info = get_physical_network_info();
    let physical_iface = net_info.as_ref().map(|n| n.interface_alias.as_str());
    let local_dns = net_info
        .as_ref()
        .and_then(|n| n.gateway_ip.clone())
        .unwrap_or_else(|| "8.8.8.8".to_string());

    // Pre-resolve every unique proxy server domain in parallel via the LAN gateway (just like
    // single-server Xray tests do with `resolve_ip = true`) so Xray's VLESS/VMess/Trojan dialer
    // never falls back to Windows `svchost.exe` DNS (which loops through Wintun / strict_route
    // or hangs when the currently connected TUN VPN server is down).
    let raw_links: Vec<String> = entries.iter().map(|(l, _)| l.clone()).collect();
    let resolved_hosts = pre_resolve_unique_hosts(&raw_links);

    // Place a direct (freedom) outbound FIRST so Xray's internal DNS resolver sends UDP/53
    // queries directly out the physical NIC rather than routing them through `proxy-0`.
    let direct_outbound = if let Some(iface) = physical_iface {
        json!({
            "protocol": "freedom",
            "tag": "direct",
            "settings": { "domainStrategy": "UseIPv4" },
            "streamSettings": { "sockopt": { "interface": iface } }
        })
    } else {
        json!({
            "protocol": "freedom",
            "tag": "direct",
            "settings": { "domainStrategy": "UseIPv4" }
        })
    };

    let mut inbounds = vec![];
    let mut outbounds = vec![direct_outbound];
    let mut rules = vec![json!({
        "type": "field",
        "inboundTag": ["dns-local"],
        "outboundTag": "direct"
    })];

    for (i, (link, port)) in entries.iter().enumerate() {
        let tag = format!("proxy-{}", i);
        if let Some((mut outbound, orig_addr)) =
            build_xray_proxy_outbound(link, &tag, false, false, physical_iface)
        {
            // Substitute pre-resolved IPv4 into the outbound dial address while keeping TLS SNI /
            // WS / XHTTP Host headers untouched as the original domain name.
            if let Some(ip) = resolved_hosts.get(&orig_addr.to_ascii_lowercase()) {
                if let Some(vnext) = outbound
                    .get_mut("settings")
                    .and_then(|s| s.get_mut("vnext"))
                    .and_then(|v| v.as_array_mut())
                    .and_then(|arr| arr.first_mut())
                {
                    vnext["address"] = json!(ip);
                } else if let Some(srv) = outbound
                    .get_mut("settings")
                    .and_then(|s| s.get_mut("servers"))
                    .and_then(|v| v.as_array_mut())
                    .and_then(|arr| arr.first_mut())
                {
                    srv["address"] = json!(ip);
                }
            }

            let in_tag = format!("in-{}", i);
            inbounds.push(json!({
                "tag": in_tag,
                "listen": "127.0.0.1",
                "port": *port,
                "protocol": "http",
                "settings": { "allowTransparent": false }
            }));
            outbounds.push(outbound);
            rules.push(json!({
                "type": "field",
                "inboundTag": [format!("in-{}", i)],
                "outboundTag": tag
            }));
        }
    }

    let mut dns_servers = vec![local_dns.clone()];
    if local_dns != "8.8.8.8" {
        dns_servers.push("8.8.8.8".to_string());
    }
    if local_dns != "1.1.1.1" {
        dns_servers.push("1.1.1.1".to_string());
    }

    json!({
        "log": { "loglevel": "none" },
        "dns": {
            "tag": "dns-local",
            "servers": dns_servers,
            "queryStrategy": "UseIPv4"
        },
        "inbounds": inbounds,
        "outbounds": outbounds,
        "routing": {
            "domainStrategy": "AsIs",
            "rules": rules
        }
    })
}

pub fn generate_xray_config(
    link: &str,
    port: u16,
    settings: Option<&crate::core::settings::Settings>,
    tun_mode: bool,
) -> Option<(Value, String)> {
    let net_info = get_physical_network_info();
    let physical_iface = net_info.as_ref().map(|n| n.interface_alias.as_str());
    let (proxy_outbound, proxy_ip) =
        build_xray_proxy_outbound(link, "proxy", true, tun_mode, physical_iface)?;

    let direct_outbound = if let Some(iface) = physical_iface {
        json!({
            "protocol": "freedom",
            "tag": "direct",
            "settings": { "domainStrategy": "UseIPv4" },
            "streamSettings": { "sockopt": { "interface": iface } }
        })
    } else {
        json!({
            "protocol": "freedom",
            "tag": "direct",
            "settings": { "domainStrategy": "UseIPv4" }
        })
    };

    let is_proxy_only_sys = !tun_mode && settings.map_or(false, |s| s.proxy_only_mode);

    let outbounds = if is_proxy_only_sys {
        vec![
            direct_outbound,
            proxy_outbound,
            json!({"protocol": "blackhole", "tag": "block"}),
        ]
    } else {
        vec![
            proxy_outbound,
            direct_outbound,
            json!({"protocol": "blackhole", "tag": "block"}),
        ]
    };

    // Always route Xray's own internal DNS traffic (`dns-local`) straight out `direct`
    // (bound to the physical NIC) so custom public PC DNS servers like anti-sanction DNS
    // are never sent through the VPN proxy outbound.
    let mut rules: Vec<Value> = vec![json!({
        "type": "field",
        "inboundTag": ["dns-local"],
        "outboundTag": "direct"
    })];

    if is_proxy_only_sys {
        // Dedicated forced-proxy inbound for `stat-tracker` per-app proxy rules
        rules.push(json!({
            "type": "field",
            "inboundTag": ["tracker-proxy"],
            "outboundTag": "proxy"
        }));
        rules.push(json!({
            "type": "field",
            "domain": [
                "domain:ip-api.com",
                "domain:ipwho.is",
                "domain:freeipapi.com",
                "domain:myip.com",
                "domain:ipify.org",
                "domain:cp.cloudflare.com",
                "domain:www.gstatic.com"
            ],
            "outboundTag": "proxy"
        }));
        rules.push(json!({
            "type": "field",
            "ip": [
                "1.1.1.1/32",
                "1.0.0.1/32"
            ],
            "outboundTag": "proxy"
        }));
    }

    // Inject user routing rules (bypass iran, bypass lan, block ads, custom rules)
    if let Some(s) = settings {
        rules.extend(build_xray_routing_rules(s));
    }

    let bootstrap_dns = format_dns_for_xray(&resolve_bootstrap_dns());
    let mut dns_servers: Vec<Value> = Vec::new();
    let mut seen_plain: Vec<String> = Vec::new();

    if let Some(s) = settings {
        let local_dns_servers = resolve_local_dns_servers(&s.local_dns);
        let custom_dns_cidrs = collect_custom_local_dns_ipv4_cidrs(&local_dns_servers);
        if !custom_dns_cidrs.is_empty() {
            rules.push(json!({
                "type": "field",
                "ip": custom_dns_cidrs,
                "outboundTag": "direct"
            }));
        }

        // Bootstrap the VPN server's own domain (and any DoH/DoT local DNS hostname) via the
        // LAN gateway; skipFallback ensures other bypassed domains still hit the user's PC DNS first.
        let mut bootstrap_domains: Vec<String> = Vec::new();
        if let Some((proxy_host, _)) = extract_host_and_port(link) {
            if !proxy_host.is_empty() && !is_ip_address(&proxy_host) {
                bootstrap_domains.push(format!("full:{}", proxy_host));
            }
        }
        for raw in &local_dns_servers {
            if let Some(doh_host) = extract_dns_host_if_domain(raw) {
                let entry = format!("full:{}", doh_host);
                if !bootstrap_domains.contains(&entry) {
                    bootstrap_domains.push(entry);
                }
            }
        }
        if !bootstrap_domains.is_empty() {
            dns_servers.push(json!({
                "address": bootstrap_dns,
                "domains": bootstrap_domains,
                "skipFallback": true
            }));
        }

        for raw in local_dns_servers {
            let formatted = format_dns_for_xray(&raw);
            if !formatted.is_empty() && !seen_plain.contains(&formatted) {
                seen_plain.push(formatted.clone());
                dns_servers.push(json!(formatted));
            }
        }
    }

    for fallback in [bootstrap_dns.as_str(), "8.8.8.8", "1.1.1.1"] {
        if !fallback.is_empty() && !seen_plain.iter().any(|x| x == fallback) {
            seen_plain.push(fallback.to_string());
            dns_servers.push(json!(fallback));
        }
    }

    let cfg = json!({
        "__core__": "xray",
        "log": {
            "loglevel": "warning"
        },
        "dns": {
            "tag": "dns-local",
            "servers": dns_servers,
            "queryStrategy": "UseIPv4"
        },
        "inbounds": if settings.is_some() {
            let mut inbs = vec![json!({
                "listen": "127.0.0.1",
                "port": port + 1,
                "protocol": "socks",
                "settings": { "udp": true },
                "sniffing": { "enabled": true, "destOverride": ["http", "tls"] }
            })];
            if is_proxy_only_sys {
                inbs.push(json!({
                    "tag": "tracker-proxy",
                    "listen": "127.0.0.1",
                    "port": port + 2,
                    "protocol": "socks",
                    "settings": { "udp": true },
                    "sniffing": { "enabled": true, "destOverride": ["http", "tls"] }
                }));
            }
            inbs
        } else {
            vec![
                json!({
                    "listen": "127.0.0.1",
                    "port": port,
                    "protocol": "http",
                    "settings": { "allowTransparent": false },
                    "sniffing": { "enabled": true, "destOverride": ["http", "tls"] }
                }),
                json!({
                    "listen": "127.0.0.1",
                    "port": port + 1,
                    "protocol": "socks",
                    "settings": { "udp": true },
                    "sniffing": { "enabled": true, "destOverride": ["http", "tls"] }
                })
            ]
        },
        "outbounds": outbounds,
        "routing": {
            "domainStrategy": "AsIs",
            "rules": rules
        }
    });

    Some((cfg, proxy_ip))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decode_base64_handles_newlines_bom_and_urlsafe() {
        let raw = "vless://11111111-1111-1111-1111-111111111111@1.2.3.4:443#Node1\n";
        let b64 = general_purpose::STANDARD.encode(raw.as_bytes());
        let wrapped = format!("\u{feff}  {}\r\n{}\n", &b64[..16], &b64[16..]);
        assert_eq!(decode_base64_content(&wrapped), raw);
    }

    #[test]
    fn extract_subscription_links_parses_base64_plain_and_xray_json() {
        let raw = "vless://11111111-1111-1111-1111-111111111111@1.2.3.4:443#A\nnot-a-link\ntrojan://pass@5.6.7.8:443#B\n";
        let b64 = format!("{}\n", general_purpose::STANDARD.encode(raw.as_bytes()));
        let links = extract_subscription_links(&b64);
        assert_eq!(links.len(), 2);
        assert!(links[0].starts_with("vless://"));
        assert!(links[1].starts_with("trojan://"));

        let xray_json = r#"[{"remarks":"MyXray","outbounds":[{"tag":"proxy","protocol":"vless","settings":{"vnext":[{"address":"9.9.9.9","port":443,"users":[{"id":"22222222-2222-2222-2222-222222222222","encryption":"none"}]}]},"streamSettings":{"network":"ws","security":"tls","tlsSettings":{"serverName":"example.com"},"wsSettings":{"path":"/ws","host":"example.com"}}}]}]"#;
        let from_json = extract_subscription_links(xray_json);
        assert_eq!(from_json.len(), 1);
        assert!(from_json[0].starts_with("vless://22222222-2222-2222-2222-222222222222@9.9.9.9:443?"));
        assert!(from_json[0].ends_with("#MyXray"));
    }

    #[test]
    fn tun_config_puts_core_process_bypass_before_dns_rule() {
        let cfg = generate_tun_config(
            2080,
            "vless://11111111-1111-1111-1111-111111111111@1.2.3.4:443#Node1",
            Some("1.2.3.4".to_string()),
            true,
            false,
            "https://8.8.8.8/dns-query".to_string(),
            "local".to_string(),
            None,
        );
        let rules = cfg["route"]["rules"].as_array().unwrap();
        assert_eq!(rules[0]["outbound"], "direct");
        assert!(rules[0]["process_name"].as_array().unwrap().iter().any(|v| v == "xray.exe"));
        assert!(rules[0]["process_name"].as_array().unwrap().iter().any(|v| v == "sing-box.exe"));
        assert_eq!(rules[1]["protocol"], "dns");
        assert_eq!(cfg["inbounds"][0]["mtu"], 9000);
    }

    #[test]
    fn parse_dns_a_response_handles_compression_pointer() {
        let query = build_dns_a_query("example.com", 0x1234).unwrap();
        // Build response copying the question and appending a compressed A record for 93.184.216.34
        let mut resp = query.clone();
        resp[2] = 0x81; // QR=1, RD=1
        resp[3] = 0x80; // RA=1, RCODE=0
        resp[7] = 0x01; // ANCOUNT=1
        resp.extend_from_slice(&[
            0xC0, 0x0C, // pointer to QNAME at offset 12
            0x00, 0x01, // TYPE A
            0x00, 0x01, // CLASS IN
            0x00, 0x00, 0x00, 0x3C, // TTL 60
            0x00, 0x04, // RDLENGTH 4
            93, 184, 216, 34,
        ]);
        assert_eq!(parse_dns_a_response(&resp, 0x1234), Some("93.184.216.34".to_string()));
    }

    #[test]
    fn vless_ws_h2_ed_and_xhttp_pcs_normalize_cleanly() {
        let ws_link = "vless://2c969d9b-0085-492d-af63-ba6e2b500c44@LAF.aroonsid.ir:443?encryption=none&security=tls&type=ws&headerType=none&path=%3Fed%3D2048&host=mindilie.mastermarly.ir&sni=mindilie.mastermarly.ir&fp=chrome&alpn=h2#NL";
        let parsed_ws = parse_link(ws_link).expect("ws link parses");
        assert!(!link_transport_requires_xray(&parsed_ws));
        let sb_ws = clean_singbox_proxy(parsed_ws);
        assert_eq!(sb_ws["tls"]["insecure"], true);
        assert_eq!(sb_ws["tls"]["alpn"], json!(["http/1.1"]));
        assert_eq!(sb_ws["transport"]["path"], "/");
        assert_eq!(sb_ws["transport"]["max_early_data"], 2048);
        assert_eq!(sb_ws["transport"]["early_data_header_name"], "Sec-WebSocket-Protocol");

        let xhttp_link = "vless://2c969d9b-0085-492d-af63-ba6e2b500c44@NVM.kakeroo.ir:443?encryption=none&security=tls&type=xhttp&headerType=none&host=qixqoren.global.ssl.fastly.net&mode=auto&sni=office.net&fp=chrome&pcs=CD6E838B9BFE31CAB8B3D5C858B0D6223FE84ECE236C1FDB281BE93C302E1E6E&pinSHA256=CD6E838B9BFE31CAB8B3D5C858B0D6223FE84ECE236C1FDB281BE93C302E1E6E&alpn=h2#Haarlem";
        let parsed_xh = parse_link(xhttp_link).expect("xhttp link parses");
        assert!(link_transport_requires_xray(&parsed_xh));
        let (xray_cfg, _) = generate_xray_config(xhttp_link, 31000, None, false).expect("xray config");
        let tls_settings = &xray_cfg["outbounds"][0]["streamSettings"]["tlsSettings"];
        assert_eq!(
            tls_settings["pinnedPeerCertSha256"],
            "CD6E838B9BFE31CAB8B3D5C858B0D6223FE84ECE236C1FDB281BE93C302E1E6E"
        );
        assert!(tls_settings.get("allowInsecure").is_none());
        // Ensure sing-box cleaner strips Xray-only TLS pinning fields safely
        let cleaned_xh = clean_singbox_proxy(parsed_xh);
        assert!(cleaned_xh["tls"].get("pinned_cert_sha256").is_none());

        // Sweden link: missing host= param must fall back to sni=SWAED.mastermarly.ir (not LAF.aroonsid.ir)
        let sweden_link = "vless://e0de3e8d-2739-45dc-b724-662035796f23@LAF.aroonsid.ir:443?encryption=none&security=tls&type=ws&headerType=none&path=%3Fed%3D2048&sni=SWAED.mastermarly.ir&fp=chrome#SE";
        let sweden_sb = clean_singbox_proxy(parse_link(sweden_link).expect("sweden parses"));
        assert_eq!(sweden_sb["transport"]["headers"]["Host"], "SWAED.mastermarly.ir");
        assert_eq!(sweden_sb["transport"]["max_early_data"], 2048);

        // Mass sing-box test config must use ipv4_only strategy (prevents AAAA SOA hang)
        let sb_mass = generate_mass_test_config(vec![ws_link.to_string(), sweden_link.to_string()], 25000);
        assert_eq!(sb_mass["dns"]["strategy"], "ipv4_only");
        assert_eq!(sb_mass["inbounds"].as_array().unwrap().len(), 2);

        // Mass Xray test config must place a direct (freedom) outbound FIRST so internal DNS
        // never loops through proxy-0, and bundle Reality+MLKEM and XHTTP+pcs cleanly.
        let reality_link = "vless://e0de3e8d-2739-45dc-b724-662035796f23@LAST.kimjo.ir:45179?encryption=mlkem768x25519plus.native.0rtt.mQv1XlozzcwLsVa5Y_cgPD2M-U0CgRI550C_ehZkXjw&security=reality&type=tcp&headerType=none&flow=xtls-rprx-vision&sni=www.hetzner.com&fp=chrome&pbk=egZynJAwPTXhxzAxwOrI8ok6mpHQUWM2HwoC_R3EuiM&sid=e3a14fe4867b06e5&spx=%2F#RO";
        let xr_mass = generate_mass_xray_test_config(vec![xhttp_link.to_string(), reality_link.to_string()], 26000);
        assert_eq!(xr_mass["dns"]["queryStrategy"], "UseIPv4");
        assert_eq!(xr_mass["inbounds"].as_array().unwrap().len(), 2);
        assert_eq!(xr_mass["outbounds"][0]["protocol"], "freedom");
        assert_eq!(xr_mass["outbounds"][0]["tag"], "direct");
        assert_eq!(xr_mass["outbounds"][1]["streamSettings"]["tlsSettings"]["pinnedPeerCertSha256"], "CD6E838B9BFE31CAB8B3D5C858B0D6223FE84ECE236C1FDB281BE93C302E1E6E");
        assert_eq!(xr_mass["outbounds"][2]["settings"]["vnext"][0]["users"][0]["flow"], "xtls-rprx-vision");
        // Plain Reality (encryption=none) also routes to Xray so modern Reality servers work
        let plain_reality = "vless://e0de3e8d-2739-45dc-b724-662035796f23@PRESUSE.kimjo.ir:21760?encryption=none&security=reality&type=tcp&flow=xtls-rprx-vision&sni=www.hetzner.com&fp=chrome&pbk=egZynJAwPTXhxzAxwOrI8ok6mpHQUWM2HwoC_R3EuiM&sid=e3a14fe4867b06e5&spx=%2F#IT";
        assert!(link_transport_requires_xray(&parse_link(plain_reality).expect("reality parses")));
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn physical_network_info_skips_virtual_tun_adapters() {
        if let Some(info) = get_physical_network_info() {
            println!("Detected physical network: {:?}", info);
            assert!(!info.interface_alias.is_empty());
            assert!(!info.interface_alias.to_ascii_lowercase().contains("vxray"));
            if let Some(gw) = info.gateway_ip {
                assert_ne!(gw, "172.19.0.1");
            }
            for dns in &info.dns_servers {
                let ip: std::net::Ipv4Addr = dns.parse().expect("valid IPv4 DNS");
                assert!(is_usable_adapter_dns_ipv4(ip));
            }
        }
    }

    #[test]
    fn generated_bypass_dns_configs_pass_bundled_core_validators() {
        use crate::core::settings::{RoutingRule, Settings};
        let manifest_dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let root_dir = manifest_dir.parent().unwrap_or(&manifest_dir);
        let sb_bin = root_dir.join("bin").join(if cfg!(windows) { "sing-box.exe" } else { "sing-box" });
        let xr_bin = root_dir.join("bin").join(if cfg!(windows) { "xray.exe" } else { "xray" });
        if !sb_bin.exists() || !xr_bin.exists() {
            return;
        }

        let mut settings = Settings::default();
        settings.local_dns = "local".to_string();
        settings.bypass_iran = true;
        settings.routing_rules = vec![
            RoutingRule {
                id: "b1".into(),
                pattern: "epicgames.com".into(),
                action: "bypass".into(),
                enabled: true,
                kind: "domain".into(),
            },
            RoutingRule {
                id: "b2".into(),
                pattern: r"C:\Program Files\Steam\Steam.exe".into(),
                action: "bypass".into(),
                enabled: true,
                kind: "process".into(),
            },
            RoutingRule {
                id: "p1".into(),
                pattern: "youtube.com".into(),
                action: "proxy".into(),
                enabled: true,
                kind: "domain".into(),
            },
        ];

        let tmp = std::env::temp_dir();

        // 1. Validate TUN sidecar config (normal + proxy_only) with bundled sing-box
        for proxy_only in [false, true] {
            settings.proxy_only_mode = proxy_only;
            let tun_cfg = generate_tun_config(
                2080,
                "vless://11111111-1111-1111-1111-111111111111@vpn.example.net:443#Node1",
                Some("1.2.3.4".to_string()),
                false,
                false,
                settings.remote_dns.clone(),
                settings.local_dns.clone(),
                Some(&settings),
            );
            let p = tmp.join(format!("vxray_test_tun_{}.json", proxy_only));
            std::fs::write(&p, serde_json::to_string_pretty(&tun_cfg).unwrap()).unwrap();
            let out = std::process::Command::new(&sb_bin)
                .args(["check", "-c", p.to_str().unwrap()])
                .output()
                .expect("run sing-box check");
            let _ = std::fs::remove_file(&p);
            assert!(
                out.status.success(),
                "sing-box TUN check failed (proxy_only={}): {}",
                proxy_only,
                String::from_utf8_lossy(&out.stderr)
            );
        }

        // 2. Validate sing-box main core config with bundled sing-box
        settings.proxy_only_mode = false;
        let ws_link = "vless://2c969d9b-0085-492d-af63-ba6e2b500c44@LAF.aroonsid.ir:443?encryption=none&security=tls&type=ws&path=%2F&host=mindilie.mastermarly.ir&sni=mindilie.mastermarly.ir&fp=chrome#NL";
        let (sb_cfg, _, _) = generate_config(ws_link, 2080, Some(&settings), false).unwrap();
        let p_sb = tmp.join("vxray_test_sb_main.json");
        std::fs::write(&p_sb, serde_json::to_string_pretty(&sb_cfg).unwrap()).unwrap();
        let out_sb = std::process::Command::new(&sb_bin)
            .args(["check", "-c", p_sb.to_str().unwrap()])
            .output()
            .expect("run sing-box check main");
        let _ = std::fs::remove_file(&p_sb);
        assert!(
            out_sb.status.success(),
            "sing-box main check failed: {}",
            String::from_utf8_lossy(&out_sb.stderr)
        );

        // 3. Validate Xray main core config with bundled xray
        let reality_link = "vless://e0de3e8d-2739-45dc-b724-662035796f23@PRESUSE.kimjo.ir:21760?encryption=none&security=reality&type=tcp&flow=xtls-rprx-vision&sni=www.hetzner.com&fp=chrome&pbk=egZynJAwPTXhxzAxwOrI8ok6mpHQUWM2HwoC_R3EuiM&sid=e3a14fe4867b06e5&spx=%2F#IT";
        let (mut xr_cfg, _, _) = generate_config(reality_link, 2080, Some(&settings), false).unwrap();
        if let Some(obj) = xr_cfg.as_object_mut() {
            obj.remove("__core__");
        }
        let p_xr = tmp.join("vxray_test_xr_main.json");
        std::fs::write(&p_xr, serde_json::to_string_pretty(&xr_cfg).unwrap()).unwrap();
        let out_xr = std::process::Command::new(&xr_bin)
            .args(["run", "-test", "-c", p_xr.to_str().unwrap()])
            .output()
            .expect("run xray -test");
        let _ = std::fs::remove_file(&p_xr);
        assert!(
            out_xr.status.success(),
            "xray main check failed: {}\n{}",
            String::from_utf8_lossy(&out_xr.stdout),
            String::from_utf8_lossy(&out_xr.stderr)
        );

        // 4. Validate batch sing-box and batch Xray latency test configs with bundled cores
        let sb_batch = generate_mass_test_config_with_ports(&[(ws_link.to_string(), 39401)]);
        let p_sbb = tmp.join("vxray_test_sb_batch.json");
        std::fs::write(&p_sbb, serde_json::to_string_pretty(&sb_batch).unwrap()).unwrap();
        let out_sbb = std::process::Command::new(&sb_bin)
            .args(["check", "-c", p_sbb.to_str().unwrap()])
            .output()
            .expect("run sing-box batch check");
        let _ = std::fs::remove_file(&p_sbb);
        assert!(
            out_sbb.status.success(),
            "sing-box batch check failed: {}",
            String::from_utf8_lossy(&out_sbb.stderr)
        );

        let xr_batch = generate_mass_xray_test_config_with_ports(&[(reality_link.to_string(), 39402)]);
        assert_eq!(xr_batch["dns"]["tag"], "dns-local");
        assert_eq!(xr_batch["routing"]["rules"][0]["inboundTag"], json!(["dns-local"]));
        assert_eq!(xr_batch["routing"]["rules"][0]["outboundTag"], "direct");
        let p_xrb = tmp.join("vxray_test_xr_batch.json");
        std::fs::write(&p_xrb, serde_json::to_string_pretty(&xr_batch).unwrap()).unwrap();
        let out_xrb = std::process::Command::new(&xr_bin)
            .args(["run", "-test", "-c", p_xrb.to_str().unwrap()])
            .output()
            .expect("run xray batch -test");
        let _ = std::fs::remove_file(&p_xrb);
        assert!(
            out_xrb.status.success(),
            "xray batch check failed: {}\n{}",
            String::from_utf8_lossy(&out_xrb.stdout),
            String::from_utf8_lossy(&out_xrb.stderr)
        );

        // 5. Antigravity, Gemini, and Microsoft Store Muse process rules expand cleanly
        //    to their helper executables and dedicated companion domains (without ever matching
        //    shared msedgewebview2.exe), and stat-tracker enforces them in Xray Proxy mode.
        let muse_names = extract_process_names(
            r"C:\Program Files\WindowsApps\Facebook.Muse_7.19.0.0_x64__8xx8rvfyw5nnt\Muse.Root.exe",
        );
        assert!(muse_names.iter().any(|n| n == "Muse.Root.exe"));
        assert!(muse_names.iter().any(|n| n == "Muse.ChromeHost.exe"));
        assert!(muse_names.iter().any(|n| n == "Muse.FileWorker.exe"));
        assert!(!muse_names.iter().any(|n| n.to_ascii_lowercase().contains("webview")));
        let muse_domains = extract_process_companion_domains(
            r"C:\Program Files\WindowsApps\Facebook.Muse_7.19.0.0_x64__8xx8rvfyw5nnt\Muse.Root.exe",
        );
        assert!(muse_domains.contains(&"metaaivm.com"));
        assert!(muse_domains.contains(&"meta.ai"));
        assert!(muse_domains.contains(&"muse.ai"));

        let ag_names = extract_process_names(
            r"C:\Users\sadra\AppData\Local\Programs\antigravity\Antigravity.exe",
        );
        assert!(ag_names.iter().any(|n| n == "Antigravity.exe"));
        assert!(ag_names.iter().any(|n| n == "language_server.exe"));
        assert!(ag_names.iter().any(|n| n == "agy-desktop-helper.exe"));
        let ag_domains = extract_process_companion_domains("Antigravity.exe");
        assert!(ag_domains.contains(&"cloudcode-pa.googleapis.com"));
        assert!(ag_domains.contains(&"daily-cloudcode-pa.googleapis.com"));

        let gem_names = extract_process_names(
            r"C:\Users\sadra\AppData\Local\Google\Gemini\Gemini.exe",
        );
        assert!(gem_names.iter().any(|n| n == "Gemini.exe"));
        assert!(gem_names.iter().any(|n| n == "GeminiConnector.exe"));
        assert!(gem_names.iter().any(|n| n == "GeminiAppLauncher.exe"));
        let gem_domains = extract_process_companion_domains("Gemini.exe");
        assert!(gem_domains.contains(&"gemini.google.com"));
        assert!(gem_domains.contains(&"geminiweb-pa.clients6.google.com"));

        // 6. Validate stat-tracker (Xray Proxy mode) with Antigravity, Gemini, and Muse rules
        //    under both Bypass Mode and Proxy-Only Mode with bundled sing-box + xray.
        settings.routing_rules.push(RoutingRule {
            id: "ag".into(),
            pattern: r"C:\Users\sadra\AppData\Local\Programs\antigravity\Antigravity.exe".into(),
            action: "bypass".into(),
            enabled: true,
            kind: "process".into(),
        });
        settings.routing_rules.push(RoutingRule {
            id: "gem".into(),
            pattern: r"C:\Users\sadra\AppData\Local\Google\Gemini\Gemini.exe".into(),
            action: "bypass".into(),
            enabled: true,
            kind: "process".into(),
        });
        settings.routing_rules.push(RoutingRule {
            id: "muse".into(),
            pattern: r"C:\Program Files\WindowsApps\Facebook.Muse_7.19.0.0_x64__8xx8rvfyw5nnt\Muse.Root.exe".into(),
            action: "bypass".into(),
            enabled: true,
            kind: "process".into(),
        });
        for proxy_only in [false, true] {
            settings.proxy_only_mode = proxy_only;
            let trk_cfg = generate_tracker_config(2080, Some(&settings), false);
            assert_eq!(trk_cfg["dns"]["independent_cache"], true);
            assert_eq!(
                trk_cfg["outbounds"][0]["server_port"],
                if proxy_only { 2082 } else { 2081 }
            );
            let trk_rules = trk_cfg["route"]["rules"].as_array().unwrap();
            assert!(trk_rules.iter().any(|r| {
                r["outbound"] == "direct"
                    && r["process_name"]
                        .as_array()
                        .map_or(false, |a| a.iter().any(|n| n == "language_server.exe"))
            }));
            assert!(trk_rules.iter().any(|r| {
                r["outbound"] == "direct"
                    && r["domain_suffix"]
                        .as_array()
                        .map_or(false, |a| a.iter().any(|d| d == "metaaivm.com"))
            }));
            let p_trk = tmp.join(format!("vxray_test_tracker_{}.json", proxy_only));
            std::fs::write(&p_trk, serde_json::to_string_pretty(&trk_cfg).unwrap()).unwrap();
            let out_trk = std::process::Command::new(&sb_bin)
                .args(["check", "-c", p_trk.to_str().unwrap()])
                .output()
                .expect("run sing-box tracker check");
            let _ = std::fs::remove_file(&p_trk);
            assert!(
                out_trk.status.success(),
                "sing-box tracker check failed (proxy_only={}): {}",
                proxy_only,
                String::from_utf8_lossy(&out_trk.stderr)
            );

            let (mut xr_po_cfg, _, _) =
                generate_config(reality_link, 2080, Some(&settings), false).unwrap();
            if let Some(obj) = xr_po_cfg.as_object_mut() {
                obj.remove("__core__");
            }
            let p_xr_po = tmp.join(format!("vxray_test_xr_po_{}.json", proxy_only));
            std::fs::write(&p_xr_po, serde_json::to_string_pretty(&xr_po_cfg).unwrap()).unwrap();
            let out_xr_po = std::process::Command::new(&xr_bin)
                .args(["run", "-test", "-c", p_xr_po.to_str().unwrap()])
                .output()
                .expect("run xray proxy-only -test");
            let _ = std::fs::remove_file(&p_xr_po);
            assert!(
                out_xr_po.status.success(),
                "xray proxy-only check failed (proxy_only={}): {}\n{}",
                proxy_only,
                String::from_utf8_lossy(&out_xr_po.stdout),
                String::from_utf8_lossy(&out_xr_po.stderr)
            );
        }
    }

    #[test]
    fn bypassed_websites_and_apps_route_dns_to_pc_local_dns() {
        use crate::core::settings::{RoutingRule, Settings};

        let mut settings = Settings::default();
        settings.local_dns = "194.32.214.108, 194.32.214.163".to_string();
        settings.bypass_iran = true;
        settings.proxy_only_mode = false;
        settings.routing_rules = vec![
            RoutingRule {
                id: "1".into(),
                pattern: "*.epicgames.com".into(),
                action: "bypass".into(),
                enabled: true,
                kind: "domain".into(),
            },
            RoutingRule {
                id: "2".into(),
                pattern: r"C:\Program Files\Steam\Steam.exe".into(),
                action: "bypass".into(),
                enabled: true,
                kind: "process".into(),
            },
            RoutingRule {
                id: "3".into(),
                pattern: "youtube.com".into(),
                action: "proxy".into(),
                enabled: true,
                kind: "domain".into(),
            },
        ];

        // 1. TUN config (sing-box sidecar)
        let tun_cfg = generate_tun_config(
            2080,
            "vless://11111111-1111-1111-1111-111111111111@vpn.example.net:443#Node1",
            Some("1.2.3.4".to_string()),
            false,
            false,
            "https://8.8.8.8/dns-query".to_string(),
            settings.local_dns.clone(),
            Some(&settings),
        );
        assert_eq!(tun_cfg["inbounds"][0]["mtu"], 9000);
        assert_eq!(tun_cfg["dns"]["independent_cache"], true);
        assert_eq!(tun_cfg["dns"]["final"], "dns-remote");

        let tun_dns_servers = tun_cfg["dns"]["servers"].as_array().unwrap();
        let dns_direct = tun_dns_servers
            .iter()
            .find(|s| s["tag"] == "dns-direct")
            .expect("dns-direct server");
        assert_eq!(dns_direct["address"], "194.32.214.108");
        assert_eq!(dns_direct["detour"], "direct");
        let dns_remote = tun_dns_servers
            .iter()
            .find(|s| s["tag"] == "dns-remote")
            .expect("dns-remote server");
        assert_eq!(dns_remote["address_resolver"], "dns-bootstrap");

        let tun_dns_rules = tun_cfg["dns"]["rules"].as_array().unwrap();
        assert!(tun_dns_rules.iter().any(|r| r["domain"] == json!(["vpn.example.net"]) && r["server"] == "dns-bootstrap"));
        assert!(tun_dns_rules.iter().any(|r| r["outbound"] == json!(["direct"]) && r["server"] == "dns-direct"));
        assert!(tun_dns_rules.iter().any(|r| r["domain_suffix"] == json!(["epicgames.com"]) && r["server"] == "dns-direct"));
        assert!(tun_dns_rules.iter().any(|r| r["process_name"] == json!(["Steam.exe", "steam.exe"]) && r["server"] == "dns-direct"));
        assert!(tun_dns_rules.iter().any(|r| r["domain_suffix"] == json!(["youtube.com"]) && r["server"] == "dns-remote"));

        let tun_route_rules = tun_cfg["route"]["rules"].as_array().unwrap();
        assert!(tun_route_rules.iter().any(|r| r["ip_cidr"] == json!(["194.32.214.108/32", "194.32.214.163/32"]) && r["outbound"] == "direct"));

        // 2. Sing-box main core config (Proxy mode)
        let ws_link = "vless://2c969d9b-0085-492d-af63-ba6e2b500c44@LAF.aroonsid.ir:443?encryption=none&security=tls&type=ws&path=%2F&host=mindilie.mastermarly.ir&sni=mindilie.mastermarly.ir&fp=chrome#NL";
        let (sb_cfg, _, is_xray) = generate_config(ws_link, 2080, Some(&settings), false).expect("sb cfg");
        assert!(!is_xray);
        assert_eq!(sb_cfg["dns"]["independent_cache"], true);
        assert_eq!(sb_cfg["dns"]["final"], "dns_remote");
        let sb_dns_local = sb_cfg["dns"]["servers"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["tag"] == "dns_local")
            .expect("dns_local");
        assert_eq!(sb_dns_local["address"], "194.32.214.108");
        let sb_dns_rules = sb_cfg["dns"]["rules"].as_array().unwrap();
        assert!(sb_dns_rules.iter().any(|r| r["outbound"] == json!(["direct"]) && r["server"] == "dns_local"));
        assert!(sb_dns_rules.iter().any(|r| r["domain_suffix"] == json!(["epicgames.com"]) && r["server"] == "dns_local"));
        assert!(sb_dns_rules.iter().any(|r| r["process_name"] == json!(["Steam.exe", "steam.exe"]) && r["server"] == "dns_local"));

        // 3. Xray main core config (Proxy mode)
        let reality_link = "vless://e0de3e8d-2739-45dc-b724-662035796f23@PRESUSE.kimjo.ir:21760?encryption=none&security=reality&type=tcp&flow=xtls-rprx-vision&sni=www.hetzner.com&fp=chrome&pbk=egZynJAwPTXhxzAxwOrI8ok6mpHQUWM2HwoC_R3EuiM&sid=e3a14fe4867b06e5&spx=%2F#IT";
        let (xr_cfg, _, xr_flag) = generate_config(reality_link, 2080, Some(&settings), false).expect("xr cfg");
        assert!(xr_flag);
        assert_eq!(xr_cfg["dns"]["tag"], "dns-local");
        assert_eq!(xr_cfg["routing"]["rules"][0]["inboundTag"], json!(["dns-local"]));
        assert_eq!(xr_cfg["routing"]["rules"][0]["outboundTag"], "direct");
        let xr_direct = xr_cfg["outbounds"]
            .as_array()
            .unwrap()
            .iter()
            .find(|o| o["tag"] == "direct")
            .expect("xray direct");
        assert_eq!(xr_direct["settings"]["domainStrategy"], "UseIPv4");
        let xr_dns_servers = xr_cfg["dns"]["servers"].as_array().unwrap();
        assert_eq!(xr_dns_servers[0]["domains"], json!(["full:PRESUSE.kimjo.ir"]));
        assert_eq!(xr_dns_servers[0]["skipFallback"], true);
        assert!(xr_dns_servers.iter().any(|s| s == "194.32.214.108"));
        assert!(xr_dns_servers.iter().any(|s| s == "194.32.214.163"));

        // 4. Proxy-Only mode flips final DNS to local and never auto-bypasses global 1.1.1.1
        settings.proxy_only_mode = true;
        settings.local_dns = "1.1.1.1".to_string();
        let tun_po = generate_tun_config(
            2080,
            "vless://11111111-1111-1111-1111-111111111111@vpn.example.net:443#Node1",
            Some("1.2.3.4".to_string()),
            false,
            false,
            "https://8.8.8.8/dns-query".to_string(),
            settings.local_dns.clone(),
            Some(&settings),
        );
        assert_eq!(tun_po["dns"]["final"], "dns-direct");
        assert!(tun_po["dns"]["rules"].as_array().unwrap().iter().any(|r| {
            r["server"] == "dns-remote"
                && r["domain_suffix"]
                    .as_array()
                    .map_or(false, |arr| arr.iter().any(|d| d == "ip-api.com"))
        }));
        assert!(collect_custom_local_dns_ipv4_cidrs(&["1.1.1.1".into(), "8.8.8.8".into()]).is_empty());
    }

    #[test]
    fn pre_release_parser_and_xray_fixes_hold() {
        // 1. VMess with empty sni/host falls back to server address
        let vmess_payload = json!({
            "v": "2",
            "ps": "EmptyFields",
            "add": "cdn.example.com",
            "port": "443",
            "id": "11111111-1111-1111-1111-111111111111",
            "aid": 0,
            "net": "ws",
            "host": "",
            "path": "/ws",
            "tls": "tls",
            "sni": ""
        });
        let vmess_link = format!(
            "vmess://{}",
            general_purpose::STANDARD.encode(vmess_payload.to_string().as_bytes())
        );
        let parsed_vmess = parse_link(&vmess_link).expect("vmess parses");
        assert_eq!(parsed_vmess["tls"]["server_name"], "cdn.example.com");
        assert_eq!(parsed_vmess["transport"]["headers"]["Host"], "cdn.example.com");

        // 2. Shadowsocks 2022 password with ':' and plaintext SIP002 preserve full password
        let ss2022_auth = general_purpose::STANDARD.encode(b"2022-blake3-aes-128-gcm:keyA:keyB");
        let ss2022_link = format!("ss://{}@ss.example.com:8388#SS2022", ss2022_auth);
        let parsed_ss2022 = parse_link(&ss2022_link).expect("ss2022 parses");
        assert_eq!(parsed_ss2022["method"], "2022-blake3-aes-128-gcm");
        assert_eq!(parsed_ss2022["password"], "keyA:keyB");

        let parsed_plain_ss = parse_link("ss://aes-256-gcm:sec%3Aret@plain.example.com:8388#Plain")
            .expect("plaintext sip002 ss parses");
        assert_eq!(parsed_plain_ss["method"], "aes-256-gcm");
        assert_eq!(parsed_plain_ss["password"], "sec:ret");

        // 3. Hysteria2 / TUIC empty sni falls back to host
        let parsed_hy2 = parse_link("hysteria2://pass@hy.example.com:443?sni=#Hy2").expect("hy2 parses");
        assert_eq!(parsed_hy2["tls"]["server_name"], "hy.example.com");
        let parsed_tuic = parse_link("tuic://uuid:pass@tu.example.com:443?sni=#Tuic").expect("tuic parses");
        assert_eq!(parsed_tuic["tls"]["server_name"], "tu.example.com");

        // 4. Xray 26.3.27 removed `allowInsecure` (emitting it crashes core startup), so Xray TLS
        //    configs must never contain `allowInsecure`, and generate_single_test_config_with_core
        //    respects force_xray=true
        let unpinned_ws = "vless://2c969d9b-0085-492d-af63-ba6e2b500c44@LAF.aroonsid.ir:443?encryption=none&security=tls&type=ws&path=%2Fws&sni=example.com#Unpinned";
        let (xr_unpinned, _) = generate_xray_config(unpinned_ws, 31000, None, false).expect("xray unpinned");
        assert!(
            xr_unpinned["outbounds"][0]["streamSettings"]["tlsSettings"]
                .get("allowInsecure")
                .is_none(),
            "Xray 26.3.27 rejects allowInsecure on config load"
        );
        let single_forced = generate_single_test_config_with_core(unpinned_ws, 30010, true);
        assert_eq!(single_forced["__core__"], "xray");
        let single_auto = generate_single_test_config_with_core(unpinned_ws, 30010, false);
        assert!(single_auto.get("__core__").is_none());
    }

    #[test]
    fn strict_ipv6_block_passes_bundled_singbox_and_xray_unchanged() {
        use crate::core::settings::Settings;

        // 1. Original remote DNS behavior is preserved (maps empty/local/8.8.8.8 -> 1.1.1.1)
        assert_eq!(sanitize_remote_dns(""), "https://1.1.1.1/dns-query");
        assert_eq!(sanitize_remote_dns("local"), "https://1.1.1.1/dns-query");
        assert_eq!(
            sanitize_remote_dns("https://8.8.8.8/dns-query"),
            "https://1.1.1.1/dns-query"
        );
        assert_eq!(
            sanitize_remote_dns("https://1.1.1.1/dns-query"),
            "https://1.1.1.1/dns-query"
        );

        // 2. Xray config generation stays untouched (no fragment outbound injected)
        let mut settings = Settings::default();
        settings.tls_fragment = true;
        let tls_link = "vless://2c969d9b-0085-492d-af63-ba6e2b500c44@LAF.aroonsid.ir:443?encryption=none&security=tls&type=ws&path=%2Fws&sni=example.com#PlainTLS";
        let (mut xr_cfg, _) = generate_xray_config(tls_link, 2080, Some(&settings), false).expect("xr cfg");
        assert!(xr_cfg["outbounds"].as_array().unwrap().iter().all(|o| o["tag"] != "fragment"));
        assert!(
            xr_cfg["outbounds"][0]["streamSettings"]
                .get("sockopt")
                .and_then(|so| so.get("dialerProxy"))
                .is_none()
        );

        // 3. TUN IPv6 anti-leak activates ONLY on dual-stack strict_route hosts without
        //    flooding route_exclude_address with ::1/128 split routes, while keeping mtu:9000 & gvisor.
        settings.tls_fragment = false;
        let tun_ipv4_only = generate_tun_config_with_ipv6(
            2080,
            tls_link,
            Some("1.2.3.4".to_string()),
            true,
            true,
            false,
            "https://8.8.8.8/dns-query".to_string(),
            "local".to_string(),
            Some(&settings),
        );
        assert_eq!(tun_ipv4_only["inbounds"][0]["address"], json!(["172.19.0.1/30"]));
        assert_eq!(tun_ipv4_only["inbounds"][0]["mtu"], 9000);
        assert_eq!(tun_ipv4_only["inbounds"][0]["stack"], "gvisor");
        assert_eq!(tun_ipv4_only["dns"]["servers"][0]["address"], "https://1.1.1.1/dns-query");
        assert!(tun_ipv4_only["route"]["rules"]
            .as_array()
            .unwrap()
            .iter()
            .all(|r| r["ip_cidr"] != json!(["::/0"])));

        let tun_strict = generate_tun_config_with_ipv6(
            2080,
            tls_link,
            Some("1.2.3.4".to_string()),
            true,
            true,
            true,
            "https://8.8.8.8/dns-query".to_string(),
            "local".to_string(),
            Some(&settings),
        );
        assert_eq!(
            tun_strict["inbounds"][0]["address"],
            json!(["172.19.0.1/30", "fdfe:dcba:9876::1/126"])
        );
        assert_eq!(tun_strict["inbounds"][0]["mtu"], 9000);
        assert_eq!(tun_strict["inbounds"][0]["stack"], "gvisor");
        let strict_excl = tun_strict["inbounds"][0]["route_exclude_address"].as_array().unwrap();
        assert!(strict_excl.iter().any(|v| v == "192.168.137.0/24"));
        assert!(strict_excl.iter().all(|v| v != "::1/128"), "must not expand ::1/128 into 128+ Windows routes");
        let strict_rules = tun_strict["route"]["rules"].as_array().unwrap();
        assert!(strict_rules
            .iter()
            .any(|r| r["ip_cidr"] == json!(["::/0"]) && r["outbound"] == "block"));

        // 3b. In TUN mode, sing-box proxy["server"] substitutes cached/resolved IPv4 while keeping SNI/Host
        cache_server_ip("test-tun-sb.example.com", "203.0.113.55");
        let sb_ws_link = "vless://2c969d9b-0085-492d-af63-ba6e2b500c44@test-tun-sb.example.com:443?encryption=none&security=tls&type=ws&path=%2Fws#TunSB";
        let (sb_tun_cfg, sb_tun_ip, sb_is_xray) =
            generate_config(sb_ws_link, 2080, Some(&settings), true).expect("sb tun cfg");
        assert!(!sb_is_xray);
        assert_eq!(sb_tun_ip.as_deref(), Some("203.0.113.55"));
        assert_eq!(sb_tun_cfg["outbounds"][0]["server"], "203.0.113.55");
        assert_eq!(sb_tun_cfg["outbounds"][0]["tls"]["server_name"], "test-tun-sb.example.com");
        assert_eq!(sb_tun_cfg["outbounds"][0]["transport"]["headers"]["Host"], "test-tun-sb.example.com");
        // In Proxy mode, server stays original domain
        let (sb_proxy_cfg, _, _) =
            generate_config(sb_ws_link, 2080, Some(&settings), false).expect("sb proxy cfg");
        assert_eq!(sb_proxy_cfg["outbounds"][0]["server"], "test-tun-sb.example.com");

        // 4. Validate BOTH generated configs against the REAL bundled xray.exe & sing-box.exe
        let manifest_dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let bin_dir = manifest_dir.parent().unwrap_or(&manifest_dir).join("bin");
        let tmp_dir = std::env::temp_dir().join("vxray_sec_cfg_validate");
        let _ = std::fs::create_dir_all(&tmp_dir);

        let xray_bin = bin_dir.join(format!("xray{}", crate::core::manager::EXE_EXT));
        if xray_bin.exists() {
            xr_cfg.as_object_mut().unwrap().remove("__core__");
            let xr_path = tmp_dir.join("xray_plain.json");
            std::fs::write(&xr_path, serde_json::to_vec_pretty(&xr_cfg).unwrap()).unwrap();
            let out = std::process::Command::new(&xray_bin)
                .args(["run", "-test", "-c", xr_path.to_str().unwrap()])
                .output()
                .expect("run xray -test");
            assert!(
                out.status.success(),
                "xray rejected config:\n{}\n{}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            );
        }

        let sb_bin = bin_dir.join(format!("sing-box{}", crate::core::manager::EXE_EXT));
        if sb_bin.exists() {
            let sb_path = tmp_dir.join("tun_strict_ipv6.json");
            std::fs::write(&sb_path, serde_json::to_vec_pretty(&tun_strict).unwrap()).unwrap();
            let out = std::process::Command::new(&sb_bin)
                .args(["check", "-c", sb_path.to_str().unwrap()])
                .output()
                .expect("run sing-box check");
            assert!(
                out.status.success(),
                "sing-box rejected strict IPv6 TUN config:\n{}\n{}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            );
        }

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }
}
