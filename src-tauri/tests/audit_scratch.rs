//! Integration test suite migrated from `src/core/audit_scratch.rs`.
//! Runs against the library crate (`vxray_rust`) and validates config generator invariants
//! plus real sing-box / Xray binary validation (on Windows CI / dev machines).

use serde_json::{json, Value};
use std::collections::HashSet;
use std::path::PathBuf;
use std::process::Command;

use vxray_rust::core::config::*;
use vxray_rust::core::settings::{RoutingRule, Settings};

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| PathBuf::from(".."))
}

fn bin_dir() -> PathBuf {
    repo_root().join("bin")
}

fn find_core_bin(name: &str) -> Option<PathBuf> {
    let p = bin_dir().join(name);
    if p.exists() {
        p.canonicalize().ok().or(Some(p))
    } else {
        None
    }
}

fn tags_in(arr: &[Value]) -> HashSet<String> {
    arr.iter()
        .filter_map(|o| o.get("tag").and_then(|t| t.as_str()).map(|s| s.to_string()))
        .collect()
}

fn as_str_list(v: &Value) -> Vec<String> {
    match v {
        Value::String(s) => vec![s.clone()],
        Value::Array(a) => a
            .iter()
            .filter_map(|x| x.as_str().map(String::from))
            .collect(),
        _ => vec![],
    }
}

/// Resolves cross-references between inbounds, outbounds, endpoints, routing rules, rule-sets,
/// and DNS servers. Returns human-readable descriptions of any dangling references.
fn broken_refs(name: &str, cfg: &Value) -> Vec<String> {
    let mut out = Vec::new();
    let is_xray = cfg.get("__core__").and_then(|v| v.as_str()) == Some("xray");

    let mut outbound_tags: HashSet<String> = cfg
        .get("outbounds")
        .and_then(|o| o.as_array())
        .map(|a| tags_in(a))
        .unwrap_or_default();
    if !is_xray {
        if let Some(eps) = cfg.get("endpoints").and_then(|e| e.as_array()) {
            outbound_tags.extend(tags_in(eps));
        }
    }
    let inbound_tags: HashSet<String> = cfg
        .get("inbounds")
        .and_then(|o| o.as_array())
        .map(|a| tags_in(a))
        .unwrap_or_default();

    let (rules_key, sub_key) = if is_xray {
        ("routing", "rules")
    } else {
        ("route", "rules")
    };
    if let Some(rules) = cfg
        .get(rules_key)
        .and_then(|r| r.get(sub_key))
        .and_then(|r| r.as_array())
    {
        for (i, r) in rules.iter().enumerate() {
            let ob = if is_xray {
                r.get("outboundTag")
            } else {
                r.get("outbound")
            };
            if let Some(o) = ob.and_then(|o| o.as_str()) {
                if !outbound_tags.contains(o) {
                    out.push(format!(
                        "{name}: rule[{i}] -> outbound \"{o}\" (no such outbound)"
                    ));
                }
            }
            if !is_xray {
                if let Some(rs) = r.get("rule_set") {
                    let known_sets: HashSet<String> = cfg
                        .get("route")
                        .and_then(|r| r.get("rule_set"))
                        .and_then(|s| s.as_array())
                        .map(|a| tags_in(a))
                        .unwrap_or_default();
                    for tag in as_str_list(rs) {
                        if !known_sets.contains(&tag) {
                            out.push(format!(
                                "{name}: rule[{i}] -> rule_set \"{tag}\" (no such rule_set)"
                            ));
                        }
                    }
                }
            }
            let ib = if is_xray {
                r.get("inboundTag")
            } else {
                r.get("inbound")
            };
            for t in as_str_list(&ib.cloned().unwrap_or(Value::Null)) {
                if !inbound_tags.contains(&t) {
                    out.push(format!(
                        "{name}: rule[{i}] -> inbound \"{t}\" (no such inbound)"
                    ));
                }
            }
        }
    }

    if let Some(f) = cfg
        .get(rules_key)
        .and_then(|r| r.get("final"))
        .and_then(|f| f.as_str())
    {
        if !outbound_tags.contains(f) {
            out.push(format!(
                "{name}: {rules_key}.final -> \"{f}\" (no such outbound)"
            ));
        }
    }

    if !is_xray {
        if let Some(dns) = cfg.get("dns") {
            let server_tags: HashSet<String> = dns
                .get("servers")
                .and_then(|s| s.as_array())
                .map(|a| tags_in(a))
                .unwrap_or_default();
            if let Some(rules) = dns.get("rules").and_then(|r| r.as_array()) {
                for (i, r) in rules.iter().enumerate() {
                    if let Some(s) = r.get("server").and_then(|s| s.as_str()) {
                        if !server_tags.contains(s) {
                            out.push(format!(
                                "{name}: dns.rule[{i}] -> server \"{s}\" (no such dns server)"
                            ));
                        }
                    }
                }
            }
            if let Some(f) = dns.get("final").and_then(|f| f.as_str()) {
                if !server_tags.contains(f) {
                    out.push(format!("{name}: dns.final -> \"{f}\" (no such dns server)"));
                }
            }
        }
    }
    out
}

