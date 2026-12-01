//! v2rayNG 2.3.13 / v2rayN 7.25.6: independently selectable full Xray configs.
use crate::{Api, bad, private_doh};
use serde_json::{Value, json};

// Xray reads these categories from the client's geosite.dat and geoip.dat assets.
pub(crate) fn direct_rules(direct: &str) -> [Value; 2] {
    [
        json!({"type":"field","domain":["full:localhost","domain:local","domain:lan","domain:cn","geosite:cn"],"outboundTag":direct}),
        json!({"type":"field","ip":["127.0.0.0/8","10.0.0.0/8","172.16.0.0/12","192.168.0.0/16","169.254.0.0/16","::1/128","fc00::/7","fe80::/10","geoip:cn"],"outboundTag":direct}),
    ]
}

pub fn config(mut proxy: Value, name: &str, doh: Option<&private_doh::Profile>) -> Api<Value> {
    // 2.3.13 reads display metadata from flat settings.address/settings.port.
    // Its bundled Xray accepts these native settings; legacy servers/vnext lose metadata.
    let settings = &proxy["settings"];
    let flat = if let Some(servers) = settings["servers"].as_array() {
        if servers.len() != 1 {
            return Err(bad("v2rayNG 配置必须对应单个节点"));
        }
        servers[0].clone()
    } else if let Some(servers) = settings["vnext"].as_array() {
        if servers.len() != 1 {
            return Err(bad("v2rayNG 配置必须对应单个节点"));
        }
        let server = &servers[0];
        let users = server["users"]
            .as_array()
            .filter(|v| v.len() == 1)
            .ok_or_else(|| bad("v2rayNG 节点凭据无效"))?;
        let mut flat = users[0].clone();
        if !flat.is_object() {
            return Err(bad("v2rayNG 节点凭据无效"));
        }
        flat["address"] = server["address"].clone();
        flat["port"] = server["port"].clone();
        flat
    } else {
        settings.clone()
    };
    if flat["address"].as_str().is_none_or(str::is_empty)
        || flat["port"].as_u64().is_none_or(|v| v == 0 || v > 65535)
    {
        return Err(bad("v2rayNG 节点连接信息无效"));
    }
    proxy["settings"] = flat;
    proxy["tag"] = json!("proxy");
    let mut value = json!({
        "remarks": name,
        "log": {"loglevel":"warning"},
        "inbounds": [{"tag":"socks","listen":"127.0.0.1","port":10808,"protocol":"socks",
            "settings":{"auth":"noauth","udp":true},
            "sniffing":{"enabled":true,"destOverride":["http","tls","quic"],"routeOnly":true}}],
        "outbounds": [proxy],
        "dns": {"servers":["https+local://1.1.1.1/dns-query"],"queryStrategy":"UseIP"},
        "routing": {"domainStrategy":"AsIs","rules":[
            {"type":"field","inboundTag":["socks","tun"],"port":"53","outboundTag":"dns-out"}
        ]}
    });
    value["routing"]["rules"].as_array_mut().unwrap().extend(direct_rules("direct"));
    if let Some(doh) = doh {
        // Apply per-user private DNS to the proxy only, retaining TLS and MPTCP settings.
        private_doh::configure_json(&mut value, "xray", "direct", doh)?;
    }
    value["outbounds"].as_array_mut().unwrap().extend([
        json!({"tag":"dns-out","protocol":"dns"}),
        json!({"tag":"direct","protocol":"freedom"}),
        json!({"tag":"block","protocol":"blackhole"}),
    ]);
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn custom_config_preserves_tls_ws_credentials_and_private_dns() {
        let proxy = json!({"tag":"old","protocol":"shadowsocks","settings":{"servers":[{"address":"node.example","port":443,"method":"2022-blake3-aes-128-gcm","password":"server:user"}]},"streamSettings":{"network":"ws","security":"tls","wsSettings":{"path":"/ss","headers":{"Host":"front.example"}},"tlsSettings":{"serverName":"tls.example","allowInsecure":false,"certificates":[{"usage":"verify","certificate":["test-cert"]}]},"sockopt":{"tcpMptcp":true}}});
        let doh = private_doh::Profile {
            url: "https://doh.example/dns-query/test-token".into(),
        };
        let out = config(proxy.clone(), "节点 · WSS", Some(&doh)).unwrap();
        assert_eq!(out["remarks"], "节点 · WSS");
        assert_eq!(out["inbounds"][0]["port"], 10808);
        assert_eq!(
            out["outbounds"][0]["settings"],
            proxy["settings"]["servers"][0]
        );
        assert_eq!(
            out["outbounds"][0]["streamSettings"]["tlsSettings"],
            proxy["streamSettings"]["tlsSettings"]
        );
        assert_eq!(
            out["outbounds"][0]["streamSettings"]["wsSettings"],
            proxy["streamSettings"]["wsSettings"]
        );
        assert_eq!(
            out["outbounds"][0]["streamSettings"]["sockopt"],
            json!({"tcpMptcp":true,"domainStrategy":"ForceIP"})
        );
        assert_eq!(
            out["dns"]["servers"],
            json!(["https+local://doh.example/dns-query/test-token"])
        );
        assert_eq!(out["dns"]["disableFallback"], true);
        assert!(out["routing"]["rules"].is_array());
    }
    #[test]
    fn flatten_vless_and_reject_ambiguous_accounts() {
        let mut proxy = json!({"protocol":"vless","settings":{"vnext":[{"address":"node.example","port":443,"users":[{"id":"uuid","encryption":"none","flow":"xtls-rprx-vision"}]}]}});
        let out = config(proxy.clone(), "VLESS", None).unwrap();
        assert_eq!(
            out["outbounds"][0]["settings"],
            json!({"address":"node.example","port":443,"id":"uuid","encryption":"none","flow":"xtls-rprx-vision"})
        );
        proxy["settings"]["vnext"][0]["users"] = json!([]);
        assert!(config(proxy, "bad", None).is_err());
        assert!(config(json!({"settings":{"servers":[]}}), "bad", None).is_err());
    }
}
