use url::Url;

/// Google DoH — the safe default when DNS is unset or "local" (see settings.rs default_remote_dns).
pub const DEFAULT_REMOTE_DNS: &str = "https://8.8.8.8/dns-query";

/// Sanitizes remote DNS without overriding explicit user choices:
/// - empty or "local" -> Google DoH (`https://8.8.8.8/dns-query`)
/// - bare IPv4/IPv6 -> `https://<ip>/dns-query` (IPv6 bracketed)
/// - explicit `https://`, `tls://`, `tcp://`, `udp://` URLs with a valid host -> kept verbatim
/// - anything else unrecognized -> Google DoH
pub fn sanitize_remote_dns(dns: &str) -> String {
    let dns = dns.trim();
    if dns.is_empty() || dns.eq_ignore_ascii_case("local") {
        return DEFAULT_REMOTE_DNS.to_string();
    }
    if let Ok(ip) = dns.parse::<std::net::IpAddr>() {
        return match ip {
            std::net::IpAddr::V4(v4) => format!("https://{}/dns-query", v4),
            std::net::IpAddr::V6(v6) => format!("https://[{}]/dns-query", v6),
        };
    }
    let lower = dns.to_ascii_lowercase();
    if lower.starts_with("https://")
        || lower.starts_with("tls://")
        || lower.starts_with("udp://")
        || lower.starts_with("tcp://")
    {
        if let Ok(u) = Url::parse(dns) {
            if u.host_str().map(|h| !h.is_empty()).unwrap_or(false) {
                return dns.to_string();
            }
        }
        return DEFAULT_REMOTE_DNS.to_string();
    }
    DEFAULT_REMOTE_DNS.to_string()
}

/// Sanitizes local DNS: "local" (or empty) resolves to the active physical LAN gateway DNS so
/// TUN DNS capture never loops back through svchost into the tunnel. Falls back to 8.8.8.8.
pub fn sanitize_local_dns(dns: &str) -> String {
    let dns = dns.trim();
    if dns.is_empty() || dns.eq_ignore_ascii_case("local") {
        get_physical_gateway_for_dns().unwrap_or_else(|| "8.8.8.8".to_string())
    } else if let Some(rest) = dns.strip_prefix("udp://") {
        rest.to_string()
    } else {
        dns.to_string()
    }
}

#[derive(Debug, Clone)]
pub struct PhysicalNetworkInfo {
    pub interface_alias: String,
    pub gateway_ip: Option<String>,
    pub interface_index: u32,
    pub physical_ipv4: Option<String>,
}

#[cfg(target_os = "windows")]
fn utf16_cstr_to_string(buf: &[u16]) -> String {
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..len]).trim().to_string()
}

/// Pure, cross-platform classifier for virtual/VPN/tunnel adapters so it can be unit tested.
/// Many Wintun-based VPN clients (e.g. custom branded tunnels) report `InterfaceType = 53`
/// (`IF_TYPE_PROP_VIRTUAL`) and a custom name/description, so matching only `openvpn`/`wintun`
/// misses them and wrongly selects the VPN tunnel as our physical network.
pub fn looks_like_virtual_interface(alias: &str, desc: &str) -> bool {
    let a = alias.to_ascii_lowercase();
    let d = desc.to_ascii_lowercase();
    const SKIP: &[&str] = &[
        "vxray",
        "wintun",
        "wireguard",
        "tailscale",
        "zerotier",
        "vpn",
        "tunnel",
        "virtual",
        "tap",
        "ppp",
        "loopback",
        "vethernet",
        "hyper-v",
        "hyper_v",
        "vmware",
        "virtualbox",
        "wsl",
        "docker",
        "veth",
        "bridge",
        "sing-box",
        "sing-tun",
        "openvpn",
        "tap-windows",
        "mihomo",
        "clash",
        "nekobox",
        "v2ray",
        "cloudflare",
        "warp",
    ];
    SKIP.iter().any(|k| a.contains(k) || d.contains(k))
}

#[cfg(target_os = "windows")]
fn interface_ipv4_map() -> std::collections::HashMap<u32, String> {
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        FreeMibTable, GetUnicastIpAddressTable, MIB_UNICASTIPADDRESS_TABLE,
    };
    use windows_sys::Win32::Networking::WinSock::{AF_INET, SOCKADDR_IN};
    let mut map = std::collections::HashMap::new();
    let mut table_ptr: *mut MIB_UNICASTIPADDRESS_TABLE = std::ptr::null_mut();
    if unsafe { GetUnicastIpAddressTable(AF_INET, &mut table_ptr) } != 0 || table_ptr.is_null() {
        return map;
    }
    unsafe {
        let count = (*table_ptr).NumEntries as usize;
        let rows = std::slice::from_raw_parts((*table_ptr).Table.as_ptr(), count);
        for row in rows {
            let sa: &SOCKADDR_IN = &row.Address.Ipv4;
            if sa.sin_family != AF_INET {
                continue;
            }
            let ip = std::net::Ipv4Addr::from(sa.sin_addr.S_un.S_addr.to_ne_bytes());
            if !ip.is_loopback() && !ip.is_unspecified() {
                map.entry(row.InterfaceIndex)
                    .or_insert_with(|| ip.to_string());
            }
        }
        FreeMibTable(table_ptr as *const _);
    }
    map
}