fn assert_modern_singbox_schema(cfg: &Value) {
    if let Some(outbounds) = cfg.get("outbounds").and_then(|o| o.as_array()) {
        for o in outbounds {
            let ty = o.get("type").and_then(|v| v.as_str()).unwrap_or("");
            assert!(
                !matches!(ty, "block" | "dns"),
                "legacy outbound type '{}' present",
                ty
            );
        }
    }
    if let Some(inbounds) = cfg.get("inbounds").and_then(|o| o.as_array()) {
        for i in inbounds {
            assert!(
                i.get("sniff").is_none(),
                "deprecated inbound sniff present: {}",
                i
            );
            assert!(
                i.get("sniff_override_destination").is_none(),
                "deprecated inbound sniff_override_destination present"
            );
        }
    }
    if let Some(rules) = cfg
        .get("route")
        .and_then(|r| r.get("rules"))
        .and_then(|r| r.as_array())
    {
        for r in rules {
            if let Some(action) = r.get("action").and_then(|a| a.as_str()) {
                assert!(
                    matches!(
                        action,
                        "sniff" | "hijack-dns" | "reject" | "route" | "route-options"
                    ),
                    "unexpected route action: {}",
                    action
                );
            }
        }
    }
}

const LINKS: &[&str] = &[
    "vless://11111111-1111-1111-1111-111111111111@cdn.example.com:443?encryption=none&security=tls&type=ws&path=%2Fws&host=cdn.example.com&sni=cdn.example.com#WS",
    "vless://11111111-1111-1111-1111-111111111111@cdn.example.com:443?encryption=none&security=reality&type=tcp&flow=xtls-rprx-vision&sni=www.microsoft.com&fp=chrome&pbk=egZynJAwPTXhxzAxwOrI8ok6mpHQUWM2HwoC_R3EuiM&sid=abcd#Reality",
    "vless://11111111-1111-1111-1111-111111111111@fastly.example.com:443?security=tls&type=xhttp&mode=auto&sni=cdn.example.com#XHTTP",
    "hysteria2://pass@hy.example.com:443?mport=443,8000-9000&obfs=salamander&obfs-password=secret#HY2",
    "tuic://11111111-1111-1111-1111-111111111111:pw@tuic.example.com:443#TUIC",
    "ss://aes-256-gcm:pass@5.6.7.8:8388#SS",
    "trojan://trojanpass@tr.example.com:443?sni=tr.example.com#TR",
    "wireguard://@1.2.3.4:51820?private_key=oK1z5v0mJ2l6b8Q7x4F9pR3tY5uI7oP9aS1dF3gH5j0%3D&public_key=xT5y7uI9oP1aS3dF5gH7jK9lZ1xC3vB5nM7qW9eR2tY%3D&address=10.0.0.2%2F32#WG",
];

