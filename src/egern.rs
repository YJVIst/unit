//! Egern's native YAML schema. Keep transport capabilities separate from Clash.
use crate::{
    Api, App, bad,
    network::{NodeRow, ss_password},
    private_doh::Profile,
};
use serde_json::{Value, json};

pub fn supported(n: &NodeRow) -> bool {
    match n.protocol.as_str() {
        "shadowsocks" => [
            "2022-blake3-aes-128-gcm",
            "2022-blake3-aes-256-gcm",
            "2022-blake3-chacha20-poly1305",
        ]
        .contains(&n.ss_method.as_str()),
        "anytls" => n.cert_mode != "none",
        _ => false,
    }
}

fn node(s: &App, n: &NodeRow, password: &str) -> Api<Value> {
    if n.protocol == "anytls" {
        let mut value = json!({"name":n.name,"server":n.address,"port":n.connection_port(),"password":password,
            "sni":n.sni,"skip_tls_verify":n.insecure,"udp_relay":true});
        if n.cert_mode == "self_signed" && !n.insecure {
            value["fingerprint_sha256"] = json!(n.cert_sha256);
        }
        return Ok(json!({"anytls":value}));
    }
    let mut value = json!({"name":n.name,"server":n.address,"port":n.connection_port(),"method":n.ss_method,"password":ss_password(s,n,password)?,"udp_relay":false});
    if n.ss_obfs == "http" {
        value["obfs"] = json!("http");
        value["obfs_host"] = json!(if n.ss_host.is_empty() { &n.address } else { &n.ss_host });
        value["obfs_uri"] = json!("/");
    }
    Ok(json!({"shadowsocks":value}))
}

pub fn profile(
    s: &App,
    nodes: &[&NodeRow],
    password: &str,
    tags: &[String],
    proxy: &str,
    auto: &str,
    doh: Option<&Profile>,
) -> Api<Value> {
    let proxies = nodes
        .iter()
        .map(|n| node(s, n, password))
        .collect::<Api<Vec<_>>>()?;
    let mut choices = vec![auto.to_owned()];
    choices.extend_from_slice(tags);
    let dns_url = doh
        .map(|d| d.url.as_str())
        .unwrap_or("https://dns.alidns.com/dns-query");
    let host = reqwest::Url::parse(dns_url)
        .ok()
        .and_then(|u| u.host_str().map(str::to_owned))
        .ok_or_else(|| bad("DNS 地址无效"))?;
    Ok(json!({
        "dns":{"bootstrap":["223.5.5.5","119.29.29.29"],"proxy_nameservers":[dns_url],
            "forward":[{"domain":{"match":host,"value":"bootstrap"}},{"domain_wildcard":{"match":"*","value":dns_url}}]},
        "proxies":proxies,
        "policy_groups":[{"select":{"name":proxy,"policies":choices}}, {"auto_test":{"name":auto,"policies":tags,"interval":300,"tolerance":50}}],
        "rules":[{"domain":{"match":host,"policy":"DIRECT"}},
            {"domain_suffix":{"match":"local","policy":"DIRECT"}},
            {"domain_suffix":{"match":"lan","policy":"DIRECT"}},
            {"ip_cidr":{"match":"127.0.0.0/8","policy":"DIRECT","no_resolve":true}},
            {"ip_cidr":{"match":"10.0.0.0/8","policy":"DIRECT","no_resolve":true}},
            {"ip_cidr":{"match":"172.16.0.0/12","policy":"DIRECT","no_resolve":true}},
            {"ip_cidr":{"match":"192.168.0.0/16","policy":"DIRECT","no_resolve":true}},
            {"ip_cidr6":{"match":"::1/128","policy":"DIRECT","no_resolve":true}},
            {"ip_cidr6":{"match":"fc00::/7","policy":"DIRECT","no_resolve":true}},
            {"domain_suffix":{"match":"cn","policy":"DIRECT"}},
            {"rule_set":{"match":"https://cdn.jsdelivr.net/gh/Repcz/Tool@X/Egern/Rules/ChinaDomain.yaml","policy":"DIRECT","update_interval":86400}},
            {"rule_set":{"match":"https://cdn.jsdelivr.net/gh/Repcz/Tool@X/Egern/Rules/ChinaIP.yaml","policy":"DIRECT","no_resolve":true,"update_interval":86400}},
            {"default":{"policy":proxy}}]
    }))
}
