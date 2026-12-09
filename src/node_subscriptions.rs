//! Native serializers; unsupported client combinations are excluded explicitly.
use crate::{Api, App, bad, network::NodeRow, node_options};
use serde_json::{Value, json};
use astriva_protocol::nodes as o;

pub fn supported(n: &NodeRow, format: &str) -> bool {
    if format == "egern" {
        return crate::egern::supported(n);
    }
    if format == "xray" {
        return matches!(n.protocol.as_str(), "vmess" | "vless" | "trojan")
            && !matches!(
                o::string(&n.protocol_options, "transport").as_str(),
                "http" | "quic"
            )
            && !o::boolean(&n.protocol_options, "multiplex")
            && !(n.protocol == "vmess" && o::number(&n.protocol_options, "alter_id") > 0)
            && !(n.protocol == "vless"
                && n.cert_mode == "none"
                && o::string(&n.protocol_options, "vless_auth") == "none");
    }
    if astriva_protocol::xray::enabled(&n.protocol, &n.protocol_options) {
        // URI clients can represent VLESS/Trojan XHTTP and VLESS Encryption.
        // mKCP's full tuning and VMess extension settings require native JSON.
        return o::string(&n.protocol_options, "tls_min").is_empty()
            && o::string(&n.protocol_options, "tls_max").is_empty()
            && (o::string(&n.protocol_options, "transport") == "xhttp"
                || (o::value(&n.protocol_options, "transport_headers")
                    .as_object()
                    .is_none_or(|h| h.is_empty())
                    && o::number(&n.protocol_options, "transport_idle_timeout") == 0
                    && o::number(&n.protocol_options, "transport_ping_timeout") == 0
                    && !o::boolean(&n.protocol_options, "permit_without_stream")))
            && matches!(format, "base64" | "general")
            && matches!(n.protocol.as_str(), "vless" | "trojan")
            && o::string(&n.protocol_options, "transport") != "mkcp"
            && !(n.cert_mode == "self_signed" && !n.insecure);
    }
    if matches!(n.protocol.as_str(), "anytls" | "shadowsocks") {
        return true;
    }
    if format == "sing-box" {
        return o::supported(&n.protocol);
    }
    let p = n.protocol.as_str();
    let v = &n.protocol_options;
    let t = o::string(v, "transport");
    if o::boolean(v, "udp_over_tcp") {
        return false;
    }
    if ["base64", "general"].contains(&format) {
        if n.cert_mode == "self_signed" && !n.insecure {
            return false;
        }

        if ["vmess", "vless", "trojan"].contains(&p)
            && (o::value(v, "transport_headers")
                .as_object()
                .is_some_and(|h| !h.is_empty())
                || o::number(v, "max_early_data") > 0
                || (t == "http" && o::string(v, "http_method") != "PUT"))
        {
            return false;
        }
        return !["snell", "shadowtls"].contains(&p) && !(p == "vmess" && t == "quic");
    }
    if ["surge", "surfboard"].contains(&format) {
        return ["socks", "http", "mixed"].contains(&p)
            || (p == "trojan"
                && t == "tcp"
                && !["none", "reality"].contains(&n.cert_mode.as_str()));
    }
    if p == "naive"
        || p == "snell"
        || t == "quic"
        || (["vless", "trojan"].contains(&p) && t == "http")
        || (p == "trojan" && n.cert_mode == "none")
    {
        return false;
    }
    if t == "http"
        && (n.cert_mode == "none" || o::string(v, "http_method") != "PUT")
        && ["vmess", "vless", "trojan"].contains(&p)
    {
        return false;
    }
    if format == "stash" && (p == "shadowtls" || n.cert_mode == "reality" || t == "httpupgrade") {
        return false;
    }
    if p == "hysteria2" && o::string(v, "obfs") == "gecko" {
        return false;
    }
    if p == "tuic" && o::boolean(v, "udp_over_stream") {
        return false;
    }
    true
}
fn tls(n: &NodeRow, v: &Value) -> Option<Value> {
    if n.cert_mode == "none" {
        return None;
    }
    let mut tls = json!({"enabled":true,"server_name":n.sni,"insecure":n.insecure});
    if ["vmess", "vless", "trojan"].contains(&n.protocol.as_str())
        && o::string(v, "transport") != "quic"
    {
        tls["utls"] = json!({"enabled":true,"fingerprint":o::string(v,"fingerprint")});
    }
    if n.cert_mode == "self_signed" && !n.insecure {
        tls["certificate"] = json!(n.certificate.lines().collect::<Vec<_>>());
    }
    if n.cert_mode == "reality" {
        tls["reality"] = json!({"enabled":true,"public_key":o::string(v,"reality_public_key"),"short_id":o::string(v,"reality_short_id")});
        tls["utls"] = json!({"enabled":true,"fingerprint":o::string(v,"fingerprint")});
    }
    Some(tls)
}
pub fn singbox(
    s: &App,
    n: &NodeRow,
    password: &str,
    user_id: i64,
    aux_tag: &str,
) -> Api<Vec<Value>> {
    let v = node_options::decrypt(s, &n.protocol, &n.protocol_options)?;
    if n.protocol == "shadowtls" {
        let method = o::string(&v, "inner_method");
        let pass = format!(
            "{}:{}",
            o::string(&v, "inner_key"),
            o::ss_key(password, &method)
        );
        return Ok(vec![
            json!({"type":"shadowsocks","tag":n.name,"server":n.address,"server_port":n.connection_port(),"method":method,"password":pass,"network":"tcp","detour":aux_tag}),
            json!({"type":"shadowtls","tag":aux_tag,"server":n.address,"server_port":n.connection_port(),"version":3,"password":password,"tls":{"enabled":true,"server_name":o::string(&v,"handshake_server"),"utls":{"enabled":true,"fingerprint":o::string(&v,"fingerprint")}}}),
        ]);
    }
    Ok(vec![o::outbound(o::Outbound {
        protocol: &n.protocol,
        options: &v,
        host: &n.address,
        port: n.connection_port() as u16,
        name: &n.name,
        password,
        username: &o::username(user_id),
        tls: tls(n, &v),
    })])
}
pub fn clash(s: &App, n: &NodeRow, password: &str, user_id: i64, format: &str) -> Api<Value> {
    let v = node_options::decrypt(s, &n.protocol, &n.protocol_options)?;
    let p = n.protocol.as_str();
    let mut out = json!({"name":n.name,"type":match p{"socks"=>"socks5","mixed"=>"http","shadowtls"=>"ss",_=>p},"server":n.address,"port":n.connection_port(),"udp":!["http","mixed","shadowtls"].contains(&p)});
    if n.cert_mode != "none" {
        out["tls"] = json!(true);
        out["sni"] = json!(n.sni);
        out["servername"] = json!(n.sni);
        out["skip-cert-verify"] = json!(n.insecure);
        if ["vmess", "vless", "trojan"].contains(&p) {
            out["client-fingerprint"] = o::value(&v, "fingerprint");
        }
        if n.cert_mode == "self_signed" && !n.insecure {
            out[if format == "stash" {
                "server-cert-fingerprint"
            } else {
                "fingerprint"
            }] = json!(n.cert_sha256);
        }
        let alpn = o::string(&v, "alpn");
        if !alpn.is_empty() {
            out["alpn"] = json!(alpn.split(',').map(str::trim).collect::<Vec<_>>());
        }
        if n.cert_mode == "reality" {
            out["reality-opts"] = json!({"public-key":o::string(&v,"reality_public_key"),"short-id":o::string(&v,"reality_short_id")});
            out["client-fingerprint"] = o::value(&v, "fingerprint");
        }
    }
    match p {
        "vmess" => {
            out["uuid"] = json!(password);
            out["alterId"] = o::value(&v, "alter_id");
            out["cipher"] = o::value(&v, "security");
            out["global-padding"] = o::value(&v, "global_padding");
            out["authenticated-length"] = o::value(&v, "authenticated_length");
        }
        "vless" => {
            out["uuid"] = json!(password);
            out["flow"] = o::value(&v, "flow");
        }
        "hysteria" => {
            out["auth-str"] = json!(password);
            out["up"] = o::value(&v, "up_mbps");
            out["down"] = o::value(&v, "down_mbps");
            out["obfs"] = o::value(&v, "obfs_password");
        }
        "hysteria2" => {
            out["password"] = json!(password);
            out["up"] = o::value(&v, "up_mbps");
            out["down"] = o::value(&v, "down_mbps");
            if o::string(&v, "obfs") != "none" {
                out["obfs"] = o::value(&v, "obfs");
                out["obfs-password"] = o::value(&v, "obfs_password");
            }
        }
        "tuic" => {
            if o::string(&v, "alpn").is_empty() {
                out["alpn"] = json!(["h3"]);
            }
            out["uuid"] = json!(password);
            out["password"] = json!(password);
            out["congestion-controller"] = o::value(&v, "congestion_control");
            out["udp-relay-mode"] = o::value(&v, "udp_relay_mode");
            out["reduce-rtt"] = o::value(&v, "zero_rtt_handshake");
            out["heartbeat-interval"] = json!(o::number(&v, "heartbeat") * 1000);
        }
        "socks" | "http" | "mixed" => {
            out["username"] = json!(o::username(user_id));
            out["password"] = json!(password);
        }
        "shadowtls" => {
            let method = o::string(&v, "inner_method");
            out["cipher"] = json!(method);
            out["password"] = json!(format!(
                "{}:{}",
                o::string(&v, "inner_key"),
                o::ss_key(password, &method)
            ));
            out["plugin"] = json!("shadow-tls");
            out["plugin-opts"] =
                json!({"host":o::string(&v,"handshake_server"),"password":password,"version":3});
            out["client-fingerprint"] = o::value(&v, "fingerprint");
        }
        _ => {
            out["password"] = json!(password);
        }
    }
    if ["vmess", "vless"].contains(&p) {
        out["packet-encoding"] = o::value(&v, "packet_encoding");
    }
    if ["vmess", "vless", "trojan"].contains(&p) {
        let t = o::string(&v, "transport");
        out["network"] = json!(match t.as_str() {
            "http" => "h2",
            "httpupgrade" => "ws",
            _ => t.as_str(),
        });
        if ["ws", "httpupgrade"].contains(&t.as_str()) {
            let mut headers = o::value(&v, "transport_headers");
            let host = o::string(&v, "transport_host");
            if !host.is_empty() {
                headers["Host"] = json!(host);
            }
            out["ws-opts"] = json!({"path":o::string(&v,"transport_path"),"headers":headers,"max-early-data":o::number(&v,"max_early_data"),"early-data-header-name":o::string(&v,"early_data_header_name"),"v2ray-http-upgrade":t=="httpupgrade"});
        }
        if t == "http" {
            out["h2-opts"] = json!({"path":o::string(&v,"transport_path"),"host":[o::string(&v,"transport_host")]});
        }
        if t == "grpc" {
            out["grpc-opts"] = json!({"grpc-service-name":o::string(&v,"service_name")});
        }
        if o::boolean(&v, "multiplex") {
            out["smux"] = json!({"enabled":true,"protocol":o::string(&v,"multiplex_protocol"),"max-connections":o::number(&v,"multiplex_connections"),"padding":o::boolean(&v,"multiplex_padding")});
        }
    }
    Ok(out)
}
pub fn ini(s: &App, n: &NodeRow, password: &str, user_id: i64) -> Api<String> {
    // Only representable TCP combinations reach this function.
    let mut v = if n.protocol == "trojan" {
        format!(
            "{} = trojan, {}, {}, password={password}",
            n.name,
            super::subscriptions::scalar(&n.address)?,
            n.connection_port()
        )
    } else {
        format!(
            "{} = {}, {}, {}, username={}, password={password}",
            n.name,
            if n.protocol == "socks" {
                "socks5"
            } else {
                "http"
            },
            super::subscriptions::scalar(&n.address)?,
            n.connection_port(),
            o::username(user_id)
        )
    };
    if n.cert_mode != "none" {
        if n.protocol != "trojan" {
            v.push_str(", tls=true");
        }
        v.push_str(&format!(
            ", sni={}, skip-cert-verify={}",
            super::subscriptions::scalar(&n.sni)?,
            n.insecure
        ));
        if n.cert_mode == "self_signed" && !n.insecure {
            v.push_str(&format!(
                ", server-cert-fingerprint-sha256={}",
                n.cert_sha256
            ));
        }
    }
    let _ = s;
    Ok(v)
}
pub fn uri(s: &App, n: &NodeRow, password: &str, user_id: i64) -> Api<String> {
    use base64::{Engine, engine::general_purpose::STANDARD};
    let v = node_options::decrypt(s, &n.protocol, &n.protocol_options)?;
    let p = n.protocol.as_str();
    let transport = o::string(&v, "transport");
    if p == "vmess" {
        let j = json!({"v":"2","ps":n.name,"add":n.address,"port":n.connection_port().to_string(),"id":password,"aid":o::number(&v,"alter_id").to_string(),"scy":o::string(&v,"security"),"net":if transport=="http"{"h2"}else{&transport},"type":"none","host":o::string(&v,"transport_host"),"path":if transport=="grpc"{o::string(&v,"service_name")}else{o::string(&v,"transport_path")},"tls":if n.cert_mode=="none"{""}else{"tls"},"sni":n.sni,"allowInsecure":n.insecure,"alpn":o::string(&v,"alpn")});
        return Ok(format!("vmess://{}", STANDARD.encode(j.to_string())));
    }
    let scheme = match p {
        "socks" => "socks5",
        "mixed" | "http" => {
            if n.cert_mode == "none" {
                "http"
            } else {
                "https"
            }
        }
        "naive" => {
            if o::boolean(&v, "naive_quic") {
                "naive+quic"
            } else {
                "naive+https"
            }
        }
        _ => p,
    };
    let host = if n.address.contains(':') {
        format!("[{}]", n.address)
    } else {
        n.address.clone()
    };
    let mut uri = url::Url::parse(&format!("{scheme}://{host}:{}/", n.connection_port()))
        .map_err(|_| bad("节点地址无效"))?;
    let user = if ["socks", "http", "mixed", "naive"].contains(&p) {
        o::username(user_id)
    } else {
        password.to_owned()
    };
    uri.set_username(&user).map_err(|_| bad("节点凭据无效"))?;
    if ["socks", "http", "mixed", "naive", "tuic"].contains(&p) {
        uri.set_password(Some(password))
            .map_err(|_| bad("节点凭据无效"))?;
    }
    {
        let mut q = uri.query_pairs_mut();
        if n.cert_mode != "none" {
            q.append_pair("sni", &n.sni)
                .append_pair("insecure", if n.insecure { "1" } else { "0" })
                .append_pair("allowInsecure", if n.insecure { "1" } else { "0" });
            let alpn = o::string(&v, "alpn");
            if !alpn.is_empty() {
                q.append_pair("alpn", &alpn);
            }
        }
        if ["vless", "trojan"].contains(&p) {
            q.append_pair(
                "security",
                if n.cert_mode == "none" {
                    "none"
                } else if n.cert_mode == "reality" {
                    "reality"
                } else {
                    "tls"
                },
            )
            .append_pair(
                "type",
                if transport == "http" {
                    "http"
                } else {
                    &transport
                },
            );
            if p == "vless" {
                q.append_pair("encryption", &astriva_protocol::xray::encryption(&v, false))
                    .append_pair("flow", &o::string(&v, "flow"));
            }
            if ["ws", "http", "httpupgrade", "xhttp"].contains(&transport.as_str()) {
                q.append_pair("host", &o::string(&v, "transport_host"))
                    .append_pair("path", &o::string(&v, "transport_path"));
            }
            if transport == "xhttp" {
                let stream = astriva_protocol::xray::stream(&v, "none", json!({}));
                let mut extra = stream["xhttpSettings"].clone();
                for key in ["host", "path", "mode"] {
                    extra.as_object_mut().unwrap().remove(key);
                }
                q.append_pair("mode", &o::string(&v, "xhttp_mode"))
                    .append_pair("extra", &extra.to_string());
            }
            if transport == "grpc" {
                q.append_pair("serviceName", &o::string(&v, "service_name"));
            }
            if n.cert_mode == "reality" {
                q.append_pair("pbk", &o::string(&v, "reality_public_key"))
                    .append_pair("sid", &o::string(&v, "reality_short_id"))
                    .append_pair("fp", &o::string(&v, "fingerprint"));
            }
        }
        if p == "hysteria" {
            q.append_pair("auth", password)
                .append_pair("upmbps", &o::number(&v, "up_mbps").to_string())
                .append_pair("downmbps", &o::number(&v, "down_mbps").to_string())
                .append_pair("obfsParam", &o::string(&v, "obfs_password"));
        }
        if p == "hysteria2" && o::string(&v, "obfs") != "none" {
            q.append_pair("obfs", &o::string(&v, "obfs"))
                .append_pair("obfs-password", &o::string(&v, "obfs_password"));
        }
        if p == "tuic" {
            q.append_pair("congestion_control", &o::string(&v, "congestion_control"))
                .append_pair("udp_relay_mode", &o::string(&v, "udp_relay_mode"));
        }
    }
    uri.set_fragment(Some(&n.name));
    Ok(uri.to_string())
}

