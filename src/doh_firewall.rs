//! DoH-only policy. Reuses the subscription MMDB reader; ignores client geography headers.
use crate::subscription_access::{network, normalize};
use crate::{Api, App, Error, auth, bad};
use axum::{
    Json,
    extract::State,
    http::{HeaderMap, StatusCode},
};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::Row;
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::Mutex;

pub use astriva_doh::firewall::Config;
use astriva_doh::firewall::{Policy, compile, needs_asn, needs_geo, reason};
fn asn_number(v: &str) -> Api<u32> {
    astriva_doh::firewall::asn_number(v).map_err(|e| bad(&e.to_string()))
}
#[derive(Default)]
pub struct Cache(Mutex<Option<(Instant, Arc<Policy>)>>);
fn validate(c: &mut Config) -> Api<()> {
    if !["rules", "allow", "deny"].contains(&c.empty_ua.as_str()) {
        return Err(bad("空 UA 处理方式无效"));
    }
    for values in [&mut c.ua_allow, &mut c.ua_deny] {
        if values.len() > 100 {
            return Err(bad("每组 UA 规则最多 100 条"));
        }
        for v in values.iter_mut() {
            *v = v.trim().to_lowercase();
            if v.is_empty() || v.len() > 128 || v.chars().any(char::is_control) {
                return Err(bad("UA 规则需为 1–128 字节文本"));
            }
        }
        values.sort();
        values.dedup();
    }
    for values in [&mut c.ip_allow, &mut c.ip_deny] {
        if values.len() > 1000 {
            return Err(bad("每组来源 IP 规则最多 1000 条"));
        }
        for value in values.iter_mut() {
            if value.len() > 64 {
                return Err(bad("来源 IP 或 CIDR 网段过长"));
            }
            *value = network(value.trim())?.to_string();
        }
        values.sort();
        values.dedup();
    }
    for values in [&mut c.asn_allow, &mut c.asn_deny] {
        if values.len() > 1000 {
            return Err(bad("每组 ASN 规则最多 1000 条"));
        }
        for value in values.iter_mut() {
            if value.len() > 32 {
                return Err(bad("ASN 编号过长"));
            }
            *value = format!("AS{}", asn_number(value)?);
        }
        values.sort();
        values.dedup();
    }
    for values in [&mut c.country_allow, &mut c.country_deny] {
        if values.len() > 250 {
            return Err(bad("地区规则过多"));
        }
        for v in values.iter_mut() {
            *v = v.trim().to_ascii_uppercase();
            if !crate::subscription_access::COUNTRY_CODES
                .split_whitespace()
                .any(|x| x == v)
            {
                return Err(bad("请选择有效的国家或地区"));
            }
        }
        values.sort();
        values.dedup();
    }
    Ok(())
}
async fn config(s: &App) -> Api<Arc<Policy>> {
    let mut cache = s.doh.firewall.0.lock().await;
    if let Some((at, c)) = &*cache {
        if at.elapsed() < Duration::from_secs(1) {
            return Ok(c.clone());
        }
    }
    let row = sqlx::query("SELECT config,version FROM doh_firewall")
        .fetch_one(&s.db)
        .await?;
    let v: Value = row.get("config");
    let mut c: Config = serde_json::from_value(v).map_err(|_| bad("DoH 防火墙配置无法读取"))?;
    validate(&mut c)?;
    let c = Arc::new(compile(c, row.get("version"))?);
    *cache = Some((Instant::now(), c.clone()));
    Ok(c)
}
pub async fn probe_policy(s: &App) -> Api<(i64, bool)> {
    let p = config(s)
        .await
        .map_err(|_| Error(StatusCode::SERVICE_UNAVAILABLE, "DoH 防火墙暂不可用".into()))?;
    Ok((p.version, p.config.enabled && p.config.probe_protection))
}
pub async fn check(s: &App, ip: &str, ua: &str) -> Api<Option<&'static str>> {
    let p = config(s)
        .await
        .map_err(|_| Error(StatusCode::SERVICE_UNAVAILABLE, "DoH 防火墙暂不可用".into()))?;
    let c = &p.config;
    if !c.enabled {
        return Ok(None);
    }
    let address = normalize(
        ip.parse()
            .map_err(|_| Error(StatusCode::SERVICE_UNAVAILABLE, "来源 IP 无法识别".into()))?,
    );
    let (country, asn) = if needs_geo(c) || needs_asn(c) {
        let geo = crate::subscription_access::geography(s)
            .await
            .map_err(|_| Error(StatusCode::SERVICE_UNAVAILABLE, "IP 数据库暂不可用".into()))?;
        if needs_geo(c) && !geo.ready() {
            return Err(Error(
                StatusCode::SERVICE_UNAVAILABLE,
                "地区数据库暂不可用".into(),
            ));
        }
        if needs_asn(c) && !geo.asn_ready() {
            return Err(Error(
                StatusCode::SERVICE_UNAVAILABLE,
                "ASN 数据库暂不可用".into(),
            ));
        }
        (
            if needs_geo(c) { geo.country(ip) } else { None },
            if needs_asn(c) { geo.asn(ip) } else { None },
        )
    } else {
        (None, None)
    };
    Ok(reason(&p, address, ua, country.as_deref(), asn))
}
pub async fn settings(State(s): State<App>, h: HeaderMap) -> Api<Json<Value>> {
    auth::admin(&s, &h, false).await?;
    let row = sqlx::query("SELECT config,version FROM doh_firewall")
        .fetch_one(&s.db)
        .await?;
    let geo:Value=sqlx::query_scalar("SELECT jsonb_build_object('ready',geo_data IS NOT NULL,'updated_at',geo_updated_at,'source',geo_source,'asn_ready',asn_data IS NOT NULL,'asn_updated_at',asn_updated_at) FROM subscription_access").fetch_one(&s.db).await?;
    let config: Config =
        serde_json::from_value(row.get("config")).map_err(|_| bad("DoH 防火墙配置无法读取"))?;
    Ok(Json(
        json!({"config":config,"version":row.get::<i64,_>("version"),"geo":geo}),
    ))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Save {
    config: Config,
    version: i64,
}
pub async fn save(State(s): State<App>, h: HeaderMap, Json(mut b): Json<Save>) -> Api<Json<Value>> {
    let a = auth::admin(&s, &h, true).await?;
    validate(&mut b.config)?;
    if b.config.enabled
        && needs_geo(&b.config)
        && !crate::subscription_access::geography(&s).await?.ready()
    {
        return Err(bad("请先下载地区数据库，再启用国家或地区限制"));
    }
    if b.config.enabled
        && needs_asn(&b.config)
        && !crate::subscription_access::geography(&s).await?.asn_ready()
    {
        return Err(bad("请先下载 MaxMind ASN 数据库，再启用 ASN 限制"));
    }
    let mut tx = s.db.begin().await?;
    if sqlx::query("UPDATE doh_firewall SET config=$1,version=version+1 WHERE version=$2")
        .bind(json!(b.config))
        .bind(b.version)
        .execute(&mut *tx)
        .await?
        .rows_affected()
        != 1
    {
        return Err(Error(
            StatusCode::CONFLICT,
            "配置已变化，请重新载入后再保存".into(),
        ));
    }
    auth::event(&mut tx, Some(a.user.id), "doh.firewall.save", None, "").await?;
    tx.commit().await?;
    s.doh
        .probe
        .configure(b.version + 1, b.config.enabled && b.config.probe_protection);
    *s.doh.firewall.0.lock().await = None;
    settings(State(s), h).await
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn normalize_and_validate() {
        let mut c = Config {
            ip_allow: vec!["::ffff:192.0.2.1/120".into(), "192.0.2.0/24".into()],
            asn_allow: vec!["as13335".into(), "013335".into()],
            ..Default::default()
        };
        validate(&mut c).unwrap();
        assert_eq!(c.ip_allow, vec!["192.0.2.0/24"]);
        assert_eq!(c.asn_allow, vec!["AS13335"]);
        for s in [
            "0",
            "AS4294967295",
            "4294967296",
            "AS1.10",
            "1 OR 1=1",
            "AS",
            "-1",
            "+12",
        ] {
            assert!(asn_number(s).is_err());
        }
    }
    #[test]
    fn intersection_deny_precedence_and_empty_ua() {
        let mut c = Config {
            enabled: true,
            ip_allow: vec!["192.0.2.0/24".into(), "2001:db8::/32".into()],
            ip_deny: vec!["192.0.2.4".into()],
            country_allow: vec!["CN".into()],
            asn_allow: vec!["13335".into()],
            asn_deny: vec!["15169".into()],
            ua_allow: vec!["mihomo".into()],
            empty_ua: "allow".into(),
            ..Default::default()
        };
        validate(&mut c).unwrap();
        let p = compile(c, 1).unwrap();
        let check = |ip: &str, ua: &str, co, asn| reason(&p, ip.parse().unwrap(), ua, co, asn);
        assert_eq!(check("::ffff:192.0.2.1", "", Some("CN"), Some(13335)), None);
        assert_eq!(
            check("2001:db8::1", "MiHoMo", Some("CN"), Some(13335)),
            None
        );
        assert_eq!(
            check("192.0.2.4", "mihomo", Some("CN"), Some(13335)),
            Some("ip_deny")
        );
        assert_eq!(
            check("198.51.100.1", "", Some("CN"), Some(13335)),
            Some("ip_allow")
        );
        assert_eq!(check("192.0.2.1", "", Some("CN"), None), Some("asn_allow"));
        assert_eq!(
            check("198.51.100.1", "", Some("CN"), Some(15169)),
            Some("asn_deny")
        );
        assert_eq!(
            check("192.0.2.1", "", Some("US"), Some(13335)),
            Some("country_allow")
        );
        assert_eq!(
            check("192.0.2.1", "curl", Some("CN"), Some(13335)),
            Some("ua_allow")
        );
    }
}
