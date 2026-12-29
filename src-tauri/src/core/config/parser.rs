use base64::{engine::general_purpose, Engine as _};
use serde_json::{json, Value};
use std::collections::HashMap;
use url::Url;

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
        3 => padded.push('='),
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
    if let Ok(decoded) = general_purpose::URL_SAFE_NO_PAD.decode(cleaned.trim_end_matches('=')) {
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
        || lower.starts_with("wireguard://")
}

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

    let decoded = decode_base64_content(trimmed);
    if !decoded.is_empty() {
        let from_decoded = links_from_text(&decoded);
        if !from_decoded.is_empty() {
            return from_decoded;
        }
    }
    links_from_text(trimmed)
}

fn parse_query(url: &Url) -> HashMap<String, String> {
    url.query_pairs().into_owned().collect()
}

fn clean_host(raw: &str) -> String {
    raw.trim_matches(['[', ']']).to_string()
}

/// Formats a host for embedding inside a URI authority (brackets around IPv6 literals).
pub fn uri_host(host: &str) -> String {
    let h = clean_host(host);
    if h.parse::<std::net::Ipv6Addr>().is_ok() {
        format!("[{}]", h)
    } else {
        h
    }
}

fn param_bool(params: &HashMap<String, String>, keys: &[&str]) -> Option<bool> {
    for k in keys {
        if let Some(v) = params.get(*k) {
            let t = v.trim().to_ascii_lowercase();
            return Some(matches!(t.as_str(), "1" | "true" | "yes" | "on"));
        }
    }
    None
}

/// Default to verifying certificates (`insecure: false`) unless the link explicitly opts in
/// via allowInsecure=1 / insecure=1 (or pins a certificate, which forces secure verification).
fn link_insecure(params: &HashMap<String, String>, pin_present: bool) -> bool {
    if pin_present {
        return false;
    }
    param_bool(params, &["allowInsecure", "insecure", "allow_insecure"]).unwrap_or(false)
}

fn parse_alpn(params: &HashMap<String, String>) -> Option<Vec<String>> {
    let raw = params.get("alpn")?;
    let list: Vec<String> = raw
        .split(',')
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    if list.is_empty() {
        None
    } else {
        Some(list)
    }
}

fn default_transport_alpn(transport: &str) -> Option<Value> {
    match transport {
        "ws" => Some(json!(["http/1.1"])),
        "grpc" | "httpupgrade" | "xhttp" | "splithttp" | "h2" | "http" => Some(json!(["h2"])),
        _ => None,
    }
}

pub fn parse_vless(link: &str) -> Option<Value> {
    let url = Url::parse(link).ok()?;
    let uuid = percent_encoding::percent_decode_str(url.username())
        .decode_utf8_lossy()
        .to_string();
    let host = clean_host(url.host_str()?);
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
    if let Some(flow) = params.get("flow") {
        if !flow.is_empty() && (transport == "tcp" || transport == "raw" || transport.is_empty()) {
            out["flow"] = json!(flow);
        }
    }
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
        let insecure = link_insecure(&params, pin_sha.is_some());

        let sni = params
            .get("sni")
            .filter(|s| !s.is_empty())
            .map(|s| s.as_str())
            .unwrap_or(&host);
        let mut tls = json!({
            "enabled": true,
            "server_name": sni,
            "insecure": insecure,
        });
        if let Some(pin) = pin_sha {
            tls["pinned_cert_sha256"] = json!(pin);
        }
        if let Some(vcn) = verify_by_name {
            tls["verify_peer_cert_by_name"] = json!(vcn);
        }
        if let Some(alpn) = parse_alpn(&params) {
            tls["alpn"] = json!(alpn);
        } else if let Some(a) = default_transport_alpn(transport) {
            tls["alpn"] = a;
        }
        if let Some(fp) = params.get("fp").filter(|s| !s.is_empty()) {
            tls["utls"] = json!({"enabled": true, "fingerprint": fp});
        }
        out["tls"] = tls;
    } else if security == "reality" {
        let mut reality = json!({
            "enabled": true,
            "public_key": params.get("pbk").map(|s| s.as_str()).unwrap_or(""),
            "short_id": params.get("sid").map(|s| s.as_str()).unwrap_or("")
        });
        if let Some(spx) = params.get("spx").filter(|s| !s.is_empty()) {
            reality["spider_x"] = json!(spx);
        }
        if let Some(pqv) = params.get("pqv").filter(|s| !s.is_empty()) {
            reality["mldsa65_verify"] = json!(pqv);
        }
        let sni = params
            .get("sni")
            .filter(|s| !s.is_empty())
            .map(|s| s.as_str())
            .unwrap_or(&host);
        let mut tls = json!({
            "enabled": true,
            "server_name": sni,
            "reality": reality
        });
        let fp = params.get("fp").map(|s| s.as_str()).unwrap_or("chrome");
        if !fp.is_empty() {
            tls["utls"] = json!({"enabled": true, "fingerprint": fp});
        }
        if let Some(alpn) = parse_alpn(&params) {
            tls["alpn"] = json!(alpn);
        } else if let Some(a) = default_transport_alpn(transport) {
            tls["alpn"] = a;
        }
        out["tls"] = tls;
    }

    let host_string = host.clone();
    let effective_http_host = params
        .get("host")
        .filter(|s| !s.is_empty())
        .or_else(|| params.get("sni").filter(|s| !s.is_empty()))
        .cloned()
        .unwrap_or(host_string);
    out["transport"] = match transport {
        "ws" => {
            json!({"type": "ws", "path": params.get("path").map(|s| s.as_str()).unwrap_or("/"), "headers": {"Host": effective_http_host}})
        }
        "grpc" => {
            json!({"type": "grpc", "service_name": params.get("serviceName").map(|s| s.as_str()).unwrap_or("")})
        }
        "httpupgrade" => {
            json!({"type": "httpupgrade", "path": params.get("path").map(|s| s.as_str()).unwrap_or("/"), "host": effective_http_host})
        }
        "xhttp" | "splithttp" => {
            let mut xhttp = json!({
                "type": "xhttp",
                "path": params.get("path").map(|s| s.as_str()).unwrap_or("/"),
                "host": effective_http_host
            });
            if let Some(mode) = params.get("mode").filter(|s| !s.is_empty()) {
                xhttp["mode"] = json!(mode);
            }
            if let Some(extra_raw) = params.get("extra").filter(|s| !s.is_empty()) {
                if let Ok(extra_json) = serde_json::from_str::<Value>(extra_raw) {
                    xhttp["extra"] = extra_json;
                }
            }
            xhttp
        }
        "h2" | "http" => {
            json!({"type": "http", "host": [effective_http_host], "path": params.get("path").map(|s| s.as_str()).unwrap_or("/")})
        }
        _ => {
            if params.get("headerType").map(|s| s.as_str()) == Some("http") {
                let hosts = params
                    .get("host")
                    .filter(|h| !h.is_empty())
                    .map(|h| vec![h.clone()])
                    .unwrap_or_else(|| vec![host.clone()]);
                json!({"type": "tcp", "header_type": "http", "host": hosts, "path": params.get("path").map(|s| s.as_str()).unwrap_or("/")})
            } else {
                json!({"type": "tcp"})
            }
        }
    };

    Some(out)
}

