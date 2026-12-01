//! Reconcile only this panel's marked A/AAAA records as one Cloudflare batch.
use crate::{Api, App, bad, builtin_doh, doh_admin};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::net::IpAddr;
#[derive(Clone, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
pub struct Address {
    pub ip: IpAddr,
    pub proxied: bool,
}
fn id(v: &Value) -> Api<&str> {
    v["id"]
        .as_str()
        .filter(|v| v.len() == 32 && v.bytes().all(|b| b.is_ascii_hexdigit()))
        .ok_or_else(|| bad("Cloudflare 记录 ID 无效"))
}
fn marker(c: &builtin_doh::Config) -> String {
    format!("Astriva DoH {}", c.instance_id)
}
pub(crate) fn owned_comment(c: &builtin_doh::Config, value: Option<&str>) -> bool {
    value.is_some_and(|v| v == marker(c) || v == format!("YJunit DoH {}", c.instance_id))
}
async fn rows(s: &App, c: &builtin_doh::Config) -> Api<Vec<Value>> {
    let name = builtin_doh::fqdn(&c.hostname, &c.zone_name)?;
    let v = doh_admin::cf(
        s,
        c,
        reqwest::Method::GET,
        &format!("/zones/{}/dns_records?name={name}&per_page=100", c.zone_id),
        None,
    )
    .await?;
    let rows = v.as_array().ok_or_else(|| bad("Cloudflare DNS 响应异常"))?;
    if rows.len() >= 100
        || rows.iter().any(|r| {
            !owned_comment(c, r["comment"].as_str())
                || !matches!(r["type"].as_str(), Some("A" | "AAAA"))
        })
    {
        return Err(bad("DoH 主机名存在非本面板管理的记录，未修改解析"));
    }
    for r in rows {
        id(r)?;
        address(r)?;
    }
    Ok(rows.clone())
}
fn address(v: &Value) -> Api<Address> {
    let ip: IpAddr = v["content"]
        .as_str()
        .and_then(|v| v.parse().ok())
        .ok_or_else(|| bad("Cloudflare 地址无效"))?;
    if !crate::domains::public_ip(ip) {
        return Err(bad("DoH 入口必须为公网地址"));
    }
    Ok(Address {
        ip,
        proxied: v["proxied"]
            .as_bool()
            .ok_or_else(|| bad("Cloudflare 代理状态无效"))?,
    })
}
pub async fn current(s: &App, c: &builtin_doh::Config) -> Api<Vec<Address>> {
    rows(s, c).await?.iter().map(address).collect()
}
pub async fn apply(s: &App, c: &builtin_doh::Config, wanted: &[Address]) -> Api<()> {
    let rows = rows(s, c).await?;
    let name = builtin_doh::fqdn(&c.hostname, &c.zone_name)?;
    let mark = marker(c);
    let mut desired = wanted.to_vec();
    desired.sort();
    desired.dedup();
    if desired.len() > 33 {
        return Err(bad("解析服务器数量超出上限"));
    }
    let mut remaining = desired.clone();
    let mut deletes = vec![];
    let mut puts = vec![];
    let mut posts = vec![];
    let body = |a: &Address| json!({"type":if a.ip.is_ipv4(){"A"}else{"AAAA"},"name":name,"content":a.ip.to_string(),"proxied":a.proxied,"ttl":1,"comment":mark});
    for r in &rows {
        let old = address(r)?;
        if let Some(i) = remaining.iter().position(|a| a.ip == old.ip) {
            let a = remaining.remove(i);
            if a != old || r["comment"].as_str() != Some(&mark) {
                let mut b = body(&a);
                b["id"] = json!(id(r)?);
                puts.push(b)
            }
        } else {
            deletes.push(json!({"id":id(r)?}))
        }
    }
    for a in remaining {
        posts.push(body(&a));
    }
    if !deletes.is_empty() || !puts.is_empty() || !posts.is_empty() {
        doh_admin::cf(
            s,
            c,
            reqwest::Method::POST,
            &format!("/zones/{}/dns_records/batch", c.zone_id),
            Some(json!({"deletes":deletes,"puts":puts,"posts":posts})),
        )
        .await?;
    }
    let mut actual = current(s, c).await?;
    actual.sort();
    if actual != desired {
        return Err(bad("DNS 记录尚未与服务器选择一致，将重新核对"));
    }
    Ok(())
}
