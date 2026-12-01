//! Client-template helpers for the panel-owned private DoH service.
pub use crate::doh_resolver::{Profile, profile, user_status};
use crate::{Api, bad};
use serde_json::{Value, json};
use std::net::IpAddr;
pub fn configure_json(content: &mut Value, format: &str, direct: &str, doh: &Profile) -> Api<()> {
    let u = reqwest::Url::parse(&doh.url).map_err(|_| bad("私有 DoH 地址无效"))?;
    let host = u.host_str().ok_or_else(|| bad("私有 DoH 域名无效"))?;
    match format {
        "sing-box" => {
            content["dns"] = json!({"servers":[{"type":"local","tag":"doh-bootstrap"},{"type":"https","tag":"private-doh","server":host,"server_port":u.port_or_known_default().unwrap_or(443),"path":u.path(),"domain_resolver":"doh-bootstrap"}],"final":"private-doh","strategy":"prefer_ipv4"});
            content["route"]["default_domain_resolver"] = json!("private-doh");
            if let Some(rules) = content["route"]["rules"].as_array_mut() {
                rules.insert(0, json!({"domain":[host],"outbound":direct}));
            }
        }
        "xray" => {
            content["dns"] = json!({"servers":[doh.url.replacen("https://","https+local://",1)],"queryStrategy":"UseIP","disableFallback":true});
            if let Some(outbounds) = content["outbounds"].as_array_mut() {
                for out in outbounds {
                    out["streamSettings"]["sockopt"]["domainStrategy"] = json!("ForceIP");
                }
            }
        }
        _ => {
            content["dns"] = json!({"enable":true,"ipv6":true,"default-nameserver":["223.5.5.5","119.29.29.29"],"nameserver":[doh.url],"proxy-server-nameserver":[doh.url]});
            if let Some(rules) = content["rules"].as_array_mut() {
                rules.insert(0, json!(format!("DOMAIN,{host},DIRECT")));
            }
        }
    }
    Ok(())
}
pub fn configure_ini(
    mut body: String,
    format: &str,
    addresses: &[&str],
    doh: &Profile,
) -> Api<String> {
    let u = reqwest::Url::parse(&doh.url).map_err(|_| bad("私有 DoH 地址无效"))?;
    let host = u.host_str().ok_or_else(|| bad("私有 DoH 域名无效"))?;
    body = body.replace("[Rule]\n", &format!("[Rule]\nDOMAIN,{host},DIRECT\n"));
    if format == "surfboard" {
        let mut domains: Vec<&str> = addresses
            .iter()
            .copied()
            .filter(|a| a.parse::<IpAddr>().is_err())
            .collect();
        domains.sort();
        domains.dedup();
        let mut entries = String::from("[Host]\n");
        for address in domains {
            if !crate::certificates::host(address) {
                return Err(bad("节点域名无法用于客户端 DNS 配置"));
            }
            entries.push_str(&format!("{address} = server:{}\n", doh.url));
        }
        body = body.replace("[Proxy]\n", &format!("{entries}\n[Proxy]\n"));
    }
    Ok(body)
}