fn value_to_string(v: Option<&Value>) -> Option<String> {
    match v {
        Some(Value::String(s)) => Some(s.clone()),
        Some(Value::Number(n)) => Some(n.to_string()),
        Some(Value::Bool(b)) => Some(b.to_string()),
        _ => None,
    }
}

pub fn parse_vmess(link: &str) -> Option<Value> {
    let b64 = link.strip_prefix("vmess://")?;
    let decoded = decode_base64_content(b64.split('#').next().unwrap_or(b64));
    let v: Value = serde_json::from_str(&decoded).ok()?;

    let host_raw = v.get("add")?.as_str()?;
    let host = clean_host(host_raw);
    let port_num: u16 = match v.get("port") {
        Some(Value::String(s)) => s.parse().ok()?,
        Some(Value::Number(n)) => n.as_u64()? as u16,
        _ => return None,
    };

    let scy = value_to_string(v.get("scy"))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "auto".to_string());
    let alter_id = value_to_string(v.get("aid"))
        .and_then(|s| s.parse::<u16>().ok())
        .unwrap_or(0);

    let mut out = json!({
        "type": "vmess",
        "tag": "proxy",
        "server": host,
        "server_port": port_num,
        "uuid": v.get("id").and_then(|v| v.as_str()).unwrap_or(""),
        "security": scy,
        "alter_id": alter_id
    });

    let tls_str = v.get("tls").and_then(|v| v.as_str()).unwrap_or("");
    let vmess_sni = v
        .get("sni")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| {
            v.get("peer")
                .and_then(|p| p.as_str())
                .filter(|s| !s.is_empty())
                .map(str::to_string)
        })
        .unwrap_or_else(|| host.clone());
    if tls_str == "tls" {
        let insecure = match v.get("allowInsecure") {
            Some(Value::Bool(b)) => *b,
            Some(Value::String(s)) => {
                matches!(s.trim().to_ascii_lowercase().as_str(), "1" | "true")
            }
            _ => v.get("insecure").and_then(|x| x.as_bool()).unwrap_or(false),
        };
        let mut tls = json!({
            "enabled": true,
            "server_name": vmess_sni,
            "insecure": insecure
        });
        if let Some(fp) = v
            .get("fp")
            .and_then(|f| f.as_str())
            .filter(|s| !s.is_empty())
        {
            tls["utls"] = json!({"enabled": true, "fingerprint": fp});
        }
        if let Some(alpn_raw) = v
            .get("alpn")
            .and_then(|a| a.as_str())
            .filter(|s| !s.is_empty())
        {
            let alpns: Vec<&str> = alpn_raw
                .split(',')
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
                .collect();
            if !alpns.is_empty() {
                tls["alpn"] = json!(alpns);
            }
        }
        out["tls"] = tls;
    }

    let vmess_host_fallback = v
        .get("host")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .or_else(|| {
            v.get("sni")
                .and_then(|s| s.as_str())
                .filter(|s| !s.is_empty())
        })
        .unwrap_or(&host);

    let net = v.get("net").and_then(|v| v.as_str()).unwrap_or("tcp");
    out["transport"] = match net {
        "ws" => {
            let path = v
                .get("path")
                .and_then(|s| s.as_str())
                .filter(|s| !s.is_empty())
                .unwrap_or("/");
            json!({"type": "ws", "path": path, "headers": {"Host": vmess_host_fallback}})
        }
        "grpc" => {
            let service_name = v.get("path").and_then(|s| s.as_str()).unwrap_or("");
            json!({"type": "grpc", "service_name": service_name})
        }
        "httpupgrade" => {
            let path = v
                .get("path")
                .and_then(|s| s.as_str())
                .filter(|s| !s.is_empty())
                .unwrap_or("/");
            json!({"type": "httpupgrade", "path": path, "host": vmess_host_fallback})
        }
        "xhttp" | "splithttp" => {
            let path = v
                .get("path")
                .and_then(|s| s.as_str())
                .filter(|s| !s.is_empty())
                .unwrap_or("/");
            let mut xhttp = json!({"type": "xhttp", "path": path, "host": vmess_host_fallback});
            if let Some(m_str) = v
                .get("mode")
                .and_then(|m| m.as_str())
                .filter(|s| !s.is_empty())
            {
                xhttp["mode"] = json!(m_str);
            }
            xhttp
        }
        "h2" | "http" => {
            let path = v
                .get("path")
                .and_then(|s| s.as_str())
                .filter(|s| !s.is_empty())
                .unwrap_or("/");
            json!({"type": "http", "host": [vmess_host_fallback], "path": path})
        }
        _ => {
            let header_type = v.get("type").and_then(|s| s.as_str()).unwrap_or("none");
            if header_type == "http" {
                let path = v
                    .get("path")
                    .and_then(|s| s.as_str())
                    .filter(|s| !s.is_empty())
                    .unwrap_or("/");
                json!({"type": "tcp", "header_type": "http", "host": [vmess_host_fallback], "path": path})
            } else {
                json!({"type": "tcp"})
            }
        }
    };

    Some(out)
}