/// Fast (<1ms, zero-subprocess) Win32 kernel routing table lookup for the active physical
/// default IPv4 network interface (e.g. "Wi-Fi" / "Ethernet"), LAN gateway IP, and local IPv4.
pub fn get_physical_network_info() -> Option<PhysicalNetworkInfo> {
    #[cfg(target_os = "windows")]
    {
        use windows_sys::Win32::NetworkManagement::IpHelper::{
            FreeMibTable, GetIfEntry2, GetIpForwardTable2, MIB_IF_ROW2, MIB_IPFORWARD_TABLE2,
        };
        use windows_sys::Win32::NetworkManagement::Ndis::IfOperStatusUp;
        use windows_sys::Win32::Networking::WinSock::AF_INET;

        let mut table_ptr: *mut MIB_IPFORWARD_TABLE2 = std::ptr::null_mut();
        let status = unsafe { GetIpForwardTable2(AF_INET, &mut table_ptr) };
        if status != 0 || table_ptr.is_null() {
            return None;
        }
        let ip_map = interface_ipv4_map();

        let mut best: Option<(u8, u32, PhysicalNetworkInfo)> = None;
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
                // Only real Ethernet (6) or Wi-Fi (71) link layers with a hardware MAC may be
                // treated as the physical uplink; virtual/Wintun adapters often report type 53
                // (IF_TYPE_PROP_VIRTUAL) or 131 (tunnel) and zero MAC length.
                if (if_row.Type != 6 && if_row.Type != 71) || if_row.PhysicalAddressLength == 0 {
                    continue;
                }
                let alias = utf16_cstr_to_string(&if_row.Alias);
                let desc = utf16_cstr_to_string(&if_row.Description);
                if alias.is_empty() || looks_like_virtual_interface(&alias, &desc) {
                    continue;
                }
                let gw_opt = if gw.is_unspecified() {
                    None
                } else {
                    Some(gw.to_string())
                };
                let tier = if gw_opt.is_some() { 0u8 } else { 1u8 };
                let metric = row.Metric;
                let candidate = PhysicalNetworkInfo {
                    interface_alias: alias,
                    gateway_ip: gw_opt,
                    interface_index: if_row.InterfaceIndex,
                    physical_ipv4: ip_map.get(&if_row.InterfaceIndex).cloned(),
                };
                match &best {
                    Some((bt, bm, _)) if (tier, metric) >= (*bt, *bm) => {}
                    _ => best = Some((tier, metric, candidate)),
                }
            }
            FreeMibTable(table_ptr as *const _);
        }
        best.map(|(_, _, info)| info)
    }
    #[cfg(target_os = "linux")]
    {
        // Parse /proc/net/route for the default route (destination == 00000000).
        let content = std::fs::read_to_string("/proc/net/route").ok()?;
        let mut best: Option<(u32, PhysicalNetworkInfo)> = None;
        for line in content.lines().skip(1) {
            let cols: Vec<&str> = line.split_whitespace().collect();
            if cols.len() < 11 || cols[1] != "00000000" {
                continue;
            }
            let flags: u32 = u32::from_str_radix(cols[3], 16).unwrap_or(0);
            if flags & 0x2 == 0 {
                continue; // RTF_GATEWAY
            }
            let iface = cols[0].to_string();
            let low = iface.to_ascii_lowercase();
            if [
                "vxray", "tun", "tap", "utun", "wg", "zt", "docker", "br-", "virbr", "veth",
            ]
            .iter()
            .any(|p| low.starts_with(p))
            {
                continue;
            }
            let gw_hex = u32::from_str_radix(cols[2], 16).ok()?;
            let gw = std::net::Ipv4Addr::from_le(gw_hex);
            let metric: u32 = cols[6].parse().unwrap_or(0);
            let info = PhysicalNetworkInfo {
                interface_alias: iface.clone(),
                gateway_ip: if gw.is_unspecified() {
                    None
                } else {
                    Some(gw.to_string())
                },
                interface_index: 0,
                physical_ipv4: local_ipv4_for_gateway(gw),
            };
            match &best {
                Some((bm, _)) if metric >= *bm => {}
                _ => best = Some((metric, info)),
            }
        }
        best.map(|(_, i)| i)
    }
    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    {
        None
    }
}

