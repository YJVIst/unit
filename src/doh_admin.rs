//! Administration for local DoH. DNS providers only receive the public resolver endpoint, never private records.
use crate::{Api, App, Error, auth, bad, builtin_doh, secrets};
use axum::{
    Json,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::Row;
use std::{net::IpAddr, time::Duration};
fn conflict() -> Error {
    Error(StatusCode::CONFLICT, "配置已变化，请刷新后重试".into())
}
fn missing() -> Error {
    Error(StatusCode::NOT_FOUND, "记录不存在".into())
}
pub async fn settings(State(s): State<App>, h: HeaderMap) -> Api<Json<Value>> {
    auth::admin(&s, &h, false).await?;
    let c:Value=sqlx::query_scalar("SELECT jsonb_build_object('enabled',enabled,'ready',resolver_ready,'all_plans',all_plans,'plan_ids',plan_ids,'version',version,'address',dns_address,'dns_name',dns_name) FROM builtin_doh_settings").fetch_one(&s.db).await?;
    let plans:Vec<Value>=sqlx::query_scalar("SELECT jsonb_build_object('id',id,'name',name,'enabled',enabled) FROM plans WHERE NOT deleted ORDER BY id").fetch_all(&s.db).await?;
    let count:i64=sqlx::query_scalar("SELECT count(*) FROM builtin_doh_users d JOIN users u ON u.id=d.user_id JOIN proxy_credentials pc ON pc.user_id=d.user_id AND pc.token_hash=d.credential_hash JOIN grants g ON g.user_id=u.id AND g.enabled JOIN plans p ON p.id=g.plan_id CROSS JOIN builtin_doh_settings b WHERE b.enabled AND b.resolver_ready AND (b.all_plans OR g.plan_id=ANY(b.plan_ids)) AND u.enabled AND NOT u.subscription_frozen AND u.deleted_at IS NULL AND (g.one_time OR g.expires_at>now()) AND g.upload::numeric+g.download<g.quota_bytes AND p.enabled AND NOT p.deleted").fetch_one(&s.db).await?;
    Ok(Json(
        json!({"config":c,"plans":plans,"authorized_users":count}),
    ))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Scope {
    all_plans: bool,
    plan_ids: Vec<i64>,
    version: i64,
}
pub async fn save(
    State(s): State<App>,
    h: HeaderMap,
    Json(mut b): Json<Scope>,
) -> Api<Json<Value>> {
    let a = auth::admin(&s, &h, true).await?;
    b.plan_ids.sort();
    b.plan_ids.dedup();
    if b.plan_ids.len() > 1000 {
        return Err(bad("套餐数量超出限制"));
    }
    let count: i64 =
        sqlx::query_scalar("SELECT count(*) FROM plans WHERE id=ANY($1) AND NOT deleted")
            .bind(&b.plan_ids)
            .fetch_one(&s.db)
            .await?;
    if count != b.plan_ids.len() as i64 {
        return Err(bad("所选套餐不存在"));
    }
    let mut tx = s.db.begin().await?;
    if sqlx::query("UPDATE builtin_doh_settings SET all_plans=$1,plan_ids=$2,version=version+1,updated_at=now() WHERE version=$3").bind(b.all_plans).bind(b.plan_ids).bind(b.version).execute(&mut *tx).await?.rows_affected()!=1{return Err(conflict())}
    auth::event(&mut tx, Some(a.user.id), "doh.scope", None, "").await?;
    tx.commit().await?;
    settings(State(s), h).await
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Version {
    version: i64,
}
pub async fn activate(
    State(s): State<App>,
    h: HeaderMap,
    Json(b): Json<Version>,
) -> Api<Json<Value>> {
    let a = auth::admin(&s, &h, true).await?;
    crate::doh_remote::require_local(&s).await?;
    auth::rate(&s, "doh-activate", &a.user.id.to_string(), 60, 5).await?;
    let c = builtin_doh::config(&s).await?;
    if !c.enabled {
        return Err(bad("请先启用私有 DoH"));
    }
    if c.version != b.version {
        return Err(conflict());
    }
    let domain = builtin_doh::fqdn(&c.hostname, &c.zone_name)?;
    let (_, https, detail) = crate::domains::inspect_doh(&s, &format!("https://{domain}")).await;
    if !https {
        return Err(bad(&detail));
    }
    let mut tx = s.db.begin().await?;
    if sqlx::query("UPDATE builtin_doh_settings SET resolver_ready=true,version=version+1,updated_at=now() WHERE enabled AND version=$1").bind(b.version).execute(&mut *tx).await?.rows_affected()!=1{return Err(conflict())}
    auth::event(&mut tx, Some(a.user.id), "doh.activate", None, &domain).await?;
    tx.commit().await?;
    settings(State(s), h).await
}
fn domain(value: &str) -> Api<String> {
    let v = value.trim().trim_end_matches('.').to_ascii_lowercase();
    builtin_doh::fqdn("@", &v)?;
    Ok(v)
}
fn inside(name: &str, zone: &str) -> bool {
    name == zone || name.strip_suffix(zone).is_some_and(|p| p.ends_with('.'))
}
pub async fn zones(State(s): State<App>, h: HeaderMap) -> Api<Json<Value>> {
    auth::admin(&s, &h, false).await?;
    let rows: Vec<Value> =
        sqlx::query_scalar("SELECT to_jsonb(z) FROM builtin_doh_zones z ORDER BY name")
            .fetch_all(&s.db)
            .await?;
    Ok(Json(json!({"items":rows})))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Zone {
    name: String,
    enabled: bool,
}
pub async fn add_zone(State(s): State<App>, h: HeaderMap, Json(b): Json<Zone>) -> Api<Json<Value>> {
    let a = auth::admin(&s, &h, true).await?;
    let name = domain(&b.name)?;
    let mut tx = s.db.begin().await?;
    sqlx::query("SELECT pg_advisory_xact_lock(794041046)")
        .execute(&mut *tx)
        .await?;
    let c = builtin_doh::config(&s).await?;
    if !c.zone_name.is_empty() && inside(&builtin_doh::fqdn(&c.hostname, &c.zone_name)?, &name) {
        return Err(bad("私有区域不能包含 DoH 入口域名"));
    }
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM builtin_doh_zones")
        .fetch_one(&mut *tx)
        .await?;
    if count >= 1000 {
        return Err(bad("私有区域数量达到上限"));
    }
    let id:Option<i64>=sqlx::query_scalar("INSERT INTO builtin_doh_zones(name,enabled) VALUES($1,$2) ON CONFLICT(name) DO NOTHING RETURNING id").bind(&name).bind(b.enabled).fetch_optional(&mut *tx).await?;
    let id = id.ok_or_else(|| bad("该区域已存在"))?;
    auth::event(&mut tx, Some(a.user.id), "doh.zone.add", Some(id), &name).await?;
    tx.commit().await?;
    Ok(Json(json!({"id":id})))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ZoneUpdate {
    enabled: bool,
    version: i64,
}
pub async fn update_zone(
    State(s): State<App>,
    h: HeaderMap,
    Path(id): Path<i64>,
    Json(b): Json<ZoneUpdate>,
) -> Api<Json<Value>> {
    let a = auth::admin(&s, &h, true).await?;
    let mut tx = s.db.begin().await?;
    if sqlx::query(
        "UPDATE builtin_doh_zones SET enabled=$1,version=version+1 WHERE id=$2 AND version=$3",
    )
    .bind(b.enabled)
    .bind(id)
    .bind(b.version)
    .execute(&mut *tx)
    .await?
    .rows_affected()
        != 1
    {
        return Err(conflict());
    }
    auth::event(&mut tx, Some(a.user.id), "doh.zone.toggle", Some(id), "").await?;
    tx.commit().await?;
    Ok(Json(json!({"ok":true})))
}
pub async fn records(State(s): State<App>, h: HeaderMap) -> Api<Json<Value>> {
    auth::admin(&s, &h, false).await?;
    let rows: Vec<Value> = sqlx::query_scalar(
        "SELECT to_jsonb(r) FROM builtin_doh_records r ORDER BY name,record_type,id LIMIT 10001",
    )
    .fetch_all(&s.db)
    .await?;
    Ok(Json(json!({"items":rows})))
}
pub async fn remove_zone(
    State(s): State<App>,
    h: HeaderMap,
    Path(id): Path<i64>,
    Json(b): Json<Version>,
) -> Api<Json<Value>> {
    let a = auth::admin(&s, &h, true).await?;
    let mut tx = s.db.begin().await?;
    sqlx::query("SELECT pg_advisory_xact_lock(794041046)")
        .execute(&mut *tx)
        .await?;
    let zone: Option<(String, i64)> =
        sqlx::query_as("SELECT name,version FROM builtin_doh_zones WHERE id=$1 FOR UPDATE")
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?;
    let (name, version) = zone.ok_or_else(missing)?;
    if version != b.version {
        return Err(conflict());
    }
    let has_records: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM builtin_doh_records WHERE zone_id=$1)")
            .bind(id)
            .fetch_one(&mut *tx)
            .await?;
    if has_records {
        return Err(bad("区域内还有解析记录，请先删除记录后再删除区域。"));
    }
    sqlx::query("DELETE FROM builtin_doh_zones WHERE id=$1")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    auth::event(&mut tx, Some(a.user.id), "doh.zone.delete", Some(id), &name).await?;
    tx.commit().await?;
    Ok(Json(json!({"ok":true})))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecordInput {
    zone_id: i64,
    name: String,
    record_type: String,
    value: String,
    ttl: i32,
    enabled: bool,
    #[serde(default)]
    version: i64,
}
async fn record(s: &App, h: HeaderMap, id: Option<i64>, b: RecordInput) -> Api<Json<Value>> {
    let a = auth::admin(s, &h, true).await?;
    let mut tx = s.db.begin().await?;
    sqlx::query("SELECT pg_advisory_xact_lock(794041046)")
        .execute(&mut *tx)
        .await?;
    let zone: Option<String> = sqlx::query_scalar("SELECT name FROM builtin_doh_zones WHERE id=$1")
        .bind(b.zone_id)
        .fetch_optional(&mut *tx)
        .await?;
    let zone = zone.ok_or_else(missing)?;
    let name = if b.name.trim() == "@" {
        zone.clone()
    } else {
        domain(&b.name)?
    };
    if !inside(&name, &zone) {
        return Err(bad("记录名称必须属于所选私有区域，请填写完整域名"));
    }
    let ip: IpAddr = b
        .value
        .trim()
        .parse()
        .map_err(|_| bad("请输入有效的 IP 地址"))?;
    if !matches!(
        (b.record_type.as_str(), ip),
        ("A", IpAddr::V4(_)) | ("AAAA", IpAddr::V6(_))
    ) || ip.is_unspecified()
        || ip.is_multicast()
        || !(15..=300).contains(&b.ttl)
    {
        return Err(bad("记录类型、IP 地址或 TTL 无效"));
    }
    let total: i64 = sqlx::query_scalar("SELECT count(*) FROM builtin_doh_records")
        .fetch_one(&mut *tx)
        .await?;
    let same: i64 =
        sqlx::query_scalar("SELECT count(*) FROM builtin_doh_records WHERE name=$1 AND id<>$2")
            .bind(&name)
            .bind(id.unwrap_or(0))
            .fetch_one(&mut *tx)
            .await?;
    if (id.is_none() && total >= 10000) || same >= 64 {
        return Err(bad("记录数量达到上限"));
    }
    let duplicate:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM builtin_doh_records WHERE zone_id=$1 AND name=$2 AND record_type=$3 AND value=$4 AND id<>$5)").bind(b.zone_id).bind(&name).bind(&b.record_type).bind(ip.to_string()).bind(id.unwrap_or(0)).fetch_one(&mut *tx).await?;
    if duplicate {
        return Err(bad("相同记录已存在"));
    }
    let saved: i64 = if let Some(id) = id {
        sqlx::query_scalar("UPDATE builtin_doh_records SET zone_id=$1,name=$2,record_type=$3,value=$4,ttl=$5,enabled=$6,version=version+1 WHERE id=$7 AND version=$8 RETURNING id").bind(b.zone_id).bind(&name).bind(b.record_type).bind(ip.to_string()).bind(b.ttl).bind(b.enabled).bind(id).bind(b.version).fetch_optional(&mut *tx).await?.ok_or_else(conflict)?
    } else {
        sqlx::query_scalar("INSERT INTO builtin_doh_records(zone_id,name,record_type,value,ttl,enabled) VALUES($1,$2,$3,$4,$5,$6) RETURNING id").bind(b.zone_id).bind(&name).bind(b.record_type).bind(ip.to_string()).bind(b.ttl).bind(b.enabled).fetch_one(&mut *tx).await?
    };
    auth::event(
        &mut tx,
        Some(a.user.id),
        "doh.record.save",
        Some(saved),
        &name,
    )
    .await?;
    tx.commit().await?;
    Ok(Json(json!({"id":saved})))
}
pub async fn add_record(
    State(s): State<App>,
    h: HeaderMap,
    Json(b): Json<RecordInput>,
) -> Api<Json<Value>> {
    record(&s, h, None, b).await
}
pub async fn update_record(
    State(s): State<App>,
    h: HeaderMap,
    Path(id): Path<i64>,
    Json(b): Json<RecordInput>,
) -> Api<Json<Value>> {
    record(&s, h, Some(id), b).await
}
pub async fn remove_record(
    State(s): State<App>,
    h: HeaderMap,
    Path(id): Path<i64>,
) -> Api<Json<Value>> {
    let a = auth::admin(&s, &h, true).await?;
    let mut tx = s.db.begin().await?;
    if sqlx::query("DELETE FROM builtin_doh_records WHERE id=$1")
        .bind(id)
        .execute(&mut *tx)
        .await?
        .rows_affected()
        == 0
    {
        return Err(missing());
    }
    auth::event(&mut tx, Some(a.user.id), "doh.record.delete", Some(id), "").await?;
    tx.commit().await?;
    Ok(Json(json!({"ok":true})))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DnsInput {
    address: String,
    version: i64,
}
pub(crate) async fn cf(
    s: &App,
    c: &builtin_doh::Config,
    method: reqwest::Method,
    path: &str,
    body: Option<Value>,
) -> Api<Value> {
    let client = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(4))
        .timeout(Duration::from_secs(12))
        .build()
        .map_err(|_| bad("Cloudflare 连接失败"))?;
    let mut req = client
        .request(method, format!("{}{path}", builtin_doh::api_base(s)))
        .bearer_auth(secrets::open(s, &c.credential)?);
    if let Some(body) = body {
        req = req.json(&body)
    }
    let mut r = req
        .send()
        .await
        .map_err(|_| bad("Cloudflare 暂时不可达，请重试"))?;
    if !r.status().is_success() {
        return Err(bad("Cloudflare 请求失败，请检查 DNS Edit 权限及网络"));
    }
    let mut bytes = vec![];
    while let Some(v) = r.chunk().await.map_err(|_| bad("Cloudflare 响应异常"))? {
        if bytes.len() + v.len() > 2 * 1024 * 1024 {
            return Err(bad("Cloudflare 响应过大"));
        }
        bytes.extend_from_slice(&v)
    }
    let v: Value = serde_json::from_slice(&bytes).map_err(|_| bad("Cloudflare 响应异常"))?;
    if v["success"] != true {
        return Err(bad("Cloudflare 操作失败"));
    }
    Ok(v["result"].clone())
}
pub async fn dns(State(s): State<App>, h: HeaderMap, Json(b): Json<DnsInput>) -> Api<Json<Value>> {
    let a = auth::admin(&s, &h, true).await?;
    crate::doh_remote::require_local(&s).await?;
    auth::rate(&s, "doh-dns", &a.user.id.to_string(), 60, 5).await?;
    let ip: IpAddr = b
        .address
        .trim()
        .parse()
        .map_err(|_| bad("请填写主控公网 IP"))?;
    if !crate::domains::public_ip(ip) {
        return Err(bad("请填写主控公网 IP"));
    }
    // Serialize rare administrative provider mutations; do not touch user billing transactions.
    let mut tx = s.db.begin().await?;
    sqlx::query("SELECT pg_advisory_xact_lock(794041047)")
        .execute(&mut *tx)
        .await?;
    let c = builtin_doh::config(&s).await?;
    if !c.enabled || c.credential.is_empty() {
        return Err(bad("请先启用并保存供应商配置"));
    }
    if c.version != b.version {
        return Err(conflict());
    }
    let (id, name) = write_dns(&s, &c, &mut tx, ip).await?;
    if sqlx::query("UPDATE builtin_doh_settings SET dns_address=$1,dns_record_id=$2,dns_zone_id=$3,dns_name=$4,resolver_ready=false,version=version+1 WHERE version=$5").bind(ip.to_string()).bind(&id).bind(&c.zone_id).bind(&name).bind(b.version).execute(&mut *tx).await?.rows_affected()!=1{return Err(conflict())}
    auth::event(&mut tx, Some(a.user.id), "doh.dns.configure", None, &name).await?;
    tx.commit().await?;
    // Old domain records are retained deliberately: never delete an existing DNS name during endpoint migration.
    settings(State(s), h).await
}

pub(crate) async fn write_dns(
    s: &App,
    c: &builtin_doh::Config,
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    ip: IpAddr,
) -> Api<(String, String)> {
    let row = sqlx::query(
        "SELECT instance_id,dns_record_id,dns_zone_id,dns_name FROM builtin_doh_settings",
    )
    .fetch_one(&mut **tx)
    .await?;
    let name = builtin_doh::fqdn(&c.hostname, &c.zone_name)?;
    let marker = format!("Astriva DoH {}", row.get::<uuid::Uuid, _>("instance_id"));
    let rows = cf(
        s,
        c,
        reqwest::Method::GET,
        &format!("/zones/{}/dns_records?name={name}&per_page=100", c.zone_id),
        None,
    )
    .await?;
    let rows = rows.as_array().ok_or_else(|| bad("Cloudflare 响应异常"))?;
    if rows.len() > 1 || rows.iter().any(|r| !crate::doh_dns::owned_comment(c, r["comment"].as_str())) {
        return Err(bad("该主机名已有非本面板管理的记录，请更换 DoH 主机名"));
    }
    let body = json!({"type":if ip.is_ipv4(){"A"}else{"AAAA"},"name":name,"content":ip.to_string(),"proxied":c.proxied,"ttl":1,"comment":marker});
    let (method, path) = if let Some(r) = rows.first() {
        let id = r["id"]
            .as_str()
            .filter(|x| x.len() == 32 && x.bytes().all(|b| b.is_ascii_hexdigit()))
            .ok_or_else(|| bad("Cloudflare 记录 ID 无效"))?;
        (
            reqwest::Method::PUT,
            format!("/zones/{}/dns_records/{id}", c.zone_id),
        )
    } else {
        (
            reqwest::Method::POST,
            format!("/zones/{}/dns_records", c.zone_id),
        )
    };
    let r = cf(s, c, method, &path, Some(body)).await?;
    let id = r["id"]
        .as_str()
        .filter(|x| x.len() == 32 && x.bytes().all(|b| b.is_ascii_hexdigit()))
        .ok_or_else(|| bad("Cloudflare 记录 ID 无效"))?;
    Ok((id.to_owned(), name))
}