pub fn parse_ss(link: &str) -> Option<Value> {
    let raw_no_frag = link.split('#').next().unwrap_or(link);
    // Query params (SIP003 plugin / plugin_opts / uot) may follow either @host:port or legacy base64.
    let query_part = raw_no_frag.split_once('?').map(|(_, q)| q);
    let base_part = raw_no_frag.split('?').next().unwrap_or(raw_no_frag);

    let mut extra_params: HashMap<String, String> = HashMap::new();
    if let Some(q) = query_part {
        for (k, v) in Url::parse(&format!("http://localhost/?{}", q))
            .ok()?
            .query_pairs()
            .into_owned()
        {
            extra_params.insert(k, v);
        }
    }

    let legacy_tuple = || -> Option<(String, String, String, u16)> {
        let b64 = base_part.strip_prefix("ss://")?;
        let decoded = decode_base64_content(b64);
        let (auth, addr) = decoded.rsplit_once('@')?;
        let (m, p) = auth.split_once(':')?;
        let addr_clean = addr.trim();
        let (h, port_str) = if addr_clean.starts_with('[') {
            let close = addr_clean.find(']')?;
            let h = &addr_clean[1..close];
            let rest = addr_clean[close + 1..].trim_start_matches(':');
            (h.to_string(), rest)
        } else {
            addr_clean
                .rsplit_once(':')
                .map(|(h, p)| (h.to_string(), p))?
        };
        Some((
            m.to_string(),
            p.to_string(),
            h.to_string(),
            port_str.parse().ok()?,
        ))
    };

    let sip002_tuple = || -> Option<(String, String, String, u16)> {
        let u = Url::parse(base_part).ok()?;
        let h = u.host_str()?;
        let port = u.port()?;
        if let Some(raw_pass) = u.password() {
            let m = percent_encoding::percent_decode_str(u.username())
                .decode_utf8_lossy()
                .to_string();
            let p = percent_encoding::percent_decode_str(raw_pass)
                .decode_utf8_lossy()
                .to_string();
            Some((m, p, clean_host(h), port))
        } else {
            let raw_user = percent_encoding::percent_decode_str(u.username()).decode_utf8_lossy();
            let decoded_user = decode_base64_content(&raw_user);
            let (m, p) = decoded_user.split_once(':')?;
            Some((m.to_string(), p.to_string(), clean_host(h), port))
        }
    };

    let (method, password, host, port) = sip002_tuple().or_else(legacy_tuple)?;

    if method.is_empty() || password.is_empty() || host.is_empty() {
        return None;
    }

    let mut out = json!({
        "type": "shadowsocks",
        "tag": "proxy",
        "server": host,
        "server_port": port,
        "method": method,
        "password": password
    });

    // SIP003 plugin support (query_pairs already percent-decodes plugin/plugin_opts)
    let plugin = extra_params.get("plugin").filter(|s| !s.is_empty());
    if let Some(pl) = plugin {
        out["plugin"] = json!(pl);
        if let Some(opts) = extra_params.get("plugin_opts") {
            out["plugin_opts"] = json!(opts);
        } else if let Some(opts) = extra_params.get("plugin-opts") {
            out["plugin_opts"] = json!(opts);
        }
    }
    if param_bool(&extra_params, &["uot"]).unwrap_or(false) {
        out["udp_over_tcp"] = json!({"enabled": true, "version": 2});
    }

    Some(out)
}