#[cfg(target_os = "linux")]
fn local_ipv4_for_gateway(_gw: std::net::Ipv4Addr) -> Option<String> {
    // Connecting a UDP socket sends no packets yet populates the kernel-chosen source IP.
    let sock = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    sock.connect("8.8.8.8:80").ok()?;
    match sock.local_addr().ok()?.ip() {
        std::net::IpAddr::V4(v4) if !v4.is_unspecified() => Some(v4.to_string()),
        _ => None,
    }
}

pub fn get_physical_gateway_for_dns() -> Option<String> {
    get_physical_network_info().and_then(|info| info.gateway_ip)
}

pub fn get_physical_interface_name() -> Option<String> {
    get_physical_network_info().map(|info| info.interface_alias)
}

pub fn build_dns_a_query(host: &str, txid: u16) -> Option<Vec<u8>> {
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
    pkt.extend_from_slice(&[0x00, 0x01, 0x00, 0x01]);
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

pub fn parse_dns_a_response(buf: &[u8], expected_txid: u16) -> Option<String> {
    if buf.len() < 12 {
        return None;
    }
    if u16::from_be_bytes([buf[0], buf[1]]) != expected_txid {
        return None;
    }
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
            if is_fake_or_bogus_ipv4(buf[pos], buf[pos + 1], buf[pos + 2], buf[pos + 3]) {
                pos += rdlength;
                continue;
            }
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

/// Rejects FakeIP pools (`198.18.0.0/15` used by sing-box/Clash/other VPNs), unspecified,
/// loopback and multicast addresses that must never be used as a server endpoint.
pub fn is_fake_or_bogus_ipv4(a: u8, b: u8, _c: u8, _d: u8) -> bool {
    a == 0 || a == 127 || a >= 224 || (a == 198 && (b == 18 || b == 19))
}

fn resolve_host_ipv4_via_udp(host: &str, dns_ip: &str) -> Option<String> {
    let txid: u16 = 0x5678;
    let query = build_dns_a_query(host, txid)?;
    // Bind to the physical NIC IPv4 when known so a competing TUN VPN's default route does
    // not hijack our gateway DNS query into its FakeIP pool (`198.18.x.x`).
    let bind_ip = get_physical_network_info()
        .and_then(|n| n.physical_ipv4)
        .unwrap_or_else(|| "0.0.0.0".to_string());
    let sock = std::net::UdpSocket::bind((bind_ip.as_str(), 0)).ok()?;
    let _ = sock.set_read_timeout(Some(std::time::Duration::from_millis(1200)));
    let _ = sock.set_write_timeout(Some(std::time::Duration::from_millis(1200)));
    sock.send_to(&query, (dns_ip, 53)).ok()?;
    let mut buf = [0u8; 512];
    let (n, _) = sock.recv_from(&mut buf).ok()?;
    parse_dns_a_response(&buf[..n], txid)
}

pub fn is_ip_address(addr: &str) -> bool {
    addr.trim_matches(['[', ']'])
        .parse::<std::net::IpAddr>()
        .is_ok()
}

pub fn is_ip_or_cidr(pat: &str) -> bool {
    if let Some((ip, mask)) = pat.split_once('/') {
        ip.parse::<std::net::IpAddr>().is_ok() && mask.parse::<u8>().is_ok()
    } else {
        is_ip_address(pat)
    }
}

/// Resolves a proxy server hostname to an IPv4 address quickly via LAN gateway UDP/53,
/// falling back to the OS resolver on a bounded timeout so TUN loops never stall startup.
pub fn resolve_server_host_ip(host: &str, port: u16, tun_mode: bool) -> String {
    let clean = host.trim_matches(['[', ']']);
    if is_ip_address(clean) {
        return clean.to_string();
    }
    if let Some(gw) = get_physical_gateway_for_dns() {
        if let Some(ip) = resolve_host_ipv4_via_udp(clean, &gw) {
            return ip;
        }
    }
    let host_owned = clean.to_string();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        use std::net::ToSocketAddrs;
        let resolved = (host_owned.as_str(), port)
            .to_socket_addrs()
            .ok()
            .and_then(|iter| {
                let addrs: Vec<std::net::SocketAddr> = iter
                    .into_iter()
                    .filter(|sa| match sa.ip() {
                        std::net::IpAddr::V4(v4) => {
                            let o = v4.octets();
                            !is_fake_or_bogus_ipv4(o[0], o[1], o[2], o[3])
                        }
                        std::net::IpAddr::V6(_) => true,
                    })
                    .collect();
                addrs
                    .iter()
                    .find(|a| a.is_ipv4())
                    .or_else(|| addrs.first())
                    .map(|a| a.ip().to_string())
            });
        let _ = tx.send(resolved);
    });
    let timeout = std::time::Duration::from_millis(if tun_mode { 1500 } else { 2500 });
    rx.recv_timeout(timeout)
        .ok()
        .flatten()
        .unwrap_or_else(|| clean.to_string())
}

