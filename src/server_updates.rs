//! Node component selection and durable, bounded bulk update dispatch.
use crate::{Api, App, auth, bad, client_ip, maintenance};
use axum::{
    Json,
    extract::{ConnectInfo, Path, Query, State},
    http::HeaderMap,
};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::{Row, postgres::PgRow};
use std::net::SocketAddr;
use uuid::Uuid;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
struct Version([u32; 3], u32);
fn version(value: &str, core: bool) -> Option<Version> {
    let value = value
        .trim()
        .strip_prefix("sing-box version ")
        .unwrap_or(value.trim());
    let value = value.strip_prefix('v').unwrap_or(value);
    let (base, patch) = match value.split_once("-yjunit.") {
        Some((base, patch))
            if core && !patch.is_empty() && patch.bytes().all(|b| b.is_ascii_digit()) =>
        {
            (base, patch.parse().ok()?)
        }
        Some(_) => return None,
        None => (value, 0),
    };
    let parts: Vec<_> = base.split('.').collect();
    if parts.len() != 3
        || parts
            .iter()
            .any(|p| p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit()))
    {
        return None;
    }
    Some(Version(
        [
            parts[0].parse().ok()?,
            parts[1].parse().ok()?,
            parts[2].parse().ok()?,
        ],
        patch,
    ))
}
struct Release {
    data: Value,
    agent: Version,
    core: Version,
    xray: Option<Version>,
}
impl Release {
    fn parse(data: Value) -> Api<Self> {
        let agent = data["components"]["agent"]
            .as_str()
            .and_then(|v| version(v, false));
        let core = data["components"]["core"]
            .as_str()
            .and_then(|v| version(v, true));
        if data["components"]["maintenance_api"] != 1
            || data["version"]
                .as_str()
                .and_then(|v| version(v, false))
                .is_none()
        {
            return Err(bad("发布包缺少兼容的被控组件清单"));
        }
        let xray = data["components"]["xray"]
            .as_str()
            .map(|v| version(v, true).ok_or_else(|| bad("Xray 组件版本无效")))
            .transpose()?;
        Ok(Self {
            xray,
            data,
            agent: agent.ok_or_else(|| bad("发布包的 agent 版本无效"))?,
            core: core.ok_or_else(|| bad("发布包的内核版本无效"))?,
        })
    }
}
async fn release() -> Api<Release> {
    Release::parse(
        maintenance::request(reqwest::Method::POST, "/check-node", Some(json!({}))).await?,
    )
}
const SERVER: &str = "SELECT s.*, COALESCE(s.updater_seen>now()-interval '90 seconds',false) AS updater_online, EXISTS(SELECT 1 FROM server_updates WHERE server_id=s.id AND state IN('pending','running')) AS updating FROM servers s WHERE NOT s.deleted";
fn decision(row: &PgRow, r: &Release) -> (&'static str, &'static str) {
    if !row.get::<bool, _>("enabled") {
        return ("disabled", "服务器已停用");
    }
    if row.get::<bool, _>("updating") {
        return ("active", "已有更新任务");
    }
    if row.get::<String, _>("deploy_state") == "installing" {
        return ("installing", "服务器正在安装");
    }
    if !row.get::<bool, _>("updater_online") {
        return ("offline", "被控更新服务离线或尚未接入");
    }
    if !row
        .get::<String, _>("updater_features")
        .split(',')
        .any(|v| v == "node-repository-v1")
    {
        return (
            "migration_required",
            "旧维护服务需先通过接入命令迁移到独立节点更新源，原配置与计量日志会保留",
        );
    }
    let (Some(agent), Some(core)) = (
        version(row.get("agent_version"), false),
        version(row.get("core_version"), true),
    ) else {
        return (
            "unknown",
            "尚未收到可识别的 agent 或内核版本，请等待被控上报",
        );
    };
    let xr: Option<Version> = row
        .get::<String, _>("xray_version")
        .split_whitespace()
        .find_map(|v| version(v, true));
    if r.agent < agent
        || r.core < core
        || r.xray
            .zip(xr)
            .is_some_and(|(target, current)| target < current)
    {
        return ("newer", "已安装组件版本高于发布包，跳过以避免降级");
    }
    if r.agent == agent && r.core == core && r.xray.is_none_or(|target| Some(target) == xr) {
        return ("latest", "Agent 与内核已是最新版本");
    }
    // Updater version is only a compatibility guard, never an update trigger.
    let target = r.data["components"]["maintenance"]
        .as_str()
        .and_then(|v| version(v, false));
    let current = version(row.get("updater_version"), false);
    if target.is_none() || current.is_none() || target < current {
        return ("incompatible", "发布包不兼容当前更新服务，无法安全升级");
    }
    ("available", "发现新的 agent 或内核版本")
}
pub async fn check(State(s): State<App>, h: HeaderMap, Path(id): Path<i64>) -> Api<Json<Value>> {
    let a = auth::admin(&s, &h, true).await?;
    auth::rate(&s, "node-update-check", &a.user.id.to_string(), 60, 10).await?;
    let row = sqlx::query(&format!("{SERVER} AND s.id=$1"))
        .bind(id)
        .fetch_optional(&s.db)
        .await?
        .ok_or_else(|| bad("服务器不存在"))?;
    let r = release().await?;
    let (status, message) = decision(&row, &r);
    let jobs:Vec<Value>=sqlx::query_scalar("SELECT to_jsonb(j) FROM server_updates j WHERE server_id=$1 ORDER BY created_at DESC LIMIT 5").bind(id).fetch_all(&s.db).await?;
    Ok(Json(
        json!({"release":r.data,"available":status=="available","ready":row.get::<bool,_>("updater_online"),"status":status,"message":message,"jobs":jobs}),
    ))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Update {
    password: String,
    version: String,
}
pub async fn update(
    State(s): State<App>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    h: HeaderMap,
    Path(id): Path<i64>,
    Json(b): Json<Update>,
) -> Api<Json<Value>> {
    let uid = maintenance::reauth(&s, &h, b.password).await?;
    let r = release().await?;
    if r.data["version"] != b.version {
        return Err(bad("发布版本已变化，请重新检查"));
    }
    let mut tx = s.db.begin().await?;
    let row = sqlx::query(&format!("{SERVER} AND s.id=$1 FOR UPDATE OF s"))
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(|| bad("服务器不存在"))?;
    let (state, message) = decision(&row, &r);
    if state != "available" {
        return Err(bad(message));
    }
    let job = Uuid::new_v4();
    let inserted=sqlx::query("INSERT INTO server_updates(id,server_id,version,state,actor_id) VALUES($1,$2,$3,'pending',$4) ON CONFLICT DO NOTHING").bind(job).bind(id).bind(b.version).bind(uid).execute(&mut *tx).await?.rows_affected();
    if inserted == 0 {
        return Err(bad("该服务器已有更新任务"));
    }
    auth::event(
        &mut tx,
        Some(uid),
        "server.update",
        Some(id),
        &client_ip(&s, &h, peer),
    )
    .await?;
    tx.commit().await?;
    Ok(Json(json!({"id":job})))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Bulk {
    password: String,
    idempotency: Uuid,
}
pub async fn bulk(
    State(s): State<App>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    h: HeaderMap,
    Json(b): Json<Bulk>,
) -> Api<Json<Value>> {
    let uid = maintenance::reauth(&s, &h, b.password).await?;
    if let Some(actor) =
        sqlx::query_scalar::<_, i64>("SELECT actor_id FROM server_update_batches WHERE id=$1")
            .bind(b.idempotency)
            .fetch_optional(&s.db)
            .await?
    {
        if actor != uid {
            return Err(bad("更新批次已存在，请重新操作"));
        }
        return Ok(Json(json!({"id":b.idempotency})));
    }
    let r = release().await?;
    let mut tx = s.db.begin().await?;
    // Serialize bulk creators, while node heartbeats and unrelated work keep running.
    sqlx::query("SELECT pg_advisory_xact_lock(7461062828)")
        .execute(&mut *tx)
        .await?;
    let inserted=sqlx::query("INSERT INTO server_update_batches(id,actor_id,version,components) VALUES($1,$2,$3,$4) ON CONFLICT DO NOTHING").bind(b.idempotency).bind(uid).bind(r.data["version"].as_str().unwrap()).bind(&r.data["components"]).execute(&mut *tx).await?.rows_affected();
    if inserted == 0 {
        let actor: i64 =
            sqlx::query_scalar("SELECT actor_id FROM server_update_batches WHERE id=$1")
                .bind(b.idempotency)
                .fetch_one(&mut *tx)
                .await?;
        if actor != uid {
            return Err(bad("更新批次已存在，请重新操作"));
        }
        return Ok(Json(json!({"id":b.idempotency})));
    }
    let rows = sqlx::query(&format!("{SERVER} ORDER BY s.id FOR UPDATE OF s"))
        .fetch_all(&mut *tx)
        .await?;
    for row in rows {
        let id: i64 = row.get("id");
        let (state, mut message) = decision(&row, &r);
        let mut job = None;
        if state == "available" {
            job=sqlx::query_scalar::<_,Uuid>("INSERT INTO server_updates(id,server_id,version,state,actor_id,batch_id) VALUES($1,$2,$3,'pending',$4,$5) ON CONFLICT DO NOTHING RETURNING id")
                .bind(Uuid::new_v4()).bind(id).bind(r.data["version"].as_str().unwrap()).bind(uid).bind(b.idempotency).fetch_optional(&mut *tx).await?;
            if job.is_none() {
                message = "已有更新任务";
            }
        }
        sqlx::query("INSERT INTO server_update_batch_items(batch_id,server_id,server_name,job_id,reason) VALUES($1,$2,$3,$4,$5)").bind(b.idempotency).bind(id).bind(row.get::<String,_>("name")).bind(job).bind(message).execute(&mut *tx).await?;
    }
    auth::event(
        &mut tx,
        Some(uid),
        "server.bulk_update",
        None,
        &client_ip(&s, &h, peer),
    )
    .await?;
    tx.commit().await?;
    Ok(Json(json!({"id":b.idempotency})))
}
#[derive(Deserialize)]
pub struct Page {
    id: Option<Uuid>,
    page: Option<i64>,
    page_size: Option<i64>,
}
pub async fn batch(State(s): State<App>, h: HeaderMap, Query(q): Query<Page>) -> Api<Json<Value>> {
    auth::admin(&s, &h, false).await?;
    let size = crate::api::page_size(q.page_size, 20)?;
    let page = q.page.unwrap_or(1).clamp(1, 100000);
    let batch:Option<Value>=sqlx::query_scalar("SELECT to_jsonb(b) FROM server_update_batches b WHERE ($1::uuid IS NULL OR id=$1) ORDER BY created_at DESC LIMIT 1").bind(q.id).fetch_optional(&s.db).await?;
    let Some(batch) = batch else {
        return Ok(Json(json!({"batch":null,"items":[]})));
    };
    let id: Uuid = serde_json::from_value(batch["id"].clone()).map_err(|_| bad("更新批次无效"))?;
    let summary:Value=sqlx::query_scalar("SELECT jsonb_build_object('total',count(*),'skipped',count(*) FILTER(WHERE i.job_id IS NULL),'pending',count(*) FILTER(WHERE j.state='pending'),'running',count(*) FILTER(WHERE j.state='running'),'succeeded',count(*) FILTER(WHERE j.state='succeeded'),'failed',count(*) FILTER(WHERE j.state='failed')) FROM server_update_batch_items i LEFT JOIN server_updates j ON j.id=i.job_id WHERE i.batch_id=$1").bind(id).fetch_one(&s.db).await?;
    let items:Vec<Value>=sqlx::query_scalar("SELECT jsonb_build_object('server_id',i.server_id,'name',i.server_name,'state',COALESCE(j.state,'skipped'),'message',COALESCE(NULLIF(j.message,''),i.reason),'job_id',i.job_id) FROM server_update_batch_items i LEFT JOIN server_updates j ON j.id=i.job_id WHERE i.batch_id=$1 ORDER BY i.server_id LIMIT $2 OFFSET $3").bind(id).bind(size).bind((page-1)*size).fetch_all(&s.db).await?;
    Ok(Json(
        json!({"batch":batch,"summary":summary,"items":items,"page":page,"page_size":size}),
    ))
}
/// Existing updater agents already poll this queue. Claim at most three nodes per batch.
pub async fn claim(db: &sqlx::PgPool, server: i64, token: &[u8]) -> Api<Option<Value>> {
    let mut tx = db.begin().await?;
    sqlx::query("SELECT id FROM servers WHERE id=$1 AND token_hash=$2 AND NOT deleted AND enabled FOR SHARE").bind(server).bind(token).fetch_optional(&mut *tx).await?.ok_or_else(crate::unauthorized)?;
    let row=sqlx::query("SELECT * FROM server_updates WHERE server_id=$1 AND state IN('pending','running') ORDER BY created_at LIMIT 1").bind(server).fetch_optional(&mut *tx).await?;
    let Some(row) = row else { return Ok(None) };
    let id: Uuid = row.get("id");
    if let Some(batch) = row.get::<Option<Uuid>, _>("batch_id") {
        sqlx::query("SELECT id FROM server_update_batches WHERE id=$1 FOR UPDATE")
            .bind(batch)
            .execute(&mut *tx)
            .await?;
        let state: String =
            sqlx::query_scalar("SELECT state FROM server_updates WHERE id=$1 FOR UPDATE")
                .bind(id)
                .fetch_one(&mut *tx)
                .await?;
        if !["pending", "running"].contains(&state.as_str()) {
            return Ok(None);
        }
        if state == "pending" {
            let count: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM server_updates WHERE batch_id=$1 AND state='running'",
            )
            .bind(batch)
            .fetch_one(&mut *tx)
            .await?;
            if count >= 3 {
                return Ok(None);
            }
            sqlx::query("UPDATE server_updates SET state='running',message='已下发，等待被控执行更新',updated_at=now() WHERE id=$1").bind(id).execute(&mut *tx).await?;
        }
    }
    let job = sqlx::query_scalar(
        "SELECT to_jsonb(j) FROM server_updates j WHERE id=$1 AND state IN('pending','running')",
    )
    .bind(id)
    .fetch_optional(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(job)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_versions() {
        assert!(
            version("sing-box version 1.14.4-yjunit.10", true) > version("1.14.4-yjunit.3", true)
        );
        assert!(version("1.14.5", true) > version("1.14.4-yjunit.99", true));
        assert!(version("1.14.4-yjunit.3", true) > version("1.14.4", true));
        assert_eq!(version("v0.7.1", false), version("0.7.1", false));
        for v in [
            "",
            "unknown",
            "1.2",
            "1.2.3.4",
            "1.2.3-beta",
            "1.2.x",
            "1.2.3-yjunit.",
        ] {
            assert!(version(v, true).is_none(), "{v}");
        }
    }
}