pub fn parse_trojan(link: &str) -> Option<Value> {
    let url = Url::parse(link).ok()?;
    let password = percent_encoding::percent_decode_str(url.username())
        .decode_utf8_lossy()
        .to_string();
    let host = clean_host(url.host_str()?);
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
    if security == "tls" || (!security.is_empty() && security != "reality" && security != "none") {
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
        let insecure = link_insecure(&params, pin_sha.is_some());
        let sni = params
            .get("sni")
            .filter(|s| !s.is_empty())
            .map(|s| s.as_str())
            .unwrap_or(&host);
        let mut tls = json!({"enabled": true, "server_name": sni, "insecure": insecure});
        if let Some(pin) = pin_sha {
            tls["pinned_cert_sha256"] = json!(pin);
        }
        if let Some(vcn) = verify_by_name {
            tls["verify_peer_cert_by_name"] = json!(vcn);
        }
        if let Some(alpn) = parse_alpn(&params) {
            tls["alpn"] = json!(alpn);
        } else if let Some(a) =
            default_transport_alpn(params.get("type").map(|s| s.as_str()).unwrap_or("tcp"))
        {
            tls["alpn"] = a;
        }
        if let Some(fp) = params.get("fp").filter(|s| !s.is_empty()) {
            tls["utls"] = json!({"enabled": true, "fingerprint": fp});
        }
        out["tls"] = tls;
    } else if security == "reality" {
        let sni = params
            .get("sni")
            .filter(|s| !s.is_empty())
            .map(|s| s.as_str())
            .unwrap_or(&host);
        let mut tls = json!({
            "enabled": true,
            "server_name": sni,
            "reality": {
                "enabled": true,
                "public_key": params.get("pbk").map(|s| s.as_str()).unwrap_or(""),
                "short_id": params.get("sid").map(|s| s.as_str()).unwrap_or("")
            }
        });
        let fp = params.get("fp").map(|s| s.as_str()).unwrap_or("chrome");
        if !fp.is_empty() {
            tls["utls"] = json!({"enabled": true, "fingerprint": fp});
        }
        out["tls"] = tls;
    }

    let transport = params.get("type").map(|s| s.as_str()).unwrap_or("tcp");
    let effective_http_host = params
        .get("host")
        .filter(|s| !s.is_empty())
        .or_else(|| params.get("sni").filter(|s| !s.is_empty()))
        .cloned()
        .unwrap_or_else(|| host.clone());
    out["transport"] = match transport {
        "ws" => {
            json!({"type": "ws", "path": params.get("path").map(|s| s.as_str()).unwrap_or("/"), "headers": {"Host": effective_http_host}})
        }
        "grpc" => {
            json!({"type": "grpc", "service_name": params.get("serviceName").map(|s| s.as_str()).unwrap_or("")})
        }
        "httpupgrade" => {
            json!({"type": "httpupgrade", "path": params.get("path").map(|s| s.as_str()).unwrap_or("/"), "host": effective_http_host})
        }
        "xhttp" | "splithttp" => {
            let mut xhttp = json!({
                "type": "xhttp",
                "path": params.get("path").map(|s| s.as_str()).unwrap_or("/"),
                "host": effective_http_host
            });
            if let Some(mode) = params.get("mode").filter(|s| !s.is_empty()) {
                xhttp["mode"] = json!(mode);
            }
            if let Some(extra_raw) = params.get("extra").filter(|s| !s.is_empty()) {
                if let Ok(extra_json) = serde_json::from_str::<Value>(extra_raw) {
                    xhttp["extra"] = extra_json;
                }
            }
            xhttp
        }
        "h2" | "http" => {
            json!({"type": "http", "host": [effective_http_host], "path": params.get("path").map(|s| s.as_str()).unwrap_or("/")})
        }
        _ => {
            if params.get("headerType").map(|s| s.as_str()) == Some("http") {
                let hosts = params
                    .get("host")
                    .filter(|h| !h.is_empty())
                    .map(|h| vec![h.clone()])
                    .unwrap_or_else(|| vec![host.clone()]);
                json!({"type": "tcp", "header_type": "http", "host": hosts, "path": params.get("path").map(|s| s.as_str()).unwrap_or("/")})
            } else {
                json!({"type": "tcp"})
            }
        }
    };

    Some(out)
}