#[test]
fn all_protocol_configs_have_valid_references_and_modern_schema() {
    let s = Settings::default();
    for link in LINKS {
        for tun_mode in [false, true] {
            let (cfg, _ip, is_xray) = generate_config(link, 2080, Some(&s), tun_mode)
                .unwrap_or_else(|e| panic!("generate_config failed for {}: {}", link, e));
            let refs = broken_refs(link, &cfg);
            assert!(refs.is_empty(), "broken refs for {}: {:?}", link, refs);
            if !is_xray {
                assert_modern_singbox_schema(&cfg);
                if cfg.get("endpoints").is_some() {
                    assert!(cfg
                        .get("outbounds")
                        .and_then(|o| o.as_array())
                        .map(|a| !a.iter().any(|o| o["type"] == "wireguard"))
                        .unwrap_or(false));
                }
            }
        }
    }
}

#[test]
fn secure_tls_defaults_and_cert_pin_semantics_hold() {
    // Default must verify certificates even when server link omits insecure flags.
    let plain_tls = parse_vless("vless://11111111-1111-1111-1111-111111111111@example.com:443?security=tls&type=ws&sni=example.com#A").unwrap();
    assert_eq!(plain_tls["tls"]["insecure"], json!(false));

    // Explicit opt-in on the link enables insecure.
    let opted_in = parse_vless("vless://11111111-1111-1111-1111-111111111111@example.com:443?security=tls&allowInsecure=1#B").unwrap();
    assert_eq!(opted_in["tls"]["insecure"], json!(true));

    // Certificate pin disables insecure skip (pin verification is stronger than insecure).
    let pinned = parse_vless(&format!(
        "vless://11111111-1111-1111-1111-111111111111@example.com:443?security=tls&pcs={}#P",
        "A".repeat(64)
    ))
    .unwrap();
    assert_eq!(pinned["tls"]["insecure"], json!(false));

    let s = Settings {
        allow_insecure_tls: true,
        // Reality links that do not support TLS fragment + plain non-Reality links: core_choice="xray" forces Xray.
        core_choice: "xray".to_string(),
        ..Default::default()
    };
    let link =
        "vless://11111111-1111-1111-1111-111111111111@example.com:443?security=tls&type=tcp#X";
    let xr = parse_vless(link).unwrap();
    assert_eq!(xr["tls"]["insecure"], json!(false));
    let (xr_cfg, _ip, is_xray) =
        generate_session_config(link, 2080, &s, false, 19090, "sec").unwrap();
    assert!(is_xray);
    assert_eq!(
        xr_cfg["outbounds"][0]["streamSettings"]["tlsSettings"]["allowInsecure"],
        json!(true)
    );
    let default_xray_settings = Settings {
        core_choice: "xray".to_string(),
        ..Default::default()
    };
    let (xr_default, _, _) =
        generate_config(link, 2080, Some(&default_xray_settings), false).unwrap();
    assert_eq!(
        xr_default["outbounds"][0]["streamSettings"]["tlsSettings"]["allowInsecure"],
        json!(false)
    );
}

