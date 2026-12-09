//! Client profiles are generated from authorized nodes only, never from a remote converter.
use crate::{
    Api, App, Error, bad,
    network::{NodeRow, ss_password},
};
use axum::http::StatusCode;
use serde_json::{Value, json};
const CLASH_DOMAINS: &str = "https://cdn.jsdelivr.net/gh/Loyalsoldier/clash-rules@release/direct.txt";
const CLASH_IPS: &str = "https://cdn.jsdelivr.net/gh/Loyalsoldier/clash-rules@release/cncidr.txt";
const SURGE_DOMAINS: &str = "https://cdn.jsdelivr.net/gh/Loyalsoldier/surge-rules@release/direct.txt";
const SURGE_IPS: &str = "https://cdn.jsdelivr.net/gh/Loyalsoldier/surge-rules@release/cncidr.txt";
const SING_DOMAINS: &str = "https://cdn.jsdelivr.net/gh/SagerNet/sing-geosite@rule-set/geosite-cn.srs";
const SING_IPS: &str = "https://cdn.jsdelivr.net/gh/SagerNet/sing-geoip@rule-set/geoip-cn.srs";

pub struct Rendered {
    pub body: String,
    pub content_type: &'static str,
    pub excluded: String,
}
// UA chooses serialization only; authorization and subscription firewall checks stay unchanged.
pub fn client_format<'a>(explicit: Option<&'a str>, ua: &str) -> &'a str {
    if let Some(format) = explicit {
        return if format == "v2rayng" { "base64" } else { format };
    }
    let ua = ua.trim_start().to_ascii_lowercase();
    for (product, format) in [
        ("clash meta", "clashmeta"),
        ("clash.meta", "clashmeta"),
        ("clashmeta", "clashmeta"),
        ("clashmetaforandroid", "clashmeta"),
        ("clash verge", "mihomo"),
        ("clash-verge", "mihomo"),
        ("clash-verge-rev", "mihomo"),
        ("clashverge", "mihomo"),
        ("clashvergerev", "mihomo"),
        ("flclash", "mihomo"),
        ("mihomo", "mihomo"),
        ("clashforandroid", "clash"),
        ("clash", "clash"),
        ("sing-box", "sing-box"),
        ("singbox", "sing-box"),
        ("sfa", "sing-box"),
        ("sfi", "sing-box"),
        ("sfm", "sing-box"),
        ("sft", "sing-box"),
        ("v2rayng", "base64"),
        ("v2rayn", "v2rayn"),
        ("xray", "xray"),
        ("xray-core", "xray"),
        ("stash", "stash"),
        ("surge", "surge"),
        ("egern", "egern"),
        ("surfboard", "surfboard"),
    ] {
        if ua
            .strip_prefix(product)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with(['/', ' ', '\t', '(']))
        {
            return format;
        }
    }
    "base64"
}
// Client identifiers are the configured names. Never alter a user's label to
// manufacture uniqueness; ambiguous/unrepresentable profiles fail explicitly.
fn tags(names: impl Iterator<Item = String>, ini: bool, builtin: bool) -> Api<Vec<String>> {
    let mut seen = std::collections::HashSet::new();
    let mut result = Vec::new();
    for name in names {
        if name.is_empty()
            || name
                .chars()
                .any(|c| c.is_control() || (ini && ",=[]#;\\\"".contains(c)))
        {
            return Err(bad("节点名称包含此客户端无法表示的字符，请修改节点名称"));
        }
        if builtin
            && ["DIRECT", "REJECT", "REJECT-DROP", "PASS", "COMPATIBLE"].contains(&name.as_str())
        {
            return Err(bad("节点名称与客户端内置策略重名，请修改节点名称"));
        }
        if !seen.insert(name.clone()) {
            return Err(bad("套餐内存在同名节点，请修改节点名称后重新获取订阅"));
        }
        result.push(name);
    }
    Ok(result)
}
fn group(base: &str, names: &[String]) -> String {
    let mut value = base.to_owned();
    while names.contains(&value) {
        value.push('_');
    }
    value
}
pub(crate) fn scalar(s: &str) -> Api<&str> {
    if s.chars().any(|c| c.is_control() || ",\"\\".contains(c)) {
        return Err(bad("节点配置包含客户端无法安全表示的字符"));
    }
    Ok(s)
}
pub fn render(
    s: &App,
    all: &[NodeRow],
    password: &str,
    user_id: i64,
    format: &str,
    url: &str,
    doh: Option<&crate::private_doh::Profile>,
) -> Api<Rendered> {
    let ini = matches!(format, "surge" | "surfboard");
    if !matches!(
        format,
        "v2rayn"
            | "xray"
            | "sing-box"
            | "clash"
            | "clashmeta"
            | "mihomo"
            | "stash"
            | "surge"
            | "egern"
            | "surfboard"
    ) {
        return Err(bad(
            "支持 v2rayng、v2rayn、xray、sing-box、clash、clashmeta、stash、surge、egern、surfboard、base64",
        ));
    }
    let capability = match format {
        "v2rayn" => "xray",
        "mihomo" => "clashmeta",
        _ => format,
    };
    let nodes: Vec<_> = all
        .iter()
        .filter(|n| {
            crate::node_subscriptions::supported(n, capability)
                && !(matches!(format, "stash" | "surge" | "surfboard")
                    && n.protocol == "shadowsocks"
                    && n.ss_method == "2022-blake3-chacha20-poly1305")
        })
        .collect();
    if nodes.is_empty() {
        return Err(Error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "当前套餐没有此客户端支持的节点".into(),
        ));
    }
    let excluded = (all.len() - nodes.len()).to_string();
    let tags = tags(
        nodes.iter().map(|n| n.name.clone()),
        ini,
        format != "sing-box",
    )?;
    let proxy = group(
        if format == "sing-box" {
            "proxy"
        } else {
            "PROXY"
        },
        &tags,
    );
    let auto = group("AUTO", &tags);
    let fallback = group("FALLBACK", &tags);
    let direct = group("DIRECT", &tags);
    if format == "egern" {
        let content = crate::egern::profile(s, &nodes, password, &tags, &proxy, &auto, doh)?;
        // YAML 1.2 flow values use JSON quoting; no untrusted text is interpolated as YAML syntax.
        let body = content.as_object().unwrap().iter().map(|(key, value)|
            format!("{}: {}\n", serde_json::to_string(key).unwrap(), serde_json::to_string(value).unwrap())
        ).collect::<String>();
        return Ok(Rendered { body, content_type: "application/yaml; charset=utf-8", excluded });
    }
    if ini {
        let mut body = format!(
            "#!MANAGED-CONFIG {url} interval=21600 strict=false\n# Astriva · {format} · excluded incompatible nodes: {excluded}\n[General]\nloglevel = notify\nallow-wifi-access = false\ndns-server = 223.5.5.5, 119.29.29.29\n"
        );
        if format == "surge" {
            if let Some(doh) = doh {
                body.push_str(&format!("encrypted-dns-server = {}\n", doh.url));
            } else {
                body.push_str("encrypted-dns-server = https://dns.alidns.com/dns-query\n");
            }
        }
        body.push_str("skip-proxy = 127.0.0.0/8, 10.0.0.0/8, 172.16.0.0/12, 192.168.0.0/16, localhost, *.local\n\n[Proxy]\n");
        for (n, tag) in nodes.iter().zip(&tags) {
            let host = scalar(&n.address)?;
            if astriva_protocol::nodes::supported(&n.protocol) {
                body.push_str(&crate::node_subscriptions::ini(s, n, password, user_id)?);
            } else if n.protocol == "shadowsocks" {
                body.push_str(&format!(
                    "{tag} = ss, {host}, {}, encrypt-method={}, password={}, udp-relay=false",
                    n.connection_port(),
                    scalar(&n.ss_method)?,
                    scalar(&ss_password(s, n, password)?)?
                ));
                if n.ss_obfs == "http" {
                    body.push_str(&format!(", obfs=http, obfs-host={}", scalar(&n.ss_host)?));
                }
            } else {
                body.push_str(&format!(
                    "{tag} = anytls, {host}, {}, password={}, sni={}, skip-cert-verify={}",
                    n.connection_port(),
                    scalar(password)?,
                    scalar(&n.sni)?,
                    n.insecure
                ));
                if n.cert_mode == "self_signed" && !n.insecure {
                    body.push_str(&format!(
                        ", server-cert-fingerprint-sha256={}",
                        scalar(&n.cert_sha256)?
                    ));
                }
            }
            body.push('\n');
        }
        let list = tags.join(", ");
        body.push_str(&format!("\n[Proxy Group]\n{proxy} = select, {auto}, {fallback}, {list}\n{auto} = url-test, {list}, url=http://www.gstatic.com/generate_204, interval=300, tolerance=50\n{fallback} = fallback, {list}, url=http://www.gstatic.com/generate_204, interval=300\n\n[Rule]\nDOMAIN-SUFFIX,local,DIRECT\nDOMAIN-SUFFIX,lan,DIRECT\nIP-CIDR,127.0.0.0/8,DIRECT,no-resolve\nIP-CIDR,10.0.0.0/8,DIRECT,no-resolve\nIP-CIDR,172.16.0.0/12,DIRECT,no-resolve\nIP-CIDR,192.168.0.0/16,DIRECT,no-resolve\nIP-CIDR6,::1/128,DIRECT,no-resolve\nIP-CIDR6,fc00::/7,DIRECT,no-resolve\nDOMAIN-SUFFIX,cn,DIRECT\nDOMAIN-SET,{SURGE_DOMAINS},DIRECT,update-interval=86400\nRULE-SET,{SURGE_IPS},DIRECT,no-resolve,update-interval=86400\nFINAL,{proxy}\n"));
        if let Some(doh) = doh {
            body = crate::private_doh::configure_ini(
                body,
                format,
                &nodes.iter().map(|n| n.address.as_str()).collect::<Vec<_>>(),
                doh,
            )?;
        }
        return Ok(Rendered {
            body,
            content_type: "text/plain; charset=utf-8",
            excluded,
        });
    }
    if format == "v2rayn" {
        let configs = nodes
            .iter()
            .map(|n| {
                crate::v2rayng::config(
                    crate::node_subscriptions::xray(s, n, password)?,
                    &n.name,
                    doh,
                )
            })
            .collect::<Api<Vec<_>>>()?;
        return Ok(Rendered {
            body: serde_json::to_string_pretty(&configs).unwrap(),
            content_type: "application/json; charset=utf-8",
            excluded,
        });
    }
    let mut content: Value = if format == "xray" {
        let outbounds = nodes
            .iter()
            .map(|n| crate::node_subscriptions::xray(s, n, password))
            .collect::<Api<Vec<_>>>()?;
        json!({"log":{"loglevel":"warning"},"inbounds":[{"tag":"local","listen":"127.0.0.1","port":1080,"protocol":"socks","settings":{"auth":"noauth","udp":true}}],"outbounds":outbounds})
    } else if format == "sing-box" {
        let mut choices = vec![auto.clone()];
        choices.extend(tags.clone());
        let mut outbounds =
            vec![json!({"type":"selector","tag":proxy,"outbounds":choices,"default":auto})];
        for (n, tag) in nodes.iter().zip(&tags) {
            let aux = group(&format!("astriva-shadowtls-{}", n.id), &tags);
            outbounds.extend(sing_node(s, n, password, user_id, tag, &aux)?);
        }
        outbounds.push(json!({"type":"urltest","tag":auto,"outbounds":tags,"url":"http://www.gstatic.com/generate_204","interval":"5m","tolerance":50}));
        outbounds.push(json!({"type":"direct","tag":direct}));
        // Fetch rule files before the selected node or its private resolver is available.
        let downloader = group("rule-download", &tags);
        let bootstrap = if doh.is_some() { "doh-bootstrap" } else { "local" };
        outbounds.push(json!({"type":"direct","tag":downloader,"domain_resolver":bootstrap}));
        json!({"log":{"level":"warn","timestamp":true},"dns":{"servers":[{"type":"local","tag":"local"},{"type":"https","tag":"remote","server":"1.1.1.1","path":"/dns-query","detour":proxy}],"final":"remote","strategy":"prefer_ipv4"},"inbounds":[{"type":"mixed","tag":"mixed-in","listen":"127.0.0.1","listen_port":1080}],"outbounds":outbounds,
            "experimental":{"cache_file":{"enabled":true}},
            "route":{
                "default_domain_resolver":"local",
                "rule_set":[
                    {"tag":"cn-domains","type":"remote","format":"binary","url":SING_DOMAINS,"download_detour":downloader,"update_interval":"1d"},
                    {"tag":"cn-ips","type":"remote","format":"binary","url":SING_IPS,"download_detour":downloader,"update_interval":"1d"}
                ],
                "rules":[{"action":"sniff"},{"protocol":"dns","action":"hijack-dns"},{"ip_is_private":true,"outbound":direct},
                    {"domain_suffix":[".local",".lan",".cn"],"outbound":direct},
                    {"rule_set":["cn-domains","cn-ips"],"outbound":direct}],
                "final":proxy
            }})
    } else {
        let mut proxies = Vec::new();
        for (n, tag) in nodes.iter().zip(&tags) {
            let p = if astriva_protocol::nodes::supported(&n.protocol) {
                crate::node_subscriptions::clash(s, n, password, user_id, format)?
            } else if n.protocol == "shadowsocks" {
                let mut p = json!({"name":tag,"type":"ss","server":n.address,"port":n.connection_port(),"cipher":n.ss_method,"password":ss_password(s,n,password)?,"udp":false});
                if n.ss_obfs == "http" {
                    p["plugin"] = json!("obfs");
                    p["plugin-opts"] = json!({"mode":"http","host":n.ss_host});
                }
                p
            } else {
                let mut p = json!({"name":tag,"type":"anytls","server":n.address,"port":n.connection_port(),"password":password,"sni":n.sni,"skip-cert-verify":n.insecure,"udp":true});
                if n.cert_mode == "self_signed" && !n.insecure {
                    p[if format == "stash" {
                        "server-cert-fingerprint"
                    } else {
                        "fingerprint"
                    }] = json!(n.cert_sha256);
                }
                p
            };
            proxies.push(p);
        }
        let mut choices = vec![auto.clone(), fallback.clone()];
        choices.extend(tags.clone());
        json!({"mixed-port":1080,"allow-lan":false,"bind-address":"127.0.0.1","mode":"rule","log-level":"warning","dns":{"enable":true,"ipv6":true,"default-nameserver":["223.5.5.5","119.29.29.29"],"nameserver":["https://dns.alidns.com/dns-query","https://doh.pub/dns-query"]},"proxies":proxies,"proxy-groups":[{"name":proxy,"type":"select","proxies":choices},{"name":auto,"type":"url-test","proxies":tags,"url":"http://www.gstatic.com/generate_204","interval":300,"tolerance":50},{"name":fallback,"type":"fallback","proxies":tags,"url":"http://www.gstatic.com/generate_204","interval":300}],"rule-providers":{
            "cn-domains":{"type":"http","behavior":"domain","url":CLASH_DOMAINS,"path":"./ruleset/astriva-cn-domains.yaml","interval":86400},
            "cn-ips":{"type":"http","behavior":"ipcidr","url":CLASH_IPS,"path":"./ruleset/astriva-cn-ips.yaml","interval":86400}
        },"rules":["DOMAIN-SUFFIX,local,DIRECT","DOMAIN-SUFFIX,lan,DIRECT","IP-CIDR,127.0.0.0/8,DIRECT,no-resolve","IP-CIDR,10.0.0.0/8,DIRECT,no-resolve","IP-CIDR,172.16.0.0/12,DIRECT,no-resolve","IP-CIDR,192.168.0.0/16,DIRECT,no-resolve","IP-CIDR6,::1/128,DIRECT,no-resolve","IP-CIDR6,fc00::/7,DIRECT,no-resolve","DOMAIN-SUFFIX,cn,DIRECT","RULE-SET,cn-domains,DIRECT","RULE-SET,cn-ips,DIRECT,no-resolve",format!("MATCH,{proxy}")]})
    };
    if let Some(doh) = doh {
        crate::private_doh::configure_json(&mut content, format, &direct, doh)?;
    }
    if format == "xray" {
        // The first authorized proxy is Xray's default outbound.
        content["outbounds"].as_array_mut().unwrap().push(json!({"tag":direct,"protocol":"freedom"}));
        content["routing"] = json!({"domainStrategy":"AsIs","rules":crate::v2rayng::direct_rules(&direct)});
    }
    Ok(Rendered {
        body: serde_json::to_string_pretty(&content).unwrap(),
        content_type: "application/json; charset=utf-8",
        excluded,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn subscription_client_format_selection() {
        assert_eq!(client_format(None, "Surge/3500 CFNetwork/1400"), "surge");
        assert_eq!(client_format(None, "Egern/2.0"), "egern");
        assert_eq!(client_format(None, " EGERN"), "egern");
        for (ua, expected) in [
            ("Mozilla/5.0", "base64"), ("", "base64"), ("not-surge/1", "base64"),
            ("Clash-Verge/v2", "mihomo"), ("Clash.Meta/v1.18", "clashmeta"),
            ("Clash/1", "clash"), ("Mihomo/1", "mihomo"), ("SFI/1", "sing-box"),
            ("sing-box/1.12", "sing-box"), ("v2rayNG/1.10", "base64"),
            ("v2rayN/7", "v2rayn"), ("Xray/25", "xray"), ("Stash/3", "stash"),
            ("Surfboard/2", "surfboard"), ("v2rayNext/1", "base64"),
        ] {
            assert_eq!(client_format(None, ua), expected, "{ua}");
        }
        assert_eq!(client_format(Some("base64"), "Surge/1"), "base64");
        assert_eq!(client_format(Some("v2rayng"), "v2rayNG/2.3.13"), "base64");
        assert_eq!(client_format(Some("xray"), "v2rayNG/2.3.13"), "xray");
        assert_eq!(client_format(Some("xray"), "Egern/1"), "xray");
        assert_eq!(client_format(Some("invalid"), "Egern/1"), "invalid");
    }
    #[test]
    fn labels_are_exact_and_collisions_are_explicit() {
        let originals = vec!["AnyTLS 01 · ACME".into(), "节点·1".into(), "AUTO".into()];
        assert_eq!(
            tags(originals.clone().into_iter(), true, true).unwrap(),
            originals
        );
        assert_eq!(group("AUTO", &originals), "AUTO_");
        assert!(tags(vec!["同名".into(), "同名".into()].into_iter(), false, false).is_err());
        assert!(tags(vec!["a,b".into()].into_iter(), true, true).is_err());
        assert!(tags(vec!["DIRECT".into()].into_iter(), false, true).is_err());
        assert_eq!(
            group("DIRECT", &["DIRECT".into(), "DIRECT_".into()]),
            "DIRECT__"
        );
    }
}

pub(crate) fn sing_node(s: &App, n: &NodeRow, password: &str, user_id: i64, tag: &str, aux: &str) -> Api<Vec<Value>> {
    if astriva_protocol::nodes::supported(&n.protocol) {
        return crate::node_subscriptions::singbox(s, n, password, user_id, aux);
    }
    let outbound = match n.protocol.as_str() {
        "shadowsocks" => {
            let mut out = json!({"type":"shadowsocks","tag":tag,"server":n.address,"server_port":n.connection_port(),"method":n.ss_method,"password":ss_password(s,n,password)?,"network":"tcp"});
            if n.ss_obfs == "http" {
                out["plugin"] = json!("obfs-local");
                out["plugin_opts"] = json!(format!("obfs=http;obfs-host={}", n.ss_host));
            }
            out
        }
        "anytls" => {
            let mut tls = json!({"enabled":true,"server_name":n.sni,"insecure":n.insecure});
            if n.cert_mode == "self_signed" && !n.insecure {
                tls["certificate"] = json!(n.certificate.lines().collect::<Vec<_>>());
            }
            json!({"type":"anytls","tag":tag,"server":n.address,"server_port":n.connection_port(),"password":password,"tls":tls})
        }
        _ => return Err(bad("不支持的节点协议")),
    };
    Ok(vec![outbound])
}
