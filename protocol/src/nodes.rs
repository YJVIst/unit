//! Allowlisted node settings shared by the controller and agent. No raw core JSON.
use serde_json::{Value, json};
use std::sync::OnceLock;

pub fn catalog() -> &'static Value {
    static CATALOG: OnceLock<Value> = OnceLock::new();
    CATALOG.get_or_init(|| serde_json::from_str(include_str!("../node-options.json")).unwrap())
}
pub fn supported(protocol: &str) -> bool {
    catalog()["protocols"]
        .as_array()
        .unwrap()
        .iter()
        .any(|v| v["id"] == protocol)
}
pub fn fields(protocol: &str) -> impl Iterator<Item = &'static Value> {
    let protocol = protocol.to_owned();
    catalog()["fields"]
        .as_array()
        .unwrap()
        .iter()
        .filter(move |v| {
            v["protocols"]
                .as_array()
                .unwrap()
                .iter()
                .any(|p| p == &protocol)
        })
}
pub fn username(user: i64) -> String {
    format!("u-{user}")
}
pub fn identity(grant: i64, node: i64, multiplier: i32) -> String {
    format!("g-{grant}-n-{node}-m-{multiplier}")
}
pub fn ss_key(password: &str, method: &str) -> String {
    use base64::Engine;
    use sha2::{Digest, Sha256};
    let hash = Sha256::digest(password.as_bytes());
    base64::engine::general_purpose::STANDARD.encode(
        &hash[..if method == "2022-blake3-aes-128-gcm" {
            16
        } else {
            32
        }],
    )
}
pub fn value(options: &Value, key: &str) -> Value {
    options.get(key).cloned().unwrap_or_else(|| {
        catalog()["fields"]
            .as_array()
            .unwrap()
            .iter()
            .find(|v| v["key"] == key)
            .map(|f| f["default"].clone())
            .unwrap_or(Value::Null)
    })
}
pub fn string(options: &Value, key: &str) -> String {
    value(options, key).as_str().unwrap_or("").to_owned()
}
pub fn boolean(options: &Value, key: &str) -> bool {
    value(options, key).as_bool().unwrap_or(false)
}
pub fn number(options: &Value, key: &str) -> u64 {
    value(options, key).as_u64().unwrap_or(0)
}
pub fn host(s: &str) -> bool {
    s.parse::<std::net::IpAddr>().is_ok()
        || (!s.is_empty()
            && s.len() <= 253
            && s.split('.').all(|s| {
                !s.is_empty()
                    && s.len() <= 63
                    && !s.starts_with('-')
                    && !s.ends_with('-')
                    && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
            }))
}
pub fn validate(protocol: &str, options: &Value, cert_mode: &str) -> Result<(), String> {
    let fail = |s: &str| Err(s.to_owned());
    if !supported(protocol) {
        return fail("不支持的节点协议");
    }
    let object = options.as_object().ok_or("协议配置必须为对象")?;
    if serde_json::to_vec(options)
        .map_err(|_| "协议配置无效")?
        .len()
        > 16384
    {
        return fail("协议配置过大");
    }
    for (key, v) in object {
        let f = fields(protocol)
            .find(|f| f["key"] == *key)
            .ok_or_else(|| format!("不支持的协议选项：{key}"))?;
        let valid = match f["kind"].as_str().unwrap() {
            "range" => v.as_str().is_some_and(|s| {
                crate::xray::range(s).is_some_and(|(a, b)| {
                    a >= f["min"].as_u64().unwrap_or(0)
                        && b <= f["max"].as_u64().unwrap_or(u64::MAX)
                })
            }),
            "bool" => v.is_boolean(),
            "number" => v.as_u64().is_some_and(|n| {
                n >= f["min"].as_u64().unwrap_or(0) && n <= f["max"].as_u64().unwrap_or(u64::MAX)
            }),
            "select" => f["options"].as_array().unwrap().contains(v),
            "headers" => v.as_object().is_some_and(|headers| {
                headers.len() <= 16
                    && headers.iter().all(|(k, v)| {
                        !k.is_empty()
                            && k.len() <= 64
                            && k.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
                            && v.as_str().is_some_and(|s| {
                                s.len() <= 1024 && !s.chars().any(char::is_control)
                            })
                    })
            }),
            _ => v
                .as_str()
                .is_some_and(|s| s.len() <= 4096 && !s.chars().any(char::is_control)),
        };
        if !valid {
            return Err(format!("{} 格式或范围无效", f["label"].as_str().unwrap()));
        }
    }
    let transport = string(options, "transport");
    let tls = cert_mode != "none";
    if !["none", "acme", "self_signed", "uploaded", "reality"].contains(&cert_mode) {
        return fail("证书方案无效");
    }
    if ["hysteria", "hysteria2", "tuic", "naive"].contains(&protocol) && !tls {
        return fail("该协议必须启用 TLS");
    }
    if ["socks", "snell", "shadowtls"].contains(&protocol) && tls {
        return fail("该协议不使用本地 TLS 证书");
    }
    if cert_mode == "reality"
        && (!["vless", "trojan"].contains(&protocol)
            || !["tcp", "xhttp"].contains(&transport.as_str()))
    {
        return fail("REALITY 仅支持 VLESS/Trojan TCP 或 XHTTP");
    }
    if cert_mode == "reality" && !host(&string(options, "reality_server")) {
        return fail("请填写 REALITY 握手目标域名");
    }
    if !string(options, "flow").is_empty()
        && protocol == "vless"
        && (!tls || transport != "tcp" || boolean(options, "multiplex"))
    {
        return fail("Vision 要求 TLS/REALITY、TCP 且关闭复用");
    }
    if transport == "quic" && !tls && ["vmess", "vless", "trojan"].contains(&protocol) {
        return fail("QUIC 传输必须启用 TLS");
    }
    for key in ["transport_host", "snell_host", "handshake_server"] {
        let v = string(options, key);
        if fields(protocol).any(|f| f["key"] == key) && !v.is_empty() && !host(&v) {
            return Err(format!("{key} 必须为有效域名或 IP"));
        }
    }
    if matches!(transport.as_str(), "ws" | "http" | "httpupgrade" | "xhttp") {
        let path = string(options, "transport_path");
        if !path.starts_with('/') || path.len() > 2048 {
            return fail("传输路径必须以 / 开头且不超过 2048 字符");
        }
    }
    let sid = string(options, "reality_short_id");
    if !sid.is_empty()
        && (sid.len() > 16
            || !sid.len().is_multiple_of(2)
            || !sid.bytes().all(|c| c.is_ascii_hexdigit()))
    {
        return fail("REALITY Short ID 必须为不超过 16 位的偶数长度十六进制");
    }
    if protocol == "hysteria2"
        && string(options, "obfs") != "none"
        && string(options, "obfs_password").is_empty()
    {
        return fail("启用混淆时必须填写混淆密码");
    }
    if protocol == "hysteria"
        && (number(options, "up_mbps") == 0 || number(options, "down_mbps") == 0)
    {
        return fail("Hysteria 带宽必须大于 0；Hysteria2 可用 0 选择自动拥塞控制");
    }
    if protocol == "hysteria2" && string(options, "obfs") == "gecko" {
        let min = match number(options, "gecko_min_packet_size") {
            0 => 512,
            n => n,
        };
        let max = match number(options, "gecko_max_packet_size") {
            0 => 1200,
            n => n,
        };
        if min > max {
            return fail("Gecko 最小包长不能大于最大包长（默认 512 / 1200）");
        }
    }
    if protocol == "shadowtls" {
        use base64::Engine;
        if !host(&string(options, "handshake_server")) {
            return fail("请填写 ShadowTLS 握手目标");
        }
        let key = string(options, "inner_key");
        if !key.is_empty() {
            let size = if string(options, "inner_method") == "2022-blake3-aes-128-gcm" {
                16
            } else {
                32
            };
            if !base64::engine::general_purpose::STANDARD
                .decode(key)
                .is_ok_and(|v| v.len() == size)
            {
                return fail("ShadowTLS 内层密钥长度或编码无效");
            }
        }
    }
    let packet = number(options, "initial_packet_size");
    if packet > 0 && packet < 1200 {
        return fail("初始 QUIC 包长需要至少 1200 字节");
    }
    if protocol == "vless"
        && !string(options, "flow").is_empty()
        && string(options, "tls_max") == "1.2"
    {
        return fail("Vision 需要 TLS 1.3");
    }
    let min = string(options, "tls_min");
    let max = string(options, "tls_max");
    if !min.is_empty() && !max.is_empty() && min > max {
        return fail("TLS 最低版本不能高于最高版本");
    }
    let alpn = string(options, "alpn");
    if alpn.split(',').any(|s| s.trim().len() > 64)
        || alpn.split(',').count() > 8
        || (!alpn.is_empty() && alpn.split(',').any(|s| s.trim().is_empty()))
    {
        return fail("ALPN 过长");
    }
    if ["hysteria", "hysteria2", "tuic"].contains(&protocol) && max == "1.2" {
        return fail("QUIC 协议需要 TLS 1.3");
    }
    if protocol == "naive" && !alpn.is_empty() && !alpn.split(',').any(|p| p.trim() == "h2") {
        return fail("Naive HTTPS 必须保留 h2 ALPN");
    }
    if protocol == "socks" && string(options, "network") == "udp" {
        return fail("SOCKS 需要 TCP 建立认证会话");
    }
    crate::xray::validate(protocol, options, cert_mode)?;
    Ok(())
}