/// Converts a `mport` value like `443-8443,20000` into sing-box port range strings
/// (`443:8443`, `20000:20000` — sing-box requires colon ranges in server_ports).
pub fn normalize_hy2_port_ranges(mport: &str) -> Vec<String> {
    mport
        .split(',')
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .filter_map(|part| {
            if let Some((a, b)) = part.split_once('-').or_else(|| part.split_once(':')) {
                let start: u16 = a.trim().parse().ok()?;
                let end: u16 = b.trim().parse().ok()?;
                if start == 0 || end < start {
                    return None;
                }
                Some(format!("{}:{}", start, end))
            } else {
                let p: u16 = part.parse().ok()?;
                if p == 0 {
                    return None;
                }
                Some(format!("{}:{}", p, p))
            }
        })
        .collect()
}

pub fn parse_hysteria2(link: &str) -> Option<Value> {
    let url = Url::parse(link).ok()?;
    let mut password = percent_encoding::percent_decode_str(url.username())
        .decode_utf8_lossy()
        .to_string();
    if password.is_empty() {
        if let Some(p) = url.password() {
            password = percent_encoding::percent_decode_str(p)
                .decode_utf8_lossy()
                .to_string();
        }
    }
    let host = clean_host(url.host_str()?);
    let port = url.port().unwrap_or(443);
    let params = parse_query(&url);

    let mut out = json!({
        "type": "hysteria2",
        "tag": "proxy",
        "server": host,
        "server_port": port,
        "password": password,
        "tls": {
            "enabled": true,
            "server_name": params.get("sni").filter(|s| !s.is_empty()).map(|s| s.as_str()).unwrap_or(&host),
            "insecure": link_insecure(&params, false)
        }
    });

    if let Some(obfs) = params.get("obfs").filter(|s| !s.is_empty()) {
        let obfs_pass = params
            .get("obfs-password")
            .or_else(|| params.get("obfs_password"))
            .cloned()
            .unwrap_or_default();
        out["obfs"] = json!({"type": obfs, "password": obfs_pass});
    }
    if let Some(up) = params
        .get("upmbps")
        .or_else(|| params.get("up_mbps"))
        .and_then(|v| v.parse::<u32>().ok())
    {
        out["up_mbps"] = json!(up);
    }
    if let Some(down) = params
        .get("downmbps")
        .or_else(|| params.get("down_mbps"))
        .and_then(|v| v.parse::<u32>().ok())
    {
        out["down_mbps"] = json!(down);
    }
    if let Some(mport) = params.get("mport").filter(|s| !s.is_empty()) {
        let ranges = normalize_hy2_port_ranges(mport);
        if !ranges.is_empty() {
            out["server_ports"] = json!(ranges);
            let interval = params
                .get("hop_interval")
                .or_else(|| params.get("interval"))
                .cloned()
                .unwrap_or_else(|| "30s".to_string());
            out["hop_interval"] = json!(interval);
        }
    }
    if let Some(alpn) = parse_alpn(&params) {
        out["tls"]["alpn"] = json!(alpn);
    }

    Some(out)
}

pub fn parse_tuic(link: &str) -> Option<Value> {
    let url = Url::parse(link).ok()?;
    let uuid = percent_encoding::percent_decode_str(url.username())
        .decode_utf8_lossy()
        .to_string();
    let password = percent_encoding::percent_decode_str(url.password().unwrap_or(""))
        .decode_utf8_lossy()
        .to_string();
    if uuid.is_empty() || password.is_empty() {
        return None;
    }
    let host = clean_host(url.host_str()?);
    let port = url.port().unwrap_or(443);
    let params = parse_query(&url);

    let cc = params
        .get("congestion_control")
        .filter(|s| !s.is_empty())
        .map(|s| s.as_str())
        .unwrap_or("bbr");
    let disable_sni = param_bool(&params, &["disable_sni"]).unwrap_or(false);
    let mut out = json!({
        "type": "tuic",
        "tag": "proxy",
        "server": host,
        "server_port": port,
        "uuid": uuid,
        "password": password,
        "congestion_control": cc,
        "tls": {
            "enabled": true,
            "server_name": params.get("sni").filter(|s| !s.is_empty()).map(|s| s.as_str()).unwrap_or(&host),
            "insecure": link_insecure(&params, false),
            "disable_sni": disable_sni
        }
    });

    if let Some(urm) = params.get("udp_relay_mode").filter(|s| !s.is_empty()) {
        out["udp_relay_mode"] = json!(urm);
    }
    if param_bool(&params, &["zero_rtt_handshake", "zero_rtt"]).unwrap_or(false) {
        out["zero_rtt_handshake"] = json!(true);
    }
    if let Some(alpn) = parse_alpn(&params) {
        out["tls"]["alpn"] = json!(alpn);
    }
    if let Some(hb) = params.get("heartbeat").filter(|s| !s.is_empty()) {
        out["heartbeat"] = json!(hb);
    }

    Some(out)
}

