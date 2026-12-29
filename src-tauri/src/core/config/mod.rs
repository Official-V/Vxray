pub(crate) mod geo_fallback;
pub mod network;
pub mod parser;
pub mod routing;
pub mod singbox;
pub mod tun;
pub mod xray;

// In a binary-only crate some re-exports are consumed by commands/tests added incrementally.
#[allow(unused_imports)]
mod reexports {
    pub use super::network::{
        build_dns_a_query, get_physical_gateway_for_dns, get_physical_interface_name,
        get_physical_network_info, ip_to_cidr, is_ip_address, is_ip_or_cidr, parse_dns_a_response,
        resolve_server_host_ip, resolve_server_host_ips, sanitize_local_dns, sanitize_remote_dns,
        PhysicalNetworkInfo, DEFAULT_REMOTE_DNS,
    };
    pub use super::parser::{
        apply_insecure_policy, clean_routing_pattern, clean_singbox_proxy, decode_base64_content,
        extract_host_and_port, extract_subscription_links, is_supported_proxy_link,
        link_transport_requires_xray, normalize_hy2_port_ranges, parse_hysteria2, parse_link,
        parse_ss, parse_trojan, parse_tuic, parse_vless, parse_vmess, parse_wireguard, uri_host,
        xray_config_to_link,
    };
    pub use super::routing::{
        build_singbox_routing_rules, build_singbox_rule_sets, build_xray_routing_rules,
        has_rule_set, process_rule_conflict, resolve_rule_set_path, user_rule_sets_dir,
    };
    pub use super::singbox::{
        build_dns_server_entry, build_singbox_dns, generate_mass_test_config,
        generate_mass_test_config_with_core, generate_singbox_session, generate_single_test_config,
        generate_single_test_config_with_core, wireguard_endpoint_from_proxy,
    };
    pub use super::tun::{
        build_tun_inbound, core_process_names, generate_tun_config, generate_tun_config_with_clash,
        tun_adapter_ready, tun_mtu, tun_stack,
    };
    pub use super::xray::{
        generate_mass_xray_test_config, generate_xray_config, link_supported_by_xray,
    };
}
#[allow(unused_imports)]
pub use reexports::*;

use crate::core::settings::Settings;
use serde_json::{json, Value};

/// Generates the main core config for `link`.
/// Returns `(config_json, resolved_server_ip, is_xray)`.
/// - Sing-box TUN mode returns a **unified single-process** config (tun-in + mixed-in + clash_api).
/// - Xray TUN mode returns the Xray config (`__core__: "xray"`); callers pair it with
///   `generate_tun_config_with_clash` for the sing-box TUN sidecar.
pub fn generate_config(
    link: &str,
    port: u16,
    settings: Option<&Settings>,
    tun_mode: bool,
) -> Result<(Value, Option<String>, bool), String> {
    let default_settings;
    let s = match settings {
        Some(s) => s,
        None => {
            default_settings = Settings::default();
            &default_settings
        }
    };
    let secret = crate::core::random_hex_secret();
    generate_session_config(link, port, s, tun_mode, s.clash_api_port, &secret)
}

