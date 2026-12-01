//! Download credentials are encrypted at rest and never returned or sent to redirect hosts.
use crate::{
    Api, App, Error, auth, bad, secrets,
    subscription_access::{self, MAX_DB},
};
use axum::{
    Json,
    extract::State,
    http::{HeaderMap, StatusCode},
};
use chrono::{Datelike, Utc};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::Row;
use std::{io::Read, time::Duration};

const MAX_ARCHIVE: usize = 128 * 1024 * 1024;
const R2_HOST: &str =
    "mm-prod-geoip-databases.a2649acb697e2c09b632799562c076f2.r2.cloudflarestorage.com";

async fn view(s: &App) -> Api<Value> {
    let r = sqlx::query("SELECT p.provider,p.account_id,p.credential<>'' AS has_key,p.version,a.geo_data IS NOT NULL AS ready,a.geo_source AS source,a.geo_updated_at AS updated_at,a.geo_build_epoch,octet_length(a.geo_data) AS bytes,a.asn_data IS NOT NULL AS asn_ready,a.asn_updated_at,a.asn_build_epoch,octet_length(a.asn_data) AS asn_bytes FROM geoip_provider_settings p CROSS JOIN subscription_access a").fetch_one(&s.db).await?;
    Ok(
        json!({"provider":r.get::<String,_>("provider"),"account_id":r.get::<String,_>("account_id"),"has_key":r.get::<bool,_>("has_key"),"version":r.get::<i64,_>("version"),"ready":r.get::<bool,_>("ready"),"source":r.get::<String,_>("source"),"updated_at":r.get::<Option<chrono::DateTime<Utc>>,_>("updated_at"),"build_epoch":r.get::<Option<i64>,_>("geo_build_epoch"),"bytes":r.get::<Option<i32>,_>("bytes"),"asn_ready":r.get::<bool,_>("asn_ready"),"asn_updated_at":r.get::<Option<chrono::DateTime<Utc>>,_>("asn_updated_at"),"asn_build_epoch":r.get::<Option<i64>,_>("asn_build_epoch"),"asn_bytes":r.get::<Option<i32>,_>("asn_bytes")}),
    )
}
pub async fn settings(State(s): State<App>, h: HeaderMap) -> Api<Json<Value>> {
    auth::admin(&s, &h, false).await?;
    Ok(Json(view(&s).await?))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Save {
    provider: String,
    account_id: String,
    #[serde(default)]
    license_key: String,
    version: i64,
}
pub async fn save(State(s): State<App>, h: HeaderMap, Json(b): Json<Save>) -> Api<Json<Value>> {
    let a = auth::admin(&s, &h, true).await?;
    auth::rate(&s, "geoip-settings", &a.user.id.to_string(), 60, 20).await?;
    let _permit = s
        .subscription_access
        .updates
        .clone()
        .try_acquire_owned()
        .map_err(|_| bad("地区数据库正在更新，请稍后保存"))?;
    if !["dbip", "maxmind"].contains(&b.provider.as_str()) {
        return Err(bad("地区数据源无效"));
    }
    let account = b.account_id.trim();
    if (!account.is_empty() && (account.len() > 20 || !account.bytes().all(|v| v.is_ascii_digit())))
        || (b.provider == "maxmind" && account.is_empty())
    {
        return Err(bad("请输入有效的 MaxMind 账户 ID"));
    }
    let key = b.license_key.trim();
    if !key.is_empty()
        && (!(16..=256).contains(&key.len())
            || !key
                .bytes()
                .all(|v| v.is_ascii_alphanumeric() || v == b'_' || v == b'-'))
    {
        return Err(bad("MaxMind 许可密钥格式无效"));
    }
    let mut tx = s.db.begin().await?;
    let row =
        sqlx::query("SELECT version,account_id,credential FROM geoip_provider_settings FOR UPDATE")
            .fetch_one(&mut *tx)
            .await?;
    if row.get::<i64, _>("version") != b.version {
        return Err(Error(
            StatusCode::CONFLICT,
            "配置已变化，请重新载入后重试".into(),
        ));
    }
    let previous: String = row.get("credential");
    if key.is_empty() && !previous.is_empty() && account != row.get::<String, _>("account_id") {
        return Err(bad("更换账户 ID 时请同时填写新的许可密钥"));
    }
    let credential = if key.is_empty() {
        previous
    } else {
        secrets::seal(&s, key)?
    };
    if b.provider == "maxmind" && credential.is_empty() {
        return Err(bad("请填写 MaxMind 许可密钥"));
    }
    sqlx::query("UPDATE geoip_provider_settings SET provider=$1,account_id=$2,credential=$3,version=version+1").bind(&b.provider).bind(account).bind(credential).execute(&mut *tx).await?;
    auth::event(&mut tx, Some(a.user.id), "site.geoip_provider", None, "").await?;
    tx.commit().await?;
    Ok(Json(view(&s).await?))
}
fn redirect_url(value: &str) -> Api<url::Url> {
    let u = url::Url::parse(value).map_err(|_| bad("地区数据源重定向无效"))?;
    if u.scheme() != "https"
        || !u.username().is_empty()
        || u.password().is_some()
        || u.port_or_known_default() != Some(443)
        || !matches!(u.host_str(), Some("download.maxmind.com")) && u.host_str() != Some(R2_HOST)
    {
        return Err(bad("地区数据源重定向不受信任"));
    }
    Ok(u)
}
fn status_error(status: StatusCode) -> Error {
    match status.as_u16() {
        401 | 403 => bad(
            "MaxMind 认证失败或账户没有 GeoLite City / ASN 下载权限，请检查账户 ID、许可密钥和数据库授权",
        ),
        429 => bad("地区数据源下载次数已达上限，请稍后重试"),
        _ => bad("地区数据源暂不可用，请稍后重试"),
    }
}
async fn bounded_body(mut response: reqwest::Response) -> Api<Vec<u8>> {
    if !response.status().is_success() {
        return Err(status_error(response.status()));
    }
    if response
        .content_length()
        .is_some_and(|v| v > MAX_ARCHIVE as u64)
    {
        return Err(bad("地区数据库下载超出限制"));
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| bad("地区数据库下载中断"))?
    {
        if bytes.len() + chunk.len() > MAX_ARCHIVE {
            return Err(bad("地区数据库下载超出限制"));
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}
fn unpack(bytes: &[u8], edition: Option<&str>) -> Api<Vec<u8>> {
    let gzip = flate2::read::GzDecoder::new(bytes);
    if edition.is_none() {
        let mut out = Vec::new();
        gzip.take(MAX_DB as u64 + 1)
            .read_to_end(&mut out)
            .map_err(|_| bad("地区数据库解压失败"))?;
        if out.len() > MAX_DB {
            return Err(bad("地区数据库解压超出限制"));
        }
        return Ok(out);
    }
    let edition = edition.unwrap();
    let filename = format!("{edition}.mmdb");
    // Never extract paths to disk. Bound total decompression as well as the chosen file.
    let mut archive = tar::Archive::new(gzip.take((MAX_DB + 8 * 1024 * 1024 + 1) as u64));
    let mut out = None;
    let mut entries = 0;
    for entry in archive.entries().map_err(|_| bad("地区数据库压缩包无效"))? {
        entries += 1;
        if entries > 64 {
            return Err(bad("地区数据库压缩包条目超出限制"));
        }
        let mut entry = entry.map_err(|_| bad("地区数据库压缩包不完整"))?;
        let path = entry.path().map_err(|_| bad("地区数据库文件名无效"))?;
        if path.file_name().and_then(|v| v.to_str()) != Some(filename.as_str()) {
            continue;
        }
        if !entry.header().entry_type().is_file() || entry.size() > MAX_DB as u64 || out.is_some() {
            return Err(bad("地区数据库文件无效"));
        }
        let mut data = Vec::new();
        entry
            .read_to_end(&mut data)
            .map_err(|_| bad("地区数据库解压失败"))?;
        let reader = maxminddb::Reader::from_source(data.as_slice())
            .map_err(|_| bad("不是有效的 MaxMind 数据库"))?;
        if reader.metadata.database_type != edition {
            return Err(bad("MaxMind 数据库类型不符"));
        }
        out = Some(data);
    }
    out.ok_or_else(|| bad("压缩包中缺少所需的 MaxMind 数据库"))
}
async fn fetch_maxmind(
    client: &reqwest::Client,
    account: &str,
    key: &str,
    edition: &'static str,
) -> Api<Vec<u8>> {
    let mut response = client
        .get(format!(
            "https://download.maxmind.com/geoip/databases/{edition}/download?suffix=tar.gz"
        ))
        .basic_auth(account, Some(key))
        .send()
        .await
        .map_err(|_| bad("MaxMind 下载连接失败"))?;
    for _ in 0..3 {
        if !response.status().is_redirection() {
            break;
        }
        let location = response
            .headers()
            .get(reqwest::header::LOCATION)
            .and_then(|v| v.to_str().ok())
            .ok_or_else(|| bad("地区数据源重定向无效"))?;
        let u = redirect_url(location)?;
        // Basic auth is deliberately confined to the initial MaxMind request.
        response = client
            .get(u)
            .send()
            .await
            .map_err(|_| bad("地区数据库下载连接失败"))?;
    }
    let bytes = bounded_body(response).await?;
    tokio::task::spawn_blocking(move || unpack(&bytes, Some(edition)))
        .await
        .map_err(|_| bad("MaxMind 数据库解压失败"))?
}
async fn fetch(s: &App, uid: i64) -> Api<()> {
    let row = sqlx::query("SELECT provider,account_id,credential FROM geoip_provider_settings")
        .fetch_one(&s.db)
        .await?;
    let maxmind = row.get::<String, _>("provider") == "maxmind";
    let client = reqwest::Client::builder()
        .user_agent("Astriva-GeoIP/2")
        .timeout(Duration::from_secs(90))
        .connect_timeout(Duration::from_secs(15))
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|_| bad("下载服务不可用"))?;
    if maxmind {
        let account: String = row.get("account_id");
        let encrypted: String = row.get("credential");
        if account.is_empty() || encrypted.is_empty() {
            return Err(bad("请先保存 MaxMind 账户 ID 和许可密钥"));
        }
        let key = zeroize::Zeroizing::new(secrets::open(s, &encrypted)?);
        // Keep the old pair available until both archives and both MMDBs validate.
        let city = fetch_maxmind(&client, &account, &key, "GeoLite2-City").await?;
        let asn = fetch_maxmind(&client, &account, &key, "GeoLite2-ASN").await?;
        return subscription_access::install_databases(
            s,
            uid,
            city,
            "MaxMind GeoLite City · GeoNames",
            Some(asn),
        )
        .await;
    }
    let bytes = {
        let mut found = None;
        for month in [
            Utc::now(),
            Utc::now()
                .checked_sub_months(chrono::Months::new(1))
                .unwrap(),
        ] {
            let url = format!(
                "https://download.db-ip.com/free/dbip-country-lite-{}-{:02}.mmdb.gz",
                month.year(),
                month.month()
            );
            let response = client
                .get(url)
                .send()
                .await
                .map_err(|_| bad("地区数据库下载连接失败"))?;
            if response.status() == StatusCode::NOT_FOUND {
                continue;
            }
            found = Some(bounded_body(response).await?);
            break;
        }
        found.ok_or_else(|| bad("近期地区数据库暂未发布，请稍后重试"))?
    };
    let data = tokio::task::spawn_blocking(move || unpack(&bytes, None))
        .await
        .map_err(|_| bad("地区数据库解压失败"))??;
    subscription_access::install(s, uid, data, "DB-IP Lite · CC BY 4.0").await
}
pub async fn download(State(s): State<App>, h: HeaderMap) -> Api<Json<Value>> {
    let a = auth::admin(&s, &h, true).await?;
    auth::rate(&s, "geoip-update", &a.user.id.to_string(), 60, 2).await?;
    let _permit = s
        .subscription_access
        .updates
        .clone()
        .try_acquire_owned()
        .map_err(|_| bad("地区数据库正在更新"))?;
    tokio::time::timeout(Duration::from_secs(240), fetch(&s, a.user.id))
        .await
        .map_err(|_| bad("地区数据库更新超时，请查看更新时间后重试"))??;
    Ok(Json(json!({"ok":true})))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn redirect_allowlist() {
        assert!(redirect_url(&format!("https://{R2_HOST}/file?signature=private")).is_ok());
        for u in [
            "http://download.maxmind.com/x",
            "https://download.maxmind.com.evil.test/x",
            "https://localhost/x",
            "https://127.0.0.1/x",
            "https://a:b@download.maxmind.com/x",
            "https://download.maxmind.com:444/x",
        ] {
            assert!(redirect_url(u).is_err());
        }
    }
    #[test]
    fn invalid_archive_rejected() {
        assert!(unpack(b"not gzip", Some("GeoLite2-City")).is_err());
        assert!(unpack(b"not gzip", None).is_err());
    }
}
