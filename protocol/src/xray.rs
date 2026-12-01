//! Xray-only extensions. Standard nodes retain the sing-box renderer.
use crate::{Node, nodes as o};
use serde_json::{Value, json};

pub fn enabled(protocol: &str, options: &Value) -> bool {
    matches!(protocol, "vmess" | "vless" | "trojan")
        && (matches!(o::string(options, "transport").as_str(), "xhttp" | "mkcp")
            || (protocol == "vless" && o::string(options, "vless_auth") != "none"))
}
pub fn range(s: &str) -> Option<(u64, u64)> {
    if s.is_empty() || s.len() > 24 {
        return None;
    }
    let mut fields = s.split('-');
    let a = fields.next()?.parse().ok()?;
    let b = fields.next().map(str::parse).transpose().ok()?.unwrap_or(a);
    (fields.next().is_none() && a <= b).then_some((a, b))
}
fn padding(s: &str) -> bool {
    if s.is_empty() {
        return true;
    }
    if s.len() > 256 {
        return false;
    }
    let fields = s.split('.').collect::<Vec<_>>();
    if fields.len() > 9 || fields.len() % 2 == 0 {
        return false;
    }
    fields.iter().enumerate().all(|(i, s)| {
        let parts = s
            .split('-')
            .map(str::parse::<u64>)
            .collect::<Result<Vec<_>, _>>();
        parts.is_ok_and(|v| {
            v.len() == 3
                && v[0] <= 100
                && v[1] <= v[2]
                && v[2] <= if i % 2 == 0 { 16384 } else { 1000 }
                && (i != 0 || (v[0] == 100 && v[1] > 0))
        })
    })
}
pub fn validate(protocol: &str, options: &Value, cert: &str) -> Result<(), String> {
    if !enabled(protocol, options) {
        return Ok(());
    }
    let fail = |s: &str| Err(s.to_owned());
    let transport = o::string(options, "transport");
    for key in [
        "packet_encoding",
        "tls_handshake_timeout",
        "max_early_data",
        "early_data_header_name",
        "global_padding",
        "authenticated_length",
    ] {
        if o::value(options, key) != o::value(&json!({}), key) {
            return fail(&format!(
                "{key} 是 sing-box 专用选项；使用 Xray 扩展前请恢复默认值"
            ));
        }
    }

    if matches!(transport.as_str(), "http" | "quic") {
        return fail("VLESS Encryption 不支持此 sing-box 专用传输组合");
    }
    if o::boolean(options, "multiplex") {
        return fail("Xray 扩展使用 XHTTP Xmux；请关闭 sing-box 复用选项");
    }
    if protocol == "vmess" && o::number(options, "alter_id") != 0 {
        return fail("Xray 不支持旧版 VMess alterId，请使用 0");
    }
    if protocol == "vless" && cert == "none" && o::string(options, "vless_auth") == "none" {
        return fail("Xray VLESS 需要 TLS、REALITY 或 VLESS Encryption");
    }
    if transport == "mkcp" {
        if o::number(options, "kcp_window") < o::number(options, "kcp_mtu") {
            return fail("mKCP 发送窗口不能小于 MTU");
        }
        if o::string(options, "kcp_mask") == "salamander"
            && o::string(options, "kcp_secret").is_empty()
        {
            return fail("Salamander 需要混淆密钥");
        }
        if o::string(options, "kcp_mask") == "mkcp-legacy"
            && o::string(options, "kcp_header") == "dns"
            && !o::string(options, "kcp_secret").is_empty()
            && !o::host(&o::string(options, "kcp_secret"))
        {
            return fail("DNS 包头的值需要填写有效域名");
        }
    }
    if transport == "xhttp" {
        let mode = o::string(options, "xhttp_mode");
        if (o::string(options, "xhttp_method") == "GET"
            || matches!(
                o::string(options, "xhttp_data_placement").as_str(),
                "cookie" | "header"
            ))
            && mode != "packet-up"
        {
            return fail("GET 或请求头/ Cookie 上传仅支持 packet-up 模式");
        }
        if o::value(options, "transport_headers")
            .as_object()
            .is_some_and(|h| h.keys().any(|k| k.eq_ignore_ascii_case("host")))
        {
            return fail("请通过传输 Host 字段配置 Host");
        }
        if range(&o::string(options, "xhttp_xmux_max_concurrency")).is_some_and(|(_, b)| b > 0)
            && range(&o::string(options, "xhttp_xmux_max_connections")).is_some_and(|(_, b)| b > 0)
        {
            return fail("Xmux 最大并发与连接数量只需启用一项");
        }
        for key in [
            "padding_key",
            "padding_header",
            "session_key",
            "sequence_key",
            "data_key",
        ] {
            let value = o::string(options, &format!("xhttp_{key}"));
            if value.len() > 64
                || !value
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
            {
                return fail("XHTTP 参数名仅支持字母、数字、横线和下划线");
            }
        }
        if matches!(
            o::string(options, "xhttp_data_placement").as_str(),
            "header" | "cookie"
        ) || o::string(options, "xhttp_method") == "GET"
        {
            let (_, post) = range(&o::string(options, "xhttp_post_bytes")).ok_or("上传大小无效")?;
            let (_, padding) = range(&o::string(options, "xhttp_padding")).ok_or("填充大小无效")?;
            let limit = match o::number(options, "xhttp_max_header_bytes") {
                0 => 8192,
                v => v,
            };
            if post.max(2048).saturating_mul(2) + padding + 2048 > limit {
                return fail("请求头上传超过服务端请求头容量，请降低上传大小/填充或提高请求头限制");
            }
        }
        let table = o::string(options, "xhttp_session_table");
        if !table.is_empty()
            && ![
                "ALPHABET", "Alphabet", "BASE36", "Base62", "HEX", "alphabet", "base36", "hex",
                "number",
            ]
            .contains(&table.as_str())
        {
            return fail("会话 ID 字符表无效，请选择预定义字符表或留空");
        }
    }
    if !padding(&o::string(options, "vless_server_padding"))
        || !padding(&o::string(options, "vless_client_padding"))
    {
        return fail("VLESS 填充格式无效或超出安全长度/延时范围");
    }
    Ok(())
}
pub fn encryption(options: &Value, server: bool) -> String {
    if o::string(options, "vless_auth") == "none" {
        return "none".into();
    }
    let ticket = if server {
        format!("{}s", o::string(options, "vless_ticket"))
    } else {
        o::string(options, "vless_resumption")
    };
    let padding = o::string(
        options,
        if server {
            "vless_server_padding"
        } else {
            "vless_client_padding"
        },
    );
    format!(
        "mlkem768x25519plus.{}.{}.{}{}",
        o::string(options, "vless_appearance"),
        ticket,
        if padding.is_empty() {
            String::new()
        } else {
            padding + "."
        },
        o::string(
            options,
            if server {
                "vless_private"
            } else {
                "vless_public"
            }
        )
    )
}
pub fn stream(options: &Value, cert: &str, tls: Value) -> Value {
    let typ = o::string(options, "transport");
    let mut v =
        json!({"network":typ,"security":match cert{"none"=>"none","reality"=>"reality",_=>"tls"}});
    if cert != "none" {
        v[if cert == "reality" {
            "realitySettings"
        } else {
            "tlsSettings"
        }] = tls;
    }
    if typ == "xhttp" {
        let mut x = json!({"host":o::string(options,"transport_host"),"path":o::string(options,"transport_path"),"mode":o::string(options,"xhttp_mode"),"headers":o::value(options,"transport_headers")});
        for (key, target) in [
            ("padding", "xPaddingBytes"),
            ("padding_obfs", "xPaddingObfsMode"),
            ("padding_key", "xPaddingKey"),
            ("padding_header", "xPaddingHeader"),
            ("padding_placement", "xPaddingPlacement"),
            ("padding_method", "xPaddingMethod"),
            ("method", "uplinkHTTPMethod"),
            ("session_placement", "sessionIDPlacement"),
            ("session_key", "sessionIDKey"),
            ("session_table", "sessionIDTable"),
            ("session_length", "sessionIDLength"),
            ("sequence_placement", "seqPlacement"),
            ("sequence_key", "seqKey"),
            ("data_placement", "uplinkDataPlacement"),
            ("data_key", "uplinkDataKey"),
            ("chunk_size", "uplinkChunkSize"),
            ("no_grpc_header", "noGRPCHeader"),
            ("no_sse_header", "noSSEHeader"),
            ("post_bytes", "scMaxEachPostBytes"),
            ("post_interval", "scMinPostsIntervalMs"),
            ("buffered_posts", "scMaxBufferedPosts"),
            ("stream_secs", "scStreamUpServerSecs"),
            ("max_header_bytes", "serverMaxHeaderBytes"),
        ] {
            x[target] = o::value(options, &format!("xhttp_{key}"));
        }
        if range(&o::string(options, "xhttp_post_bytes")).is_some_and(|(_, b)| b == 0) {
            x["scMaxEachPostBytes"] = json!(if matches!(
                o::string(options, "xhttp_data_placement").as_str(),
                "header" | "cookie"
            ) || o::string(options, "xhttp_method") == "GET"
            {
                2048
            } else {
                1000000
            });
        }
        let mut xmux = json!({"hKeepAlivePeriod":o::value(options,"xhttp_keepalive")});
        for (key, target) in [
            ("max_concurrency", "maxConcurrency"),
            ("max_connections", "maxConnections"),
            ("reuse_times", "cMaxReuseTimes"),
            ("request_times", "hMaxRequestTimes"),
            ("reusable_secs", "hMaxReusableSecs"),
        ] {
            xmux[target] = o::value(options, &format!("xhttp_xmux_{key}"));
        }
        x["xmux"] = xmux;
        v["xhttpSettings"] = x;
    } else if typ == "mkcp" {
        let mut k = json!({});
        for (key, target) in [
            ("mtu", "mtu"),
            ("tti", "tti"),
            ("up", "uplinkCapacity"),
            ("down", "downlinkCapacity"),
            ("cwnd", "cwndMultiplier"),
            ("window", "maxSendingWindow"),
        ] {
            k[target] = o::value(options, &format!("kcp_{key}"));
        }
        v["kcpSettings"] = k;
        let mask = o::string(options, "kcp_mask");
        if mask != "none" {
            v["finalmask"] = json!({"udp":[{"type":mask,"settings":if mask=="salamander"{json!({"password":o::string(options,"kcp_secret")})}else{json!({"header":o::string(options,"kcp_header"),"value":o::string(options,"kcp_secret")})}}]});
        }
    } else if matches!(typ.as_str(), "ws" | "httpupgrade") {
        let mut headers = o::value(options, "transport_headers");
        let host = o::string(options, "transport_host");
        if !host.is_empty() {
            headers["Host"] = json!(host);
        }
        v[if typ == "ws" {
            "wsSettings"
        } else {
            "httpupgradeSettings"
        }] = json!({"path":o::string(options,"transport_path"),"host":host,"headers":headers});
    } else if typ == "grpc" {
        v["grpcSettings"] = json!({"serviceName":o::string(options,"service_name"),"idle_timeout":o::number(options,"transport_idle_timeout"),"health_check_timeout":o::number(options,"transport_ping_timeout"),"permit_without_stream":o::boolean(options,"permit_without_stream")});
    }
    v
}
pub fn inbound(n: &Node, tls: Value) -> Value {
    let users = n
        .users
        .iter()
        .map(|u| {
            let mut user = json!({"email":o::identity(u.grant_id,n.id,n.multiplier_bps),"level":0});
            user[if n.protocol == "trojan" {
                "password"
            } else {
                "id"
            }] = json!(u.password);
            if n.protocol == "vless" {
                user["flow"] = o::value(&n.protocol_options, "flow");
            }
            user
        })
        .collect::<Vec<_>>();
    let mut settings = json!({"clients":users});
    if n.protocol == "vless" {
        settings["decryption"] = json!(encryption(&n.protocol_options, true));
    }
    json!({"tag":format!("node-{}",n.id),"listen":"0.0.0.0","port":n.port,"protocol":n.protocol,"settings":settings,"streamSettings":stream(&n.protocol_options,&n.cert_mode,tls),"sniffing":{"enabled":true,"destOverride":["http","tls","quic"],"routeOnly":true}})
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn core_selection_and_validation() {
        for p in ["vmess", "vless", "trojan", "anytls", "shadowsocks"] {
            assert!(!enabled(p, &json!({})));
        }
        assert!(enabled("vless", &json!({"transport":"xhttp"})));
        assert!(enabled("vless", &json!({"vless_auth":"mlkem768"})));
        assert!(!enabled("shadowsocks", &json!({"transport":"xhttp"})));
        assert!(validate("vless", &json!({"transport":"xhttp"}), "none").is_err());
        assert!(
            validate(
                "vless",
                &json!({"transport":"xhttp","multiplex":true}),
                "uploaded"
            )
            .is_err()
        );
        assert!(
            validate(
                "vless",
                &json!({"transport":"xhttp","xhttp_method":"GET"}),
                "uploaded"
            )
            .is_err()
        );
        assert!(
            validate(
                "vless",
                &json!({"transport":"xhttp","xhttp_method":"GET","xhttp_mode":"packet-up"}),
                "uploaded"
            )
            .is_ok()
        );
        assert!(padding("100-111-1111.75-0-111.50-0-3333"));
        assert!(!padding("100-1-99999999"));
        assert!(!padding("100-1-2.100-0-2"));
        assert_eq!(range("30-60"), Some((30, 60)));
        assert_eq!(range("60-30"), None);
        assert_eq!(range("1--2"), None);
    }
}