/// Parses `wireguard://` links into a protocol-neutral model that singbox.rs turns into a
/// native WireGuard `endpoint` (sing-box 1.12 modern endpoint schema).
pub fn parse_wireguard(link: &str) -> Option<Value> {
    let url = Url::parse(link).ok()?;
    let pairs: Vec<(String, String)> = url.query_pairs().into_owned().collect();
    let get_any = |keys: &[&str]| -> Option<String> {
        pairs
            .iter()
            .find(|(k, v)| {
                keys.iter().any(|key| k.eq_ignore_ascii_case(key)) && !v.trim().is_empty()
            })
            .map(|(_, v)| v.clone())
    };

    let private_key = get_any(&["private_key", "privatekey", "private-key"]).or_else(|| {
        let u = percent_encoding::percent_decode_str(url.username())
            .decode_utf8_lossy()
            .to_string();
        if u.is_empty() {
            None
        } else {
            Some(u)
        }
    })?;
    let public_key = get_any(&["public_key", "publickey", "public-key", "pbk"])?;
    let preshared_key = get_any(&["preshared_key", "presharedkey", "preshared-key", "psk"]);

    let host = clean_host(url.host_str()?);
    let port = url.port().unwrap_or(51820);

    // Collect repeated address params plus comma-separated values.
    let mut addresses: Vec<String> = Vec::new();
    for (k, v) in &pairs {
        if k.eq_ignore_ascii_case("address")
            || k.eq_ignore_ascii_case("local_address")
            || k.eq_ignore_ascii_case("localaddress")
        {
            for item in v.split(',') {
                let item = item.trim();
                if item.is_empty() {
                    continue;
                }
                if item.contains('/') {
                    addresses.push(item.to_string());
                } else if let Ok(ip) = item.parse::<std::net::IpAddr>() {
                    match ip {
                        std::net::IpAddr::V4(_) => addresses.push(format!("{}/32", item)),
                        std::net::IpAddr::V6(_) => addresses.push(format!("{}/128", item)),
                    }
                }
            }
        }
    }
    if addresses.is_empty() {
        addresses.push("10.0.0.2/32".to_string());
    }

    let mut reserved: Vec<u8> = Vec::new();
    if let Some(res) = get_any(&["reserved"]) {
        for part in res.split(',') {
            if let Ok(n) = part.trim().parse::<u16>() {
                if n <= 255 {
                    reserved.push(n as u8);
                }
            }
        }
        if reserved.is_empty() {
            let decoded = decode_base64_content(&res);
            if !decoded.is_empty() {
                reserved = decoded.as_bytes().iter().copied().take(3).collect();
            }
        }
    }

    let mtu: u16 = get_any(&["mtu"])
        .and_then(|s| s.parse().ok())
        .unwrap_or(1280);
    let mut allowed_ips: Vec<String> = Vec::new();
    for (k, v) in &pairs {
        if k.eq_ignore_ascii_case("allowed_ip")
            || k.eq_ignore_ascii_case("allowedips")
            || k.eq_ignore_ascii_case("allowed_ips")
        {
            for item in v.split(',') {
                let t = item.trim();
                if !t.is_empty() {
                    allowed_ips.push(t.to_string());
                }
            }
        }
    }
    if allowed_ips.is_empty() {
        allowed_ips = vec!["0.0.0.0/0".to_string(), "::/0".to_string()];
    }

    let mut out = json!({
        "type": "wireguard",
        "tag": "proxy",
        "server": host,
        "server_port": port,
        "private_key": private_key,
        "peer_public_key": public_key,
        "local_address": addresses,
        "mtu": mtu,
        "allowed_ips": allowed_ips
    });
    if let Some(psk) = preshared_key {
        out["pre_shared_key"] = json!(psk);
    }
    if !reserved.is_empty() {
        out["reserved"] = json!(reserved);
    }
    Some(out)
}

pub fn clean_singbox_proxy(mut proxy: Value) -> Value {
    let mut remove_transport = false;
    let mut transport_type = String::new();
    if let Some(transport) = proxy.get_mut("transport").and_then(|t| t.as_object_mut()) {
        let t_type = transport
            .get("type")
            .and_then(|t| t.as_str())
            .unwrap_or("")
            .to_string();
        transport_type = t_type.clone();
        if t_type == "tcp" {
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
                            let decoded = percent_encoding::percent_decode_str(v)
                                .decode_utf8_lossy()
                                .to_string();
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
            transport.remove("mode");
            transport.remove("extra");
        }
    }
    if remove_transport {
        if let Some(obj) = proxy.as_object_mut() {
            obj.remove("transport");
        }
    }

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

    if let Some(obj) = proxy.as_object_mut() {
        obj.remove("encryption");
    }
    proxy
}