pub fn transport(options: &Value) -> Option<Value> {
    let typ = string(options, "transport");
    if typ == "tcp" {
        return None;
    }
    let mut v = json!({"type":typ});
    match typ.as_str() {
        "ws" | "http" | "httpupgrade" => {
            v["path"] = value(options, "transport_path");
            let mut headers = value(options, "transport_headers");
            let host = string(options, "transport_host");
            if !host.is_empty() {
                if typ == "ws" {
                    headers["Host"] = json!(host);
                } else if typ == "http" {
                    v["host"] = json!([host]);
                } else {
                    v["host"] = json!(host);
                }
            }
            if headers.as_object().is_some_and(|h| !h.is_empty()) {
                v["headers"] = headers;
            }
            if typ == "http" {
                v["method"] = value(options, "http_method");
            }
            if typ == "ws" {
                v["max_early_data"] = value(options, "max_early_data");
                v["early_data_header_name"] = value(options, "early_data_header_name");
            }
        }
        "grpc" => {
            v["service_name"] = value(options, "service_name");
            v["permit_without_stream"] = value(options, "permit_without_stream");
        }
        _ => (),
    }
    if matches!(typ.as_str(), "http" | "grpc") {
        for (k, source) in [
            ("idle_timeout", "transport_idle_timeout"),
            ("ping_timeout", "transport_ping_timeout"),
        ] {
            let n = number(options, source);
            if n > 0 {
                v[k] = json!(format!("{n}s"));
            }
        }
    }
    Some(v)
}
pub fn tls_options(tls: &mut Value, options: &Value) {
    let alpn = string(options, "alpn");
    if !alpn.is_empty() {
        tls["alpn"] = json!(
            alpn.split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
        );
    }
    for (key, source) in [("min_version", "tls_min"), ("max_version", "tls_max")] {
        let v = string(options, source);
        if !v.is_empty() {
            tls[key] = json!(v);
        }
    }
    tls["handshake_timeout"] = json!(format!("{}s", number(options, "tls_handshake_timeout")));
}
fn common_quic(v: &mut Value, o: &Value) {
    for k in [
        "stream_receive_window",
        "connection_receive_window",
        "max_concurrent_streams",
        "initial_packet_size",
    ] {
        if number(o, k) > 0 {
            v[k] = value(o, k);
        }
    }
    for k in ["idle_timeout", "keep_alive_period"] {
        if number(o, k) > 0 {
            v[k] = json!(format!("{}s", number(o, k)));
        }
    }
    if boolean(o, "disable_path_mtu_discovery") {
        v["disable_path_mtu_discovery"] = json!(true);
    }
}
fn common(v: &mut Value, protocol: &str, o: &Value, outbound: bool) {
    if outbound && ["naive", "socks"].contains(&protocol) && boolean(o, "udp_over_tcp") {
        v["udp_over_tcp"] =
            json!({"enabled":true,"version":if string(o,"udp_over_tcp_version")=="1"{1}else{2}});
    }

    match protocol {
        "vmess" | "vless" | "trojan" => {
            if let Some(t) = transport(o) {
                v["transport"] = t;
            }
            if boolean(o, "multiplex") {
                let mut m = json!({"enabled":true,"padding":boolean(o,"multiplex_padding")});
                if outbound {
                    m["protocol"] = value(o, "multiplex_protocol");
                    m["max_connections"] = value(o, "multiplex_connections");
                }
                v["multiplex"] = m;
            }
        }
        "hysteria" | "hysteria2" => {
            v["up_mbps"] = value(o, "up_mbps");
            v["down_mbps"] = value(o, "down_mbps");
            if protocol == "hysteria" {
                v["obfs"] = value(o, "obfs_password");
            } else {
                let typ = string(o, "obfs");
                if typ != "none" {
                    let mut obfs = json!({"type":typ,"password":string(o,"obfs_password")});
                    if typ == "gecko" {
                        for (key, source) in [
                            ("min_packet_size", "gecko_min_packet_size"),
                            ("max_packet_size", "gecko_max_packet_size"),
                        ] {
                            if number(o, source) > 0 {
                                obfs[key] = value(o, source);
                            }
                        }
                    }
                    v["obfs"] = obfs;
                }
                v["bbr_profile"] = value(o, "bbr_profile");
                if !outbound {
                    v["ignore_client_bandwidth"] = value(o, "ignore_client_bandwidth");
                    v["masquerade"] = json!({"type":"string","content":string(o,"masquerade_content"),"status_code":number(o,"masquerade_status")});
                }
            }
            common_quic(v, o);
        }
        "tuic" => {
            v["congestion_control"] = value(o, "congestion_control");
            v["zero_rtt_handshake"] = value(o, "zero_rtt_handshake");
            v["heartbeat"] = json!(format!("{}s", number(o, "heartbeat")));
            if outbound {
                if !boolean(o, "udp_over_stream") {
                    v["udp_relay_mode"] = value(o, "udp_relay_mode");
                }
                v["udp_over_stream"] = value(o, "udp_over_stream");
            } else {
                v["auth_timeout"] = json!(format!("{}s", number(o, "auth_timeout")));
            }
            common_quic(v, o);
        }
        "naive" => {
            v["quic_congestion_control"] = value(o, "naive_congestion_control");
            if outbound {
                v["quic"] = value(o, "naive_quic");
            } else {
                v["network"] = json!(if boolean(o, "naive_quic") {
                    vec!["tcp", "udp"]
                } else {
                    vec!["tcp"]
                });
            }
        }
        "snell" => {
            let version = string(o, "snell_version");
            v["version"] = json!(if version == "6" {
                6
            } else if outbound {
                4
            } else {
                5
            });
            v["psk"] = value(o, "psk");
            if version == "6" {
                v["mode"] = value(o, "snell_mode");
            } else {
                v["obfs_mode"] = value(o, "snell_obfs");
                if outbound {
                    v["obfs_host"] = value(o, "snell_host");
                }
            }
        }
        _ => (),
    }
    if outbound && ["hysteria", "hysteria2", "tuic", "socks", "snell"].contains(&protocol) {
        v["network"] = json!(string(o, "network").split(',').collect::<Vec<_>>());
    }
}
pub fn inbound(node: &crate::Node, tls: Option<Value>) -> Result<Value, String> {
    let p = node.protocol.as_str();
    let o = &node.protocol_options;
    validate(p, o, &node.cert_mode)?;
    if p == "shadowtls" {
        return Err("ShadowTLS must wrap an authenticated SS inbound".into());
    }
    let users: Vec<Value> = node
        .users
        .iter()
        .map(|u| {
            let name = identity(u.grant_id, node.id, node.multiplier_bps);
            match p {
                "vmess" => json!({"name":name,"uuid":u.password,"alterId":number(o,"alter_id")}),
                "vless" => json!({"name":name,"uuid":u.password,"flow":string(o,"flow")}),
                "tuic" => json!({"name":name,"uuid":u.password,"password":u.password}),
                "hysteria" => json!({"name":name,"auth_str":u.password}),
                "http" | "mixed" | "socks" | "naive" => {
                    json!({"username":username(u.user_id),"password":u.password})
                }
                "snell" => json!({"name":name,"userkey":u.password}),
                _ => json!({"name":name,"password":u.password}),
            }
        })
        .collect();
    let mut v = json!({"type":p,"tag":format!("node-{}",node.id),"listen":"::","listen_port":node.port,"users":users});
    if ["http", "mixed", "socks", "naive"].contains(&p) {
        v["yjunit_user_names"] = json!(
            node.users
                .iter()
                .map(|u| (
                    username(u.user_id),
                    identity(u.grant_id, node.id, node.multiplier_bps)
                ))
                .collect::<std::collections::BTreeMap<_, _>>()
        );
    }
    if let Some(mut tls) = tls {
        tls_options(&mut tls, o);
        if p == "tuic" && tls.get("alpn").is_none() {
            tls["alpn"] = json!(["h3"]);
        }
        v["tls"] = tls;
    }
    common(&mut v, p, o, false);
    Ok(v)
}
pub struct Outbound<'a> {
    pub protocol: &'a str,
    pub options: &'a Value,
    pub host: &'a str,
    pub port: u16,
    pub name: &'a str,
    pub password: &'a str,
    pub username: &'a str,
    pub tls: Option<Value>,
}
pub fn outbound(input: Outbound<'_>) -> Value {
    let Outbound {
        protocol,
        options: o,
        host,
        port,
        name,
        password,
        username,
        tls,
    } = input;
    let mut v = json!({"type":if protocol=="mixed"{"http"}else{protocol},"tag":name,"server":host,"server_port":port});
    match protocol {
        "vmess" => {
            v["uuid"] = json!(password);
            v["security"] = value(o, "security");
            v["alter_id"] = value(o, "alter_id");
            v["global_padding"] = value(o, "global_padding");
            v["authenticated_length"] = value(o, "authenticated_length");
            v["packet_encoding"] = value(o, "packet_encoding");
        }
        "vless" => {
            v["uuid"] = json!(password);
            v["flow"] = value(o, "flow");
            v["packet_encoding"] = value(o, "packet_encoding");
        }
        "tuic" => {
            v["uuid"] = json!(password);
            v["password"] = json!(password);
        }
        "hysteria" => {
            v["auth_str"] = json!(password);
        }
        "snell" => {
            v["userkey"] = json!(password);
        }
        "socks" | "http" | "mixed" | "naive" => {
            v["username"] = json!(username);
            v["password"] = json!(password);
            if protocol == "socks" {
                v["version"] = json!("5");
            }
        }
        _ => {
            v["password"] = json!(password);
        }
    }
    if let Some(mut tls) = tls {
        // Cronet negotiates its own ALPN/version and rejects these overrides.
        if protocol != "naive" {
            tls_options(&mut tls, o);
        }
        if protocol == "tuic" && tls.get("alpn").is_none() {
            tls["alpn"] = json!(["h3"]);
        }
        v["tls"] = tls;
    }
    common(&mut v, protocol, o, true);
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn protocol_settings_reject_unsafe_or_incompatible_combinations() {
        assert!(
            validate(
                "vless",
                &json!({"transport":"ws","flow":"xtls-rprx-vision"}),
                "self_signed"
            )
            .is_err()
        );
        assert!(
            validate(
                "vless",
                &json!({"transport":"tcp","flow":"xtls-rprx-vision"}),
                "self_signed"
            )
            .is_ok()
        );
        assert!(validate("socks", &json!({}), "self_signed").is_err());
        assert!(validate("tuic", &json!({}), "none").is_err());
        assert!(
            validate(
                "vmess",
                &json!({"certificate_path":"/etc/shadow"}),
                "self_signed"
            )
            .is_err()
        );
        assert!(
            validate(
                "vmess",
                &json!({"transport_headers":{"Host":"safe\r\nInjected: yes"}}),
                "self_signed"
            )
            .is_err()
        );
        assert!(validate("hysteria2", &json!({"obfs":"salamander"}), "self_signed").is_err());
        assert!(
            validate(
                "hysteria2",
                &json!({"obfs":"salamander","obfs_password":"secret"}),
                "self_signed"
            )
            .is_ok()
        );
        assert!(
            validate(
                "vless",
                &json!({"reality_server":"example.com","reality_short_id":"123"}),
                "reality"
            )
            .is_err()
        );
        assert!(
            validate(
                "vless",
                &json!({"reality_server":"example.com","reality_short_id":"1234"}),
                "reality"
            )
            .is_ok()
        );
        assert!(validate("vmess", &json!({"max_early_data":65537}), "self_signed").is_err());
    }
    #[test]
    fn catalog_is_unique_and_defaults_are_valid_for_each_protocol() {
        let mut ids = std::collections::HashSet::new();
        for p in catalog()["protocols"].as_array().unwrap() {
            let p = p["id"].as_str().unwrap();
            assert!(ids.insert(p));
            let mode = if ["socks", "snell", "shadowtls"].contains(&p) {
                "none"
            } else {
                "self_signed"
            };
            let mut defaults = json!({});
            let mut keys = std::collections::HashSet::new();
            for field in fields(p) {
                let key = field["key"].as_str().unwrap();
                assert!(keys.insert(key));
                defaults[key] = field["default"].clone();
            }
            validate(p, &defaults, mode).unwrap();
        }
    }
}
