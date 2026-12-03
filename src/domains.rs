//! Explicit same-instance HTTPS aliases. Never enables arbitrary CORS origins.
use crate::{Api, App, auth, bad, security};
use axum::{
    Json,
    extract::{Path, Query, State},
    http::HeaderMap,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    net::{IpAddr, SocketAddr},
    time::Duration,
};
fn missing() -> crate::Error {
    crate::Error(axum::http::StatusCode::NOT_FOUND, "域名不存在".into())
}

pub(crate) fn normalize(text: &str) -> Api<String> {
    let text = text.trim();
    let full = if text.contains("://") {
        text.to_owned()
    } else {
        format!("https://{text}")
    };
    let u = reqwest::Url::parse(&full).map_err(|_| bad("请填写有效的 HTTPS 域名"))?;
    if u.scheme() != "https"
        || !u.username().is_empty()
        || u.password().is_some()
        || u.query().is_some()
        || u.fragment().is_some()
        || u.path() != "/"
        || u.port_or_known_default() != Some(443)
        || !u.host_str().is_some_and(|h| {
            crate::certificates::host(h) && h.contains('.') && h.parse::<IpAddr>().is_err()
        })
    {
        return Err(bad("请填写 HTTPS 域名，不包含路径、账号或自定义端口"));
    }
    Ok(u.origin().ascii_serialization())
}
pub(crate) fn public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v) => {
            let [a, b, c, _] = v.octets();
            !(v.is_private()
                || v.is_loopback()
                || v.is_link_local()
                || v.is_multicast()
                || v.is_broadcast()
                || v.is_documentation()
                || v.is_unspecified()
                || a == 0
                || a >= 240
                || (a == 100 && (64..=127).contains(&b))
                || (a == 198 && (b == 18 || b == 19))
                || (a == 192 && b == 0 && c == 0))
        }
        IpAddr::V6(v) => {
            let a = v.segments();
            // Only public global unicast, excluding documentation and embedded IPv4.
            (a[0] & 0xe000) == 0x2000
                && !(a[0] == 0x2001 && a[1] <= 0x1ff)
                && !(a[0] == 0x2001 && a[1] == 0xdb8)
                && a[0] != 0x2002
                && !(a[0] == 0x3fff && a[1] < 0x1000)
        }
    }
}
pub async fn allowed(s: &App, value: Option<&str>) -> bool {
    let Some(value) = value else { return false };
    if value == s.origin {
        return true;
    }
    sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM site_domains WHERE origin=$1 AND enabled)")
        .bind(value)
        .fetch_one(&s.db)
        .await
        .unwrap_or(false)
}
pub async fn list(State(s): State<App>, h: HeaderMap) -> Api<Json<Value>> {
    auth::admin(&s, &h, false).await?;
    let rows: Vec<Value> = sqlx::query_scalar("SELECT to_jsonb(d) FROM site_domains d ORDER BY id")
        .fetch_all(&s.db)
        .await?;
    Ok(Json(json!({"primary":s.origin,"domains":rows})))
}
pub(crate) async fn link_origin<'e>(s: &App, db: impl sqlx::PgExecutor<'e>) -> Api<String> {
    Ok(
        sqlx::query_scalar("SELECT origin FROM site_domains WHERE for_links")
            .fetch_optional(db)
            .await?
            .unwrap_or_else(|| s.origin.clone()),
    )
}
pub async fn select_links(
    State(s): State<App>,
    h: HeaderMap,
    Path(id): Path<i64>,
) -> Api<Json<Value>> {
    let a = auth::admin(&s, &h, true).await?;
    let mut tx = s.db.begin().await?;
    sqlx::query("SELECT pg_advisory_xact_lock(738125)")
        .execute(&mut *tx)
        .await?;
    sqlx::query("UPDATE site_domains SET for_links=false WHERE for_links")
        .execute(&mut *tx)
        .await?;
    if id != 0 {
        let changed = sqlx::query("UPDATE site_domains SET for_links=true WHERE id=$1 AND enabled AND dns_ok AND https_ok")
            .bind(id).execute(&mut *tx).await?;
        if changed.rows_affected() == 0 {
            return Err(bad("请选择已通过检查并启用的绑定域名"));
        }
    }
    auth::event(&mut tx, Some(a.user.id), "domain.links", Some(id), "").await?;
    tx.commit().await?;
    list(State(s), h).await
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Add {
    origin: String,
}
pub async fn add(State(s): State<App>, h: HeaderMap, Json(b): Json<Add>) -> Api<Json<Value>> {
    let a = auth::admin(&s, &h, true).await?;
    let origin = normalize(&b.origin)?;
    if origin == s.origin {
        return Err(bad("该域名已经是主站网址"));
    }
    let mut tx = s.db.begin().await?;
    sqlx::query("SELECT pg_advisory_xact_lock(738125)")
        .execute(&mut *tx)
        .await?;
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM site_domains")
        .fetch_one(&mut *tx)
        .await?;
    if count >= 20 {
        return Err(bad("最多添加 20 个访问域名"));
    }
    let id: Option<i64> = sqlx::query_scalar(
        "INSERT INTO site_domains(origin) VALUES($1) ON CONFLICT DO NOTHING RETURNING id",
    )
    .bind(origin)
    .fetch_optional(&mut *tx)
    .await?;
    let id = id.ok_or_else(|| bad("该域名已添加"))?;
    auth::event(&mut tx, Some(a.user.id), "domain.add", Some(id), "").await?;
    tx.commit().await?;
    list(State(s), h).await
}
#[derive(Deserialize)]
pub struct Probe {
    nonce: String,
}
pub async fn proof(State(s): State<App>, Query(q): Query<Probe>) -> Api<Json<Value>> {
    if q.nonce.len() != 64 || !q.nonce.bytes().all(|v| v.is_ascii_hexdigit()) {
        return Err(bad("无效的检查请求"));
    }
    Ok(Json(
        json!({"proof":hex::encode(security::code_hash(&s,"domain-probe",&q.nonce))}),
    ))
}
async fn inspect(s: &App, origin: &str) -> (bool, bool, String) {
    inspect_at(s, origin, "/api/domain-probe").await
}
pub(crate) async fn inspect_doh(s: &App, origin: &str) -> (bool, bool, String) {
    inspect_at(s, origin, "/dns-query/probe").await
}
async fn inspect_at(s: &App, origin: &str, path: &str) -> (bool, bool, String) {
    let Ok(u) = reqwest::Url::parse(origin) else {
        return (false, false, "域名格式无效".into());
    };
    let Some(host) = u.host_str() else {
        return (false, false, "缺少域名".into());
    };
    let resolved =
        tokio::time::timeout(Duration::from_secs(5), tokio::net::lookup_host((host, 443))).await;
    let addresses: Vec<SocketAddr> = match resolved {
        Ok(Ok(v)) => v.collect(),
        _ => return (false, false, "DNS 查询失败，请检查域名解析".into()),
    };
    if addresses.is_empty() || addresses.iter().any(|a| !public_ip(a.ip())) {
        return (false, false, "域名必须解析到公网地址".into());
    }
    let nonce = auth::random_token();
    let result: Result<bool, reqwest::Error> = async {
        let client = reqwest::Client::builder()
            .no_proxy()
            .resolve_to_addrs(host, &addresses)
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(12))
            .build()?;
        let mut response = client
            .get(format!("{origin}{path}"))
            .query(&[("nonce", &nonce)])
            .send()
            .await?;
        if !response.status().is_success() {
            return Ok(false);
        }
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await? {
            if bytes.len() + chunk.len() > 4096 {
                return Ok(false);
            }
            bytes.extend_from_slice(&chunk);
        }
        let v: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        Ok(v["proof"].as_str()
            == Some(hex::encode(security::code_hash(s, "domain-probe", &nonce)).as_str()))
    }
    .await;
    match result {
        Ok(true) => (true, true, "DNS、HTTPS 及本站连接均通过".into()),
        _ => (
            true,
            false,
            "HTTPS 或本站身份检查失败，请核对证书与反向代理配置".into(),
        ),
    }
}
pub async fn check(State(s): State<App>, h: HeaderMap, Path(id): Path<i64>) -> Api<Json<Value>> {
    let a = auth::admin(&s, &h, true).await?;
    auth::rate(&s, "domain-check", &a.user.id.to_string(), 60, 10).await?;
    let origin: String = sqlx::query_scalar("SELECT origin FROM site_domains WHERE id=$1")
        .bind(id)
        .fetch_optional(&s.db)
        .await?
        .ok_or_else(missing)?;
    let (dns, https, detail) = inspect(&s, &origin).await;
    let mut tx = s.db.begin().await?;
    // Compare-and-set prevents a concurrent disable/delete being undone by a slow probe.
    sqlx::query("UPDATE site_domains SET dns_ok=$2,https_ok=$3,detail=$4,checked_at=now() WHERE id=$1 RETURNING enabled").bind(id).bind(dns).bind(https).bind(detail).fetch_optional(&mut *tx).await?.ok_or_else(missing)?;

    auth::event(&mut tx, Some(a.user.id), "domain.check", Some(id), "").await?;
    tx.commit().await?;
    list(State(s), h).await
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Toggle {
    enabled: bool,
}
pub async fn toggle(
    State(s): State<App>,
    h: HeaderMap,
    Path(id): Path<i64>,
    Json(b): Json<Toggle>,
) -> Api<Json<Value>> {
    let a = auth::admin(&s, &h, true).await?;
    let mut tx = s.db.begin().await?;
    let n=sqlx::query("UPDATE site_domains SET enabled=$2 WHERE id=$1 AND (NOT $2 OR (dns_ok AND https_ok AND checked_at>now()-interval '15 minutes'))").bind(id).bind(b.enabled).execute(&mut *tx).await?.rows_affected();
    if n == 0 {
        return Err(bad("请先检查域名，DNS、HTTPS 与本站连接通过后才能启用"));
    }
    auth::event(&mut tx, Some(a.user.id), "domain.toggle", Some(id), "").await?;
    tx.commit().await?;
    list(State(s), h).await
}
pub async fn remove(State(s): State<App>, h: HeaderMap, Path(id): Path<i64>) -> Api<Json<Value>> {
    let a = auth::admin(&s, &h, true).await?;
    let mut tx = s.db.begin().await?;
    sqlx::query("DELETE FROM site_domains WHERE id=$1")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    auth::event(&mut tx, Some(a.user.id), "domain.remove", Some(id), "").await?;
    tx.commit().await?;
    list(State(s), h).await
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn origins() {
        assert_eq!(normalize("Example.COM/").unwrap(), "https://example.com");
        for s in [
            "http://example.com",
            "https://example.com/path",
            "https://user@example.com",
            "127.0.0.1",
            "example.com?x=1",
            "example.com:8443",
        ] {
            assert!(normalize(s).is_err(), "{s}");
        }
    }
    #[test]
    fn public_addresses() {
        for s in [
            "127.0.0.1",
            "10.0.0.1",
            "::1",
            "::ffff:127.0.0.1",
            "100.64.1.1",
            "169.254.169.254",
            "2001:db8::1",
            "2002:7f00:1::1",
        ] {
            assert!(!public_ip(s.parse().unwrap()), "{s}");
        }
        for s in ["1.1.1.1", "2606:4700:4700::1111"] {
            assert!(public_ip(s.parse().unwrap()));
        }
    }
}