#[test]
fn protocol_parsers_reject_missing_required_fields_and_normalize_ranges() {
    assert!(
        parse_tuic("tuic://host:443").is_none(),
        "TUIC without credentials must be rejected"
    );
    assert!(
        parse_tuic("tuic://uuid-only@host:443").is_none(),
        "TUIC without password must be rejected"
    );
    assert!(
        parse_wireguard("wireguard://host:51820").is_none(),
        "WireGuard without keys must be rejected"
    );
    assert!(
        parse_vless("vless://:443").is_none(),
        "VLESS without uuid must be rejected"
    );

    let hy2 = parse_hysteria2("hysteria2://pass@hy.example.com:443?mport=443,8000-9000&obfs=salamander&obfs-password=opass#H").unwrap();
    let ports = hy2["server_ports"].as_array().expect("server_ports array");
    assert!(
        ports
            .iter()
            .all(|p| p.as_str().map(|s| s.contains(':')).unwrap_or(false)),
        "all server_ports must be colon ranges: {:?}",
        ports
    );

    let ss2022 = parse_ss(&format!(
        "ss://{}@ss.example.com:8388#S",
        base64::Engine::encode(
            &base64::engine::general_purpose::STANDARD,
            b"2022-blake3-aes-128-gcm:k1:k2"
        )
    ))
    .unwrap();
    assert_eq!(ss2022["method"], "2022-blake3-aes-128-gcm");
    assert_eq!(ss2022["password"], "k1:k2");
}

#[test]
fn tun_and_sidecar_configs_are_complete_and_consistent() {
    let s = Settings {
        strict_route: true,
        bypass_lan: true,
        fakeip_enabled: true,
        block_quic: true,
        routing_rules: vec![RoutingRule {
            id: "p1".into(),
            pattern: "telegram.exe".into(),
            action: "proxy".into(),
            kind: "process".into(),
            enabled: true,
            port: Some("443".into()),
        }],
        ..Default::default()
    };

    let unified = generate_singbox_session(LINKS[0], 2080, &s, true, 19091, "topsecret")
        .unwrap()
        .0;
    assert_modern_singbox_schema(&unified);
    assert!(broken_refs("unified", &unified).is_empty());
    let tun_in = unified["inbounds"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["type"] == "tun")
        .expect("tun inbound");
    assert_eq!(tun_in["mtu"], json!(1500));
    assert_eq!(tun_in["stack"], json!("mixed"));
    assert_eq!(tun_in["udp_timeout"], json!("5m"));
    assert_eq!(tun_in["endpoint_independent_nat"], json!(true));
    assert_eq!(
        unified["experimental"]["clash_api"]["secret"],
        json!("topsecret")
    );
    assert!(tun_in["route_exclude_address"]
        .as_array()
        .map(|a| !a.is_empty())
        .unwrap_or(false));

    let sidecar = generate_tun_config_with_clash(
        2080,
        LINKS[0],
        Some("93.184.216.34".into()),
        true,
        true,
        "https://8.8.8.8/dns-query".into(),
        "local".into(),
        Some(&s),
        19092,
        "sidesec",
    );
    assert_modern_singbox_schema(&sidecar);
    assert!(broken_refs("sidecar", &sidecar).is_empty());
    assert_eq!(sidecar["outbounds"][0]["server_port"], json!(2081));
}