/// Generates the session's main core config with the exact runtime `local_port`,
/// `clash_port`, and per-session `clash_secret` chosen by the connection manager.
/// Returns `(config_json, resolved_server_ip, is_xray)`.
pub fn generate_session_config(
    link: &str,
    port: u16,
    s: &Settings,
    tun_mode: bool,
    clash_port: u16,
    secret: &str,
) -> Result<(Value, Option<String>, bool), String> {
    let parsed = parse_link(link).ok_or_else(|| "Invalid or unsupported proxy link".to_string())?;

    let mut use_xray = link_transport_requires_xray(&parsed);
    if !use_xray && link_supported_by_xray(&parsed) {
        if s.core_choice == "xray" {
            use_xray = true;
        }
        // Sing-box native TLS fragment doesn't support Reality; Xray's fragment freedom
        // outbound does, so auto-route Reality + tls_fragment to Xray.
        let is_reality = parsed
            .get("tls")
            .and_then(|t| t.get("reality"))
            .and_then(|r| r.get("enabled"))
            .and_then(|b| b.as_bool())
            .unwrap_or(false);
        if s.tls_fragment && is_reality {
            use_xray = true;
        }
    }

    if use_xray && link_supported_by_xray(&parsed) {
        if let Some((mut cfg, ip)) = generate_xray_config(link, port, Some(s), tun_mode) {
            cfg["__core__"] = json!("xray");
            return Ok((cfg, Some(ip), true));
        }
    }

    let (cfg, ip) = generate_singbox_session(link, port, s, tun_mode, clash_port, secret)?;
    Ok((cfg, ip, false))
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::engine::general_purpose;
    use base64::Engine;
    use std::process::Command;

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
        assert!(
            from_json[0].starts_with("vless://22222222-2222-2222-2222-222222222222@9.9.9.9:443?")
        );
        assert!(from_json[0].ends_with("#MyXray"));
    }

    #[test]
    fn sanitize_remote_dns_is_not_inverted() {
        assert_eq!(sanitize_remote_dns(""), DEFAULT_REMOTE_DNS);
        assert_eq!(sanitize_remote_dns("local"), DEFAULT_REMOTE_DNS);
        assert_eq!(sanitize_remote_dns("8.8.8.8"), "https://8.8.8.8/dns-query");
        assert_eq!(
            sanitize_remote_dns("2001:4860:4860::8888"),
            "https://[2001:4860:4860::8888]/dns-query"
        );
        assert_eq!(
            sanitize_remote_dns("https://1.1.1.1/dns-query"),
            "https://1.1.1.1/dns-query"
        );
        assert_eq!(sanitize_remote_dns("tls://dns.google"), "tls://dns.google");
        assert_eq!(sanitize_remote_dns("garbage-not-dns"), DEFAULT_REMOTE_DNS);
    }

    #[test]
    fn tun_config_uses_modern_schema_and_safe_mtu() {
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
        assert_eq!(rules[0]["action"], "sniff");
        assert_eq!(rules[1]["outbound"], "direct");
        assert!(rules[1]["process_name"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "xray.exe"));
        assert!(rules[1]["process_name"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "xray"));
        assert_eq!(rules[2]["protocol"], "dns");
        assert_eq!(rules[2]["action"], "hijack-dns");
        assert_eq!(cfg["inbounds"][0]["mtu"], 1500);
        assert_eq!(cfg["inbounds"][0]["stack"], "mixed");
        assert_eq!(cfg["inbounds"][0]["endpoint_independent_nat"], true);
        assert!(cfg["inbounds"][0]["address"]
            .as_array()
            .unwrap()
            .contains(&json!("fdfe:dcba:9876::1/126")));
        assert!(rules
            .iter()
            .any(|r| r["ip_version"] == 6 && r["action"] == "reject"));
        assert!(cfg["outbounds"]
            .as_array()
            .unwrap()
            .iter()
            .all(|o| o["type"] != "block" && o["type"] != "dns"));
    }

    #[test]
    fn parse_dns_a_response_handles_compression_pointer() {
        let query = build_dns_a_query("example.com", 0x1234).unwrap();
        let mut resp = query.clone();
        resp[2] = 0x81;
        resp[3] = 0x80;
        resp[7] = 0x01;
        resp.extend_from_slice(&[
            0xC0, 0x0C, 0x00, 0x01, 0x00, 0x01, 0x00, 0x00, 0x00, 0x3C, 0x00, 0x04, 93, 184, 216,
            34,
        ]);
        assert_eq!(
            parse_dns_a_response(&resp, 0x1234),
            Some("93.184.216.34".to_string())
        );
    }

    #[test]
    fn tls_is_secure_by_default_unless_explicitly_opted_in() {
        let plain_link =
            "vless://2c969d9b-0085-492d-af63-ba6e2b500c44@example.com:443?security=tls&type=tcp#A";
        let sb = clean_singbox_proxy(parse_link(plain_link).unwrap());
        assert_eq!(sb["tls"]["insecure"], false);
        let (xr, _) = generate_xray_config(plain_link, 31000, None, false).unwrap();
        assert_eq!(
            xr["outbounds"][0]["streamSettings"]["tlsSettings"]["allowInsecure"],
            false
        );

        let insecure_link = "vless://2c969d9b-0085-492d-af63-ba6e2b500c44@example.com:443?security=tls&type=tcp&allowInsecure=1#B";
        let sb2 = clean_singbox_proxy(parse_link(insecure_link).unwrap());
        assert_eq!(sb2["tls"]["insecure"], true);
        let (xr2, _) = generate_xray_config(insecure_link, 31000, None, false).unwrap();
        assert_eq!(
            xr2["outbounds"][0]["streamSettings"]["tlsSettings"]["allowInsecure"],
            true
        );

        // Global opt-in setting forces insecure, off by default.
        let mut s = Settings::default();
        assert!(!s.allow_insecure_tls);
        s.allow_insecure_tls = true;
        let (cfg, _, _) = generate_config(plain_link, 21080, Some(&s), false).unwrap();
        assert_eq!(cfg["outbounds"][0]["tls"]["insecure"], true);
    }

    #[test]
    fn parser_phase4_protocols_cover_edge_cases() {
        // IPv6 literal in VLESS
        let v6 = parse_vless("vless://11111111-1111-1111-1111-111111111111@[2001:db8::1]:8443?security=tls&type=ws#V6").unwrap();
        assert_eq!(v6["server"], "2001:db8::1");
        assert_eq!(v6["server_port"], 8443);

        // Hysteria2 percent-decoded password, obfs, mport, insecure default
        let hy2 = parse_hysteria2("hysteria2://p%40ss%3Aword@hy.example.com:443?obfs=salamander&obfs-password=op%2Bpass&mport=443,8000-8100&upmbps=50&downmbps=200&sni=cdn.example.com&insecure=1#HY2").unwrap();
        assert_eq!(hy2["password"], "p@ss:word");
        assert_eq!(hy2["obfs"]["type"], "salamander");
        assert_eq!(hy2["obfs"]["password"], "op+pass");
        assert_eq!(hy2["server_ports"], json!(["443:443", "8000:8100"]));
        assert_eq!(hy2["up_mbps"], 50);
        assert_eq!(hy2["down_mbps"], 200);
        assert_eq!(hy2["tls"]["insecure"], true);
        let hy2_secure = parse_hysteria2("hysteria2://pw@hy.example.com:443").unwrap();
        assert_eq!(hy2_secure["tls"]["insecure"], false);

        // TUIC percent-decoded uuid/password, congestion default bbr
        let tuic = parse_tuic("tuic://u%40id:p%23ss@tu.example.com:8443?congestion_control=cubic&udp_relay_mode=quic&zero_rtt_handshake=1&disable_sni=1&alpn=h3,h2&sni=tu.example.com#TUIC").unwrap();
        assert_eq!(tuic["uuid"], "u@id");
        assert_eq!(tuic["password"], "p#ss");
        assert_eq!(tuic["congestion_control"], "cubic");
        assert_eq!(tuic["udp_relay_mode"], "quic");
        assert_eq!(tuic["zero_rtt_handshake"], true);
        assert_eq!(tuic["tls"]["disable_sni"], true);
        assert_eq!(tuic["tls"]["alpn"], json!(["h3", "h2"]));
        let tuic_def =
            parse_tuic("tuic://11111111-1111-1111-1111-111111111111:pw@tu.example.com:443")
                .unwrap();
        assert_eq!(tuic_def["congestion_control"], "bbr");
        assert_eq!(tuic_def["tls"]["insecure"], false);

        // VMess scy, fp, alpn
        let vmess_obj = json!({
            "v": "2", "add": "[::1]", "port": 443, "id": "11111111-1111-1111-1111-111111111111",
            "aid": "0", "scy": "aes-128-gcm", "net": "ws", "tls": "tls", "fp": "firefox", "alpn": "http/1.1,h2"
        });
        // Note: IPv6 in VMess add should not retain brackets in server field
        let vmess_obj = {
            let mut m = vmess_obj.clone();
            m["add"] = json!("::1");
            m
        };
        let link = format!(
            "vmess://{}",
            general_purpose::STANDARD.encode(vmess_obj.to_string())
        );
        let vmess = parse_vmess(&link).unwrap();
        assert_eq!(vmess["server"], "::1");
        assert_eq!(vmess["security"], "aes-128-gcm");
        assert_eq!(vmess["tls"]["insecure"], false);
        assert_eq!(vmess["tls"]["utls"]["fingerprint"], "firefox");
        assert_eq!(vmess["tls"]["alpn"], json!(["http/1.1", "h2"]));

        // SS SIP003 plugin + plugin_opts + IPv6 literal
        let ss = parse_ss("ss://aes-256-gcm:sec%3Aret@[2001:db8::2]:8388?plugin=v2ray-plugin&plugin_opts=mode%3Dwebsocket%3Btls&uot=1#SS").unwrap();
        assert_eq!(ss["server"], "2001:db8::2");
        assert_eq!(ss["password"], "sec:ret");
        assert_eq!(ss["plugin"], "v2ray-plugin");
        assert_eq!(ss["plugin_opts"], "mode=websocket;tls");
        assert_eq!(ss["udp_over_tcp"]["enabled"], true);

        // Missing required fields rejected cleanly
        assert!(parse_vless("vless://:443").is_none());
        assert!(parse_tuic("tuic://host:443").is_none());
        assert!(parse_wireguard("wireguard://host:51820").is_none());

        // WireGuard link -> modern endpoint
        let wg = parse_wireguard("wireguard://a%2Bkey@wg.example.com:51820?private_key=priv%2Bkey&public_key=pubkey&preshared_key=psk&address=10.0.0.5/32,fd00::2/128&reserved=1,2,3&mtu=1420").unwrap();
        assert_eq!(wg["private_key"], "priv+key");
        assert_eq!(wg["local_address"], json!(["10.0.0.5/32", "fd00::2/128"]));
        assert_eq!(wg["reserved"], json!([1, 2, 3]));
        let ep = wireguard_endpoint_from_proxy(&wg);
        assert_eq!(ep["type"], "wireguard");
        assert_eq!(ep["address"], json!(["10.0.0.5/32", "fd00::2/128"]));
        assert_eq!(ep["peers"][0]["public_key"], "pubkey");
    }

    #[test]
    fn pre_release_parser_and_xray_fixes_hold() {
        let ws_link = "vless://2c969d9b-0085-492d-af63-ba6e2b500c44@LAF.aroonsid.ir:443?encryption=none&security=tls&type=ws&headerType=none&path=%3Fed%3D2048&host=mindilie.mastermarly.ir&sni=mindilie.mastermarly.ir&fp=chrome&alpn=h2#NL";
        let parsed_ws = parse_link(ws_link).unwrap();
        assert!(!link_transport_requires_xray(&parsed_ws));
        let sb_ws = clean_singbox_proxy(parsed_ws);
        assert_eq!(sb_ws["tls"]["insecure"], false);
        assert_eq!(sb_ws["tls"]["alpn"], json!(["http/1.1"]));
        assert_eq!(sb_ws["transport"]["path"], "/");
        assert_eq!(sb_ws["transport"]["max_early_data"], 2048);
        assert_eq!(
            sb_ws["transport"]["early_data_header_name"],
            "Sec-WebSocket-Protocol"
        );

        let xhttp_link = "vless://2c969d9b-0085-492d-af63-ba6e2b500c44@NVM.kakeroo.ir:443?encryption=none&security=tls&type=xhttp&headerType=none&host=qixqoren.global.ssl.fastly.net&mode=auto&sni=office.net&fp=chrome&pcs=CD6E838B9BFE31CAB8B3D5C858B0D6223FE84ECE236C1FDB281BE93C302E1E6E&pinSHA256=CD6E838B9BFE31CAB8B3D5C858B0D6223FE84ECE236C1FDB281BE93C302E1E6E&alpn=h2#Haarlem";
        let parsed_xh = parse_link(xhttp_link).unwrap();
        assert!(link_transport_requires_xray(&parsed_xh));
        let (xray_cfg, _) = generate_xray_config(xhttp_link, 31000, None, false).unwrap();
        assert_eq!(
            xray_cfg["outbounds"][0]["streamSettings"]["tlsSettings"]["pinnedPeerCertSha256"],
            "CD6E838B9BFE31CAB8B3D5C858B0D6223FE84ECE236C1FDB281BE93C302E1E6E"
        );
        assert_eq!(
            xray_cfg["outbounds"][0]["streamSettings"]["tlsSettings"]["allowInsecure"],
            false
        );
        let cleaned_xh = clean_singbox_proxy(parsed_xh);
        assert!(cleaned_xh["tls"].get("pinned_cert_sha256").is_none());

        let vmess_payload = json!({"v":"2","ps":"EmptyFields","add":"cdn.example.com","port":"443","id":"11111111-1111-1111-1111-111111111111","aid":0,"net":"ws","host":"","path":"/ws","tls":"tls","sni":""});
        let vmess_link = format!(
            "vmess://{}",
            general_purpose::STANDARD.encode(vmess_payload.to_string().as_bytes())
        );
        let parsed_vmess = parse_link(&vmess_link).unwrap();
        assert_eq!(parsed_vmess["tls"]["server_name"], "cdn.example.com");
        assert_eq!(
            parsed_vmess["transport"]["headers"]["Host"],
            "cdn.example.com"
        );

        let ss2022_auth = general_purpose::STANDARD.encode(b"2022-blake3-aes-128-gcm:keyA:keyB");
        let ss2022_link = format!("ss://{}@ss.example.com:8388#SS2022", ss2022_auth);
        let parsed_ss2022 = parse_link(&ss2022_link).unwrap();
        assert_eq!(parsed_ss2022["method"], "2022-blake3-aes-128-gcm");
        assert_eq!(parsed_ss2022["password"], "keyA:keyB");

        let reality_link = "vless://e0de3e8d-2739-45dc-b724-662035796f23@LAST.kimjo.ir:45179?encryption=mlkem768x25519plus.native.0rtt.mQv1XlozzcwLsVa5Y_cgPD2M-U0CgRI550C_ehZkXjw&security=reality&type=tcp&headerType=none&flow=xtls-rprx-vision&sni=www.hetzner.com&fp=chrome&pbk=egZynJAwPTXhxzAxwOrI8ok6mpHQUWM2HwoC_R3EuiM&sid=e3a14fe4867b06e5&spx=%2F#RO";
        let xr_mass = generate_mass_xray_test_config(
            vec![xhttp_link.to_string(), reality_link.to_string()],
            26000,
        );
        assert_eq!(xr_mass["dns"]["queryStrategy"], "UseIPv4");
        assert_eq!(xr_mass["inbounds"].as_array().unwrap().len(), 2);

        let s = Settings {
            tls_fragment: true,
            ..Default::default()
        };
        // XHTTP forces Xray; fragment should also work on TCP/Reality
        let (xr_frag, _, is_xr) = generate_config(reality_link, 2080, Some(&s), false).unwrap();
        assert!(is_xr);
        assert_eq!(
            xr_frag["outbounds"][0]["streamSettings"]["sockopt"]["dialerProxy"],
            "fragment"
        );
        let frag = xr_frag["outbounds"]
            .as_array()
            .unwrap()
            .iter()
            .find(|o| o["tag"] == "fragment")
            .unwrap();
        assert_eq!(frag["settings"]["fragment"]["packets"], "tlshello");
    }

    fn find_bin(exe: &str) -> Option<std::path::PathBuf> {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("bin");
        let p = root.join(exe);
        if p.exists() {
            p.canonicalize().ok().or(Some(p))
        } else {
            None
        }
    }

    #[test]
    fn generated_configs_pass_real_singbox_and_xray_validators() {
        let (sb_name, xr_name) = if cfg!(windows) {
            ("sing-box.exe", "xray.exe")
        } else {
            ("sing-box", "xray")
        };
        let Some(sb_bin) = find_bin(sb_name) else {
            eprintln!("{sb_name} not bundled; skipping");
            return;
        };
        let Some(xr_bin) = find_bin(xr_name) else {
            eprintln!("{xr_name} not bundled; skipping");
            return;
        };
        let bin_dir = sb_bin.parent().unwrap().to_path_buf();
        let tmp = std::env::temp_dir().join(format!("vxray-validate-{}", std::process::id()));
        std::fs::create_dir_all(&tmp).unwrap();

        let vless_ws = "vless://2c969d9b-0085-492d-af63-ba6e2b500c44@example.com:443?encryption=none&security=tls&type=ws&path=%2Fws&host=cdn.example.com&sni=cdn.example.com#WS";
        let hy2 = "hysteria2://pass@hy.example.com:443?mport=443,8000-9000&obfs=salamander&obfs-password=abc#HY2";
        let tuic = "tuic://11111111-1111-1111-1111-111111111111:pw@tu.example.com:443#TUIC";
        let ss = "ss://aes-256-gcm:pass@5.6.7.8:8388#SS";
        let wg = "wireguard://@1.2.3.4:51820?private_key=oK1z5v0mJ2l6b8Q7x4F9pR3tY5uI7oP9aS1dF3gH5j0%3D&public_key=xT5y7uI9oP1aS3dF5gH7jK9lZ1xC3vB5nM7qW9eR2tY%3D&address=10.0.0.2/32#WG";
        let reality = "vless://e0de3e8d-2739-45dc-b724-662035796f23@example.com:443?encryption=none&security=reality&type=tcp&flow=xtls-rprx-vision&sni=www.microsoft.com&fp=chrome&pbk=egZynJAwPTXhxzAxwOrI8ok6mpHQUWM2HwoC_R3EuiM&sid=e3a14fe4#R";

        let settings = Settings {
            tls_fragment: true,
            fakeip_enabled: true,
            block_quic: true,
            strict_route: true,
            routing_rules: vec![crate::core::settings::RoutingRule {
                id: "p".into(),
                pattern: "telegram.exe".into(),
                action: "proxy".into(),
                kind: "process".into(),
                enabled: true,
                port: None,
            }],
            ..Default::default()
        };

        // 1. Unified Sing-box TUN config (tun + mixed + clash_api)
        let mut sb_tun =
            generate_singbox_session(vless_ws, 2080, &settings, true, 19091, "secret123")
                .unwrap()
                .0;
        sb_tun.as_object_mut().unwrap().remove("__core__");
        let sb_path = tmp.join("sb_unified_tun.json");
        std::fs::write(&sb_path, sb_tun.to_string()).unwrap();
        let out = Command::new(&sb_bin)
            .current_dir(&bin_dir)
            .args(["check", "-c", sb_path.to_str().unwrap()])
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "sing-box unified TUN failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );

        // 2. Sing-box non-TUN variants: hysteria2, tuic, ss, wireguard
        for link in [vless_ws, hy2, tuic, ss, wg] {
            let cfg = generate_singbox_session(link, 2080, &settings, false, 19092, "secret123")
                .unwrap()
                .0;
            let p = tmp.join("sb_case.json");
            std::fs::write(&p, cfg.to_string()).unwrap();
            let out = Command::new(&sb_bin)
                .current_dir(&bin_dir)
                .args(["check", "-c", p.to_str().unwrap()])
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "sing-box failed for {}: {}",
                link,
                String::from_utf8_lossy(&out.stderr)
            );
        }

        // 3. Mass sing-box test config
        let mass = generate_mass_test_config(
            vec![vless_ws.to_string(), hy2.to_string(), ss.to_string()],
            25000,
        );
        let p = tmp.join("sb_mass.json");
        std::fs::write(&p, mass.to_string()).unwrap();
        let out = Command::new(&sb_bin)
            .current_dir(&bin_dir)
            .args(["check", "-c", p.to_str().unwrap()])
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "sing-box mass failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );

        // 4. TUN sidecar config (Xray + TUN)
        let sidecar = generate_tun_config_with_clash(
            2080,
            vless_ws,
            Some("1.2.3.4".into()),
            true,
            true,
            "https://8.8.8.8/dns-query".into(),
            "local".into(),
            Some(&settings),
            19093,
            "sec456",
        );
        let p = tmp.join("sb_sidecar.json");
        std::fs::write(&p, sidecar.to_string()).unwrap();
        let out = Command::new(&sb_bin)
            .current_dir(&bin_dir)
            .args(["check", "-c", p.to_str().unwrap()])
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "sing-box sidecar failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );

        // 5. Xray configs (Reality + fragment, XHTTP + fragment, plain TLS + fragment, bypass Iran geo codes)
        for link in [reality, vless_ws] {
            let (mut xr_cfg, _) = generate_xray_config(link, 2080, Some(&settings), false).unwrap();
            xr_cfg.as_object_mut().unwrap().remove("__core__");
            let p = tmp.join("xr_case.json");
            std::fs::write(&p, xr_cfg.to_string()).unwrap();
            let out = Command::new(&xr_bin)
                .current_dir(&bin_dir)
                .args(["run", "-test", "-c", p.to_str().unwrap()])
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "xray failed for {}: {}",
                link,
                String::from_utf8_lossy(&out.stdout)
            );
        }

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn mlkem_xhttp_vless_session_routes_to_xray_with_socks_on_port_plus_one() {
        let link = "vless://11111111-1111-1111-1111-111111111111@45.134.38.168:8443?type=xhttp&security=reality&encryption=mlkem768x25519plus.native.0rtt.test&pbk=abc123&sid=01&sni=www.cloudflare.com#MLKEM";
        let s = Settings::default();
        for tun_mode in [false, true] {
            let (cfg, ip, is_xray) =
                generate_session_config(link, 24100, &s, tun_mode, 19091, "sec-test").unwrap();
            assert!(is_xray, "ML-KEM XHTTP must use Xray core");
            assert_eq!(cfg["__core__"], json!("xray"));
            assert_eq!(ip.as_deref(), Some("45.134.38.168"));
            let inbounds = cfg["inbounds"].as_array().unwrap();
            assert_eq!(inbounds.len(), 1);
            assert_eq!(inbounds[0]["protocol"], "socks");
            assert_eq!(inbounds[0]["port"], 24101);
            assert_eq!(
                cfg["outbounds"][0]["settings"]["vnext"][0]["users"][0]["encryption"],
                json!("mlkem768x25519plus.native.0rtt.test")
            );
            if !tun_mode {
                assert!(cfg["outbounds"][0]["streamSettings"]["sockopt"]["interface"].is_null());
            }
        }
    }

    #[test]
    fn unified_singbox_session_adds_tun_only_in_tun_mode() {
        let link =
            "vless://11111111-1111-1111-1111-111111111111@1.2.3.4:443?security=tls&type=tcp#Plain";
        let s = Settings {
            core_choice: "sing-box".to_string(),
            ..Default::default()
        };
        let (plain_cfg, _, is_xray) =
            generate_session_config(link, 24200, &s, false, 19092, "sec-test").unwrap();
        assert!(!is_xray);
        let tags: Vec<&str> = plain_cfg["inbounds"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|i| i["tag"].as_str())
            .collect();
        assert!(tags.contains(&"mixed-in"));
        assert!(!tags.contains(&"tun-in"));

        let (tun_cfg, _, is_xray) =
            generate_session_config(link, 24200, &s, true, 19092, "sec-test").unwrap();
        assert!(!is_xray);
        let tags: Vec<&str> = tun_cfg["inbounds"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|i| i["tag"].as_str())
            .collect();
        assert!(tags.contains(&"mixed-in"));
        assert!(tags.contains(&"tun-in"));
    }
}
