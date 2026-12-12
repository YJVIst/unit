//! Manual enrollment, credential fencing and narrowly scoped retirement receipts.
use crate::{Api, App, auth, bad, client_ip, network, secrets};
use axum::{
    Json,
    extract::{ConnectInfo, Path, Query, State},
    http::HeaderMap,
};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::{Postgres, Row, Transaction};
use std::net::SocketAddr;
use uuid::Uuid;
use astriva_protocol::AgentConfig;
fn name(value: &str) -> Api<&str> {
    let value = value.trim();
    if value.is_empty() || value.chars().count() > 64 || value.chars().any(char::is_control) {
        Err(bad("服务器名称需为 1–64 个字符"))
    } else {
        Ok(value)
    }
}
pub async fn list(State(s): State<App>, h: HeaderMap) -> Api<Json<Value>> {
    auth::admin(&s, &h, false).await?;
    let mut items:Vec<Value>=sqlx::query_scalar("WITH traffic AS (SELECT server_id,sum(upload)::bigint up,sum(download)::bigint down FROM usage_cursors GROUP BY server_id) SELECT (to_jsonb(s)-'token_hash'-'ssh_port'-'fingerprint'-'previous_addresses')||jsonb_build_object('traffic_upload',COALESCE(t.up,0),'traffic_download',COALESCE(t.down,0),'online',COALESCE(s.last_seen>now()-interval '30 seconds',false)) FROM servers s LEFT JOIN traffic t ON t.server_id=s.id WHERE NOT s.deleted ORDER BY s.id").fetch_all(&s.db).await?;
    // Old agents may only report the egress address. Resolve those entries
    // from the local geography database without issuing per-server HTTP calls.
    let missing = |row: &Value| row["inventory"]["country_code"].as_str().unwrap_or("").is_empty()
        && row["host"].as_str().is_some_and(|ip| !ip.is_empty());
    if items.iter().any(missing)
        && let Ok(geo) = crate::subscription_access::geography(&s).await {
        for row in items.iter_mut().filter(|r| missing(r)) {
            if let Some(code) = row["host"].as_str().and_then(|ip| geo.country(ip)) {
                row["inventory"]["country_code"] = json!(code);
            }
        }
    }
    Ok(Json(json!({"items":items})))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Create {
    name: String,
    #[serde(default)]
    enable_bbr: bool,
}
async fn issue(s: &App, tx: &mut Transaction<'_, Postgres>, id: i64, bbr: bool) -> Api<Value> {
    let token = auth::random_token();
    let ticket = auth::random_token();
    let config = AgentConfig {
        enable_bbr: bbr,
        controller: s.origin.clone(),
        token: token.clone(),
        core_path: "/usr/local/lib/astriva-agent/sing-box".into(),
        xray_path: astriva_protocol::default_xray_path(),
        data_dir: "/var/lib/astriva-agent".into(),
        stats_port: 19091,
    };
    sqlx::query("UPDATE servers SET token_hash=$2,deploy_state='manual',deploy_error='',last_seen=NULL,running=false,engine_report=NULL,engine_restarts='{}',applied_revision='',desired_revision='',last_error='',updater_seen=NULL WHERE id=$1").bind(id).bind(secrets::digest(&token)).execute(&mut **tx).await?;
    sqlx::query("DELETE FROM install_tickets WHERE server_id=$1 OR expires_at<now()")
        .bind(id)
        .execute(&mut **tx)
        .await?;
    sqlx::query("INSERT INTO install_tickets(token_hash,server_id,agent_config,expires_at,agent_token_hash) VALUES($1,$2,$3,now()+interval '10 minutes',$4)").bind(secrets::digest(&ticket)).bind(id).bind(secrets::seal(s,&serde_json::to_string(&config).map_err(|_|bad("生成配置失败"))?)?).bind(secrets::digest(&token)).execute(&mut **tx).await?;
    Ok(
        json!({"id":id,"command":format!(r#"( umask 077; f=$(mktemp); trap 'rm -f "$f"' EXIT; curl -fsSL '{}/install/{}/install.sh' -o "$f" && sh "$f" )"#,s.origin,ticket),"expires_in":600}),
    )
}
pub async fn create(
    State(s): State<App>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    h: HeaderMap,
    Json(b): Json<Create>,
) -> Api<Json<Value>> {
    let a = auth::admin(&s, &h, true).await?;
    let mut tx = s.db.begin().await?;
    let id:i64=sqlx::query_scalar("INSERT INTO servers(name,host,ssh_port,fingerprint,token_hash,enable_bbr) VALUES($1,'',22,'',$2,$3) RETURNING id").bind(name(&b.name)?).bind(secrets::digest(&auth::random_token())).bind(b.enable_bbr).fetch_one(&mut *tx).await?;
    let result = issue(&s, &mut tx, id, b.enable_bbr).await?;
    auth::event(
        &mut tx,
        Some(a.user.id),
        "server.create",
        Some(id),
        &client_ip(&s, &h, peer),
    )
    .await?;
    tx.commit().await?;
    Ok(Json(result))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Edit {
    name: String,
    #[serde(default)]
    enabled: Option<bool>,
}
pub async fn edit(
    State(s): State<App>,
    Path(id): Path<i64>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    h: HeaderMap,
    Json(b): Json<Edit>,
) -> Api<Json<Value>> {
    let a = auth::admin(&s, &h, true).await?;
    if b.enabled == Some(false) {
        crate::doh_remote::server_in_use(&s, id).await?;
    }
    let mut tx = s.db.begin().await?;
    if sqlx::query(
        "UPDATE servers SET name=$2,enabled=COALESCE($3,enabled) WHERE id=$1 AND NOT deleted",
    )
    .bind(id)
    .bind(name(&b.name)?)
    .bind(b.enabled)
    .execute(&mut *tx)
    .await?
    .rows_affected()
        == 0
    {
        return Err(bad("服务器不存在"));
    }
    auth::event(
        &mut tx,
        Some(a.user.id),
        "server.edit",
        Some(id),
        &client_ip(&s, &h, peer),
    )
    .await?;
    tx.commit().await?;
    Ok(Json(json!({"ok":true})))
}
pub async fn command(State(s): State<App>, Path(id): Path<i64>, h: HeaderMap) -> Api<Json<Value>> {
    rotate(s, id, h, false).await
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RestartEngine {
    engine: String,
    restart: i64,
}

pub async fn restart_engine(
    State(s): State<App>,
    Path(id): Path<i64>,
    h: HeaderMap,
    Json(b): Json<RestartEngine>,
) -> Api<Json<Value>> {
    let a = auth::admin(&s, &h, true).await?;
    if !matches!(b.engine.as_str(), "sing-box" | "Xray") || !(0..i64::MAX).contains(&b.restart) {
        return Err(bad("无效的内核或重启序号"));
    }
    // Accept one outstanding request per engine. A stale click must never restart it twice.
    let mut tx = s.db.begin().await?;
    let changed=sqlx::query("UPDATE servers SET engine_restarts=jsonb_set(engine_restarts,ARRAY[$2::text],to_jsonb($3::bigint+1))
        WHERE id=$1 AND enabled AND NOT deleted AND last_seen>now()-interval '30 seconds'
        AND engine_report->'states'->$2->>'state' IN ('running','failed','waiting')
        AND (engine_report->'states'->$2->>'restart')::bigint=$3
        AND coalesce((engine_restarts->>$2)::bigint,0)=$3")
        .bind(id).bind(&b.engine).bind(b.restart).execute(&mut *tx).await?.rows_affected();
    if changed != 1 {
        return Err(bad("内核已离线、空闲或正在重启，请刷新后重试"));
    }
    sqlx::query("SELECT bump_agent_config('server',$1)")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    auth::event(
        &mut tx,
        Some(a.user.id),
        "server.engine_restart",
        Some(id),
        &b.engine,
    )
    .await?;
    tx.commit().await?;
    Ok(Json(json!({"ok":true})))
}
pub async fn failover(State(s): State<App>, Path(id): Path<i64>, h: HeaderMap) -> Api<Json<Value>> {
    rotate(s, id, h, true).await
}
async fn rotate(s: App, id: i64, h: HeaderMap, failover: bool) -> Api<Json<Value>> {
    let a = auth::admin(&s, &h, true).await?;
    crate::doh_remote::server_in_use(&s, id).await?;
    auth::rate(&s, "server-enrollment", &a.user.id.to_string(), 60, 10).await?;
    let mut tx = s.db.begin().await?;
    let row = sqlx::query("SELECT * FROM servers WHERE id=$1 AND NOT deleted FOR UPDATE")
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(|| bad("服务器不存在"))?;
    if !failover && !row.get::<String, _>("agent_version").is_empty() {
        return Err(bad("已接入的服务器请使用故障切换"));
    }
    if !row.get::<bool, _>("enabled") {
        return Err(bad("请先启用服务器"));
    }
    if failover {
        sqlx::query("UPDATE servers SET previous_addresses=ARRAY(SELECT DISTINCT ip FROM (SELECT host ip FROM servers WHERE id=$1 UNION SELECT address FROM nodes WHERE server_id=$1 AND NOT deleted AND address=(SELECT host FROM servers WHERE id=$1) UNION SELECT unnest(previous_addresses) FROM servers WHERE id=$1) a WHERE ip<>''),host='',inventory='{}',network_tuning='{}',agent_version='',core_version='',xray_version='',updater_features='' WHERE id=$1").bind(id).execute(&mut *tx).await?;
        sqlx::query("UPDATE server_updates SET state='failed',message='故障切换已撤销旧接入',updated_at=now() WHERE server_id=$1 AND state IN('pending','running')").bind(id).execute(&mut *tx).await?;
        sqlx::query("DELETE FROM online_devices WHERE server_id=$1")
            .bind(id)
            .execute(&mut *tx)
            .await?;
        sqlx::query(
            "DELETE FROM node_online WHERE node_id IN(SELECT id FROM nodes WHERE server_id=$1)",
        )
        .bind(id)
        .execute(&mut *tx)
        .await?;
    }
    let result = issue(&s, &mut tx, id, row.get("enable_bbr")).await?;
    auth::event(
        &mut tx,
        Some(a.user.id),
        if failover {
            "server.failover"
        } else {
            "server.enrollment"
        },
        Some(id),
        "",
    )
    .await?;
    tx.commit().await?;
    Ok(Json(result))
}
#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Delete {
    #[serde(default)]
    force: bool,
}
pub async fn remove(
    State(s): State<App>,
    Path(id): Path<i64>,
    Query(b): Query<Delete>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    h: HeaderMap,
) -> Api<Json<Value>> {
    let a = auth::admin(&s, &h, true).await?;
    let mut tx = s.db.begin().await?;
    crate::doh_remote::server_in_use(&s, id).await?;
    let row=sqlx::query("SELECT *,COALESCE(last_seen>now()-interval '90 seconds' OR updater_seen>now()-interval '90 seconds',false) online FROM servers WHERE id=$1 AND NOT deleted FOR UPDATE").bind(id).fetch_optional(&mut *tx).await?.ok_or_else(||bad("服务器不存在"))?;
    let count: i64 =
        sqlx::query_scalar("SELECT count(*) FROM nodes WHERE server_id=$1 AND NOT deleted")
            .bind(id)
            .fetch_one(&mut *tx)
            .await?;
    if count > 0 && !b.force {
        return Err(bad("服务器仍有节点，请勾选强制删除"));
    }
    let online = row.get::<bool, _>("online");
    if online
        && !row
            .get::<String, _>("updater_features")
            .split(',')
            .any(|v| v == "retirement-v1")
    {
        return Err(bad("请先更新该服务器的被控维护服务，再执行在线卸载"));
    }
    let retirement = if online {
        let job = Uuid::new_v4();
        sqlx::query("INSERT INTO server_retirements(id,server_id,token_hash,state) VALUES($1,$2,$3,'pending')").bind(job).bind(id).bind(row.get::<Vec<u8>,_>("token_hash")).execute(&mut *tx).await?;
        Some(job)
    } else {
        None
    };
    sqlx::query("UPDATE nodes SET deleted=true,enabled=false WHERE server_id=$1 AND NOT deleted")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM node_plans WHERE node_id IN(SELECT id FROM nodes WHERE server_id=$1)")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "UPDATE servers SET deleted=true,enabled=false,running=false,token_hash=$2 WHERE id=$1",
    )
    .bind(id)
    .bind(secrets::digest(&auth::random_token()))
    .execute(&mut *tx)
    .await?;
    sqlx::query("DELETE FROM install_tickets WHERE server_id=$1")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("UPDATE server_updates SET state='failed',message='服务器已删除',updated_at=now() WHERE server_id=$1 AND state IN('pending','running')").bind(id).execute(&mut *tx).await?;
    auth::event(
        &mut tx,
        Some(a.user.id),
        "server.delete",
        Some(id),
        &client_ip(&s, &h, peer),
    )
    .await?;
    tx.commit().await?;
    Ok(Json(
        json!({"ok":true,"deleted_nodes":count,"retirement_id":retirement,"cleanup":if online{"pending"}else{"offline_revoked"}}),
    ))
}
pub async fn retirements(State(s): State<App>, h: HeaderMap) -> Api<Json<Value>> {
    auth::admin(&s, &h, false).await?;
    let items:Vec<Value>=sqlx::query_scalar("SELECT (to_jsonb(r)-'token_hash')||jsonb_build_object('server_name',s.name) FROM server_retirements r JOIN servers s ON s.id=r.server_id ORDER BY r.created_at DESC LIMIT 20").fetch_all(&s.db).await?;
    Ok(Json(json!({"items":items})))
}
pub async fn retirement(State(s): State<App>, h: HeaderMap) -> Api<Json<Value>> {
    let token = network::agent_token_hash(&h)?;
    // A revoked credential authorizes only its own fixed uninstall command/receipt.
    let task:Option<Value>=sqlx::query_scalar("SELECT jsonb_build_object('id',id,'action','uninstall','state',state) FROM server_retirements WHERE token_hash=$1 AND expires_at>now() AND state IN('pending','running')").bind(&token).fetch_optional(&s.agent_db).await?;
    if task.is_none() {
        network::agent_identity(&s, &h).await?;
    }
    Ok(Json(json!({"task":task})))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Receipt {
    state: String,
    message: String,
}
pub async fn retirement_report(
    State(s): State<App>,
    h: HeaderMap,
    Path(id): Path<Uuid>,
    Json(b): Json<Receipt>,
) -> Api<Json<Value>> {
    if !["running", "succeeded", "failed"].contains(&b.state.as_str()) || b.message.len() > 500 {
        return Err(bad("卸载结果无效"));
    }
    let token = network::agent_token_hash(&h)?;
    let n=sqlx::query("UPDATE server_retirements SET state=$3,message=$4,updated_at=now() WHERE id=$1 AND token_hash=$2 AND expires_at>now() AND (state IN('pending','running') OR state=$3)").bind(id).bind(token).bind(b.state).bind(b.message).execute(&s.agent_db).await?.rows_affected();
    if n == 0 {
        return Err(crate::unauthorized());
    }
    Ok(Json(json!({"ok":true})))
}

pub async fn save_inventory(
    tx: &mut Transaction<'_, Postgres>,
    id: i64,
    b: &astriva_protocol::NetworkInventory,
) -> Api<()> {
    if b.interfaces.len() > 64
        || (!b.country_code.is_empty() && !crate::subscription_access::COUNTRY_CODES.split_whitespace().any(|c|c==b.country_code))
        || b.provider.len() > 640
        || b.provider.chars().any(char::is_control)
        || b.public_ip.len() > 64
        || b.checked_at < 0
        || b.checked_at > chrono::Utc::now().timestamp() + 300
    {
        return Err(bad("网卡上报无效"));
    }
    for interface in &b.interfaces {
        if interface.name.is_empty()
            || interface.name.len() > 64
            || interface.name.chars().any(char::is_control)
            || interface.addresses.len() > 16
            || interface
                .addresses
                .iter()
                .any(|ip| ip.parse::<std::net::IpAddr>().is_err())
        {
            return Err(bad("网卡上报无效"));
        }
    }
    if b.public_detected {
        let ip = b
            .public_ip
            .parse::<std::net::IpAddr>()
            .map_err(|_| bad("出口 IP 无效"))?;
        if ip.is_unspecified() || ip.is_loopback() || ip.is_multicast() {
            return Err(bad("出口 IP 无效"));
        }
        let previous: String = sqlx::query_scalar("SELECT host FROM servers WHERE id=$1")
            .bind(id)
            .fetch_one(&mut **tx)
            .await?;
        if previous != b.public_ip {
            // Only literal addresses that tracked this server move automatically. Custom
            // domain names, SNI, certificates and independent connection addresses remain.
            let mut addresses: Vec<String> =
                sqlx::query_scalar("SELECT previous_addresses FROM servers WHERE id=$1")
                    .bind(id)
                    .fetch_one(&mut **tx)
                    .await?;
            addresses.push(previous);
            addresses.retain(|v| v.parse::<std::net::IpAddr>().is_ok());
            sqlx::query("UPDATE nodes SET address=$2,updated_at=now() WHERE server_id=$1 AND NOT deleted AND relay_port IS NULL AND address=ANY($3)").bind(id).bind(&b.public_ip).bind(addresses).execute(&mut **tx).await?;
            sqlx::query("UPDATE servers SET host=$2,previous_addresses='{}' WHERE id=$1")
                .bind(id)
                .bind(&b.public_ip)
                .execute(&mut **tx)
                .await?;
        }
    }
    sqlx::query("UPDATE servers SET inventory=$2,deploy_state='installed' WHERE id=$1 AND inventory IS DISTINCT FROM $2").bind(id).bind(json!(b)).execute(&mut **tx).await?;
    Ok(())
}
