//! Cloudflare discovery and panel-owned DoH settings.
//! Cloudflare credentials stay encrypted and never appear in responses/audit logs.
use crate::{Api, App, Error, auth, bad, secrets};
use axum::{
    Json,
    extract::State,
    http::{HeaderMap, StatusCode},
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::FromRow;
use std::{collections::HashSet, time::Duration};

#[derive(FromRow)]
pub(crate) struct Config {
    pub(crate) instance_id: uuid::Uuid,
    pub(crate) enabled: bool,
    pub(crate) credential: String,
    pub(crate) zone_id: String,
    pub(crate) zone_name: String,
    pub(crate) hostname: String,
    pub(crate) proxied: bool,
    pub(crate) version: i64,
    verified_at: Option<DateTime<Utc>>,
    resolver_ready: bool,
}
pub(crate) async fn config(s: &App) -> Api<Config> {
    Ok(sqlx::query_as("SELECT instance_id,enabled,credential,zone_id,zone_name,hostname,proxied,version,verified_at,resolver_ready FROM builtin_doh_settings WHERE singleton")
        .fetch_one(&s.db).await?)
}
fn public(c: &Config) -> Value {
    json!({"enabled":c.enabled,"provider":"cloudflare","has_key":!c.credential.is_empty(),
        "zone_id":c.zone_id,"zone_name":c.zone_name,"hostname":c.hostname,"proxied":c.proxied,
        "version":c.version,"verified_at":c.verified_at,"domain":if c.zone_name.is_empty(){String::new()}else{fqdn(&c.hostname,&c.zone_name).unwrap_or_default()},
        "resolver_ready":c.resolver_ready,"stage":if c.resolver_ready{"active"}else{"configuration"}})
}
pub async fn settings(State(s): State<App>, h: HeaderMap) -> Api<Json<Value>> {
    auth::admin(&s, &h, false).await?;
    Ok(Json(public(&config(&s).await?)))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Enable {
    enabled: bool,
    version: i64,
}
pub async fn enable(State(s): State<App>, h: HeaderMap, Json(b): Json<Enable>) -> Api<Json<Value>> {
    let a = auth::admin(&s, &h, true).await?;
    auth::rate(&s, "builtin-doh-settings", &a.user.id.to_string(), 60, 20).await?;
    let mut tx = s.db.begin().await?;
    let changed = sqlx::query("UPDATE builtin_doh_settings SET enabled=$1,version=version+1,updated_at=now() WHERE singleton AND version=$2")
        .bind(b.enabled).bind(b.version).execute(&mut *tx).await?;
    if changed.rows_affected() != 1 {
        return Err(conflict());
    }
    auth::event(
        &mut tx,
        Some(a.user.id),
        "doh.enable",
        None,
        if b.enabled { "enabled" } else { "disabled" },
    )
    .await?;
    tx.commit().await?;
    s.doh.monitor.configure(b.enabled, b.version + 1);
    Ok(Json(public(&config(&s).await?)))
}
fn conflict() -> Error {
    Error(StatusCode::CONFLICT, "配置已变化，请刷新后重试".into())
}
fn require_enabled(c: &Config) -> Api<()> {
    if c.enabled {
        Ok(())
    } else {
        Err(bad("请先在站点设置中启用内置私有 DoH"))
    }
}
fn token(input: &str) -> Api<String> {
    let v = input.trim();
    if !(20..=4096).contains(&v.len()) || !v.bytes().all(|b| b.is_ascii_graphic()) {
        return Err(bad("请输入有效的 Cloudflare API 令牌"));
    }
    Ok(v.to_owned())
}
fn key(s: &App, c: &Config, input: &str) -> Api<String> {
    if input.trim().is_empty() {
        if c.credential.is_empty() {
            return Err(bad("请填写 Cloudflare API 令牌"));
        }
        secrets::open(s, &c.credential)
    } else {
        token(input)
    }
}
pub(crate) fn fqdn(label: &str, zone: &str) -> Api<String> {
    let zone = zone.trim_end_matches('.').to_ascii_lowercase();
    let label = label.trim().to_ascii_lowercase();
    if zone.parse::<std::net::IpAddr>().is_ok()
        || !zone.contains('.')
        || !crate::certificates::host(&zone)
    {
        return Err(bad("Cloudflare 返回了无效的域名"));
    }
    let full = if label == "@" {
        zone
    } else {
        if label.is_empty()
            || !crate::certificates::host(&label)
            || label.parse::<std::net::IpAddr>().is_ok()
        {
            return Err(bad("主机名仅允许字母、数字、连字符和点；根域名请填写 @"));
        }
        format!("{label}.{zone}")
    };
    if full.len() > 253 {
        return Err(bad("DoH 域名长度超过限制"));
    }
    Ok(full)
}
#[derive(Serialize)]
struct Zone {
    id: String,
    name: String,
    status: String,
    account: String,
}
fn api_error(status: u16) -> Error {
    let message = match status {
        401 | 403 => "Cloudflare 令牌无效、已过期或缺少域名读取权限",
        429 => "Cloudflare 请求过于频繁，请稍后重试",
        _ => "Cloudflare 暂时不可用，请稍后重试",
    };
    Error(StatusCode::BAD_GATEWAY, message.into())
}
pub(crate) fn api_base(s: &App) -> String {
    // Test-only fixed loopback fixture; no administrator-configurable upstream/SSRF.
    if !s.secure && s.origin.starts_with("http://127.0.0.1:") {
        if let Ok(v) = std::env::var("ASTRIVA_DOH_PROVIDER_TEST_URL") {
            if reqwest::Url::parse(&v).is_ok_and(|u| {
                u.scheme() == "http"
                    && u.host_str() == Some("127.0.0.1")
                    && u.username().is_empty()
                    && u.password().is_none()
                    && u.query().is_none()
                    && u.fragment().is_none()
                    && u.path() == "/"
            }) {
                return v.trim_end_matches('/').into();
            }
        }
    }
    "https://api.cloudflare.com/client/v4".into()
}
async fn list_zones(s: &App, key: &str) -> Api<Vec<Zone>> {
    let client = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(4))
        .timeout(Duration::from_secs(12))
        .user_agent("Astriva-DoH/1")
        .build()
        .map_err(|_| api_error(500))?;
    let base = api_base(s);
    let operation = async {
        let mut zones = Vec::new();
        let mut ids = HashSet::new();
        for page in 1..=200 {
            let mut response = client
                .get(format!("{base}/zones"))
                .query(&[("per_page", 50), ("page", page)])
                .bearer_auth(key)
                .send()
                .await
                .map_err(|_| api_error(500))?;
            if !response.status().is_success() {
                return Err(api_error(response.status().as_u16()));
            }
            let mut body = Vec::new();
            while let Some(chunk) = response.chunk().await.map_err(|_| api_error(500))? {
                if body.len() + chunk.len() > 2 * 1024 * 1024 {
                    return Err(api_error(500));
                }
                body.extend_from_slice(&chunk);
            }
            let v: Value = serde_json::from_slice(&body).map_err(|_| api_error(500))?;
            if v["success"] != true {
                return Err(api_error(403));
            }
            let rows = v["result"].as_array().ok_or_else(|| api_error(500))?;
            let before = zones.len();
            for r in rows {
                let id = r["id"].as_str().unwrap_or_default();
                let name = r["name"].as_str().unwrap_or_default().to_ascii_lowercase();
                if id.len() != 32
                    || !id.bytes().all(|b| b.is_ascii_hexdigit())
                    || fqdn("@", &name).is_err()
                {
                    return Err(api_error(500));
                }
                if ids.insert(id.to_owned()) {
                    zones.push(Zone {
                        id: id.into(),
                        name,
                        status: r["status"]
                            .as_str()
                            .unwrap_or("unknown")
                            .chars()
                            .take(40)
                            .collect(),
                        account: r["account"]["name"]
                            .as_str()
                            .unwrap_or_default()
                            .chars()
                            .take(200)
                            .collect(),
                    });
                }
            }
            let pages = v["result_info"]["total_pages"].as_u64();
            if !rows.is_empty() && zones.len() == before {
                return Err(api_error(500));
            }
            if rows.is_empty()
                || pages.is_some_and(|p| page as u64 >= p)
                || (pages.is_none() && rows.len() < 50)
            {
                zones.sort_by(|a, b| a.name.cmp(&b.name));
                return Ok(zones);
            }
        }
        Err(bad("域名数量超过单次加载上限，请缩小令牌的授权域名范围"))
    };
    tokio::time::timeout(Duration::from_secs(25), operation)
        .await
        .map_err(|_| api_error(500))?
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Discover {
    #[serde(default)]
    api_token: String,
}
pub async fn zones(
    State(s): State<App>,
    h: HeaderMap,
    Json(b): Json<Discover>,
) -> Api<Json<Value>> {
    let a = auth::admin(&s, &h, true).await?;
    auth::rate(&s, "doh-cloudflare", &a.user.id.to_string(), 60, 12).await?;
    let c = config(&s).await?;
    require_enabled(&c)?;
    let key = key(&s, &c, &b.api_token)?;
    let zones = list_zones(&s, &key).await?;
    Ok(Json(json!({"zones":zones,"version":c.version})))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SaveProvider {
    #[serde(default)]
    api_token: String,
    zone_id: String,
    hostname: String,
    proxied: bool,
    version: i64,
}
pub async fn save(
    State(s): State<App>,
    h: HeaderMap,
    Json(b): Json<SaveProvider>,
) -> Api<Json<Value>> {
    let a = auth::admin(&s, &h, true).await?;
    auth::rate(&s, "doh-cloudflare-save", &a.user.id.to_string(), 60, 10).await?;
    let c = config(&s).await?;
    require_enabled(&c)?;
    if c.version != b.version {
        return Err(conflict());
    }
    if b.zone_id.len() != 32 || !b.zone_id.bytes().all(|v| v.is_ascii_hexdigit()) {
        return Err(bad("请选择令牌有权限的域名"));
    }
    // Validate user-supplied labels before any external request.
    fqdn(&b.hostname, "example.test")?;
    let key = key(&s, &c, &b.api_token)?;
    let zones = list_zones(&s, &key).await?;
    let z = zones
        .iter()
        .find(|z| z.id == b.zone_id)
        .ok_or_else(|| bad("所选域名不在此令牌的授权范围内，请重新加载域名"))?;
    if z.status != "active" {
        return Err(bad("所选域名尚未在 Cloudflare 激活，请先完成域名配置"));
    }
    let hostname = b.hostname.trim().to_ascii_lowercase();
    let full = fqdn(&hostname, &z.name)?;
    if c.zone_id != z.id || c.hostname != hostname {
        crate::doh_remote::require_domain_change(&s).await?;
    }
    let encrypted = secrets::seal(&s, &key)?;
    let mut tx = s.db.begin().await?;
    sqlx::query("SELECT pg_advisory_xact_lock(794041046)")
        .execute(&mut *tx)
        .await?;
    let shadowed: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM builtin_doh_zones WHERE name=$1 OR right($1,length(name)+1)='.'||name)").bind(&full).fetch_one(&mut *tx).await?;
    if shadowed {
        return Err(bad("DoH 入口域名不能位于私有解析区域中"));
    }
    let changed=sqlx::query("UPDATE builtin_doh_settings SET resolver_ready=CASE WHEN zone_id=$2 AND hostname=$4 THEN resolver_ready ELSE false END,credential=$1,zone_id=$2,zone_name=$3,hostname=$4,proxied=$5,version=version+1,verified_at=now(),updated_at=now() WHERE singleton AND enabled AND version=$6")
        .bind(encrypted).bind(&z.id).bind(&z.name).bind(&hostname).bind(b.proxied).bind(b.version).execute(&mut *tx).await?;
    if changed.rows_affected() != 1 {
        return Err(conflict());
    }
    if c.proxied != b.proxied || c.hostname != hostname || c.zone_id != z.id {
        sqlx::query("UPDATE doh_deployment SET pending=true,phase='queued',next_retry=NULL,version=version+1 WHERE managed").execute(&mut *tx).await?;
    }
    auth::event(
        &mut tx,
        Some(a.user.id),
        "doh.provider.save",
        None,
        "cloudflare",
    )
    .await?;
    tx.commit().await?;
    Ok(Json(public(&config(&s).await?)))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn names_and_tokens_are_bounded() {
        assert_eq!(fqdn(" DoH ", "Example.COM").unwrap(), "doh.example.com");
        assert_eq!(fqdn("@", "example.com").unwrap(), "example.com");
        assert_eq!(
            fqdn("private.doh", "example.com").unwrap(),
            "private.doh.example.com"
        );
        for label in [
            "",
            "*",
            "https://doh",
            "doh/path",
            "-doh",
            "doh_1",
            "doh..x",
            "a\r\nb",
        ] {
            assert!(fqdn(label, "example.com").is_err());
        }
        assert!(fqdn(&"x".repeat(64), "example.com").is_err());
        assert!(token("short").is_err());
        assert!(token(&"x".repeat(4097)).is_err());
        assert!(token("xxxxxxxxxxxxxxxxxxxx\r\nAuthorization: x").is_err());
    }
}
