use anyhow::{Result as Api, anyhow};
use ipnet::IpNet;
use serde::{Deserialize, Serialize};
use std::net::IpAddr;
fn bad(s: &str) -> anyhow::Error {
    anyhow!("{s}")
}
pub fn normalize(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V6(v) => v.to_ipv4_mapped().map(IpAddr::V4).unwrap_or(ip),
        _ => ip,
    }
}
pub fn network(value: &str) -> Api<IpNet> {
    if let Ok(ip) = value.parse::<IpAddr>() {
        return Ok(IpNet::from(normalize(ip)));
    }
    let net: IpNet = value
        .parse()
        .map_err(|_| bad("IP 规则需要有效的 IPv4、IPv6 或 CIDR 网段"))?;
    // A mapped prefix is normalized with the same identity as incoming IPv4.
    if let IpNet::V6(n) = net
        && let Some(ip) = n.addr().to_ipv4_mapped()
    {
        if n.prefix_len() < 96 {
            return Err(bad("IPv4 映射网段前缀必须至少为 96"));
        }
        return IpNet::new(ip.into(), n.prefix_len() - 96)
            .map(|v| v.trunc())
            .map_err(|_| bad("IP 网段无效"));
    }
    Ok(net.trunc())
}
#[derive(Clone, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub enabled: bool,
    pub probe_protection: bool,
    pub ua_allow: Vec<String>,
    pub ua_deny: Vec<String>,
    pub country_allow: Vec<String>,
    pub ip_allow: Vec<String>,
    pub ip_deny: Vec<String>,
    pub asn_allow: Vec<String>,
    pub asn_deny: Vec<String>,
    pub country_deny: Vec<String>,
    #[serde(default = "empty_policy")]
    pub empty_ua: String,
    pub deny_unknown_country: bool,
}
fn empty_policy() -> String {
    "rules".into()
}
impl Default for Config {
    fn default() -> Self {
        Self {
            enabled: false,
            probe_protection: false,
            ua_allow: vec![],
            ua_deny: vec![],
            country_allow: vec![],
            ip_allow: vec![],
            ip_deny: vec![],
            asn_allow: vec![],
            asn_deny: vec![],
            country_deny: vec![],
            empty_ua: empty_policy(),
            deny_unknown_country: false,
        }
    }
}
pub struct Policy {
    pub version: i64,
    pub config: Config,
    ip_allow: Vec<IpNet>,
    ip_deny: Vec<IpNet>,
    asn_allow: Vec<u32>,
    asn_deny: Vec<u32>,
}
pub fn asn_number(value: &str) -> Api<u32> {
    let value = value.trim().to_ascii_uppercase();
    let text = value.strip_prefix("AS").unwrap_or(&value);
    if text.is_empty() || text.len() > 10 || !text.bytes().all(|b| b.is_ascii_digit()) {
        return Err(bad("ASN 需为 AS13335 或 13335 形式的编号"));
    }
    text.parse::<u32>()
        .ok()
        .filter(|n| *n > 0 && *n < u32::MAX)
        .ok_or_else(|| bad("ASN 编号需在 1–4294967294 范围内"))
}
pub fn compile(c: Config, version: i64) -> Api<Policy> {
    let numbers = |values: &[String]| -> Api<Vec<u32>> {
        let mut v = values
            .iter()
            .map(|s| asn_number(s))
            .collect::<Api<Vec<_>>>()?;
        v.sort_unstable();
        v.dedup();
        Ok(v)
    };
    Ok(Policy {
        version,
        ip_allow: c.ip_allow.iter().map(|s| network(s)).collect::<Api<_>>()?,
        ip_deny: c.ip_deny.iter().map(|s| network(s)).collect::<Api<_>>()?,
        asn_allow: numbers(&c.asn_allow)?,
        asn_deny: numbers(&c.asn_deny)?,
        config: c,
    })
}
pub fn needs_asn(c: &Config) -> bool {
    !c.asn_allow.is_empty() || !c.asn_deny.is_empty()
}
pub fn needs_geo(c: &Config) -> bool {
    !c.country_allow.is_empty() || !c.country_deny.is_empty() || c.deny_unknown_country
}
pub fn reason(
    p: &Policy,
    ip: IpAddr,
    ua: &str,
    country: Option<&str>,
    asn: Option<u32>,
) -> Option<&'static str> {
    let c = &p.config;
    if !c.enabled {
        return None;
    }
    let ip = normalize(ip);
    if p.ip_deny.iter().any(|n| n.contains(&ip)) {
        return Some("ip_deny");
    }
    if country.is_some_and(|x| c.country_deny.iter().any(|v| v == x)) {
        return Some("country_deny");
    }
    if asn.is_some_and(|x| p.asn_deny.binary_search(&x).is_ok()) {
        return Some("asn_deny");
    }
    if ua.len() > 1024 {
        return Some("ua_length");
    }
    let ua = ua.to_lowercase();
    if c.ua_deny.iter().any(|v| ua.contains(v)) {
        return Some("ua_deny");
    }
    if !p.ip_allow.is_empty() && !p.ip_allow.iter().any(|n| n.contains(&ip)) {
        return Some("ip_allow");
    }
    if !c.country_allow.is_empty()
        && !country.is_some_and(|x| c.country_allow.iter().any(|v| v == x))
    {
        return Some("country_allow");
    }
    if c.deny_unknown_country && country.is_none() {
        return Some("country_unknown");
    }
    if !p.asn_allow.is_empty() && !asn.is_some_and(|x| p.asn_allow.binary_search(&x).is_ok()) {
        return Some("asn_allow");
    }
    if ua.is_empty() {
        if c.empty_ua == "deny" {
            return Some("empty_ua");
        }
        if c.empty_ua == "allow" {
            return None;
        }
    }
    if !c.ua_allow.is_empty() && !c.ua_allow.iter().any(|v| ua.contains(v)) {
        return Some("ua_allow");
    }
    None
}