#[test]
fn generated_matrix_passes_real_core_checks_without_warnings() {
    let (sb_name, xr_name) = if cfg!(windows) {
        ("sing-box.exe", "xray.exe")
    } else {
        ("sing-box", "xray")
    };
    let Some(sb_bin) = find_core_bin(sb_name) else {
        eprintln!("{sb_name} not present in bin/; skipping real binary check");
        return;
    };
    let xr_bin = find_core_bin(xr_name);
    let bin = bin_dir();
    let tmp = std::env::temp_dir().join(format!("vxray-it-{}", std::process::id()));
    std::fs::create_dir_all(&tmp).unwrap();

    let mut checked_sb = 0;
    let mut checked_xr = 0;

    let run_sb = |name: &str, cfg: &Value| {
        let mut clean = cfg.clone();
        if let Some(o) = clean.as_object_mut() {
            o.remove("__core__");
        }
        let p = tmp.join(format!("sb_{}.json", name));
        std::fs::write(&p, serde_json::to_string_pretty(&clean).unwrap()).unwrap();
        let out = Command::new(&sb_bin)
            .current_dir(&bin)
            .args(["check", "-c", p.to_str().unwrap()])
            .output()
            .expect("spawn sing-box");
        assert!(
            out.status.success(),
            "sing-box check failed for {}: {}",
            name,
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(
            String::from_utf8_lossy(&out.stderr).trim().is_empty(),
            "sing-box check emitted warnings for {}: {}",
            name,
            String::from_utf8_lossy(&out.stderr)
        );
    };

    let run_xr = |name: &str, cfg: &Value| {
        let mut clean = cfg.clone();
        if let Some(o) = clean.as_object_mut() {
            o.remove("__core__");
        }
        let p = tmp.join(format!("xr_{}.json", name));
        std::fs::write(&p, serde_json::to_string_pretty(&clean).unwrap()).unwrap();
        let out = Command::new(xr_bin.as_ref().unwrap())
            .current_dir(&bin)
            .args(["run", "-test", "-c", p.to_str().unwrap()])
            .output()
            .expect("spawn xray");
        assert!(
            out.status.success(),
            "xray -test failed for {}: {}",
            name,
            String::from_utf8_lossy(&out.stdout)
        );
    };

    for (idx, link) in LINKS.iter().enumerate() {
        let mut s = Settings::default();
        s.routing_rules.push(RoutingRule {
            id: "k".into(),
            pattern: "youtube".into(),
            action: "proxy".into(),
            kind: "domain_keyword".into(),
            enabled: true,
            port: None,
        });
        s.routing_rules.push(RoutingRule {
            id: "pr".into(),
            pattern: "".into(),
            action: "block".into(),
            kind: "port".into(),
            enabled: true,
            port: Some("8000:8100".into()),
        });
        for tun in [false, true] {
            let (cfg, _ip, is_xray) = generate_config(link, 2080, Some(&s), tun).unwrap();
            if is_xray {
                if xr_bin.is_some() {
                    run_xr(&format!("m{}_t{}", idx, tun as u8), &cfg);
                    checked_xr += 1;
                }
                if tun {
                    let sc = generate_tun_config_with_clash(
                        2080,
                        link,
                        None,
                        true,
                        false,
                        "https://8.8.8.8/dns-query".into(),
                        "local".into(),
                        Some(&s),
                        19095,
                        "pw",
                    );
                    run_sb(&format!("sidecar_t{}", idx), &sc);
                    checked_sb += 1;
                }
            } else {
                run_sb(&format!("m{}_t{}", idx, tun as u8), &cfg);
                checked_sb += 1;
            }
        }
    }

    // Xray fragment on TLS and Reality (fragment freedom + dialerProxy + physical interface sockopt).
    if xr_bin.is_some() {
        let s = Settings {
            core_choice: "xray".to_string(),
            tls_fragment: true,
            ..Default::default()
        };
        let (xr, _, is_xr) =
            generate_session_config(LINKS[0], 2080, &s, false, 19096, "s").unwrap();
        assert!(is_xr);
        run_xr("tls_fragment", &xr);
        let (xr_r, _, is_xr2) =
            generate_session_config(LINKS[1], 2080, &s, false, 19096, "s").unwrap();
        assert!(is_xr2);
        run_xr("reality_fragment", &xr_r);
        checked_xr += 2;
    }

    let _ = std::fs::remove_dir_all(&tmp);
    println!(
        "validated {} sing-box configs and {} xray configs",
        checked_sb, checked_xr
    );
    assert!(checked_sb >= 5);
}

#[test]
fn singbox_configs_actually_start_live_without_fatal_runtime_errors() {
    let sb = match find_core_bin(if cfg!(windows) {
        "sing-box.exe"
    } else {
        "sing-box"
    }) {
        Some(p) => p,
        None => return,
    };

    // 1. Regression guard: TUN route_exclude_address must never carve out TUN DNS peer subnets
    //    (172.19.0.1/30 inside 172.16.0.0/12, or fdfe:dcba:9876::1/126 inside fc00::/7),
    //    and dns_local must never carry `"detour": "direct"` (rejected by sing-box 1.12 at Start()).
    let s_tun = Settings {
        bypass_lan: true,
        strict_route: true,
        fakeip_enabled: true,
        ..Default::default()
    };
    let tun_sc = generate_tun_config_with_clash(
        2080,
        "vless://11111111-1111-1111-1111-111111111111@1.2.3.4:443?security=tls&type=ws#Node",
        Some("1.2.3.4".into()),
        true,
        true,
        "https://8.8.8.8/dns-query".into(),
        "local".into(),
        Some(&s_tun),
        19881,
        "secret",
    );
    let excludes: Vec<&str> = tun_sc["inbounds"][0]["route_exclude_address"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|v| v.as_str())
        .collect();
    assert!(!excludes.contains(&"172.16.0.0/12"));
    assert!(!excludes.contains(&"fc00::/7"));
    assert!(excludes.contains(&"127.0.0.0/8"));
    assert!(excludes.contains(&"1.2.3.4/32"));
    for srv in tun_sc["dns"]["servers"].as_array().unwrap() {
        assert_ne!(
            srv.get("detour").and_then(|v| v.as_str()),
            Some("direct"),
            "sing-box 1.12 rejects detour: direct on dns servers at Start()"
        );
    }

    // 2. Real `sing-box run -c` startup smoke tests (catches runtime Start() errors that `check` misses).
    let tmp = std::env::temp_dir().join(format!("vxray_live_run_{}", std::process::id()));
    let _ = std::fs::create_dir_all(&tmp);

    let cases: Vec<(&str, Value)> = {
        let s_default = Settings::default();
        let (cfg_sys, _, _) = generate_session_config(
            "vless://11111111-1111-1111-1111-111111111111@1.2.3.4:443?security=tls&type=ws#Node",
            39810,
            &s_default,
            false,
            39811,
            "live-secret",
        )
        .unwrap();
        let s_domain_dns = Settings {
            remote_dns: "https://dns.google/dns-query".into(),
            ..Default::default()
        };
        let (cfg_domain, _, _) = generate_session_config(
            "vless://11111111-1111-1111-1111-111111111111@1.2.3.4:443?security=tls&type=ws#Node",
            39812,
            &s_domain_dns,
            false,
            39813,
            "live-secret-2",
        )
        .unwrap();
        let cfg_mass = generate_mass_test_config(
            vec!["vless://11111111-1111-1111-1111-111111111111@1.2.3.4:443?security=tls&type=ws#Node".into()],
            39820,
        );
        vec![
            ("sys_proxy", cfg_sys),
            ("domain_doh", cfg_domain),
            ("mass_test", cfg_mass),
        ]
    };

    for (name, cfg) in cases {
        let p = tmp.join(format!("{}.json", name));
        let err_path = tmp.join(format!("{}.err", name));
        std::fs::write(&p, serde_json::to_string_pretty(&cfg).unwrap()).unwrap();
        let err_file = std::fs::File::create(&err_path).unwrap();
        let mut cmd = Command::new(&sb);
        cmd.args(["run", "-c"])
            .arg(&p)
            .stdout(std::process::Stdio::null())
            .stderr(err_file);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000);
        }
        let mut child = cmd.spawn().expect("spawn sing-box run");
        std::thread::sleep(std::time::Duration::from_millis(1200));
        let exited = child.try_wait().expect("try_wait");
        if exited.is_none() {
            let _ = child.kill();
            let _ = child.wait();
        }
        let stderr = std::fs::read_to_string(&err_path).unwrap_or_default();
        assert!(
            exited.is_none(),
            "sing-box run exited early for {} ({:?}): {}",
            name,
            exited,
            stderr
        );
        assert!(
            !stderr.contains("FATAL"),
            "sing-box run logged FATAL for {}: {}",
            name,
            stderr
        );
    }

    let _ = std::fs::remove_dir_all(&tmp);
}