/// Applies the opt-in global "Allow Insecure TLS" setting to a parsed proxy outbound.
pub fn apply_insecure_policy(proxy: &mut Value, allow_insecure_all: bool) {
    if !allow_insecure_all {
        return;
    }
    if let Some(tls) = proxy.get_mut("tls").and_then(|t| t.as_object_mut()) {
        let has_pin = tls
            .get("pinned_cert_sha256")
            .and_then(|v| v.as_str())
            .map(|s| !s.is_empty())
            .unwrap_or(false);
        if !has_pin {
            tls.insert("insecure".to_string(), json!(true));
        }
    }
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
    } else if link.starts_with("wireguard://") {
        parse_wireguard(link)
    } else {
        None
    }
}

pub fn extract_host_and_port(link: &str) -> Option<(String, u16)> {
    let v = parse_link(link)?;
    let server = v.get("server").and_then(|s| s.as_str())?;
    let port = v.get("server_port").and_then(|p| p.as_u64())?;
    Some((server.to_string(), port as u16))
}

pub fn clean_routing_pattern(pat: &str) -> String {
    let mut cleaned = pat
        .trim_start_matches("http://")
        .trim_start_matches("https://");
    if let Some(idx) = cleaned.find('/') {
        if !super::network::is_ip_or_cidr(pat) {
            cleaned = &cleaned[..idx];
        }
    }
    cleaned.to_string()
}

pub fn link_transport_requires_xray(proxy: &Value) -> bool {
    if proxy.get("type").and_then(|t| t.as_str()) == Some("wireguard") {
        return false;
    }
    if let Some(enc) = proxy.get("encryption").and_then(|e| e.as_str()) {
        if !enc.is_empty() && enc != "none" {
            return true;
        }
    }
    if let Some(transport) = proxy.get("transport") {
        let t_type = transport.get("type").and_then(|t| t.as_str()).unwrap_or("");
        let h_type = transport
            .get("header_type")
            .and_then(|h| h.as_str())
            .unwrap_or("");
        if t_type == "xhttp" || t_type == "splithttp" || h_type == "http" {
            return true;
        }
    }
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
        if has_pin || has_vcn {
            return true;
        }
    }
    false
}