/// Resolves all IP addresses (both IPv4 and IPv6) for strict_route `route_exclude_address`.
pub fn resolve_server_host_ips(host: &str, port: u16) -> Vec<String> {
    let clean = host.trim_matches(['[', ']']);
    if let Ok(ip) = clean.parse::<std::net::IpAddr>() {
        return vec![ip.to_string()];
    }
    let mut out: Vec<String> = Vec::new();
    if let Some(gw) = get_physical_gateway_for_dns() {
        if let Some(v4) = resolve_host_ipv4_via_udp(clean, &gw) {
            out.push(v4);
        }
    }
    let (tx, rx) = std::sync::mpsc::channel();
    let host_owned = clean.to_string();
    std::thread::spawn(move || {
        use std::net::ToSocketAddrs;
        let v = (host_owned.as_str(), port)
            .to_socket_addrs()
            .map(|it| it.map(|sa| sa.ip().to_string()).collect::<Vec<_>>())
            .unwrap_or_default();
        let _ = tx.send(v);
    });
    if let Ok(ips) = rx.recv_timeout(std::time::Duration::from_millis(1200)) {
        for ip in ips {
            let bogus = ip
                .parse::<std::net::Ipv4Addr>()
                .ok()
                .map(|v4| {
                    let o = v4.octets();
                    is_fake_or_bogus_ipv4(o[0], o[1], o[2], o[3])
                })
                .unwrap_or(false);
            if bogus {
                continue;
            }
            if !out.contains(&ip) {
                out.push(ip);
            }
        }
    }
    out
}

/// Returns CIDR notation (with /32 or /128) for an IP address string, or raw if already CIDR.
pub fn ip_to_cidr(ip: &str) -> String {
    if ip.contains('/') {
        return ip.to_string();
    }
    let bare = ip.trim_matches(['[', ']']);
    match bare.parse::<std::net::IpAddr>() {
        Ok(std::net::IpAddr::V4(_)) => format!("{}/32", bare),
        Ok(std::net::IpAddr::V6(_)) => format!("{}/128", bare),
        Err(_) => ip.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn virtual_and_vpn_adapters_are_not_mistaken_for_physical() {
        assert!(looks_like_virtual_interface(
            "Arman VPN",
            "Arman VPN Tunnel"
        ));
        assert!(looks_like_virtual_interface(
            "Local Area Connection 2",
            "Wintun Userspace Tunnel"
        ));
        assert!(looks_like_virtual_interface(
            "vEthernet (WSL)",
            "Hyper-V Virtual Ethernet Adapter"
        ));
        assert!(looks_like_virtual_interface("sing-tun", "sing-tun"));
        assert!(!looks_like_virtual_interface(
            "Wi-Fi",
            "MediaTek Wi-Fi 6E MT7922 Wireless LAN Card"
        ));
        assert!(!looks_like_virtual_interface(
            "Ethernet",
            "Realtek PCIe GbE Family Controller"
        ));
    }

    #[test]
    fn fakeip_and_bogus_ipv4_answers_are_rejected_in_dns_parser() {
        let q = build_dns_a_query("example.com", 0x1234).unwrap();
        // Build a minimal valid response: header (QR=1, RCODE=0, 1 question, 1 answer)
        let mut resp = vec![
            0x12, 0x34, 0x81, 0x80, 0x00, 0x01, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00,
        ];
        // question section copy from query body after 12-byte header
        resp.extend_from_slice(&q[12..]);
        resp.extend_from_slice(&[0xC0, 0x0C]); // name pointer
        resp.extend_from_slice(&1u16.to_be_bytes()); // A
        resp.extend_from_slice(&1u16.to_be_bytes()); // IN
        resp.extend_from_slice(&60u32.to_be_bytes());
        resp.extend_from_slice(&4u16.to_be_bytes());

        // FakeIP 198.18.0.153 must be skipped, not returned
        let mut fake = resp.clone();
        fake.extend_from_slice(&[198, 18, 0, 153]);
        assert_eq!(parse_dns_a_response(&fake, 0x1234), None);

        // Real public IP is returned
        let mut real = resp;
        real.extend_from_slice(&[45, 134, 38, 168]);
        assert_eq!(
            parse_dns_a_response(&real, 0x1234),
            Some("45.134.38.168".to_string())
        );
    }
}
