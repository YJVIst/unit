//! Single remote DoH orchestration. No provider/DB credential crosses the agent boundary.
use crate::{Api, App, Error, auth, bad, network, secrets};
use axum::{
    Json,
    extract::{Path, State},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::{Connection, Row};
use std::{
    collections::BTreeMap,
    net::{IpAddr, SocketAddr},
    sync::Arc,
    time::{Duration, Instant},
};
use astriva_doh::{Report, Snapshot, SyncReply, SyncRequest};
#[derive(Default)]
pub struct Cache(pub tokio::sync::Mutex<Option<(String, Arc<Snapshot>, Instant)>>);
fn conflict() -> Error {
    Error(StatusCode::CONFLICT, "配置已变化，请刷新后重试".into())
}
async fn assigned(s: &App, id: i64) -> Api<bool> {
    Ok(
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM doh_targets WHERE server_id=$1)")
            .bind(id)
            .fetch_one(&s.db)
            .await?,
    )
}
pub async fn settings(State(s): State<App>, h: HeaderMap) -> Api<Json<Value>> {
    auth::admin(&s, &h, false).await?;
    let deployment:Value=sqlx::query_scalar("SELECT jsonb_build_object('version',version,'managed',managed,'include_local',include_local,'active_local',active_local,'local_address',local_address,'pending',pending,'phase',phase,'last_error',last_error,'next_retry',next_retry,'switching',switching,'cert_domain',cert_domain,'cert_expires_at',cert_expires_at,'has_certificate',certificate<>'') FROM doh_deployment").fetch_one(&s.db).await?;
    let servers:Vec<Value>=sqlx::query_scalar("SELECT jsonb_build_object('id',s.id,'name',s.name,'host',s.host,'online',COALESCE(s.last_seen>now()-interval '30 seconds',false),'doh_capable',s.doh_capable,'selected',COALESCE(t.selected,false),'active',COALESCE(t.active,false),'synced',COALESCE(t.last_seen>now()-interval '10 seconds' AND t.applied_revision<>'',false),'last_error',COALESCE(t.last_error,''),'queued_batches',COALESCE(t.queued_batches,0)) FROM servers s LEFT JOIN doh_targets t ON t.server_id=s.id WHERE (s.enabled AND NOT s.deleted) OR t.server_id IS NOT NULL ORDER BY s.id").fetch_all(&s.db).await?;
    Ok(Json(json!({"deployment":deployment,"servers":servers})))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Prepare {
    version: i64,
    server_ids: Vec<i64>,
    include_local: bool,
    #[serde(default)]
    local_address: String,
}
pub async fn prepare(
    State(s): State<App>,
    h: HeaderMap,
    Json(mut b): Json<Prepare>,
) -> Api<Json<Value>> {
    let a = auth::admin(&s, &h, true).await?;
    auth::rate(&s, "doh-deployment", &a.user.id.to_string(), 60, 10).await?;
    b.server_ids.sort_unstable();
    b.server_ids.dedup();
    if b.server_ids.len() > 32 || (b.server_ids.is_empty() && !b.include_local) {
        return Err(bad("请至少选择一个解析位置，远端最多 32 台"));
    }
    let c = crate::builtin_doh::config(&s).await?;
    if !c.enabled || c.credential.is_empty() {
        return Err(bad("请先启用私有 DoH 并保存 DNS 供应商"));
    }
    let domain = crate::builtin_doh::fqdn(&c.hostname, &c.zone_name)?;
    let mut tx = s.db.begin().await?;
    sqlx::query("SELECT pg_advisory_xact_lock(794041047)")
        .execute(&mut *tx)
        .await?;
    let d = sqlx::query("SELECT * FROM doh_deployment FOR UPDATE")
        .fetch_one(&mut *tx)
        .await?;
    if d.get::<i64, _>("version") != b.version || d.get::<bool, _>("switching") {
        return Err(conflict());
    }
    let local = if b.local_address.trim().is_empty() {
        d.get::<String, _>("local_address")
    } else {
        b.local_address.trim().to_string()
    };
    if b.include_local && !local.parse::<IpAddr>().is_ok_and(crate::domains::public_ip) {
        return Err(bad("请选择面板本机公网 IP"));
    }
    for id in &b.server_ids {
        let row=sqlx::query("SELECT host,doh_capable,enabled AND NOT deleted AND last_seen>now()-interval '30 seconds' AS online FROM servers WHERE id=$1 FOR UPDATE").bind(id).fetch_optional(&mut *tx).await?.ok_or_else(||bad("服务器不存在"))?;
        if !row.get::<bool, _>("doh_capable") {
            return Err(bad("所选服务器需先更新 Agent"));
        }
        if !row.get::<bool, _>("online")
            || !row
                .get::<String, _>("host")
                .parse::<IpAddr>()
                .is_ok_and(crate::domains::public_ip)
        {
            return Err(bad("请选择在线且已上报公网 IP 的服务器"));
        }
        if sqlx::query_scalar::<_,bool>("SELECT EXISTS(SELECT 1 FROM nodes WHERE server_id=$1 AND enabled AND NOT deleted AND port=443)").bind(id).fetch_one(&mut *tx).await?{return Err(bad("所选服务器 443 已被节点占用"))}
    }
    let old: Vec<i64> = sqlx::query_scalar("SELECT server_id FROM doh_targets")
        .fetch_all(&mut *tx)
        .await?;
    sqlx::query("UPDATE doh_targets SET selected=false")
        .execute(&mut *tx)
        .await?;
    for id in &b.server_ids {
        sqlx::query("INSERT INTO doh_targets(server_id) VALUES($1) ON CONFLICT(server_id) DO UPDATE SET selected=true").bind(id).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO doh_remote_assignments(epoch,server_id) SELECT epoch,$1 FROM doh_deployment ON CONFLICT(epoch,server_id) DO UPDATE SET retired_at=NULL").bind(id).execute(&mut *tx).await?;
    }
    sqlx::query("UPDATE doh_remote_assignments a SET retired_at=now() WHERE retired_at IS NULL AND NOT EXISTS(SELECT 1 FROM doh_targets t WHERE t.server_id=a.server_id AND (t.selected OR t.active))").execute(&mut *tx).await?;
    sqlx::query("DELETE FROM doh_targets WHERE NOT selected AND NOT active")
        .execute(&mut *tx)
        .await?;
    let secret = if d.get::<String, _>("probe_secret").is_empty() {
        secrets::seal(&s, &auth::random_token())?
    } else {
        d.get("probe_secret")
    };
    sqlx::query("UPDATE doh_deployment SET managed=true,include_local=$1,local_address=$2,domain=$3,probe_secret=$4,pending=true,phase='queued',next_retry=NULL,last_error='',version=version+1,updated_at=now() WHERE singleton").bind(b.include_local).bind(local).bind(domain).bind(secret).execute(&mut *tx).await?;
    for id in old.iter().chain(b.server_ids.iter()) {
        sqlx::query("SELECT bump_agent_config('server',$1)")
            .bind(id)
            .execute(&mut *tx)
            .await?;
    }
    auth::event(&mut tx, Some(a.user.id), "doh.targets.save", None, "").await?;
    tx.commit().await?;
    settings(State(s), h).await
}
async fn snapshot(s: &App, _id: i64) -> Api<Arc<Snapshot>> {
    let mut cache = s.doh.remote.0.lock().await;
    let mut tx = s.control_db.begin().await?;
    sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ READ ONLY")
        .execute(&mut *tx)
        .await?;
    let epoch:String=sqlx::query_scalar("SELECT jsonb_build_array((SELECT version FROM doh_deployment),(SELECT version FROM builtin_doh_settings),(SELECT version FROM doh_firewall),(SELECT version FROM subscription_access),(SELECT version FROM doh_snapshot_version),(SELECT COALESCE(sum(revision),0) FROM agent_config_versions))::text").fetch_one(&mut *tx).await?;
    if let Some((old, snap, at)) = &*cache {
        if *old == epoch && at.elapsed() < Duration::from_secs(15) {
            return Ok(snap.clone());
        }
    }
    let row=sqlx::query("SELECT d.*,b.enabled AS service_enabled,b.proxied FROM doh_deployment d CROSS JOIN builtin_doh_settings b WHERE d.certificate<>''").fetch_optional(&mut *tx).await?.ok_or_else(crate::unauthorized)?;
    let fw = sqlx::query("SELECT config,version FROM doh_firewall")
        .fetch_one(&mut *tx)
        .await?;
    let firewall: astriva_doh::firewall::Config =
        serde_json::from_value(fw.get("config")).map_err(|_| bad("DoH 防火墙配置无效"))?;
    let geo=sqlx::query("SELECT CASE WHEN $1 THEN encode(sha256(geo_data),'hex') ELSE '' END geo_hash,CASE WHEN $2 THEN encode(sha256(asn_data),'hex') ELSE '' END asn_hash FROM subscription_access")
        .bind(firewall.enabled&&astriva_doh::firewall::needs_geo(&firewall)).bind(firewall.enabled&&astriva_doh::firewall::needs_asn(&firewall)).fetch_one(&mut *tx).await?;
    let users=sqlx::query("SELECT encode(d.token_hash,'hex') hash,u.id,u.name,u.email,g.plan_id,CASE WHEN g.one_time THEN 253402300799::bigint ELSE floor(EXTRACT(EPOCH FROM g.expires_at))::bigint END expires_at FROM builtin_doh_users d JOIN users u ON u.id=d.user_id JOIN proxy_credentials pc ON pc.user_id=u.id AND pc.token_hash=d.credential_hash JOIN grants g ON g.user_id=u.id AND g.enabled JOIN plans p ON p.id=g.plan_id CROSS JOIN builtin_doh_settings b WHERE u.enabled AND NOT u.subscription_frozen AND u.deleted_at IS NULL AND (g.one_time OR g.expires_at>now()) AND g.upload::numeric+g.download<g.quota_bytes AND p.enabled AND NOT p.deleted AND (b.all_plans OR g.plan_id=ANY(b.plan_ids)) LIMIT 100001").fetch_all(&mut *tx).await?;
    if users.len() > 100000 {
        return Err(bad("DoH 授权快照超出当前单服务器容量"));
    }
    let users = users
        .into_iter()
        .map(|u| {
            (
                u.get("hash"),
                astriva_doh::User {
                    id: u.get("id"),
                    name: u.get("name"),
                    email: u.get("email"),
                    plan_id: u.get("plan_id"),
                    expires_at: u.get("expires_at"),
                },
            )
        })
        .collect();
    let zones = sqlx::query("SELECT name,enabled FROM builtin_doh_zones")
        .fetch_all(&mut *tx)
        .await?
        .into_iter()
        .map(|r| (r.get("name"), r.get("enabled")))
        .collect();
    let mut nodes: BTreeMap<String, Vec<i64>> = BTreeMap::new();
    for r in sqlx::query("SELECT lower(rtrim(n.address,'.')) name,CASE WHEN n.enabled AND NOT n.deleted AND s.enabled AND NOT s.deleted THEN np.plan_id END plan_id FROM nodes n LEFT JOIN servers s ON s.id=n.server_id LEFT JOIN node_plans np ON np.node_id=n.id").fetch_all(&mut *tx).await?{
        let plans=nodes.entry(r.get("name")).or_default();if let Some(p)=r.get::<Option<i64>,_>("plan_id"){plans.push(p)}
    }
    for plans in nodes.values_mut() {
        plans.sort_unstable();
        plans.dedup()
    }
    let mut records: BTreeMap<String, Vec<astriva_doh::Record>> = BTreeMap::new();
    for r in sqlx::query(
        "SELECT z.name AS zone,r.name,r.record_type,r.value,r.ttl FROM builtin_doh_records r JOIN builtin_doh_zones z ON z.id=r.zone_id WHERE r.enabled ORDER BY r.id",
    )
    .fetch_all(&mut *tx)
    .await?
    {
        records
            .entry(r.get("name"))
            .or_default()
            .push(astriva_doh::Record {
                zone: r.get("zone"),
                kind: r.get("record_type"),
                value: r.get("value"),
                ttl: r.get::<i32, _>("ttl") as u32,
            });
    }
    let mut snap = Snapshot {
        epoch: row.get::<uuid::Uuid, _>("epoch").to_string(),
        revision: String::new(),
        enabled: row.get::<bool, _>("service_enabled"),
        domain: row.get("domain"),
        proxied: row.get("proxied"),
        certificate: secrets::open(s, row.get("certificate"))?,
        private_key: secrets::open(s, row.get("private_key"))?,
        probe_secret: secrets::open(s, row.get("probe_secret"))?,
        firewall_version: fw.get("version"),
        firewall,
        geo_hash: geo.get::<Option<String>, _>("geo_hash").unwrap_or_default(),
        asn_hash: geo.get::<Option<String>, _>("asn_hash").unwrap_or_default(),
        users,
        zones,
        nodes,
        records,
    };
    snap.revision =
        astriva_doh::digest(&serde_json::to_vec(&snap).map_err(|_| bad("快照编码失败"))?);
    tx.commit().await?;
    let snap = Arc::new(snap);
    *cache = Some((epoch, snap.clone(), Instant::now()));
    Ok(snap)
}
pub async fn sync(
    State(mut s): State<App>,
    h: HeaderMap,
    Json(b): Json<SyncRequest>,
) -> Api<Response> {
    s.db = s.control_db.clone();
    let id = network::agent_identity(&s, &h).await?;
    auth::rate(&s, "doh-sync", &id.to_string(), 60, 60).await?;
    if b.revision.len() > 64
        || b.applied_revision.len() > 64
        || b.error.len() > 512
        || b.queued_batches > 100000
    {
        return Err(bad("状态字段无效"));
    }
    let start = astriva_doh::now();
    if !assigned(&s, id).await?
        || !sqlx::query_scalar::<_, bool>(
            "SELECT certificate<>'' AND cert_domain=domain FROM doh_deployment",
        )
        .fetch_one(&s.db)
        .await?
    {
        return Ok((
            [(header::CACHE_CONTROL, "no-store")],
            Json(SyncReply {
                server_time: start,
                lease_seconds: 0,
                snapshot: None,
                revision: String::new(),
                assigned: false,
            }),
        )
            .into_response());
    }
    let snap = snapshot(&s, id).await?;
    sqlx::query("UPDATE doh_targets SET last_seen=now(),applied_revision=$2,last_error=$3,queued_batches=$4 WHERE server_id=$1").bind(id).bind(&b.applied_revision).bind(&b.error).bind(b.queued_batches as i32).execute(&s.db).await?;
    let revision = snap.revision.clone();
    let payload = (revision != b.revision).then(|| (*snap).clone());
    Ok((
        [("cache-control", "no-store"), ("x-accel-buffering", "no")],
        Json(SyncReply {
            server_time: start,
            lease_seconds: 30,
            snapshot: payload,
            revision,
            assigned: true,
        }),
    )
        .into_response())
}
pub async fn geography(
    State(mut s): State<App>,
    h: HeaderMap,
    Path((kind, hash)): Path<(String, String)>,
) -> Api<Response> {
    s.db = s.control_db.clone();
    let id = network::agent_identity(&s, &h).await?;
    auth::rate(&s, "doh-geo", &id.to_string(), 60, 12).await?;
    if !assigned(&s, id).await?
        || !sqlx::query_scalar::<_, bool>(
            "SELECT certificate<>'' AND cert_domain=domain FROM doh_deployment",
        )
        .fetch_one(&s.db)
        .await?
    {
        return Err(crate::unauthorized());
    }
    let sql = match kind.as_str() {
        "geo" => "SELECT geo_data FROM subscription_access WHERE encode(sha256(geo_data),'hex')=$1",
        "asn" => "SELECT asn_data FROM subscription_access WHERE encode(sha256(asn_data),'hex')=$1",
        _ => return Err(bad("数据库类型无效")),
    };
    let data: Option<Vec<u8>> = sqlx::query_scalar(sql)
        .bind(hash)
        .fetch_optional(&s.db)
        .await?
        .flatten();
    let data =
        data.ok_or_else(|| Error(StatusCode::NOT_FOUND, "地区数据库已更新，请重新同步".into()))?;
    Ok((
        [
            ("content-type", "application/octet-stream"),
            ("cache-control", "no-store"),
            ("x-accel-buffering", "no"),
        ],
        data,
    )
        .into_response())
}
pub async fn logs(
    State(mut s): State<App>,
    h: HeaderMap,
    Json(b): Json<Report>,
) -> Api<Json<Value>> {
    s.db = s.control_db.clone();
    let id = network::agent_identity(&s, &h).await?;
    auth::rate(&s, "doh-report", &id.to_string(), 60, 600).await?;
    let epoch = uuid::Uuid::parse_str(&b.epoch).map_err(|_| bad("批次来源无效"))?;
    if !sqlx::query_scalar::<_,bool>("SELECT EXISTS(SELECT 1 FROM doh_remote_assignments WHERE epoch=$1 AND server_id=$2 AND (retired_at IS NULL OR retired_at>now()-interval '8 days'))").bind(epoch).bind(id).fetch_one(&s.db).await?{return Err(crate::unauthorized())}
    validate_batch(&b.batch)?;
    crate::doh_monitor::flush(&s, &b.batch).await?;
    Ok(Json(json!({"ok":true})))
}
fn validate_batch(b: &astriva_doh::logging::Batch) -> Api<()> {
    if b.logs.len() > 16384 || b.metrics.len() > 10081 {
        return Err(bad("日志批次过大"));
    }
    let hex = |v: &str| v.len() == 64 && v.bytes().all(|b| b.is_ascii_hexdigit());
    let now = astriva_doh::now();
    for l in &b.logs {
        if !hex(&l.key)
            || (!l.generation.is_empty() && !hex(&l.generation))
            || l.user_id < 0
            || l.user_name.len() > 1024
            || l.email.len() > 512
            || l.user_agent.len() > 1024
            || l.qname.len() > 1012
            || l.qtype.len() > 32
            || l.blocked_by.len() > 64
            || l.hits < 1
            || l.hits > 1_000_000_000
            || l.bucket % 60 != 0
            || l.bucket > now + 60
            || l.last_seen < l.bucket
            || l.last_seen >= l.bucket + 60
            || l.client_ip.parse::<IpAddr>().is_err()
            || l.client_net.len() > 64
            || ![
                "success",
                "nxdomain",
                "refused",
                "servfail",
                "error",
                "blocked",
                "denied",
                "rate_limited",
                "invalid",
                "unavailable",
            ]
            .contains(&l.outcome.as_str())
        {
            return Err(bad("日志字段无效"));
        }
    }
    for m in &b.metrics {
        if m.bucket % 60 != 0
            || m.bucket > now + 60
            || m.queries < 0
            || m.queries > 1_000_000_000
            || m.successes < 0
            || m.successes > m.queries
            || m.dropped < 0
            || m.dropped > m.queries
        {
            return Err(bad("统计字段无效"));
        }
    }
    Ok(())
}
async fn probe(s: &App, host: &str, ip: IpAddr, remote: Option<&Snapshot>) -> Api<()> {
    if !crate::domains::public_ip(ip) {
        return Err(bad("入口地址必须为公网 IP"));
    }
    let client = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .resolve(host, SocketAddr::new(ip, 443))
        .connect_timeout(Duration::from_secs(4))
        .timeout(Duration::from_secs(8))
        .build()
        .map_err(|_| bad("HTTPS 检查无法启动"))?;
    let nonce = auth::random_token();
    let mut response = client
        .get(format!("https://{host}/dns-query/probe"))
        .query(&[("nonce", &nonce)])
        .send()
        .await
        .map_err(|_| bad("无法通过 HTTPS 连接该服务器，请检查 443 端口、域名证书及防火墙"))?;
    if !response.status().is_success() {
        return Err(bad("目标 DoH 服务尚未就绪"));
    }
    let mut bytes = vec![];
    while let Some(b) = response
        .chunk()
        .await
        .map_err(|_| bad("HTTPS 检查响应异常"))?
    {
        if bytes.len() + b.len() > 4096 {
            return Err(bad("HTTPS 检查响应过大"));
        }
        bytes.extend_from_slice(&b)
    }
    let v: Value = serde_json::from_slice(&bytes).map_err(|_| bad("目标不是本站 DoH 服务"))?;
    let expected = if let Some(snap) = remote {
        if v["epoch"] != snap.epoch || v["revision"] != snap.revision || v["dns_ok"] != true {
            return Err(bad("远端规则尚未同步，请刷新状态后重试"));
        }
        astriva_doh::digest(format!("{}:{}:{}", snap.probe_secret, snap.epoch, nonce).as_bytes())
    } else {
        hex::encode(crate::security::code_hash(s, "domain-probe", &nonce))
    };
    if v["proof"].as_str() != Some(&expected) {
        return Err(bad("目标 DoH 身份验证失败"));
    }
    Ok(())
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Switch {
    version: i64,
}
pub async fn switch(State(s): State<App>, h: HeaderMap, Json(b): Json<Switch>) -> Api<Json<Value>> {
    let a = auth::admin(&s, &h, true).await?;
    auth::rate(&s, "doh-switch", &a.user.id.to_string(), 60, 3).await?;
    if sqlx::query("UPDATE doh_deployment SET pending=true,phase='queued',next_retry=NULL,cert_retry_at=NULL,last_error='' WHERE version=$1 AND managed AND NOT switching").bind(b.version).execute(&s.db).await?.rows_affected()!=1{return Err(conflict())}
    settings(State(s), h).await
}
async fn phase(s: &App, p: &str) -> Api<()> {
    sqlx::query("UPDATE doh_deployment SET phase=$1 WHERE singleton")
        .bind(p)
        .execute(&s.db)
        .await?;
    Ok(())
}
async fn apply(s: &App) -> Api<()> {
    let c = crate::builtin_doh::config(s).await?;
    if !c.enabled {
        return Err(bad("私有 DoH 已关闭，启用后继续配置"));
    }
    let row = sqlx::query("SELECT * FROM doh_deployment")
        .fetch_one(&s.db)
        .await?;
    let version: i64 = row.get("version");
    let local: bool = row.get("include_local");
    let local_ip: String = row.get("local_address");
    let domain = crate::builtin_doh::fqdn(&c.hostname, &c.zone_name)?;
    let targets=sqlx::query("SELECT t.server_id,s.host,s.enabled AND NOT s.deleted AND s.last_seen>now()-interval '30 seconds' AS online FROM doh_targets t JOIN servers s ON s.id=t.server_id WHERE t.selected ORDER BY t.server_id").fetch_all(&s.db).await?;
    if targets.is_empty() && !local {
        return Err(bad("至少选择一个解析服务器"));
    }
    phase(s, "checking").await?;
    let mut addresses = vec![];
    if local {
        let ip: IpAddr = local_ip.parse().map_err(|_| bad("本机公网 IP 无效"))?;
        probe(s, &domain, ip, None).await?;
        addresses.push(crate::doh_dns::Address {
            ip,
            proxied: c.proxied,
        });
    }
    for target in &targets {
        if !target.get::<bool, _>("online") {
            return Err(bad("所选服务器离线，原 DNS 保持不变"));
        }
        let ip: IpAddr = target
            .get::<String, _>("host")
            .parse()
            .map_err(|_| bad("服务器公网 IP 无效"))?;
        let snap = snapshot(s, target.get("server_id")).await?;
        probe(s, &domain, ip, Some(&snap)).await?;
        addresses.push(crate::doh_dns::Address {
            ip,
            proxied: c.proxied,
        });
    }
    let old = crate::doh_dns::current(s, &c).await?;
    let mut tx = s.db.begin().await?;
    sqlx::query("SELECT pg_advisory_xact_lock(794041047)")
        .execute(&mut *tx)
        .await?;
    let current: i64 = sqlx::query_scalar("SELECT version FROM builtin_doh_settings FOR UPDATE")
        .fetch_one(&mut *tx)
        .await?;
    if current != c.version {
        return Err(conflict());
    }
    if sqlx::query("UPDATE doh_deployment SET switching=true,rollback_records=$2,phase='publishing',updated_at=now() WHERE version=$1 AND NOT switching").bind(version).bind(json!(old)).execute(&mut *tx).await?.rows_affected()!=1{return Err(conflict())}
    tx.commit().await?;
    let result:Api<()>=async{
 crate::doh_dns::apply(s,&c,&addresses).await?;
 let mut tx=s.db.begin().await?;sqlx::query("SELECT pg_advisory_xact_lock(794041047)").execute(&mut *tx).await?;
 let removed:Vec<i64>=sqlx::query_scalar("SELECT server_id FROM doh_targets WHERE NOT selected").fetch_all(&mut *tx).await?;
 sqlx::query("UPDATE doh_targets SET active=selected").execute(&mut *tx).await?;
 for target in &targets {sqlx::query("UPDATE doh_targets SET published_ip=$2 WHERE server_id=$1").bind(target.get::<i64,_>("server_id")).bind(target.get::<String,_>("host")).execute(&mut *tx).await?;}
 sqlx::query("UPDATE doh_remote_assignments a SET retired_at=now() WHERE retired_at IS NULL AND NOT EXISTS(SELECT 1 FROM doh_targets t WHERE t.server_id=a.server_id AND t.selected)").execute(&mut *tx).await?;
 sqlx::query("DELETE FROM doh_targets WHERE NOT selected").execute(&mut *tx).await?;
 for id in removed{sqlx::query("SELECT bump_agent_config('server',$1)").bind(id).execute(&mut *tx).await?;}
 if sqlx::query("UPDATE doh_deployment SET active_local=include_local,pending=false,phase='ready',last_error='',next_retry=NULL,switching=false,rollback_records=NULL,updated_at=now() WHERE version=$1").bind(version).execute(&mut *tx).await?.rows_affected()!=1{return Err(conflict())}
 if sqlx::query("UPDATE builtin_doh_settings SET dns_address=$1,dns_record_id='',dns_zone_id=$2,dns_name=$3,resolver_ready=true,version=version+1 WHERE version=$4").bind(addresses[0].ip.to_string()).bind(&c.zone_id).bind(&domain).bind(c.version).execute(&mut *tx).await?.rows_affected()!=1{return Err(conflict())}
 auth::event(&mut tx,None,"doh.targets.applied",None,"").await?;tx.commit().await?;Ok(())
 }.await;
    if let Err(error) = result {
        // A lost commit acknowledgement must not undo a committed deployment.
        let done: bool = sqlx::query_scalar(
            "SELECT version=$1 AND NOT pending AND NOT switching FROM doh_deployment",
        )
        .bind(version)
        .fetch_one(&s.db)
        .await
        .unwrap_or(false);
        if done {
            return Ok(());
        }
        if rollback(s).await.is_err() {
            return Err(bad("DNS 切换未完成，正在恢复原入口，请勿重复操作"));
        }
        return Err(error);
    }
    Ok(())
}
async fn rollback(s: &App) -> Api<()> {
    let Some(value)=sqlx::query_scalar::<_,Value>("SELECT rollback_records FROM doh_deployment WHERE switching AND rollback_records IS NOT NULL").fetch_optional(&s.db).await? else{return Ok(())};
    let old: Vec<crate::doh_dns::Address> =
        serde_json::from_value(value).map_err(|_| bad("DNS 恢复记录无效"))?;
    let c = crate::builtin_doh::config(s).await?;
    crate::doh_dns::apply(s, &c, &old).await?;
    sqlx::query("UPDATE doh_deployment SET switching=false,rollback_records=NULL,pending=true,phase='retry',next_retry=now()+interval '1 minute',last_error='已恢复原 DNS，稍后重试' WHERE singleton").execute(&s.db).await?;
    Ok(())
}
// Changing proxy mode must not wait for an offline target to pass a health check.
// Keep the current address set, and serialize against the provider-setting row.
async fn sync_proxy(s: &App) -> Api<()> {
    let mut tx = s.db.begin().await?;
    let c: crate::builtin_doh::Config =
        sqlx::query_as("SELECT * FROM builtin_doh_settings FOR UPDATE")
            .fetch_one(&mut *tx)
            .await?;
    let old = crate::doh_dns::current(s, &c).await?;
    if old.iter().any(|v| v.proxied != c.proxied) {
        let wanted = old
            .into_iter()
            .map(|v| crate::doh_dns::Address {
                ip: v.ip,
                proxied: c.proxied,
            })
            .collect::<Vec<_>>();
        crate::doh_dns::apply(s, &c, &wanted).await?;
    }
    tx.commit().await?;
    Ok(())
}
pub fn start(s: App) {
    tokio::spawn(async move {
        let mut timer = tokio::time::interval(Duration::from_secs(5));
        timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            timer.tick().await;
            let result:Api<()>=async{
 let needed:bool=sqlx::query_scalar("SELECT managed AND (switching OR ((pending OR EXISTS(SELECT 1 FROM doh_acme_challenges) OR EXISTS(SELECT 1 FROM doh_targets t JOIN servers s ON s.id=t.server_id WHERE t.active AND t.selected AND t.published_ip<>s.host)) AND (next_retry IS NULL OR next_retry<=now())) OR (EXISTS(SELECT 1 FROM doh_targets WHERE active) AND (cert_expires_at IS NULL OR cert_expires_at<now()+interval '30 days') AND (cert_retry_at IS NULL OR cert_retry_at<=now()))) FROM doh_deployment").fetch_one(&s.db).await?;
 if !needed{return Ok(())}
 // Use one short-lived maintenance connection, not a slot in the user/agent pools.
 let mut lock=sqlx::PgConnection::connect_with(&s.db.connect_options()).await?;if !sqlx::query_scalar::<_,bool>("SELECT pg_try_advisory_lock(794041048)").fetch_one(&mut lock).await?{return Ok(())}
 // All DNS mutations and recovery are fenced by this session lock.
 if sqlx::query_scalar::<_,bool>("SELECT switching FROM doh_deployment").fetch_one(&s.db).await?{return rollback(&s).await}
 sqlx::query("UPDATE doh_deployment SET pending=true WHERE managed").execute(&s.db).await?;
 sync_proxy(&s).await?;
 let c=crate::builtin_doh::config(&s).await?;crate::doh_acme::cleanup(&s,&c).await?;
 let has_remote:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM doh_targets WHERE selected)").fetch_one(&s.db).await?;
 if has_remote{
 phase(&s,"certificate").await?;
 crate::doh_acme::ensure(&s).await?;
 phase(&s,"synchronizing").await?;
 // Allow the conditional synchronization loop to apply a new certificate.
 tokio::time::sleep(Duration::from_secs(3)).await;
 }
 apply(&s).await
 }.await;
            if let Err(e) = result {
                let msg = if e.0.is_client_error() {
                    e.1
                } else {
                    "配置暂未完成，请检查服务器状态和 DNS 供应商权限".into()
                };
                let _=sqlx::query("UPDATE doh_deployment SET phase='retry',last_error=$1,next_retry=now()+interval '1 minute' WHERE managed").bind(msg).execute(&s.db).await;
            }
        }
    });
}
pub(crate) async fn require_local(s: &App) -> Api<()> {
    if sqlx::query_scalar::<_, bool>("SELECT managed OR switching FROM doh_deployment")
        .fetch_one(&s.db)
        .await?
    {
        return Err(bad("请通过解析服务器选择配置入口"));
    }
    Ok(())
}
pub(crate) async fn require_domain_change(s: &App) -> Api<()> {
    if sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS(SELECT 1 FROM doh_targets) OR switching FROM doh_deployment",
    )
    .fetch_one(&s.db)
    .await?
    {
        return Err(bad("请先仅选择面板本机并应用，再更换 DoH 域名"));
    }
    Ok(())
}
pub(crate) async fn server_in_use(s: &App, id: i64) -> Api<()> {
    if assigned(s, id).await? {
        return Err(bad("请先从 DoH 解析服务器中移除该服务器并完成配置"));
    }
    Ok(())
}