pub fn xray_config_to_link(config: &Value) -> Option<String> {
    let remark = config.get("remarks").and_then(|r| r.as_str()).unwrap_or("");
    let outbounds = config.get("outbounds").and_then(|o| o.as_array())?;
    let proxy = outbounds.iter().find(|o| {
        let tag = o.get("tag").and_then(|t| t.as_str()).unwrap_or("");
        let proto = o.get("protocol").and_then(|p| p.as_str()).unwrap_or("");
        tag == "proxy"
            || (proto != "freedom" && proto != "blackhole" && proto != "direct" && proto != "block")
    })?;

    let proto = proxy.get("protocol").and_then(|p| p.as_str())?;
    let settings = proxy.get("settings")?;
    let stream = proxy.get("streamSettings");

    let fragment = if remark.is_empty() {
        String::new()
    } else {
        format!("#{}", urlencoding::encode(remark))
    };

    match proto {
        "vless" => {
            let vnext = settings.get("vnext")?.as_array()?.first()?;
            let addr = uri_host(vnext.get("address")?.as_str()?);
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
            let q_str = if query.is_empty() {
                String::new()
            } else {
                format!("?{}", query.join("&"))
            };
            Some(format!(
                "vless://{}@{}:{}{}{}",
                id, addr, port, q_str, fragment
            ))
        }
        "vmess" => {
            let vnext = settings.get("vnext")?.as_array()?.first()?;
            let addr = vnext.get("address")?.as_str()?;
            let port = vnext.get("port")?.as_u64()?;
            let user = vnext.get("users")?.as_array()?.first()?;
            let id = user.get("id")?.as_str()?;
            let aid = user.get("alterId").and_then(|v| v.as_u64()).unwrap_or(0);
            let scy = user
                .get("security")
                .and_then(|v| v.as_str())
                .unwrap_or("auto");

            let net = stream
                .and_then(|s| s.get("network"))
                .and_then(|v| v.as_str())
                .unwrap_or("tcp");
            let sec = stream
                .and_then(|s| s.get("security"))
                .and_then(|v| v.as_str())
                .unwrap_or("none");
            let tls_s = stream.and_then(|s| s.get("tlsSettings"));
            let sni = tls_s
                .and_then(|t| t.get("serverName"))
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let fp = tls_s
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
                "v": "2", "ps": remark, "add": addr, "port": port.to_string(), "id": id,
                "aid": aid.to_string(), "scy": scy, "net": net, "type": header_type,
                "host": host, "path": path, "tls": if sec == "tls" { "tls" } else { "" }, "sni": sni, "fp": fp
            });
            let b64 = general_purpose::STANDARD.encode(vmess_obj.to_string().as_bytes());
            Some(format!("vmess://{}", b64))
        }
        "trojan" => {
            let server = settings.get("servers")?.as_array()?.first()?;
            let addr = uri_host(server.get("address")?.as_str()?);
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
            let q_str = if query.is_empty() {
                String::new()
            } else {
                format!("?{}", query.join("&"))
            };
            Some(format!(
                "trojan://{}@{}:{}{}{}",
                urlencoding::encode(password),
                addr,
                port,
                q_str,
                fragment
            ))
        }
        "shadowsocks" => {
            let server = settings.get("servers")?.as_array()?.first()?;
            let addr = uri_host(server.get("address")?.as_str()?);
            let port = server.get("port")?.as_u64()?;
            let method = server.get("method")?.as_str()?;
            let password = server.get("password")?.as_str()?;
            let b64 =
                general_purpose::STANDARD.encode(format!("{}:{}", method, password).as_bytes());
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
            let path = ws
                .and_then(|w| w.get("path"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let host = ws
                .and_then(|w| {
                    w.get("host").and_then(|v| v.as_str()).or_else(|| {
                        w.get("headers")
                            .and_then(|h| h.get("Host"))
                            .and_then(|v| v.as_str())
                    })
                })
                .unwrap_or("")
                .to_string();
            (host, path)
        }
        "httpupgrade" => {
            let hu = s.get("httpupgradeSettings");
            (
                hu.and_then(|w| w.get("host"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string(),
                hu.and_then(|w| w.get("path"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string(),
            )
        }
        "xhttp" | "splithttp" => {
            let xh = s
                .get("xhttpSettings")
                .or_else(|| s.get("splithttpSettings"));
            (
                xh.and_then(|w| w.get("host"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string(),
                xh.and_then(|w| w.get("path"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string(),
            )
        }
        "grpc" => (
            String::new(),
            s.get("grpcSettings")
                .and_then(|g| g.get("serviceName"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
        ),
        "h2" | "http" => {
            let h2 = s.get("httpSettings");
            let host = h2
                .and_then(|w| w.get("host"))
                .and_then(|h| {
                    h.as_array()
                        .and_then(|a| a.first())
                        .and_then(|v| v.as_str())
                        .or_else(|| h.as_str())
                })
                .unwrap_or("")
                .to_string();
            (
                host,
                h2.and_then(|w| w.get("path"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string(),
            )
        }
        _ => (String::new(), String::new()),
    }
}

fn append_xray_stream_query(stream: Option<&Value>, query: &mut Vec<String>) {
    let Some(stream) = stream else { return };
    let net = stream
        .get("network")
        .and_then(|n| n.as_str())
        .unwrap_or("tcp");
    query.push(format!("type={}", net));
    if let Some(sec) = stream.get("security").and_then(|s| s.as_str()) {
        if !sec.is_empty() {
            query.push(format!("security={}", sec));
        }
    }
    if let Some(tls) = stream.get("tlsSettings") {
        if let Some(sni) = tls
            .get("serverName")
            .and_then(|s| s.as_str())
            .filter(|s| !s.is_empty())
        {
            query.push(format!("sni={}", urlencoding::encode(sni)));
        }
        if let Some(fp) = tls
            .get("fingerprint")
            .and_then(|s| s.as_str())
            .filter(|s| !s.is_empty())
        {
            query.push(format!("fp={}", urlencoding::encode(fp)));
        }
        if let Some(alpn) = tls.get("alpn").and_then(|a| a.as_array()) {
            let joined: Vec<&str> = alpn.iter().filter_map(|v| v.as_str()).collect();
            if !joined.is_empty() {
                query.push(format!("alpn={}", urlencoding::encode(&joined.join(","))));
            }
        }
        if tls
            .get("allowInsecure")
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
        {
            query.push("allowInsecure=1".to_string());
        }
    }
    if let Some(reality) = stream.get("realitySettings") {
        if let Some(sni) = reality
            .get("serverName")
            .and_then(|s| s.as_str())
            .filter(|s| !s.is_empty())
        {
            query.push(format!("sni={}", urlencoding::encode(sni)));
        }
        if let Some(pbk) = reality
            .get("publicKey")
            .and_then(|s| s.as_str())
            .filter(|s| !s.is_empty())
        {
            query.push(format!("pbk={}", urlencoding::encode(pbk)));
        }
        if let Some(sid) = reality
            .get("shortId")
            .and_then(|s| s.as_str())
            .filter(|s| !s.is_empty())
        {
            query.push(format!("sid={}", urlencoding::encode(sid)));
        }
        if let Some(fp) = reality
            .get("fingerprint")
            .and_then(|s| s.as_str())
            .filter(|s| !s.is_empty())
        {
            query.push(format!("fp={}", urlencoding::encode(fp)));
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
            .filter(|s| !s.is_empty())
        {
            query.push(format!("mode={}", urlencoding::encode(mode)));
        }
    }
}
