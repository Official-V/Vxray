use serde_json::{json, Value};

use super::network::{get_physical_network_info, resolve_server_host_ip, sanitize_local_dns};
use super::parser::{apply_insecure_policy, parse_link};
use super::routing::build_xray_routing_rules;
use crate::core::settings::Settings;

fn fragment_params(settings: Option<&Settings>) -> (String, String) {
    let len = settings
        .map(|s| s.fragment_length.trim().to_string())
        .filter(|s| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit() || c == '-'))
        .unwrap_or_else(|| "10-20".to_string());
    let interval = settings
        .map(|s| s.fragment_interval.trim().to_string())
        .filter(|s| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit() || c == '-'))
        .unwrap_or_else(|| "10-20".to_string());
    (len, interval)
}

pub fn link_supported_by_xray(proxy: &Value) -> bool {
    matches!(
        proxy.get("type").and_then(|t| t.as_str()).unwrap_or(""),
        "vless" | "vmess" | "trojan" | "shadowsocks"
    )
}

fn build_xray_proxy_outbound(
    link: &str,
    tag: &str,
    resolve_ip: bool,
    tun_mode: bool,
    physical_iface: Option<&str>,
    allow_insecure_all: bool,
) -> Option<(Value, String)> {
    let mut sb = parse_link(link)?;
    apply_insecure_policy(&mut sb, allow_insecure_all);

    let protocol = sb.get("type").and_then(|t| t.as_str())?.to_string();
    if !matches!(
        protocol.as_str(),
        "vless" | "vmess" | "trojan" | "shadowsocks"
    ) {
        return None;
    }

    let host = sb.get("server").and_then(|s| s.as_str())?.to_string();
    if host.is_empty() {
        return None;
    }
    let server_port = sb
        .get("server_port")
        .and_then(|p| p.as_u64())
        .unwrap_or(443) as u16;

    let target_addr = if resolve_ip {
        resolve_server_host_ip(&host, server_port, tun_mode)
    } else {
        host.clone()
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
        let xray_net = match net {
            "xhttp" | "splithttp" => "xhttp",
            "http" | "h2" => "h2",
            "raw" => "tcp",
            other => other,
        };
        stream_settings["network"] = json!(xray_net);

        if xray_net == "tcp" {
            if transport.get("header_type").and_then(|h| h.as_str()) == Some("http") {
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
                                "Content-Type": ["application/octet-stream"],
                                "Connection": ["keep-alive"]
                            }
                        }
                    }
                });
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
            let raw_path = transport
                .get("path")
                .and_then(|p| p.as_str())
                .unwrap_or("/");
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
                "headers": { "Host": ws_host }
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
            let mut xh = json!({
                "mode": transport.get("mode").and_then(|m| m.as_str()).unwrap_or("auto"),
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
        if tls
            .get("reality")
            .and_then(|r| r.get("enabled"))
            .and_then(|b| b.as_bool())
            .unwrap_or(false)
        {
            let reality = tls.get("reality").unwrap();
            stream_settings["security"] = json!("reality");
            let mut rs = json!({
                "serverName": tls.get("server_name").unwrap_or(&json!(host)),
                "publicKey": reality.get("public_key").unwrap_or(&json!("")),
                "shortId": reality.get("short_id").unwrap_or(&json!("")),
                "spiderX": reality.get("spider_x").unwrap_or(&json!("/"))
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
            let net_now = stream_settings
                .get("network")
                .and_then(|n| n.as_str())
                .unwrap_or("");
            let is_ws_net = net_now == "ws" || net_now == "httpupgrade";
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
            let mut has_pin = false;
            if let Some(pin) = tls.get("pinned_cert_sha256").and_then(|v| v.as_str()) {
                if !pin.is_empty() {
                    tls_settings["pinnedPeerCertSha256"] = json!(pin);
                    has_pin = true;
                }
            }
            // Secure by default: allowInsecure ONLY when link explicitly opted in or
            // settings.allow_insecure_tls was enabled above.
            tls_settings["allowInsecure"] = json!(
                !has_pin
                    && tls
                        .get("insecure")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false)
            );
            if let Some(vcn) = tls.get("verify_peer_cert_by_name").and_then(|v| v.as_str()) {
                if !vcn.is_empty() {
                    tls_settings["verifyPeerCertByName"] = json!(vcn);
                }
            }
            stream_settings["tlsSettings"] = tls_settings;
        }
    }

    // Bind the proxy outbound directly to the physical NIC ONLY in TUN mode (loop prevention).
    // In System Proxy mode leave OS routing untouched so chain/multi-NIC routing works normally.
    if tun_mode {
        if let Some(iface) = physical_iface {
            if !iface.is_empty() {
                stream_settings["sockopt"] = json!({ "interface": iface });
            }
        }
    }

    let outbound_settings = match protocol.as_str() {
        "vless" => {
            let vless_encryption = sb
                .get("encryption")
                .and_then(|e| e.as_str())
                .unwrap_or("none");
            let mut user = json!({
                "id": sb.get("uuid").cloned().unwrap_or_else(|| json!("")),
                "encryption": vless_encryption,
                "packetEncoding": "xudp"
            });
            if stream_settings.get("network").and_then(|n| n.as_str()) == Some("tcp") {
                if let Some(flow) = sb.get("flow") {
                    if !flow.as_str().unwrap_or("").is_empty() {
                        user["flow"] = flow.clone();
                    }
                }
            }
            json!({ "vnext": [{ "address": target_addr, "port": server_port, "users": [user] }] })
        }
        "vmess" => json!({
            "vnext": [{
                "address": target_addr,
                "port": server_port,
                "users": [{
                    "id": sb.get("uuid").cloned().unwrap_or_else(|| json!("")),
                    "alterId": sb.get("alter_id").cloned().unwrap_or_else(|| json!(0)),
                    "security": sb.get("security").cloned().unwrap_or_else(|| json!("auto"))
                }]
            }]
        }),
        "trojan" => json!({
            "servers": [{
                "address": target_addr,
                "port": server_port,
                "password": sb.get("password").cloned().unwrap_or_else(|| json!(""))
            }]
        }),
        "shadowsocks" => {
            let srv = json!({
                "address": target_addr,
                "port": server_port,
                "method": sb.get("method").cloned().unwrap_or_else(|| json!("aes-256-gcm")),
                "password": sb.get("password").cloned().unwrap_or_else(|| json!(""))
            });
            if let Some(uot) = sb
                .get("udp_over_tcp")
                .and_then(|u| u.get("enabled"))
                .and_then(|b| b.as_bool())
            {
                let _ = uot;
            }
            json!({ "servers": [srv] })
        }
        _ => return None,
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

pub fn generate_mass_xray_test_config(links: Vec<String>, start_port: u16) -> Value {
    let net_info = get_physical_network_info();
    let physical_iface = net_info.as_ref().map(|n| n.interface_alias.as_str());
    let local_dns = net_info
        .as_ref()
        .and_then(|n| n.gateway_ip.clone())
        .unwrap_or_else(|| "8.8.8.8".to_string());

    let mut inbounds = vec![];
    let mut outbounds = vec![];
    let mut rules = vec![];

    for (i, link) in links.iter().enumerate() {
        let tag = format!("proxy-{}", i);
        if let Some((outbound, _)) =
            build_xray_proxy_outbound(link, &tag, false, false, physical_iface, false)
        {
            let port = start_port.saturating_add(i as u16);
            let in_tag = format!("in-{}", i);
            inbounds.push(json!({
                "tag": in_tag,
                "listen": "127.0.0.1",
                "port": port,
                "protocol": "http",
                "settings": { "allowTransparent": false }
            }));
            outbounds.push(outbound);
            rules.push(json!({
                "type": "field",
                "inboundTag": [in_tag],
                "outboundTag": tag
            }));
        }
    }

    let mut dns_servers = vec![local_dns.clone()];
    if local_dns != "8.8.8.8" {
        dns_servers.push("8.8.8.8".to_string());
    }

    json!({
        "log": { "loglevel": "none" },
        "dns": { "servers": dns_servers, "queryStrategy": "UseIPv4" },
        "inbounds": inbounds,
        "outbounds": outbounds,
        "routing": { "domainStrategy": "AsIs", "rules": rules }
    })
}

pub fn generate_xray_config(
    link: &str,
    port: u16,
    settings: Option<&Settings>,
    tun_mode: bool,
) -> Option<(Value, String)> {
    let allow_insecure_all = settings.map(|s| s.allow_insecure_tls).unwrap_or(false);
    let net_info = get_physical_network_info();
    let physical_iface = net_info.as_ref().map(|n| n.interface_alias.as_str());
    let (mut proxy_outbound, proxy_ip) = build_xray_proxy_outbound(
        link,
        "proxy",
        true,
        tun_mode,
        physical_iface,
        allow_insecure_all,
    )?;

    let direct_outbound = if let Some(iface) = physical_iface {
        json!({
            "protocol": "freedom",
            "tag": "direct",
            "streamSettings": { "sockopt": { "interface": iface } }
        })
    } else {
        json!({"protocol": "freedom", "tag": "direct"})
    };

    let mut rules: Vec<Value> = Vec::new();
    let is_proxy_only_sys = !tun_mode && settings.map(|s| s.proxy_only_mode).unwrap_or(false);

    // Real Xray TLS fragment: a dedicated `fragment` freedom outbound handles physical
    // dialing, and `proxy` dials through it via `sockopt.dialerProxy = "fragment"`.
    // Build `outbounds` AFTER mutating `proxy_outbound` so `dialerProxy` is not lost.
    let mut fragment_outbound_to_add: Option<Value> = None;
    let tls_fragment = settings.map(|s| s.tls_fragment).unwrap_or(false);
    if tls_fragment {
        let sec = proxy_outbound["streamSettings"]["security"]
            .as_str()
            .unwrap_or("none")
            .to_string();
        if sec == "tls" || sec == "reality" {
            let (length, interval) = fragment_params(settings);
            let mut frag_sockopt = json!({ "tcpNoDelay": true });
            if let Some(iface) = physical_iface {
                if !iface.is_empty() {
                    frag_sockopt["interface"] = json!(iface);
                }
            }
            fragment_outbound_to_add = Some(json!({
                "tag": "fragment",
                "protocol": "freedom",
                "settings": {
                    "fragment": {
                        "packets": "tlshello",
                        "length": length,
                        "interval": interval
                    }
                },
                "streamSettings": { "sockopt": frag_sockopt }
            }));
            if proxy_outbound["streamSettings"]["sockopt"].is_null() {
                proxy_outbound["streamSettings"]["sockopt"] = json!({});
            }
            proxy_outbound["streamSettings"]["sockopt"]["dialerProxy"] = json!("fragment");
        }
    }

    let mut outbounds = vec![
        proxy_outbound.clone(),
        direct_outbound,
        json!({"protocol": "blackhole", "tag": "block"}),
    ];
    if let Some(frag) = fragment_outbound_to_add {
        outbounds.insert(1, frag);
    }
    if is_proxy_only_sys {
        // Xray's default outbound (first in list) must be `direct` in proxy-only mode.
        let pos_proxy = outbounds.iter().position(|o| o["tag"] == "proxy");
        let pos_direct = outbounds.iter().position(|o| o["tag"] == "direct");
        if let (Some(pp), Some(pd)) = (pos_proxy, pos_direct) {
            outbounds.swap(pp, pd);
        }
        rules.push(json!({
            "type": "field",
            "domain": [
                "domain:ip-api.com", "domain:ipwho.is", "domain:freeipapi.com",
                "domain:myip.com", "domain:ipify.org", "domain:cp.cloudflare.com"
            ],
            "outboundTag": "proxy"
        }));
        rules.push(json!({
            "type": "field",
            "ip": ["1.1.1.1/32", "1.0.0.1/32"],
            "outboundTag": "proxy"
        }));
    }

    if let Some(s) = settings {
        rules.extend(build_xray_routing_rules(s));
    }

    let local_dns = sanitize_local_dns(settings.map(|s| s.local_dns.as_str()).unwrap_or("local"));
    let remote_dns = settings
        .map(|s| super::network::sanitize_remote_dns(&s.remote_dns))
        .unwrap_or_else(|| "https://8.8.8.8/dns-query".to_string());
    let dns_servers = json!([remote_dns, local_dns, "8.8.8.8"]);

    let socks_port = port.saturating_add(1);
    let inbounds = if settings.is_some() {
        // Session mode: Xray always exposes SOCKS5 on port+1 only. In System Proxy mode our Rust
        // mixed relay (HTTP CONNECT + SOCKS5 + traffic counter) listens on `port` and forwards here;
        // in TUN mode the sing-box sidecar forwards TUN flows to `port+1` and `port` stays free for
        // an instant, leak-free System Proxy fallback.
        vec![json!({
            "tag": "socks-in",
            "listen": "127.0.0.1",
            "port": socks_port,
            "protocol": "socks",
            "settings": { "udp": true, "auth": "noauth" },
            "sniffing": { "enabled": true, "destOverride": ["http", "tls"] }
        })]
    } else {
        vec![
            json!({
                "tag": "http-in",
                "listen": "127.0.0.1",
                "port": port,
                "protocol": "http",
                "settings": { "allowTransparent": false },
                "sniffing": { "enabled": true, "destOverride": ["http", "tls"] }
            }),
            json!({
                "tag": "socks-in",
                "listen": "127.0.0.1",
                "port": socks_port,
                "protocol": "socks",
                "settings": { "udp": true, "auth": "noauth" },
                "sniffing": { "enabled": true, "destOverride": ["http", "tls"] }
            }),
        ]
    };

    let cfg = json!({
        "__core__": "xray",
        "log": { "loglevel": "warning" },
        "dns": {
            "servers": dns_servers,
            "queryStrategy": if settings.map(|s| s.ipv6_mode.as_str()) == Some("tunnel") { "UseIP" } else { "UseIPv4" }
        },
        "inbounds": inbounds,
        "outbounds": outbounds,
        "routing": {
            "domainStrategy": "AsIs",
            "rules": rules
        }
    });

    Some((cfg, proxy_ip))
}