pub fn xray(s: &App, n: &NodeRow, password: &str) -> Api<Value> {
    let v = node_options::decrypt(s, &n.protocol, &n.protocol_options)?;
    let mut tls = json!({"serverName":n.sni,"allowInsecure":n.insecure,"fingerprint":o::string(&v,"fingerprint")});
    for (key, target) in [("tls_min", "minVersion"), ("tls_max", "maxVersion")] {
        let value = o::string(&v, key);
        if !value.is_empty() {
            tls[target] = json!(value);
        }
    }
    let alpn = o::string(&v, "alpn");
    if !alpn.is_empty() {
        tls["alpn"] = json!(alpn.split(',').map(str::trim).collect::<Vec<_>>());
    }
    if n.cert_mode == "reality" {
        tls = json!({"serverName":n.sni,"fingerprint":o::string(&v,"fingerprint"),"password":o::string(&v,"reality_public_key"),"shortId":o::string(&v,"reality_short_id")});
    }
    if n.cert_mode == "self_signed" && !n.insecure {
        tls["disableSystemRoot"] = json!(true);
        tls["certificates"] =
            json!([{"certificate":n.certificate.lines().collect::<Vec<_>>(),"usage":"verify"}]);
    }
    let mut account = json!({"id":password});
    if n.protocol == "vless" {
        account["encryption"] = json!(astriva_protocol::xray::encryption(&v, false));
        account["flow"] = o::value(&v, "flow");
    }
    if n.protocol == "vmess" {
        account["security"] = o::value(&v, "security");
    }
    let settings = if n.protocol == "trojan" {
        json!({"servers":[{"address":n.address,"port":n.connection_port(),"password":password}]})
    } else {
        json!({"vnext":[{"address":n.address,"port":n.connection_port(),"users":[account]}]})
    };
    Ok(
        json!({"tag":n.name,"protocol":n.protocol,"settings":settings,"streamSettings":astriva_protocol::xray::stream(&v,&n.cert_mode,tls)}),
    )
}
