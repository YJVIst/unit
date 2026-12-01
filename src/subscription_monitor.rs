//! Bounded minute aggregation; no token-bearing URL or plaintext credential is stored.
use crate::{Api, App, Error, auth, bad, secrets};
use axum::{
    Json,
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::Row;
use std::{
    collections::{BTreeMap, HashMap},
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering},
    },
    time::Duration,
};
const OUTCOMES: &[&str] = &[
    "success",
    "blocked",
    "invalid_token",
    "inactive",
    "rate_limited",
    "invalid",
    "method_not_allowed",
    "unavailable",
    "error",
];
const KINDS: &[&str] = &[
    "distinct_ips",
    "distinct_networks",
    "distinct_agents",
    "requests",
    "failures",
    "blocked",
];
const ACTIONS: &[&str] = &["alert", "freeze", "disable_user"];
#[derive(Clone, Default)]
pub struct Attempt {
    pub user_id: i64,
    pub user_name: String,
    pub email: String,
    pub generation: String,
    pub ip: String,
    pub ua: String,
    pub template: String,
    pub method: String,
    pub blocked_by: String,
    pub http_status: i32,
}
#[derive(Serialize)]
struct Log {
    bucket: i64,
    key: String,
    user_id: i64,
    user_name: String,
    email: String,
    generation: String,
    client_ip: String,
    client_net: String,
    user_agent: String,
    template: String,
    method: String,
    outcome: String,
    blocked_by: String,
    http_status: i32,
    hits: i64,
    last_seen: i64,
}
#[derive(Default, Serialize)]
struct Metric {
    bucket: i64,
    requests: i64,
    successes: i64,
    dropped: i64,
}
#[derive(Default)]
struct Buffer {
    logs: HashMap<String, Log>,
    metrics: BTreeMap<i64, Metric>,
}
pub struct Runtime {
    buffer: Mutex<Buffer>,
    cap: usize,
    pub dropped: AtomicU64,
    pub last_flush: AtomicI64,
    pub last_evaluation: AtomicI64,
    pending: AtomicU64,
    stopping: AtomicBool,
    drained: tokio::sync::Notify,
}
struct Batch {
    id: uuid::Uuid,
    logs: Vec<Log>,
    metrics: Vec<Metric>,
}
impl Runtime {
    pub fn new(pool: u32) -> Self {
        Self {
            buffer: Mutex::new(Buffer::default()),
            cap: (pool as usize * 256).clamp(1024, 8192),
            dropped: AtomicU64::new(0),
            last_flush: AtomicI64::new(0),
            last_evaluation: AtomicI64::new(0),
            pending: AtomicU64::new(0),
            stopping: AtomicBool::new(false),
            drained: tokio::sync::Notify::new(),
        }
    }
    pub fn record(&self, mut a: Attempt, outcome: &str) {
        let now = Utc::now().timestamp();
        let bucket = now.div_euclid(60) * 60;
        a.ua = a.ua.chars().filter(|c| !c.is_control()).take(256).collect();
        a.template = a
            .template
            .chars()
            .filter(|c| !c.is_control())
            .take(253)
            .collect();
        let key = hex::encode(secrets::digest(
            &json!([
                bucket,
                a.user_id,
                a.user_name,
                a.email,
                a.generation,
                a.ip,
                a.ua,
                a.template,
                a.method,
                a.blocked_by,
                a.http_status,
                outcome
            ])
            .to_string(),
        ));
        let Ok(mut b) = self.buffer.lock() else {
            self.dropped.fetch_add(1, Ordering::Relaxed);
            return;
        };
        b.metrics.retain(|k, _| *k >= bucket - 7 * 86400);
        let metric = b.metrics.entry(bucket).or_insert_with(|| Metric {
            bucket,
            ..Default::default()
        });
        metric.requests = metric.requests.saturating_add(1);
        if outcome == "success" {
            metric.successes = metric.successes.saturating_add(1);
        }
        if let Some(row) = b.logs.get_mut(&key) {
            row.hits = row.hits.saturating_add(1);
            row.last_seen = now;
            return;
        }
        if b.logs.len() >= self.cap {
            b.metrics.get_mut(&bucket).unwrap().dropped += 1;
            self.dropped.fetch_add(1, Ordering::Relaxed);
            return;
        }
        let net =
            a.ip.parse::<std::net::IpAddr>()
                .ok()
                .and_then(|ip| ipnet::IpNet::new(ip, if ip.is_ipv4() { 24 } else { 64 }).ok())
                .map(|n| n.trunc().to_string())
                .unwrap_or_default();
        b.logs.insert(
            key.clone(),
            Log {
                bucket,
                key,
                user_id: a.user_id,
                user_name: a.user_name,
                email: a.email,
                generation: a.generation,
                client_ip: a.ip,
                client_net: net,
                user_agent: a.ua,
                template: a.template,
                method: a.method,
                outcome: outcome.into(),
                blocked_by: a.blocked_by,
                http_status: a.http_status,
                hits: 1,
                last_seen: now,
            },
        );
    }
    fn take(&self) -> Option<Batch> {
        let mut b = self.buffer.lock().ok()?;
        if b.metrics.is_empty() {
            return None;
        }
        let b = std::mem::take(&mut *b);
        Some(Batch {
            id: uuid::Uuid::new_v4(),
            logs: b.logs.into_values().collect(),
            metrics: b.metrics.into_values().collect(),
        })
    }
    fn queued(&self) -> usize {
        self.buffer.lock().map(|b| b.logs.len()).unwrap_or(0)
            + self.pending.load(Ordering::Relaxed) as usize
    }
}
async fn flush(s: &App, b: &Batch) -> Api<()> {
    let mut tx = s.control_db.begin().await?;
    let fresh =
        sqlx::query("INSERT INTO subscription_log_batches(id) VALUES($1) ON CONFLICT DO NOTHING")
            .bind(b.id)
            .execute(&mut *tx)
            .await?
            .rows_affected();
    if fresh > 0 {
        for rows in b.logs.chunks(200) {
            sqlx::query("INSERT INTO subscription_access_logs(bucket,key,user_id,user_name,email,generation,client_ip,client_net,user_agent,template,method,outcome,blocked_by,http_status,hits,last_seen) SELECT to_timestamp(x.bucket),decode(x.key,'hex'),COALESCE(NULLIF(x.user_id,0),u.id,0),CASE WHEN x.user_id>0 THEN x.user_name ELSE COALESCE(u.name,'') END,CASE WHEN x.user_id>0 THEN x.email ELSE COALESCE(u.email,'') END,decode(x.generation,'hex'),x.client_ip,x.client_net,x.user_agent,x.template,x.method,x.outcome,x.blocked_by,x.http_status,x.hits,to_timestamp(x.last_seen) FROM jsonb_to_recordset($1) AS x(bucket bigint,key text,user_id bigint,user_name text,email text,generation text,client_ip text,client_net text,user_agent text,template text,method text,outcome text,blocked_by text,http_status integer,hits bigint,last_seen bigint) LEFT JOIN proxy_credentials c ON x.user_id=0 AND c.token_hash=decode(x.generation,'hex') LEFT JOIN users u ON u.id=c.user_id AND u.deleted_at IS NULL WHERE x.bucket>=EXTRACT(EPOCH FROM now()-interval '7 days') ON CONFLICT(bucket,key) DO UPDATE SET hits=subscription_access_logs.hits+EXCLUDED.hits,last_seen=GREATEST(subscription_access_logs.last_seen,EXCLUDED.last_seen)").bind(json!(rows)).execute(&mut *tx).await?;
        }
        sqlx::query("INSERT INTO subscription_minute_metrics(bucket,requests,successes,dropped) SELECT to_timestamp(x.bucket),x.requests,x.successes,x.dropped FROM jsonb_to_recordset($1) AS x(bucket bigint,requests bigint,successes bigint,dropped bigint) WHERE x.bucket>=EXTRACT(EPOCH FROM now()-interval '7 days') ON CONFLICT(bucket) DO UPDATE SET requests=subscription_minute_metrics.requests+EXCLUDED.requests,successes=subscription_minute_metrics.successes+EXCLUDED.successes,dropped=subscription_minute_metrics.dropped+EXCLUDED.dropped").bind(json!(b.metrics)).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    s.subscription_monitor
        .last_flush
        .store(Utc::now().timestamp(), Ordering::Relaxed);
    Ok(())
}
async fn cleanup(s: &App) -> Api<()> {
    for _ in 0..4 {
        let n=sqlx::query("DELETE FROM subscription_access_logs WHERE id IN(SELECT id FROM subscription_access_logs WHERE bucket<now()-interval '7 days' ORDER BY bucket LIMIT 10000)").execute(&s.control_db).await?.rows_affected();
        if n < 10000 {
            break;
        }
    }
    sqlx::query("DELETE FROM subscription_minute_metrics WHERE bucket<now()-interval '7 days'")
        .execute(&s.control_db)
        .await?;
    sqlx::query("DELETE FROM subscription_log_batches WHERE created_at<now()-interval '8 days'")
        .execute(&s.control_db)
        .await?;
    sqlx::query(
        "DELETE FROM subscription_alerts WHERE state<>'open' AND last_seen<now()-interval '30 days'",
    )
    .execute(&s.control_db)
    .await?;
    Ok(())
}
pub fn start(s: App) {
    let maintenance = s.clone();
    tokio::spawn(async move {
        let mut pending = None;
        let mut tick = tokio::time::interval(Duration::from_secs(2));
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            tick.tick().await;
            if pending.is_none() {
                pending = s.subscription_monitor.take();
                s.subscription_monitor.pending.store(
                    pending.as_ref().map(|b| b.logs.len()).unwrap_or(0) as u64,
                    Ordering::Relaxed,
                );
            }
            if let Some(b) = &pending {
                if matches!(
                    tokio::time::timeout(Duration::from_secs(8), flush(&s, b)).await,
                    Ok(Ok(()))
                ) {
                    pending = None;
                    s.subscription_monitor.pending.store(0, Ordering::Relaxed);
                } else {
                    tracing::warn!("Subscription log batch retained for retry");
                }
            }
            if s.subscription_monitor.stopping.load(Ordering::Relaxed)
                && pending.is_none()
                && s.subscription_monitor.queued() == 0
            {
                s.subscription_monitor.drained.notify_one();
                break;
            }
        }
    });
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(60));
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            tick.tick().await;
            if evaluate(&maintenance).await.is_err() {
                tracing::warn!("Subscription alert evaluation will retry");
            }
            if cleanup(&maintenance).await.is_err() {
                tracing::warn!("Subscription retention cleanup will retry");
            }
        }
    });
}
pub async fn drain(s: &App) {
    s.subscription_monitor
        .stopping
        .store(true, Ordering::Relaxed);
    if tokio::time::timeout(
        Duration::from_secs(8),
        s.subscription_monitor.drained.notified(),
    )
    .await
    .is_err()
    {
        tracing::warn!("Subscription log drain timed out during shutdown");
    }
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct Filter {
    user: Option<String>,
    ip: Option<String>,
    ua: Option<String>,
    name: Option<String>,
    method: Option<String>,
    outcome: Option<String>,
    from: Option<DateTime<Utc>>,
    to: Option<DateTime<Utc>>,
    before: Option<i64>,
    limit: Option<i64>,
    state: Option<String>,
    rule_id: Option<i64>,
}
fn text(v: Option<String>, max: usize) -> Api<String> {
    let v = v.unwrap_or_default().trim().to_string();
    if v.len() > max || v.chars().any(char::is_control) {
        return Err(bad("筛选条件过长或包含控制字符"));
    }
    Ok(v)
}
fn size(n: Option<i64>) -> Api<i64> {
    let n = n.unwrap_or(50);
    if ![20, 50, 100, 200, 500].contains(&n) {
        return Err(bad("每页数量无效"));
    }
    Ok(n)
}
pub async fn logs(State(s): State<App>, h: HeaderMap, Query(f): Query<Filter>) -> Api<Json<Value>> {
    auth::admin(&s, &h, false).await?;
    let limit = size(f.limit)?;
    let from = f
        .from
        .unwrap_or_else(|| Utc::now() - chrono::Duration::days(7))
        .max(Utc::now() - chrono::Duration::days(7));
    let to = f.to.unwrap_or_else(Utc::now);
    if from > to {
        return Err(bad("开始时间不能晚于结束时间"));
    }
    let user = text(f.user, 254)?;
    let ip = text(f.ip, 45)?;
    let ua = text(f.ua, 256)?;
    let name = text(f.name, 253)?;
    let method = text(f.method, 16)?;
    let outcome = text(f.outcome, 20)?;
    if !outcome.is_empty() && !OUTCOMES.contains(&outcome.as_str()) {
        return Err(bad("拉取结果筛选无效"));
    }
    let mut rows:Vec<Value>=sqlx::query_scalar("SELECT to_jsonb(l)-'generation'-'key'-'client_net' FROM subscription_access_logs l WHERE bucket>=$1 AND bucket<=$2 AND ($3='' OR position(lower($3) in lower(user_name||' '||email))>0) AND ($4='' OR position($4 in client_ip)>0) AND ($5='' OR position(lower($5) in lower(user_agent))>0) AND ($6='' OR position(lower($6) in lower(template))>0) AND ($7='' OR method=$7) AND ($8='' OR outcome=$8) AND ($9::bigint IS NULL OR id<$9) ORDER BY id DESC LIMIT $10").bind(from).bind(to).bind(user).bind(ip).bind(ua).bind(name).bind(method.to_uppercase()).bind(outcome).bind(f.before).bind(limit+1).fetch_all(&s.db).await?;
    let more = rows.len() > limit as usize;
    rows.truncate(limit as usize);
    let geo = crate::subscription_access::geography(&s).await.ok();
    for row in &mut rows {
        let location = geo
            .as_ref()
            .and_then(|g| g.location(row["client_ip"].as_str().unwrap_or("")));
        row["location"] = json!(location);
        row["country"] = row["location"]["country"].clone();
    }
    Ok(Json(
        json!({"geo_ready":geo.as_ref().is_some_and(|g| g.ready()),"items":rows,"has_more":more,"retention_days":7,"queued":s.subscription_monitor.queued(),"dropped":s.subscription_monitor.dropped.load(Ordering::Relaxed),"last_flush":s.subscription_monitor.last_flush.load(Ordering::Relaxed)}),
    ))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuleInput {
    name: String,
    kind: String,
    window_minutes: i32,
    threshold: i64,
    action: String,
    enabled: bool,
    version: Option<i64>,
}
fn validate(b: &RuleInput) -> Api<()> {
    if b.name.trim().is_empty()
        || b.name.chars().count() > 80
        || b.name.chars().any(char::is_control)
        || !KINDS.contains(&b.kind.as_str())
        || !ACTIONS.contains(&b.action.as_str())
        || !(1..=1440).contains(&b.window_minutes)
        || !(1..=1_000_000_000).contains(&b.threshold)
    {
        return Err(bad("规则名称、类型、窗口或阈值无效"));
    }
    Ok(())
}
fn conflict() -> Error {
    Error(StatusCode::CONFLICT, "数据已变化，请刷新后重试".into())
}
pub async fn rules(State(s): State<App>, h: HeaderMap) -> Api<Json<Value>> {
    auth::admin(&s, &h, false).await?;
    let rows: Vec<Value> = sqlx::query_scalar(
        "SELECT to_jsonb(r) FROM subscription_alert_rules r WHERE NOT deleted ORDER BY id",
    )
    .fetch_all(&s.db)
    .await?;
    Ok(Json(json!({"items":rows})))
}
async fn save_rule(s: App, h: HeaderMap, id: Option<i64>, b: RuleInput) -> Api<Json<Value>> {
    let a = auth::admin(&s, &h, true).await?;
    validate(&b)?;
    let mut tx = s.db.begin().await?;
    sqlx::query("SELECT pg_advisory_xact_lock(794053)")
        .execute(&mut *tx)
        .await?;
    let rid = if let Some(id) = id {
        sqlx::query_scalar::<_,i64>("UPDATE subscription_alert_rules SET name=$2,kind=$3,window_minutes=$4,threshold=$5,action=$6,enabled=$7,version=version+1 WHERE id=$1 AND NOT deleted AND version=$8 RETURNING id").bind(id).bind(b.name.trim()).bind(&b.kind).bind(b.window_minutes).bind(b.threshold).bind(&b.action).bind(b.enabled).bind(b.version).fetch_optional(&mut *tx).await?.ok_or_else(conflict)?
    } else {
        let n: i64 =
            sqlx::query_scalar("SELECT count(*) FROM subscription_alert_rules WHERE NOT deleted")
                .fetch_one(&mut *tx)
                .await?;
        if n >= 50 {
            return Err(bad("最多可创建 50 条告警规则"));
        }
        sqlx::query_scalar("INSERT INTO subscription_alert_rules(name,kind,window_minutes,threshold,action,enabled) VALUES($1,$2,$3,$4,$5,$6) RETURNING id").bind(b.name.trim()).bind(&b.kind).bind(b.window_minutes).bind(b.threshold).bind(&b.action).bind(b.enabled).fetch_one(&mut *tx).await?
    };
    auth::event(
        &mut tx,
        Some(a.user.id),
        "subscription.rule.save",
        Some(rid),
        "",
    )
    .await?;
    tx.commit().await?;
    Ok(Json(json!({"id":rid})))
}
pub async fn add_rule(
    State(s): State<App>,
    h: HeaderMap,
    Json(b): Json<RuleInput>,
) -> Api<Json<Value>> {
    save_rule(s, h, None, b).await
}
pub async fn update_rule(
    State(s): State<App>,
    h: HeaderMap,
    Path(id): Path<i64>,
    Json(b): Json<RuleInput>,
) -> Api<Json<Value>> {
    save_rule(s, h, Some(id), b).await
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Version {
    version: i64,
}
pub async fn delete_rule(
    State(s): State<App>,
    h: HeaderMap,
    Path(id): Path<i64>,
    Json(b): Json<Version>,
) -> Api<Json<Value>> {
    let a = auth::admin(&s, &h, true).await?;
    let mut tx = s.db.begin().await?;
    sqlx::query("SELECT pg_advisory_xact_lock(794053)")
        .execute(&mut *tx)
        .await?;
    if sqlx::query("UPDATE subscription_alert_rules SET deleted=true,enabled=false,version=version+1 WHERE id=$1 AND version=$2 AND NOT deleted").bind(id).bind(b.version).execute(&mut *tx).await?.rows_affected()!=1{return Err(conflict());}
    auth::event(
        &mut tx,
        Some(a.user.id),
        "subscription.rule.delete",
        Some(id),
        "",
    )
    .await?;
    tx.commit().await?;
    Ok(Json(json!({"ok":true})))
}
pub async fn alerts(
    State(s): State<App>,
    h: HeaderMap,
    Query(f): Query<Filter>,
) -> Api<Json<Value>> {
    auth::admin(&s, &h, false).await?;
    let limit = size(f.limit)?;
    let user = text(f.user, 254)?;
    let state = text(f.state, 16)?;
    if !state.is_empty() && !["open", "handled", "ignored", "resolved"].contains(&state.as_str()) {
        return Err(bad("告警状态无效"));
    }
    let mut rows:Vec<Value>=sqlx::query_scalar("SELECT (to_jsonb(a)-'generation')||jsonb_build_object('user_name',u.name,'email',u.email,'subscription_frozen',u.subscription_frozen,'user_enabled',u.enabled) FROM subscription_alerts a LEFT JOIN users u ON u.id=a.user_id WHERE ($1='' OR a.state=$1) AND ($2='' OR position(lower($2) in lower(COALESCE(u.name,'')||' '||COALESCE(u.email,'')))>0) AND ($3::bigint IS NULL OR a.rule_id=$3) AND ($4::bigint IS NULL OR a.id<$4) ORDER BY a.id DESC LIMIT $5").bind(state).bind(user).bind(f.rule_id).bind(f.before).bind(limit+1).fetch_all(&s.db).await?;
    let more = rows.len() > limit as usize;
    rows.truncate(limit as usize);
    Ok(Json(json!({"items":rows,"has_more":more})))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EvidenceFilter {
    dimension: Option<String>,
    search: Option<String>,
    page: Option<i64>,
    limit: Option<i64>,
    version: Option<i64>,
}
pub async fn evidence(
    State(s): State<App>,
    h: HeaderMap,
    Path(id): Path<i64>,
    Query(f): Query<EvidenceFilter>,
) -> Api<Json<Value>> {
    let a = auth::admin(&s, &h, false).await?;
    auth::rate(&s, "subscription-evidence", &a.user.id.to_string(), 60, 120).await?;
    let dimension = f.dimension.unwrap_or_else(|| "ip".into());
    let (value, extra) = match dimension.as_str() {
        "ip" => ("client_ip", "''::text AS method,''::text AS outcome"),
        "network" => ("client_net", "''::text AS method,''::text AS outcome"),
        "ua" => ("user_agent", "''::text AS method,''::text AS outcome"),
        "query" => ("template", "method,outcome"),
        _ => return Err(bad("证据类型无效")),
    };
    let limit = size(f.limit)?;
    let page = f.page.unwrap_or(1);
    if !(1..=1_000_000).contains(&page) {
        return Err(bad("页码无效"));
    }
    let search = text(f.search, 256)?;
    let mut tx = s.db.begin().await?;
    sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY")
        .execute(&mut *tx)
        .await?;
    sqlx::query("SET LOCAL statement_timeout='5s'")
        .execute(&mut *tx)
        .await?;
    let alert:Value=sqlx::query_scalar("SELECT (to_jsonb(a)-'generation')||jsonb_build_object('user_name',u.name,'email',u.email) FROM subscription_alerts a LEFT JOIN users u ON u.id=a.user_id WHERE a.id=$1").bind(id).fetch_optional(&mut *tx).await?.ok_or_else(|| Error(StatusCode::NOT_FOUND,"告警不存在".into()))?;
    if f.version
        .is_some_and(|v| Some(v) != alert["version"].as_i64())
    {
        return Err(conflict());
    }
    let group = if dimension == "query" {
        "template,method,outcome"
    } else {
        value
    };
    // Only fixed, allowlisted identifiers are interpolated; user filters are parameters.
    let base = format!(
        "FROM subscription_alert_evidence WHERE alert_id=$1 AND ($2='' OR position(lower($2) in lower({value}))>0) GROUP BY {group}"
    );
    let total: i64 = sqlx::query_scalar(&format!("SELECT count(*) FROM (SELECT 1 {base}) t"))
        .bind(id)
        .bind(&search)
        .fetch_one(&mut *tx)
        .await?;
    let mut items:Vec<Value>=sqlx::query_scalar(&format!("SELECT to_jsonb(t) FROM (SELECT {value} AS value,{extra},sum(hits)::bigint AS hits,min(first_seen) AS first_seen,max(last_seen) AS last_seen {base} ORDER BY {group} LIMIT $3 OFFSET $4) t")).bind(id).bind(&search).bind(limit).bind((page-1)*limit).fetch_all(&mut *tx).await?;
    tx.commit().await?;
    let geo = crate::subscription_access::geography(&s).await.ok();
    if dimension == "ip" {
        for row in &mut items {
            let location = geo
                .as_ref()
                .and_then(|g| g.location(row["value"].as_str().unwrap_or("")));
            row["location"] = json!(location);
            row["country"] = row["location"]["country"].clone();
        }
    }
    Ok(Json(
        json!({"alert":alert,"items":items,"total":total,"page":page,"limit":limit,"has_more":page*limit<total,"geo_ready":geo.as_ref().is_some_and(|g|g.ready())}),
    ))
}

fn expression(kind: &str) -> Option<&'static str> {
    Some(match kind {
        "distinct_ips" => "count(DISTINCT l.client_ip)",
        "distinct_networks" => "count(DISTINCT l.client_net)",
        "distinct_agents" => "count(DISTINCT l.user_agent)",
        "requests" => "sum(l.hits)",
        "failures" => "sum(l.hits) FILTER(WHERE l.outcome<>'success')",
        "blocked" => "sum(l.hits) FILTER(WHERE l.outcome='blocked')",
        _ => return None,
    })
}
pub async fn evaluate(s: &App) -> Api<()> {
    let ids: Vec<i64> = sqlx::query_scalar(
        "SELECT id FROM subscription_alert_rules WHERE enabled AND NOT deleted ORDER BY id LIMIT 50",
    )
    .fetch_all(&s.control_db)
    .await?;
    let mut failed = false;
    for rid in ids {
        if evaluate_rule(s, rid).await.is_err() {
            failed = true;
            tracing::warn!(rule_id = rid, "Subscription rule evaluation failed");
        }
    }
    if failed {
        return Err(bad("部分规则检查未完成，请稍后重试并查看主控日志"));
    }
    s.subscription_monitor
        .last_evaluation
        .store(Utc::now().timestamp(), Ordering::Relaxed);
    Ok(())
}
async fn evaluate_rule(s: &App, rid: i64) -> Api<()> {
    let mut tx = s.control_db.begin().await?;
    sqlx::query("SET LOCAL statement_timeout='5s'")
        .execute(&mut *tx)
        .await?;
    sqlx::query("SELECT pg_advisory_xact_lock(794053)")
        .execute(&mut *tx)
        .await?;
    let Some(r) = sqlx::query(
        "SELECT * FROM subscription_alert_rules WHERE id=$1 AND enabled AND NOT deleted FOR UPDATE",
    )
    .bind(rid)
    .fetch_optional(&mut *tx)
    .await?
    else {
        return Ok(());
    };
    let kind: String = r.get("kind");
    let Some(expr) = expression(&kind) else {
        return Ok(());
    };
    let minutes: i32 = r.get("window_minutes");
    let threshold: i64 = r.get("threshold");
    let action: String = r.get("action");
    let sql = format!(
        "SELECT l.user_id,l.generation,({expr})::bigint AS value,max(l.bucket) AS last_bucket FROM subscription_access_logs l JOIN proxy_credentials c ON c.user_id=l.user_id AND c.token_hash=l.generation JOIN users u ON u.id=l.user_id JOIN grants g ON g.user_id=u.id AND g.enabled JOIN plans p ON p.id=g.plan_id LEFT JOIN subscription_alerts a ON a.rule_id=$1 AND a.user_id=l.user_id AND a.generation=l.generation WHERE u.enabled AND NOT u.subscription_frozen AND u.deleted_at IS NULL AND p.enabled AND NOT p.deleted AND (g.one_time OR g.expires_at>now()) AND g.upload::numeric+g.download<g.quota_bytes AND l.bucket>=date_trunc('minute',now())-make_interval(mins=>$2-1) AND l.bucket>date_trunc('minute',u.subscription_policy_at) AND (a.ignore_until IS NULL OR a.ignore_until<=now()) AND (a.handled_at IS NULL OR l.bucket>date_trunc('minute',a.handled_at)) GROUP BY l.user_id,l.generation HAVING ({expr})>$3 ORDER BY max(a.last_seen) ASC NULLS FIRST,l.user_id LIMIT 1000"
    );
    let hits = sqlx::query(&sql)
        .bind(rid)
        .bind(minutes)
        .bind(threshold)
        .fetch_all(&mut *tx)
        .await?;
    // Use the same order as administrator account mutations before any user/credential locks.
    if !hits.is_empty() {
        crate::billing::lock(&mut tx).await?;
    }
    for hit in hits {
        let uid: i64 = hit.get("user_id");
        let generation: Vec<u8> = hit.get("generation");
        let Some(user)=sqlx::query("SELECT u.role,u.subscription_policy_at FROM users u JOIN proxy_credentials c ON c.user_id=u.id JOIN grants g ON g.user_id=u.id AND g.enabled JOIN plans p ON p.id=g.plan_id WHERE p.enabled AND NOT p.deleted AND (g.one_time OR g.expires_at>now()) AND g.upload::numeric+g.download<g.quota_bytes AND u.id=$1 AND c.token_hash=$2 AND u.enabled AND NOT u.subscription_frozen AND u.deleted_at IS NULL AND date_trunc('minute',u.subscription_policy_at)<$3 FOR UPDATE OF u").bind(uid).bind(&generation).bind(hit.get::<DateTime<Utc>,_>("last_bucket")).fetch_optional(&mut *tx).await? else {continue;};
        let old=sqlx::query("SELECT id,state,handled_at FROM subscription_alerts WHERE rule_id=$1 AND user_id=$2 AND generation=$3 FOR UPDATE").bind(rid).bind(uid).bind(&generation).fetch_optional(&mut *tx).await?;
        let handled_at = old
            .as_ref()
            .and_then(|r| r.get::<Option<DateTime<Utc>>, _>("handled_at"));
        let mut opened = true;
        let id = if let Some(old) = old {
            let id: i64 = old.get("id");
            opened = old.get::<String, _>("state") != "open";
            sqlx::query("UPDATE subscription_alerts SET value=$2,last_seen=now(),state='open',version=version+1,handled_at=NULL,ignore_until=NULL,action=CASE WHEN state='open' THEN action ELSE '' END,note=CASE WHEN state='open' THEN note ELSE '' END,rule_name=$3,kind=$4,threshold=$5,window_minutes=$6 WHERE id=$1").bind(id).bind(hit.get::<i64,_>("value")).bind(r.get::<String,_>("name")).bind(&kind).bind(threshold).bind(minutes).execute(&mut *tx).await?;
            id
        } else {
            sqlx::query_scalar::<_,i64>("INSERT INTO subscription_alerts(rule_id,rule_name,kind,threshold,window_minutes,user_id,generation,value) VALUES($1,$2,$3,$4,$5,$6,$7,$8) RETURNING id").bind(rid).bind(r.get::<String,_>("name")).bind(&kind).bind(threshold).bind(minutes).bind(uid).bind(&generation).bind(hit.get::<i64,_>("value")).fetch_one(&mut *tx).await?
        };
        // Snapshot all matching rows, then derive the observed value from that same
        // immutable snapshot. A concurrent flush cannot make the displayed value
        // disagree with its evidence. No silent IP/sample limit is applied.
        let from:DateTime<Utc>=sqlx::query_scalar("SELECT GREATEST(date_trunc('minute',now())-make_interval(mins=>$1-1),date_trunc('minute',$2::timestamptz)+interval '1 minute',COALESCE(date_trunc('minute',$3::timestamptz)+interval '1 minute','epoch'::timestamptz))")
            .bind(minutes).bind(user.get::<DateTime<Utc>,_>("subscription_policy_at")).bind(handled_at).fetch_one(&mut *tx).await?;
        sqlx::query("DELETE FROM subscription_alert_evidence WHERE alert_id=$1")
            .bind(id)
            .execute(&mut *tx)
            .await?;
        sqlx::query("INSERT INTO subscription_alert_evidence(alert_id,client_ip,client_net,user_agent,template,method,outcome,hits,first_seen,last_seen) SELECT $1,client_ip,client_net,user_agent,template,method,outcome,sum(hits)::bigint,min(bucket),max(last_seen) FROM subscription_access_logs WHERE user_id=$2 AND generation=$3 AND bucket>=$4 GROUP BY client_ip,client_net,user_agent,template,method,outcome")
            .bind(id).bind(uid).bind(&generation).bind(from).execute(&mut *tx).await?;
        let observed: i64 = sqlx::query_scalar(&format!(
            "SELECT COALESCE(({expr}),0)::bigint FROM subscription_alert_evidence l WHERE alert_id=$1"
        ))
        .bind(id)
        .fetch_one(&mut *tx)
        .await?;
        sqlx::query(
            "UPDATE subscription_alerts SET value=$2,evidence_from=$3,evidence_at=clock_timestamp() WHERE id=$1",
        )
        .bind(id)
        .bind(observed)
        .bind(from)
        .execute(&mut *tx)
        .await?;
        if opened {
            if action != "alert" && user.get::<String, _>("role") == "admin" {
                sqlx::query(
                    "UPDATE subscription_alerts SET note='管理员账户仅告警，请人工处理' WHERE id=$1",
                )
                .bind(id)
                .execute(&mut *tx)
                .await?;
            } else if action != "alert" {
                if action == "freeze" {
                    crate::subscription_freeze::apply(s, &mut tx, uid, true).await?;
                } else {
                    crate::subscription_freeze::disable(s, &mut tx, uid, None).await?;
                }
                sqlx::query("UPDATE subscription_alerts SET state='handled',action=$2,handled_at=now(),note='自动规则处理',version=version+1 WHERE id=$1").bind(id).bind(&action).execute(&mut *tx).await?;
            }
            auth::event(&mut tx, None, "subscription.alert.trigger", Some(uid), "").await?;
            crate::telegram::subscription_alert(&mut tx, id).await?;
        }
    }
    tx.commit().await?;

    Ok(())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ActionInput {
    action: String,
    version: i64,
    hours: Option<i32>,
}
pub async fn handle(
    State(s): State<App>,
    h: HeaderMap,
    Path(id): Path<i64>,
    Json(b): Json<ActionInput>,
) -> Api<Json<Value>> {
    let who = auth::admin(&s, &h, true).await?;
    if !["freeze", "disable_user", "ignore", "resolve"].contains(&b.action.as_str())
        || b.action == "ignore" && !b.hours.is_some_and(|n| (1..=720).contains(&n))
    {
        return Err(bad("处理方式或忽略时长无效"));
    }
    let mut tx = s.db.begin().await?;
    sqlx::query("SELECT pg_advisory_xact_lock(794053)")
        .execute(&mut *tx)
        .await?;
    crate::billing::lock(&mut tx).await?;
    let a = sqlx::query("SELECT * FROM subscription_alerts WHERE id=$1 FOR UPDATE")
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(|| bad("告警不存在"))?;
    if a.get::<i64, _>("version") != b.version || a.get::<String, _>("state") != "open" {
        return Err(conflict());
    }
    let uid: i64 = a.get("user_id");
    if b.action == "freeze" || b.action == "disable_user" {
        let current:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM proxy_credentials c JOIN users u ON u.id=c.user_id WHERE c.user_id=$1 AND c.token_hash=$2 AND u.deleted_at IS NULL)").bind(uid).bind(a.get::<Vec<u8>,_>("generation")).fetch_one(&mut *tx).await?;
        if !current {
            return Err(bad("该告警的凭据已更新，请核对用户后将旧告警标记已解决"));
        }
        if b.action == "freeze" {
            crate::subscription_freeze::apply(&s, &mut tx, uid, true).await?;
        } else {
            crate::subscription_freeze::disable(&s, &mut tx, uid, Some(who.user.id)).await?;
        }
    }
    let state = match b.action.as_str() {
        "ignore" => "ignored",
        "resolve" => "resolved",
        _ => "handled",
    };
    sqlx::query("UPDATE subscription_alerts SET state=$2,action=$3,handled_at=now(),ignore_until=CASE WHEN $3='ignore' THEN now()+make_interval(hours=>$4) ELSE NULL END,note=$5,version=version+1 WHERE id=$1").bind(id).bind(state).bind(&b.action).bind(b.hours.unwrap_or(0)).bind(format!("管理员 #{}",who.user.id)).execute(&mut *tx).await?;
    auth::event(
        &mut tx,
        Some(who.user.id),
        "subscription.alert.handle",
        Some(uid),
        "",
    )
    .await?;
    tx.commit().await?;
    Ok(Json(json!({"ok":true})))
}
pub async fn check(State(s): State<App>, h: HeaderMap) -> Api<Json<Value>> {
    let who = auth::admin(&s, &h, true).await?;
    auth::rate(
        &s,
        "subscription-alert-check",
        &who.user.id.to_string(),
        60,
        3,
    )
    .await?;
    evaluate(&s).await?;
    Ok(Json(json!({"ok":true})))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn aggregation_is_bounded_and_counts_overflow() {
        let r = Runtime::new(1);
        for i in 0..5000 {
            r.record(
                Attempt {
                    user_id: 1,
                    ip: "192.0.2.1".into(),
                    ua: format!("client-{i}"),
                    template: "node.test".into(),
                    ..Default::default()
                },
                "success",
            );
        }
        let b = r.take().unwrap();
        assert_eq!(b.logs.len(), 1024);
        assert_eq!(b.metrics.iter().map(|m| m.requests).sum::<i64>(), 5000);
        assert_eq!(b.metrics.iter().map(|m| m.successes).sum::<i64>(), 5000);
        assert_eq!(b.metrics.iter().map(|m| m.dropped).sum::<i64>(), 3976);
    }
    #[test]
    fn same_identity_collapses_and_normalizes_ua() {
        let r = Runtime::new(1);
        for _ in 0..50 {
            r.record(
                Attempt {
                    user_id: 12,
                    ip: "2001:db8::1".into(),
                    ua: "a\n\rb".into(),
                    template: "node.test".into(),
                    ..Default::default()
                },
                "success",
            );
        }
        let b = r.take().unwrap();
        assert!(b.logs.len() <= 2);
        assert_eq!(b.logs.iter().map(|l| l.hits).sum::<i64>(), 50);
        assert!(
            b.logs
                .iter()
                .all(|l| l.user_agent == "ab" && l.client_net == "2001:db8::/64")
        );
    }
}
