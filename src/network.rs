use crate::{Api, App, Error, auth, bad, certificates, client_ip, secrets};
use astriva_protocol::{Desired, Heartbeat, Node as WireNode, ProxyUser};
use axum::{
    Json,
    extract::{ConnectInfo, Path, Query, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::Acquire;
use sqlx::{FromRow, Row};
use std::net::SocketAddr;
fn missing() -> Error {
    Error(StatusCode::NOT_FOUND, "记录不存在".into())
}
fn clean(s: &str, max: usize) -> Api<String> {
    let s = s.trim();
    if s.is_empty() || s.chars().count() > max || s.chars().any(char::is_control) {
        return Err(bad("名称或内容长度不符合要求"));
    }
    Ok(s.into())
}
async fn audit(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    a: i64,
    action: &str,
    ip: &str,
) -> Api<()> {
    auth::event(tx, Some(a), action, None, ip).await
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlanInput {
    pub metered_rate: Option<i64>,
    pub metered_min: Option<i64>,
    pub renewals_paused: Option<bool>,
    #[serde(default = "yes")]
    pub listed: bool,
    #[serde(default)]
    pub apply_existing: bool,
    #[serde(default)]
    pub version: i64,
    pub name: String,
    pub description: String,
    pub price_cents: i64,
    // Older admin clients still send this field. The database owns the default.
    #[serde(rename = "duration_days")]
    _legacy_duration_days: Option<i32>,
    pub traffic_bytes: i64,
    pub enabled: bool,
    #[serde(default)]
    pub device_limit: i32,
    #[serde(default = "empty_prices")]
    pub prices: Value,
}
fn yes() -> bool {
    true
}
fn empty_prices() -> Value {
    json!({})
}
fn validate_plan(b: &PlanInput) -> Api<()> {
    clean(&b.name, 64)?;
    let rate = b.metered_rate.unwrap_or(0);
    let minimum = b.metered_min.unwrap_or(0);
    if !(0..=100_000_000).contains(&rate)
        || !(0..=100_000_000_000).contains(&minimum)
        || (rate == 0) != (minimum == 0)
        || rate > 0
            && (b.prices != json!({})
                || b.renewals_paused == Some(true)
                || b.apply_existing
                || b.price_cents != 0)
    {
        return Err(bad("按量套餐须设置正数单价和最低余额，并使用独立计费方式"));
    }
    if !(0..=10000).contains(&b.device_limit)
        || !b.prices.is_object()
        || b.prices.as_object().unwrap().iter().any(|(k, v)| {
            ![
                "monthly",
                "quarterly",
                "half_yearly",
                "yearly",
                "one_time",
                "reset",
            ]
            .contains(&k.as_str())
                || (!v.is_null() && v.as_i64().is_none_or(|n| !(0..=100_000_000).contains(&n)))
        })
    {
        return Err(bad("设备数或周期价格无效"));
    }
    if b.description.chars().count() > 1000
        || !(1..=1_125_899_906_842_624).contains(&b.traffic_bytes)
        || !(0..=100_000_000).contains(&b.price_cents)
    {
        return Err(bad("套餐价格或流量不符合要求"));
    }
    Ok(())
}
pub async fn public_plans(State(s): State<App>) -> Api<Json<Value>> {
    let items: Vec<Value> = sqlx::query_scalar(
        "SELECT jsonb_build_object(
             'id', id, 'name', name, 'description', description,
             'traffic_bytes', traffic_bytes, 'device_limit', device_limit, 'renewals_paused', renewals_paused,
             'prices', jsonb_strip_nulls(jsonb_build_object(
                 'monthly', prices->'monthly', 'quarterly', prices->'quarterly',
                 'half_yearly', prices->'half_yearly', 'yearly', prices->'yearly',
                 'one_time', prices->'one_time', 'reset', prices->'reset'
             ))
         ) || CASE WHEN metered_rate>0 THEN jsonb_build_object('metered_rate',metered_rate,'metered_min',metered_min,'traffic_bytes',NULL)
                   ELSE '{}'::jsonb END FROM plans WHERE listed AND enabled AND NOT deleted ORDER BY id",
    )
    .fetch_all(&s.db)
    .await?;
    Ok(Json(json!({ "items": items })))
}

pub async fn plans(State(s): State<App>, h: HeaderMap) -> Api<Json<Value>> {
    auth::admin(&s, &h, false).await?;
    let rows: Vec<Value> =
        sqlx::query_scalar("SELECT to_jsonb(p)||jsonb_build_object('active_users',CASE WHEN p.enabled THEN COALESCE(c.total,0) ELSE 0 END) FROM plans p LEFT JOIN (SELECT g.plan_id,count(*) AS total FROM grants g JOIN users u ON u.id=g.user_id WHERE g.enabled AND g.expires_at>now() AND u.enabled GROUP BY g.plan_id) c ON c.plan_id=p.id WHERE NOT p.deleted ORDER BY p.id")
            .fetch_all(&s.db)
            .await?;
    Ok(Json(json!({"items":rows})))
}
pub async fn create_plan(
    State(s): State<App>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    h: HeaderMap,
    Json(b): Json<PlanInput>,
) -> Api<Json<Value>> {
    let a = auth::admin(&s, &h, true).await?;
    validate_plan(&b)?;
    let mut tx = s.db.begin().await?;
    let id = sqlx::query_scalar::<_, i64>(
        "INSERT INTO plans(name,description,price_cents,traffic_bytes,enabled,device_limit,prices,listed,renewals_paused,metered_rate,metered_min)
         VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11) RETURNING id",
    )
    .bind(b.name.trim()).bind(b.description).bind(b.price_cents).bind(b.traffic_bytes)
    .bind(b.enabled).bind(b.device_limit).bind(&b.prices).bind(b.listed).bind(b.renewals_paused.unwrap_or(false)).bind(b.metered_rate.unwrap_or(0)).bind(b.metered_min.unwrap_or(0))
    .fetch_one(&mut *tx).await?;
    audit(&mut tx, a.user.id, "plan.create", &client_ip(&s, &h, peer)).await?;
    tx.commit().await?;
    Ok(Json(json!({"id":id})))
}
pub async fn update_plan(
    State(s): State<App>,
    Path(id): Path<i64>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    h: HeaderMap,
    Json(b): Json<PlanInput>,
) -> Api<Json<Value>> {
    let a = auth::admin(&s, &h, true).await?;
    validate_plan(&b)?;
    let mut tx = s.db.begin().await?;
    crate::billing::lock(&mut tx).await?;
    let (current, was_paused, old_rate): (i64, bool, i64) =
        sqlx::query_as("SELECT version,renewals_paused,metered_rate FROM plans WHERE id=$1 AND NOT deleted FOR UPDATE")
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or_else(missing)?;
    if b.version != current {
        return Err(bad("套餐已变化，请刷新后重新编辑"));
    }
    if (old_rate > 0) != (b.metered_rate.unwrap_or(0) > 0) {
        return Err(bad("已建套餐的计费模式不能直接转换，请新建套餐"));
    }
    let paused = b.renewals_paused.unwrap_or(was_paused);
    sqlx::query(
        "UPDATE plans SET name=$1,description=$2,price_cents=$3,traffic_bytes=$4,enabled=$5,
         device_limit=$6,prices=$7,listed=$8,renewals_paused=$10,metered_rate=$11,metered_min=$12,version=version+1 WHERE id=$9",
    )
    .bind(b.name.trim())
    .bind(b.description)
    .bind(b.price_cents)
    .bind(b.traffic_bytes)
    .bind(b.enabled)
    .bind(b.device_limit)
    .bind(&b.prices)
    .bind(b.listed)
    .bind(id)
    .bind(paused).bind(b.metered_rate.unwrap_or(0)).bind(b.metered_min.unwrap_or(0))
    .execute(&mut *tx)
    .await?;
    if paused != was_paused {
        if paused {
            let pending: Vec<i64> = sqlx::query_scalar(
                "SELECT id FROM orders WHERE plan_id=$1 AND kind='renew' AND status='pending' ORDER BY id FOR UPDATE",
            )
            .bind(id).fetch_all(&mut *tx).await?;
            for order in pending {
                crate::billing::cancel_with_reason(&mut tx, order, "套餐已暂停续费，待付续费单已取消").await?;
            }
        }
        sqlx::query(
            "UPDATE auto_renewals r SET next_attempt_at=now() FROM grants g
             WHERE g.plan_id=$1 AND g.enabled AND NOT g.one_time AND g.user_id=r.user_id AND r.enabled",
        )
        .bind(id).execute(&mut *tx).await?;
    }
    if b.apply_existing {
        sqlx::query("UPDATE grants SET quota_bytes=$1 WHERE plan_id=$2 AND enabled")
            .bind(b.traffic_bytes)
            .bind(id)
            .execute(&mut *tx)
            .await?;
        sqlx::query("UPDATE users SET device_limit=NULL,edit_version=edit_version+1 WHERE id IN(SELECT user_id FROM grants WHERE plan_id=$1 AND enabled)").bind(id).execute(&mut *tx).await?;
    }
    audit(&mut tx, a.user.id, "plan.update", &client_ip(&s, &h, peer)).await?;
    tx.commit().await?;
    Ok(Json(json!({"ok":true})))
}
pub async fn delete_plan(
    State(s): State<App>,
    Path(id): Path<i64>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    h: HeaderMap,
) -> Api<Json<Value>> {
    let a = auth::admin(&s, &h, true).await?;
    let mut tx = s.db.begin().await?;
    crate::billing::lock(&mut tx).await?;
    sqlx::query("SELECT id FROM plans WHERE id=$1 AND NOT deleted FOR UPDATE")
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(missing)?;
    // Locking the plan also serializes deletion with node binding and grant creation.
    let used: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM grants WHERE plan_id=$1 AND enabled)")
            .bind(id)
            .fetch_one(&mut *tx)
            .await?;
    if used {
        return Err(bad(
            "该套餐下仍有用户，请先调整用户套餐或解除授权后再删除（包括已到期用户）",
        ));
    }
    let bound: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM node_plans WHERE plan_id=$1)")
            .bind(id)
            .fetch_one(&mut *tx)
            .await?;
    if bound {
        return Err(bad(
            "该套餐仍绑定节点，请先解除节点绑定后再删除（包括已停用节点）",
        ));
    }
    let pending: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM orders WHERE plan_id=$1 AND status='pending')",
    )
    .bind(id)
    .fetch_one(&mut *tx)
    .await?;
    if pending {
        return Err(bad("该套餐仍有待支付订单，请先处理或取消订单后再删除"));
    }
    // Snapshot the display name; nullable history references preserve usage and orders.
    sqlx::query(
        "UPDATE grants g SET plan_name=p.name FROM plans p WHERE g.plan_id=p.id AND p.id=$1",
    )
    .bind(id)
    .execute(&mut *tx)
    .await?;
    sqlx::query("DELETE FROM plans WHERE id=$1")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    audit(&mut tx, a.user.id, "plan.delete", &client_ip(&s, &h, peer)).await?;
    tx.commit().await?;
    Ok(Json(json!({"ok":true})))
}
#[derive(FromRow)]
pub struct NodeRow {
    pub rate_schedule: sqlx::types::Json<astriva_protocol::rates::Schedule>,
    pub protocol_options: Value,
    pub protocol: String,
    pub ss_method: String,
    pub ss_obfs: String,
    pub ss_host: String,
    pub ss_server_key: String,
    pub multiplier_bps: i32,
    #[sqlx(default)]
    pub online: bool,
    #[sqlx(default)]
    pub engine_states: Option<Value>,
    pub id: i64,
    pub name: String,
    pub address: String,
    pub port: i32,
    pub relay_port: Option<i32>,
    pub sni: String,
    pub insecure: bool,
    pub padding: Value,
    pub cert_mode: String,
    pub cert_domain: String,
    pub acme_email: String,
    pub certificate: String,
    pub private_key: String,
    pub cert_sha256: String,
}
fn engine_online(protocol: &str, options: &Value, states: &Value) -> bool {
    let engine = if astriva_protocol::xray::enabled(protocol, options) {
        "Xray"
    } else {
        "sing-box"
    };
    states[engine]["state"] == "running"
}

impl NodeRow {
    fn apply_engine_health(&mut self) {
        if let Some(states) = self.engine_states.take() {
            self.online = engine_online(&self.protocol, &self.protocol_options, &states);
        }
    }

    pub fn connection_port(&self) -> i32 {
        self.relay_port.unwrap_or(self.port)
    }
}
pub async fn nodes(State(s): State<App>, h: HeaderMap) -> Api<Json<Value>> {
    auth::admin(&s, &h, false).await?;
    let mut rows:Vec<Value>=sqlx::query_scalar("SELECT (to_jsonb(n)-'private_key'-'ss_server_key')||jsonb_build_object('online_users',(SELECT count(*) FROM node_online WHERE node_id=n.id AND last_seen>now()-interval '15 seconds'),'has_private_key',n.private_key<>'','server_name',s.name,'server_enabled',s.enabled,'server_online',COALESCE(s.last_seen>now()-interval '30 seconds',false),'server_running',s.running,'engine_states',CASE WHEN s.engine_report->>'revision'=s.desired_revision THEN s.engine_report->'states' END,'plan_ids',COALESCE((SELECT jsonb_agg(plan_id ORDER BY plan_id) FROM node_plans WHERE node_id=n.id),'[]'::jsonb)) FROM nodes n JOIN servers s ON s.id=n.server_id WHERE NOT n.deleted ORDER BY n.sort_order,n.id").fetch_all(&s.db).await?;
    for row in &mut rows {
        let protocol = row["protocol"].as_str().unwrap_or("").to_owned();
        if let Some(states) = row
            .as_object_mut()
            .and_then(|o| o.remove("engine_states"))
            .filter(Value::is_object)
        {
            row["server_running"] =
                json!(engine_online(&protocol, &row["protocol_options"], &states));
        }
        crate::node_options::redact(&protocol, &mut row["protocol_options"]);
        let schedule: astriva_protocol::rates::Schedule =
            serde_json::from_value(row["rate_schedule"].clone())
                .map_err(|_| bad("节点倍率配置无效"))?;
        row["current_multiplier_bps"] = json!(schedule.rate(
            row["multiplier_bps"].as_i64().unwrap_or(10000) as i32,
            Utc::now().timestamp()
        ));
    }
    Ok(Json(json!({"items":rows})))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NodeInput {
    #[serde(default)]
    pub rate_schedule: astriva_protocol::rates::Schedule,
    #[serde(default = "astriva_protocol::empty_options")]
    pub protocol_options: Value,
    #[serde(default)]
    pub copy_from: Option<i64>,
    #[serde(default = "astriva_protocol::default_protocol")]
    pub protocol: String,
    #[serde(default)]
    pub ss_method: String,
    #[serde(default = "astriva_protocol::default_obfs")]
    pub ss_obfs: String,
    #[serde(default)]
    pub ss_host: String,
    #[serde(default = "default_transport")]
    pub transport: String,
    #[serde(default)]
    pub multiplier: Option<f64>,
    pub name: String,
    pub server_id: i64,
    pub address: String,
    pub port: u16,
    pub relay_enabled: Option<bool>,
    pub relay_port: Option<u16>,
    #[serde(default)]
    pub sni: String,
    #[serde(default)]
    pub insecure: bool,
    #[serde(default)]
    pub padding: Vec<String>,
    #[serde(default)]
    pub cert_mode: String,
    #[serde(default)]
    pub cert_domain: String,
    #[serde(default)]
    pub acme_email: String,
    #[serde(default)]
    pub certificate: String,
    #[serde(default)]
    pub private_key: String,
    pub enabled: bool,
    pub plan_ids: Vec<i64>,
}
async fn save_node(s: &App, id: Option<i64>, mut b: NodeInput, a: i64, ip: String) -> Api<i64> {
    if let Some(source) = b.copy_from {
        if id.is_some() {
            return Err(bad("复制配置仅用于创建新节点"));
        }
        let source =
            sqlx::query_as::<_, NodeRow>("SELECT * FROM nodes WHERE id=$1 AND NOT deleted")
                .bind(source)
                .fetch_optional(&s.db)
                .await?
                .ok_or_else(missing)?;
        if source.protocol != b.protocol {
            return Err(bad("复制节点的协议已变化，请重新复制"));
        }
        if b.cert_mode == "uploaded" && b.private_key.is_empty() && b.protocol != "shadowsocks" {
            if source.cert_mode != "uploaded"
                || source.certificate != b.certificate
                || source.cert_domain != b.cert_domain
            {
                return Err(bad("证书已改变，请重新填写对应私钥"));
            }
            b.private_key = secrets::open(s, &source.private_key)?;
        }
    }
    match (b.relay_enabled, b.relay_port) {
        (Some(true), Some(1..=u16::MAX)) | (Some(false) | None, None) => {}
        _ => return Err(bad("启用中转模式时请填写 1–65535 的中转连接端口")),
    }
    b.rate_schedule.validate().map_err(bad)?;
    let multiplier = b.multiplier.unwrap_or(1.0);
    if !multiplier.is_finite() || !(0.0..=100.0).contains(&multiplier) {
        return Err(bad("倍率必须在 0 到 100 之间"));
    }
    let multiplier_bps = (multiplier * 10000.0).round() as i32;
    let name = clean(&b.name, 64)?;
    if !certificates::host(&b.address)
        || b.port == 0
        || [19091, 19092, 19093].contains(&b.port)
        || b.plan_ids.is_empty()
        || b.plan_ids.len() > 100
    {
        return Err(bad("连接地址、端口或绑定套餐无效"));
    }
    if ["anytls", "shadowsocks"].contains(&b.protocol.as_str()) && b.protocol_options != json!({}) {
        return Err(bad("现有协议不接受扩展配置"));
    }
    match b.protocol.as_str() {
        "anytls" => {
            if !b.ss_method.is_empty() || b.ss_obfs != "none" || !b.ss_host.is_empty() {
                return Err(bad("AnyTLS 节点不能包含 Shadowsocks 配置"));
            }
            if !certificates::host(&b.cert_domain)
                || !certificates::host(&b.sni)
                || !certificates::padding(&b.padding)
            {
                return Err(bad("SNI、证书域名或 padding 无效"));
            }
            if !b.insecure && b.cert_mode != "uploaded" && b.sni != b.cert_domain {
                return Err(bad("验证证书时，SNI 必须与该证书域名一致"));
            }
            if !["self_signed", "acme", "uploaded"].contains(&b.cert_mode.as_str()) {
                return Err(bad("证书类型无效"));
            }
            if !b.acme_email.is_empty() {
                auth::email(&b.acme_email)?;
            }
            if b.cert_mode == "acme"
                && (b.cert_domain.parse::<std::net::IpAddr>().is_ok() || b.port == 80)
            {
                return Err(bad("ACME 需要域名且 HTTP 验证端口 80 不能作为节点端口"));
            }
        }
        "shadowsocks" => {
            if !SS_METHODS.contains(&b.ss_method.as_str())
                || b.transport != "tcp"
                || !["none", "http"].contains(&b.ss_obfs.as_str())
            {
                return Err(bad(
                    "Shadowsocks 仅支持三种 2022 算法、TCP 传输及 none/http 伪装",
                ));
            }
            if b.ss_obfs == "http" && (!certificates::host(&b.ss_host) || b.ss_host.contains(':')) {
                return Err(bad(
                    "HTTP Host 请填写有效域名或 IPv4，不包含协议、端口或路径",
                ));
            }
            if b.ss_obfs == "none" {
                b.ss_host.clear();
            }
            b.sni.clear();
            b.insecure = false;
            b.padding.clear();
            b.cert_mode = "none".into();
            b.cert_domain.clear();
            b.acme_email.clear();
            b.certificate.clear();
            b.private_key.clear();
        }
        p if astriva_protocol::nodes::supported(p) => {}
        _ => return Err(bad("节点协议无效")),
    }
    let old = if let Some(id) = id {
        Some(
            sqlx::query_as::<_, NodeRow>("SELECT * FROM nodes WHERE id=$1 AND NOT deleted")
                .bind(id)
                .fetch_optional(&s.db)
                .await?
                .ok_or_else(missing)?,
        )
    } else {
        None
    };
    if astriva_protocol::nodes::supported(&b.protocol) {
        let copied = if let Some(source) = b.copy_from {
            sqlx::query_as::<_, NodeRow>("SELECT * FROM nodes WHERE id=$1 AND NOT deleted")
                .bind(source)
                .fetch_optional(&s.db)
                .await?
        } else {
            None
        };
        let previous = old
            .as_ref()
            .or(copied.as_ref())
            .filter(|n| n.protocol == b.protocol);
        crate::node_options::prepare(s, &mut b, previous).await?;
    }
    let ss_server_key = if b.protocol == "shadowsocks" {
        if let Some(ref n) = old
            && n.ss_method == b.ss_method
        {
            n.ss_server_key.clone()
        } else {
            secrets::seal(s, &ss_user_key(&auth::random_token(), &b.ss_method))?
        }
    } else {
        String::new()
    };
    let (cert, key, fingerprint) = if ["acme", "none", "reality"].contains(&b.cert_mode.as_str()) {
        (String::new(), String::new(), String::new())
    } else if b.cert_mode == "self_signed" {
        if let Some(ref old) = old
            && old.cert_mode == b.cert_mode
            && old.cert_domain == b.cert_domain
        {
            (
                old.certificate.clone(),
                secrets::open(s, &old.private_key)?,
                old.cert_sha256.clone(),
            )
        } else {
            let domain = b.cert_domain.clone();
            let naive = b.protocol == "naive";
            tokio::task::spawn_blocking(move || {
                if naive {
                    certificates::generate_days(&domain, 90)
                } else {
                    certificates::generate(&domain)
                }
            })
            .await
            .map_err(|_| bad("证书生成失败"))?
            .map_err(|e| bad(&e.to_string()))?
        }
    } else {
        let cert = b.certificate.clone();
        let key = if b.private_key.is_empty() {
            old.as_ref()
                .filter(|n| n.cert_mode == "uploaded")
                .map(|n| secrets::open(s, &n.private_key))
                .transpose()?
                .unwrap_or_default()
        } else {
            b.private_key.clone()
        };
        let checkcert = cert.clone();
        let checkkey = key.clone();
        let domain = b.cert_domain.clone();
        let sni = b.sni.clone();
        let verify_sni = !b.insecure;
        let fingerprint = tokio::task::spawn_blocking(move || {
            let fingerprint = certificates::validate(&checkcert, &checkkey, &domain)?;
            if verify_sni && sni != domain {
                certificates::validate(&checkcert, &checkkey, &sni)?;
            }
            Ok::<_, anyhow::Error>(fingerprint)
        })
        .await
        .map_err(|_| bad("证书校验失败"))?
        .map_err(|e| bad(&e.to_string()))?;
        (cert, key, fingerprint)
    };
    let mut tx = s.db.begin().await?;
    let server = sqlx::query("SELECT ssh_port,agent_version,core_version,xray_version FROM servers WHERE id=$1 AND NOT deleted FOR SHARE")
        .bind(b.server_id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(missing)?;
    if b.rate_schedule.enabled {
        let agent: String = server.get("agent_version");
        if !agent
            .split('.')
            .map(str::parse::<u32>)
            .collect::<Result<Vec<_>, _>>()
            .is_ok_and(|v| v.len() == 3 && v.as_slice() >= [0, 10, 1].as_slice())
        {
            return Err(bad(
                "请先将该服务器被控更新至 0.10.1 或以上，再启用动态倍率",
            ));
        }
    }
    if astriva_protocol::xray::enabled(&b.protocol, &b.protocol_options) {
        let version: String = server.get("xray_version");
        let agent: String = server.get("agent_version");
        if !version.contains("-yjunit.1")
            || !agent
                .split('.')
                .map(str::parse::<u32>)
                .collect::<Result<Vec<_>, _>>()
                .is_ok_and(|v| v.len() == 3 && v.as_slice() >= [0, 10, 0].as_slice())
        {
            return Err(bad("请先安装支持 Xray 的被控与配套内核"));
        }
    }
    if astriva_protocol::nodes::supported(&b.protocol) {
        let core: String = server.get("core_version");
        let revision = core
            .split_once("-yjunit.")
            .and_then(|(_, v)| v.parse::<u32>().ok())
            .unwrap_or(0);
        let agent: String = server.get("agent_version");
        let parts = agent
            .split('.')
            .map(str::parse::<u32>)
            .collect::<Result<Vec<_>, _>>();
        let compatible_agent =
            parts.is_ok_and(|v| v.len() == 3 && v.as_slice() >= [0, 9, 0].as_slice());
        if revision < 5 || !compatible_agent {
            return Err(bad(
                "请先更新该服务器的多协议 agent 与内核，再添加此协议节点",
            ));
        }
    }
    if b.protocol == "shadowsocks" {
        let version: String = server.get("agent_version");
        if !version.is_empty()
            && version
                .split('.')
                .take(2)
                .filter_map(|v| v.parse::<u32>().ok())
                .collect::<Vec<_>>()
                < vec![0, 6]
        {
            return Err(bad(
                "该服务器被控版本过旧，请先更新被控后再添加 Shadowsocks 节点",
            ));
        }
    }
    if server.get::<i32, _>("ssh_port") == i32::from(b.port) {
        return Err(bad("节点端口不能与 SSH 端口相同"));
    }
    let count:i64=sqlx::query_scalar("SELECT count(*) FROM nodes WHERE server_id=$1 AND NOT deleted AND id<>$2 AND (port=$3 OR ($4='acme' AND port=80) OR (cert_mode='acme' AND $3=80))").bind(b.server_id).bind(id.unwrap_or(0)).bind(i32::from(b.port)).bind(&b.cert_mode).fetch_one(&mut *tx).await?;
    if count > 0 {
        return Err(bad("该服务器端口已被节点或 ACME HTTP 验证占用"));
    }
    let mut plans = b.plan_ids.clone();
    plans.sort_unstable();
    plans.dedup();
    let available: Vec<i64> = sqlx::query_scalar(
        "SELECT id FROM plans WHERE id=ANY($1) AND NOT deleted ORDER BY id FOR SHARE",
    )
    .bind(&plans)
    .fetch_all(&mut *tx)
    .await?;
    if available.len() != plans.len() {
        return Err(bad("绑定套餐不存在"));
    }
    let key = if key.is_empty() {
        key
    } else {
        secrets::seal(s, &key)?
    };
    let padding = json!(b.padding);
    let newid = if let Some(id) = id {
        let n=sqlx::query("UPDATE nodes SET server_id=$1,name=$2,address=$3,port=$4,sni=$5,insecure=$6,padding=$7,cert_mode=$8,cert_domain=$9,acme_email=$10,certificate=$11,private_key=$12,cert_sha256=$13,enabled=$14,ss_method=$16,ss_obfs=$17,ss_host=$18,ss_server_key=$19,protocol=$20,protocol_options=$21,multiplier_bps=$22,rate_schedule=$23,updated_at=now() WHERE id=$15 AND NOT deleted").bind(b.server_id).bind(&name).bind(&b.address).bind(i32::from(b.port)).bind(&b.sni).bind(b.insecure).bind(&padding).bind(&b.cert_mode).bind(&b.cert_domain).bind(&b.acme_email).bind(&cert).bind(&key).bind(&fingerprint).bind(b.enabled).bind(id).bind(&b.ss_method).bind(&b.ss_obfs).bind(&b.ss_host).bind(&ss_server_key).bind(&b.protocol).bind(&b.protocol_options).bind(multiplier_bps).bind(sqlx::types::Json(&b.rate_schedule)).execute(&mut *tx).await?;
        if n.rows_affected() == 0 {
            return Err(missing());
        }
        id
    } else {
        sqlx::query_scalar("INSERT INTO nodes(server_id,name,address,port,sni,insecure,padding,cert_mode,cert_domain,acme_email,certificate,private_key,cert_sha256,enabled,protocol,ss_method,ss_obfs,ss_host,ss_server_key) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18,$19) RETURNING id").bind(b.server_id).bind(&name).bind(&b.address).bind(i32::from(b.port)).bind(&b.sni).bind(b.insecure).bind(&padding).bind(&b.cert_mode).bind(&b.cert_domain).bind(&b.acme_email).bind(&cert).bind(&key).bind(&fingerprint).bind(b.enabled).bind(&b.protocol).bind(&b.ss_method).bind(&b.ss_obfs).bind(&b.ss_host).bind(&ss_server_key).fetch_one(&mut *tx).await?
    };
    sqlx::query(
        "UPDATE nodes SET multiplier_bps=$1,protocol_options=$3,rate_schedule=$4,relay_port=CASE WHEN $5 THEN $6 ELSE relay_port END WHERE id=$2",
    )
    .bind(multiplier_bps)
    .bind(newid)
    .bind(&b.protocol_options)
    .bind(sqlx::types::Json(&b.rate_schedule))
    .bind(b.relay_enabled.is_some())
    .bind(b.relay_port.map(i32::from))
    .execute(&mut *tx)
    .await?;
    sqlx::query("DELETE FROM node_plans WHERE node_id=$1")
        .bind(newid)
        .execute(&mut *tx)
        .await?;
    for plan in plans {
        sqlx::query("INSERT INTO node_plans(node_id,plan_id) VALUES($1,$2)")
            .bind(newid)
            .bind(plan)
            .execute(&mut *tx)
            .await?;
    }
    audit(
        &mut tx,
        a,
        if id.is_some() {
            "node.update"
        } else {
            "node.create"
        },
        &ip,
    )
    .await?;
    tx.commit().await?;
    Ok(newid)
}
pub async fn create_node(
    State(s): State<App>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    h: HeaderMap,
    Json(b): Json<NodeInput>,
) -> Api<Json<Value>> {
    let a = auth::admin(&s, &h, true).await?;
    let id = save_node(&s, None, b, a.user.id, client_ip(&s, &h, peer)).await?;
    Ok(Json(json!({"id":id})))
}
pub async fn update_node(
    State(s): State<App>,
    Path(id): Path<i64>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    h: HeaderMap,
    Json(b): Json<NodeInput>,
) -> Api<Json<Value>> {
    let a = auth::admin(&s, &h, true).await?;
    save_node(&s, Some(id), b, a.user.id, client_ip(&s, &h, peer)).await?;
    Ok(Json(json!({"ok":true})))
}
pub async fn delete_node(
    State(s): State<App>,
    Path(id): Path<i64>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    h: HeaderMap,
) -> Api<Json<Value>> {
    let a = auth::admin(&s, &h, true).await?;
    let mut tx = s.db.begin().await?;
    if sqlx::query("UPDATE nodes SET deleted=true,enabled=false WHERE id=$1 AND NOT deleted")
        .bind(id)
        .execute(&mut *tx)
        .await?
        .rows_affected()
        == 0
    {
        return Err(missing());
    }
    sqlx::query("DELETE FROM node_plans WHERE node_id=$1")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    audit(&mut tx, a.user.id, "node.delete", &client_ip(&s, &h, peer)).await?;
    tx.commit().await?;
    Ok(Json(json!({"ok":true})))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GrantInput {
    user_id: i64,
    plan_id: i64,
    one_time: Option<bool>,
}
pub async fn grants(State(s): State<App>, h: HeaderMap) -> Api<Json<Value>> {
    auth::admin(&s, &h, false).await?;
    let items:Vec<Value>=sqlx::query_scalar("SELECT grant_public(g)||jsonb_build_object('user_name',u.name,'email',u.email,'plan_name',COALESCE(p.name,g.plan_name),'user_enabled',u.enabled,'plan_enabled',COALESCE(p.enabled,false),'prices',COALESCE(p.prices,'{}'::jsonb)) FROM grants g JOIN users u ON u.id=g.user_id LEFT JOIN plans p ON p.id=g.plan_id ORDER BY g.id DESC LIMIT 500").fetch_all(&s.db).await?;
    Ok(Json(json!({"items":items})))
}
pub async fn assign(
    State(s): State<App>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    h: HeaderMap,
    Json(b): Json<GrantInput>,
) -> Api<Json<Value>> {
    let a = auth::admin(&s, &h, true).await?;
    let mut tx = s.db.begin().await?;
    crate::billing::lock(&mut tx).await?;
    sqlx::query("SELECT id FROM users WHERE id=$1 AND enabled FOR UPDATE")
        .bind(b.user_id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(|| bad("用户不存在或已停用"))?;
    let plan = sqlx::query("SELECT * FROM plans WHERE id=$1 AND enabled AND NOT deleted FOR SHARE")
        .bind(b.plan_id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(|| bad("套餐不存在或已停用"))?;
    if plan.get::<i64, _>("metered_rate") > 0 {
        if b.one_time == Some(true) {
            return Err(bad("按量套餐不支持一次性开通方式"));
        }
        let id = crate::metered::activate(&s, &mut tx, b.user_id, &plan).await?;
        auth::event(
            &mut tx,
            Some(a.user.id),
            "grant.assign",
            Some(b.user_id),
            &client_ip(&s, &h, peer),
        )
        .await?;
        tx.commit().await?;
        return Ok(Json(json!({"id":id})));
    }
    let prices: Value = plan.get("prices");
    let once_only = crate::billing::one_time_only(&prices);
    let one_time = b.one_time.unwrap_or(once_only);
    if (one_time && !prices["one_time"].is_number()) || (!one_time && once_only) {
        return Err(bad("开通方式与套餐价格不符，请重新选择"));
    }
    crate::metered::flush(&mut tx, b.user_id).await?;
    crate::commerce::ensure_credentials(&s, &mut tx, b.user_id).await?;
    sqlx::query("UPDATE grants SET enabled=false WHERE user_id=$1 AND enabled")
        .bind(b.user_id)
        .execute(&mut *tx)
        .await?;
    let anchor = Utc::now();
    let (index, next) =
        crate::billing::grant_reset_schedule(&mut tx, one_time, anchor, anchor).await?;
    let expires = if one_time {
        crate::billing::disable_one_time_renewal(&mut tx, b.user_id).await?;
        crate::billing::never_expires()
    } else {
        anchor + chrono::Duration::days(i64::from(plan.get::<i32, _>("duration_days")))
    };
    let id = sqlx::query_scalar::<_, i64>(
        "INSERT INTO grants(user_id,plan_id,quota_bytes,expires_at,one_time,reset_anchor,reset_index,next_reset_at)
         VALUES($1,$2,$3,$4,$5,$6,$7,$8) RETURNING id",
    )
    .bind(b.user_id).bind(b.plan_id).bind(plan.get::<i64,_>("traffic_bytes")).bind(expires)
    .bind(one_time).bind(anchor).bind(index).bind(next).fetch_one(&mut *tx).await?;
    auth::event(
        &mut tx,
        Some(a.user.id),
        "grant.assign",
        Some(b.user_id),
        &client_ip(&s, &h, peer),
    )
    .await?;
    tx.commit().await?;
    Ok(Json(json!({"id":id})))
}
pub async fn revoke_grant(
    State(s): State<App>,
    Path(id): Path<i64>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    h: HeaderMap,
) -> Api<Json<Value>> {
    let a = auth::admin(&s, &h, true).await?;
    let mut tx = s.db.begin().await?;
    crate::billing::lock(&mut tx).await?;
    let uid: Option<i64> =
        sqlx::query_scalar("UPDATE grants SET enabled=false WHERE id=$1 RETURNING user_id")
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?;
    if let Some(user_id) = uid {
        crate::metered::flush(&mut tx, user_id).await?;
    }
    auth::event(
        &mut tx,
        Some(a.user.id),
        "grant.revoke",
        uid,
        &client_ip(&s, &h, peer),
    )
    .await?;
    tx.commit().await?;
    Ok(Json(json!({"ok":true})))
}
pub(crate) async fn active_grant(s: &App, uid: i64) -> Api<Option<Value>> {
    Ok(sqlx::query_scalar("SELECT grant_public(g)||jsonb_build_object('plan_name',p.name,'plan_enabled',p.enabled,'renewals_paused',p.renewals_paused,'prices',p.prices) FROM grants g JOIN plans p ON p.id=g.plan_id WHERE g.user_id=$1 AND g.enabled AND g.expires_at>now()").bind(uid).fetch_optional(&s.db).await?)
}
pub(crate) fn usable(g: &Value) -> bool {
    g["plan_enabled"] == true
        && (if g["metered_rate"].as_i64().unwrap_or(0) > 0 {
            g["metered_paused"] == false
        } else {
            g["upload"]
                .as_i64()
                .unwrap_or(i64::MAX)
                .saturating_add(g["download"].as_i64().unwrap_or(i64::MAX))
                < g["quota_bytes"].as_i64().unwrap_or(0)
        })
        && (g["one_time"] == true
            || g["expires_at"]
                .as_str()
                .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
                .is_some_and(|t| t > Utc::now()))
}
async fn allowed_nodes(s: &App, plan: i64) -> Api<Vec<NodeRow>> {
    let mut nodes: Vec<NodeRow> = sqlx::query_as("SELECT n.*, (s.running AND s.applied_revision=s.desired_revision AND s.last_seen>now()-interval '20 seconds') AS online, CASE WHEN s.engine_report->>'revision'=s.desired_revision AND s.last_seen>now()-interval '20 seconds' THEN s.engine_report->'states' END AS engine_states FROM nodes n JOIN node_plans np ON np.node_id=n.id JOIN servers s ON s.id=n.server_id WHERE np.plan_id=$1 AND n.enabled AND NOT n.deleted AND s.enabled AND NOT s.deleted ORDER BY n.sort_order,n.id").bind(plan).fetch_all(&s.db).await?;
    for node in &mut nodes {
        node.apply_engine_health();
    }
    Ok(nodes)
}
pub async fn my_subscription(State(s): State<App>, h: HeaderMap) -> Api<Json<Value>> {
    let a = auth::require(&s, &h, false).await?;
    if crate::subscription_freeze::frozen(&s, a.user.id).await? {
        return Ok(Json(
            json!({"frozen":true,"grant":null,"nodes":[],"url":null,"plans":[],"allow_rotate":false,"private_doh":{"enabled":false}}),
        ));
    }
    let grant = active_grant(&s, a.user.id).await?;
    let plans: Vec<Value> =
        sqlx::query_scalar("SELECT to_jsonb(p) FROM plans p WHERE enabled AND listed ORDER BY id")
            .fetch_all(&s.db)
            .await?;
    let credential = sqlx::query("SELECT token FROM proxy_credentials WHERE user_id=$1")
        .bind(a.user.id)
        .fetch_optional(&s.db)
        .await?;
    let token = credential
        .filter(|_| grant.as_ref().is_some_and(|g| g["plan_enabled"] == true))
        .map(|r| secrets::open(&s, r.get("token")))
        .transpose()?;
    let url = match token {
        Some(token) => Some(format!("{}/subscribe/{token}", crate::domains::link_origin(&s, &s.db).await?)),
        None => None,
    };
    let nodes = if let Some(ref g) = grant
        && usable(g)
    {
        allowed_nodes(&s, g["plan_id"].as_i64().unwrap())
            .await?
            .into_iter()
            .map(|n| json!({"id":n.id,"name":n.name,"online":n.online,"protocol":protocol_label(&n.protocol),"multiplier":n.rate_schedule.rate(n.multiplier_bps, Utc::now().timestamp()) as f64/10000.0}))
            .collect::<Vec<_>>()
    } else {
        vec![]
    };
    let balance: i64 = sqlx::query_scalar("SELECT available_balance(u) FROM users u WHERE id=$1")
        .bind(a.user.id)
        .fetch_one(&s.db)
        .await?;
    let protection = if grant
        .as_ref()
        .is_some_and(|g| g["metered_rate"].as_i64().unwrap_or_default() > 0)
    {
        Some(crate::metered::summary(&s, a.user.id).await?)
    } else {
        None
    };
    Ok(Json(
        json!({"protection":protection,"balance_cents":balance,"grant":grant,"nodes":nodes,"url":url,"plans":plans,"allow_rotate":crate::operations::load(&s).await?.allow_rotate,"private_doh":crate::private_doh::user_status(&s,a.user.id).await?}),
    ))
}
pub async fn rotate_subscription(
    State(s): State<App>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    h: HeaderMap,
) -> Api<Json<Value>> {
    let a = auth::require(&s, &h, true).await?;
    if crate::subscription_freeze::frozen(&s, a.user.id).await? {
        return Err(bad("该订阅已经冻结，请联系管理员"));
    }
    if !crate::operations::load(&s).await?.allow_rotate {
        return Err(bad("站点已关闭用户重置订阅功能，请联系管理员"));
    }
    auth::rate(&s, "subscription-rotate", &a.user.id.to_string(), 3600, 5).await?;
    let token = auth::random_token();
    let mut tx = s.db.begin().await?;
    crate::billing::lock(&mut tx).await?;
    let frozen: bool =
        sqlx::query_scalar("SELECT subscription_frozen FROM users WHERE id=$1 FOR UPDATE")
            .bind(a.user.id)
            .fetch_one(&mut *tx)
            .await?;
    if frozen {
        return Err(bad("该订阅已经冻结，请联系管理员"));
    }

    sqlx::query("UPDATE proxy_credentials SET token=$1,token_hash=$2,password=$3 WHERE user_id=$4")
        .bind(secrets::seal(&s, &token)?)
        .bind(secrets::digest(&token))
        .bind(secrets::seal(&s, &uuid::Uuid::new_v4().to_string())?)
        .bind(a.user.id)
        .execute(&mut *tx)
        .await?;
    auth::event(
        &mut tx,
        Some(a.user.id),
        "subscription.rotate",
        Some(a.user.id),
        &client_ip(&s, &h, peer),
    )
    .await?;
    tx.commit().await?;
    Ok(Json(json!({"ok":true})))
}
#[derive(Deserialize)]
pub struct Format {
    format: Option<String>,
}
pub async fn subscription(
    State(s): State<App>,
    Path(token): Path<String>,
    q: Result<Query<Format>, axum::extract::rejection::QueryRejection>,
    h: HeaderMap,
    method: axum::http::Method,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
) -> Api<Response> {
    let valid_shape = token.len() == 64 && token.bytes().all(|b| b.is_ascii_hexdigit());
    let requested_format = q.as_ref().ok().and_then(|q| q.0.format.as_deref());
    let template = crate::subscriptions::client_format(
        requested_format,
        h.get("user-agent")
            .and_then(|v| v.to_str().ok())
            .unwrap_or(""),
    );
    let template = if [
        "sing-box",
        "xray",
        "v2rayn",
        "clash",
        "clashmeta",
        "mihomo",
        "stash",
        "surge",
        "egern",
        "surfboard",
        "base64",
        "general",
    ]
    .contains(&template)
    {
        template
    } else {
        "invalid"
    }
    .to_owned();
    let ip = client_ip(&s, &h, peer)
        .parse()
        .map(crate::subscription_access::normalize)
        .map(|ip| ip.to_string())
        .unwrap_or_default();
    let ua = h
        .get("user-agent")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .chars()
        .take(1024)
        .collect::<String>();
    let mut attempt = crate::subscription_monitor::Attempt {
        generation: if valid_shape {
            hex::encode(secrets::digest(&token))
        } else {
            String::new()
        },
        ip,
        ua: if valid_shape {
            ua.replace(&token, "[redacted]")
        } else {
            ua
        },
        template: template.clone(),
        method: method.as_str().chars().take(16).collect(),
        ..Default::default()
    };
    let mut outcome = "error";
    let result: Api<Response> = async {
        if method != axum::http::Method::GET && method != axum::http::Method::HEAD {
            outcome="method_not_allowed";
            return Ok((StatusCode::METHOD_NOT_ALLOWED, [("allow","GET, HEAD"), ("cache-control","no-store")]).into_response());
        }
    let access = crate::subscription_access::check(&s, &h, peer, &mut attempt.blocked_by).await.map_err(|e| { outcome = if attempt.blocked_by.is_empty() { "error" } else { "blocked" }; e })?;
        let q = q.map_err(|_| { outcome = "invalid"; bad("订阅参数无效") })?.0;
    if token.len() != 64 || !token.bytes().all(|b| b.is_ascii_hexdigit()) {
        outcome = "invalid_token";
        crate::subscription_access::failure(&s, access.ip);
        return Err(crate::subscription_access::unavailable());
    }
    let row=sqlx::query("SELECT c.*,u.name AS log_name,u.email AS log_email,(u.enabled AND NOT u.subscription_frozen AND u.deleted_at IS NULL) AS log_active FROM proxy_credentials c JOIN users u ON u.id=c.user_id WHERE c.token_hash=$1 AND u.deleted_at IS NULL").bind(secrets::digest(&token)).fetch_optional(&s.db).await?.ok_or_else(||{outcome="invalid_token";crate::subscription_access::failure(&s,access.ip);crate::subscription_access::unavailable()})?;
    let uid: i64 = row.get("user_id");
    attempt.user_id = uid;
    attempt.user_name = row.get("log_name");
    attempt.email = row.get("log_email");
    if !row.get::<bool,_>("log_active") {
        outcome = "inactive";
        crate::subscription_access::failure(&s, access.ip);
        return Err(crate::subscription_access::unavailable());
    }
    auth::rate(&s, "subscription", &uid.to_string(), 60, 60).await.map_err(|e| { if e.0 == StatusCode::TOO_MANY_REQUESTS { outcome="rate_limited"; } e })?;
    let g = active_grant(&s, uid).await?.filter(usable).ok_or_else(|| {
        outcome="inactive";
        Error(
            StatusCode::FORBIDDEN,
            "套餐不存在、已停用、已过期或流量已用尽".into(),
        )
    })?;
    let nodes = allowed_nodes(&s, g["plan_id"].as_i64().unwrap()).await?;
    if nodes.is_empty() {
        outcome="unavailable";
        return Err(Error(
            StatusCode::SERVICE_UNAVAILABLE,
            "套餐暂未配置可用节点".into(),
        ));
    }
    let password = secrets::open(&s, row.get("password"))?;
    let tags = nodes.iter().map(|n| n.name.clone()).collect::<Vec<_>>();
    let format = template.as_str();
    if matches!(format, "base64" | "general") {
        use base64::Engine;
        let mut lines = Vec::with_capacity(nodes.len());
        let mut excluded = 0;
        for (n, tag) in nodes.iter().zip(&tags) {
            if astriva_protocol::nodes::supported(&n.protocol) {
                if crate::node_subscriptions::supported(n, format) {
                    lines.push(crate::node_subscriptions::uri(&s, n, &password, uid)?);
                } else {
                    excluded += 1;
                }
                continue;
            }
            let host = if n.address.contains(':') && !n.address.starts_with('[') {
                format!("[{}]", n.address)
            } else {
                n.address.clone()
            };
            if n.protocol == "shadowsocks" {
                let mut uri = url::Url::parse(&format!("ss://{host}:{}/", n.connection_port()))
                    .map_err(|_| bad("节点地址无效"))?;
                // SIP002: AEAD-2022 credentials stay percent-encoded, not Base64 userinfo.
                uri.set_username(&n.ss_method)
                    .map_err(|_| bad("节点算法无效"))?;
                uri.set_password(Some(&ss_password(&s, n, &password)?))
                    .map_err(|_| bad("节点凭据无效"))?;
                if n.ss_obfs == "http" {
                    uri.query_pairs_mut().append_pair(
                        "plugin",
                        &format!("obfs-local;obfs=http;obfs-host={}", n.ss_host),
                    );
                }
                let name = url::form_urlencoded::byte_serialize(tag.as_bytes())
                    .collect::<String>()
                    .replace('+', "%20");
                uri.set_fragment(Some(&name));
                lines.push(uri.to_string());
                continue;
            }
            let mut uri = url::Url::parse(&format!("anytls://{host}:{}/", n.connection_port()))
                .map_err(|_| bad("节点地址无效"))?;
            uri.set_username(&password)
                .map_err(|_| bad("节点凭据无效"))?;
            uri.query_pairs_mut()
                .append_pair("sni", &n.sni)
                .append_pair("insecure", if n.insecure { "1" } else { "0" });
            let name = url::form_urlencoded::byte_serialize(tag.as_bytes())
                .collect::<String>()
                .replace('+', "%20");
            uri.set_fragment(Some(&name));
            lines.push(uri.to_string());
        }
        if lines.is_empty() {
            return Err(bad("当前套餐没有此客户端支持的节点"));
        }
        let excluded = excluded.to_string();
        let info = subscription_info(&g);
        let body =
            base64::engine::general_purpose::STANDARD.encode(format!("{}\r\n", lines.join("\r\n")));
        return Ok((
            [
                ("content-type", "text/plain; charset=utf-8"),
                ("content-disposition", "attachment; filename=\"subscription.txt\""),
                ("x-astriva-excluded-nodes", excluded.as_str()),
                ("subscription-userinfo", info.as_str()),
                ("profile-update-interval", "6"),
                ("vary", "User-Agent"),
                ("cache-control", "no-store"),
            ],
            body,
        )
            .into_response());
    }
    let doh = crate::private_doh::profile(&s, uid, row.get::<Vec<u8>, _>("token_hash").as_slice()).await?;
    let managed_url = if matches!(format, "surge" | "surfboard") {
        let origin = crate::domains::link_origin(&s, &s.db).await?;
        let mut url = format!("{origin}/subscribe/{token}");
        if q.format.is_some() {
            url.push_str(&format!("?format={format}"));
        }
        url
    } else {
        String::new()
    };
    let rendered = crate::subscriptions::render(
        &s,
        &nodes,
        &password,
        uid,
        format,
        &managed_url,
        doh.as_ref(),
    )?;
    let info = subscription_info(&g);
    Ok((
        [
            ("content-type", rendered.content_type),
            ("subscription-userinfo", info.as_str()),
            ("x-astriva-excluded-nodes", rendered.excluded.as_str()),
            ("profile-update-interval", "6"),
            ("vary", "User-Agent"),
            ("cache-control", "no-store"),
        ],
        rendered.body,
    )
        .into_response())
    }.await;
    let status = match &result {
        Ok(response) => response.status(),
        Err(e) => e.0,
    };
    attempt.http_status = i32::from(status.as_u16());
    if status.is_success() {
        outcome = "success";
    } else if outcome == "error" && status == StatusCode::BAD_REQUEST && template == "invalid" {
        outcome = "invalid";
    } else if outcome == "error" && status == StatusCode::UNPROCESSABLE_ENTITY {
        outcome = "unavailable";
    }
    s.subscription_monitor.record(attempt, outcome);
    result
}
pub(crate) fn agent_token_hash(h: &HeaderMap) -> Api<Vec<u8>> {
    let token = h
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .filter(|s| s.len() == 64)
        .ok_or_else(crate::unauthorized)?;
    Ok(secrets::digest(token))
}
pub async fn agent_identity(s: &App, h: &HeaderMap) -> Api<i64> {
    sqlx::query_scalar("SELECT id FROM servers WHERE token_hash=$1 AND NOT deleted AND enabled")
        .bind(agent_token_hash(h)?)
        .fetch_optional(&s.db)
        .await?
        .ok_or_else(crate::unauthorized)
}
pub async fn desired(State(mut s): State<App>, h: HeaderMap) -> Api<Response> {
    s.db = s.control_db.clone();
    let id = agent_identity(&s, &h).await?;
    crate::auth::rate(&s, "agent-config", &id.to_string(), 60, 30).await?;
    desired_inner(s, h, id).await
}
pub(crate) async fn desired_inner(s: App, h: HeaderMap, id: i64) -> Api<Response> {
    let busy = || {
        Error(
            StatusCode::SERVICE_UNAVAILABLE,
            "配置正在更新，请稍后重试".into(),
        )
    };
    // Coalesce concurrent requests before acquiring a DB connection or CPU permit.
    let _guard = tokio::time::timeout(
        std::time::Duration::from_secs(8),
        s.configs.locks[id.unsigned_abs() as usize % s.configs.locks.len()].lock(),
    )
    .await
    .map_err(|_| busy())?;
    // Authentication is never cached, including after a wait for the build lock.
    if agent_identity(&s, &h).await? != id {
        return Err(crate::unauthorized());
    }
    let epoch = crate::config_cache::epoch(&s.db, id).await?;
    if let Some(payload) = s.configs.get(id, &epoch, Utc::now().timestamp()) {
        return Ok(payload.response(&h));
    }
    let permit = tokio::time::timeout(
        std::time::Duration::from_secs(8),
        s.configs.builds.clone().acquire_owned(),
    )
    .await
    .map_err(|_| busy())?
    .map_err(|_| busy())?;
    let mut tx = s.db.begin().await?;
    let nodes = sqlx::query_as::<_, NodeRow>(
        "SELECT * FROM nodes WHERE server_id=$1 AND enabled AND NOT deleted ORDER BY id",
    )
    .bind(id)
    .fetch_all(&mut *tx)
    .await?;
    // Read each user's credential once, even when many nodes share a plan.
    // Batch historical permissions in the same transaction as the configuration.
    let node_ids: Vec<i64> = nodes.iter().map(|n| n.id).collect();
    let bindings = sqlx::query(
        "SELECT node_id,plan_id FROM node_plans WHERE node_id=ANY($1) ORDER BY node_id,plan_id",
    )
    .bind(&node_ids)
    .fetch_all(&mut *tx)
    .await?;
    let mut node_plans = std::collections::HashMap::<i64, Vec<i64>>::new();
    let mut plan_ids = std::collections::BTreeSet::new();
    for row in bindings {
        let plan: i64 = row.get("plan_id");
        plan_ids.insert(plan);
        node_plans.entry(row.get("node_id")).or_default().push(plan);
    }
    let plan_ids = plan_ids.into_iter().collect::<Vec<_>>();
    let users=sqlx::query("SELECT g.id,g.user_id,g.plan_id,g.expires_at,c.password FROM grants g JOIN users u ON u.id=g.user_id JOIN proxy_credentials c ON c.user_id=u.id JOIN plans p ON p.id=g.plan_id WHERE g.plan_id=ANY($1) AND u.enabled AND NOT u.subscription_frozen AND g.enabled AND p.enabled AND g.expires_at>now() AND grant_has_traffic(g) ORDER BY g.id").bind(&plan_ids).fetch_all(&mut *tx).await?;
    let grant_ids: Vec<i64> = users.iter().map(|u| u.get("id")).collect();
    sqlx::query("INSERT INTO server_grants(server_id,grant_id) SELECT $1,g.id FROM unnest($2::bigint[]) g(id) WHERE NOT EXISTS(SELECT 1 FROM server_grants old WHERE old.server_id=$1 AND old.grant_id=g.id) ON CONFLICT DO NOTHING").bind(id).bind(&grant_ids).execute(&mut *tx).await?;
    let mut by_plan =
        std::collections::HashMap::<i64, Vec<std::sync::Arc<sqlx::postgres::PgRow>>>::new();
    for user in users {
        by_plan
            .entry(user.get("plan_id"))
            .or_default()
            .push(std::sync::Arc::new(user));
    }
    let rules=sqlx::query("SELECT node_ids,jsonb_build_object('kind',kind,'values',values) AS rule FROM access_rules WHERE enabled AND (cardinality(node_ids)=0 OR node_ids && $1::bigint[]) ORDER BY id").bind(&node_ids).fetch_all(&mut *tx).await?;
    let rules: Vec<(Vec<i64>, Value)> = rules
        .into_iter()
        .map(|r| (r.get("node_ids"), r.get("rule")))
        .collect();
    let mut inputs = Vec::with_capacity(nodes.len());
    let mut association_nodes = vec![];
    let mut association_grants = vec![];
    let mut association_rates = vec![];
    for n in nodes {
        let rates = n.rate_schedule.rates(n.multiplier_bps);
        let mut users: Vec<std::sync::Arc<sqlx::postgres::PgRow>> = node_plans
            .get(&n.id)
            .into_iter()
            .flatten()
            .filter_map(|p| by_plan.get(p))
            .flatten()
            .cloned()
            .collect();
        // Even the shortest serialized credential exceeds 64 bytes. Reject an
        // impossible payload before allocating its association arrays and copies.
        if association_nodes
            .len()
            .saturating_add(users.len().saturating_mul(rates.len()))
            > 8 * 1024 * 1024 / 64
        {
            return Err(Error(
                StatusCode::SERVICE_UNAVAILABLE,
                "节点配置超出传输大小限制".into(),
            ));
        }
        users.sort_by_key(|u| u.get::<i64, _>("id"));
        for u in &users {
            for &rate in &rates {
                association_nodes.push(n.id);
                association_grants.push(u.get::<i64, _>("id"));
                association_rates.push(rate);
            }
        }
        let rules = rules
            .iter()
            .filter(|(ids, _)| ids.is_empty() || ids.contains(&n.id))
            .map(|(_, v)| v.clone())
            .collect();
        inputs.push((n, users, rules));
    }
    sqlx::query("INSERT INTO node_grants(node_id,grant_id,multiplier_bps,server_id) SELECT x.node,x.grant_id,x.rate,$4 FROM unnest($1::bigint[],$2::bigint[],$3::int[]) AS x(node,grant_id,rate) WHERE NOT EXISTS(SELECT 1 FROM node_grants old WHERE old.node_id=x.node AND old.grant_id=x.grant_id AND old.multiplier_bps=x.rate AND old.server_id=$4) ON CONFLICT DO NOTHING").bind(&association_nodes).bind(&association_grants).bind(&association_rates).bind(id).execute(&mut *tx).await?;
    tx.commit().await?;
    let app = s.clone();
    let restarts: sqlx::types::Json<std::collections::BTreeMap<String, i64>> =
        sqlx::query_scalar("SELECT engine_restarts FROM servers WHERE id=$1")
            .bind(id)
            .fetch_one(&s.db)
            .await?;
    let doh_server: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM doh_targets WHERE server_id=$1)")
            .bind(id)
            .fetch_one(&s.db)
            .await?;
    let payload = tokio::task::spawn_blocking(move || -> Api<crate::config_cache::Payload> {
        // The permit belongs to the actual CPU job even if its requester disconnects.
        let _permit = permit;
        let s = app;
        let mut wire = Vec::with_capacity(inputs.len());
        let mut decrypted = std::collections::HashMap::<i64, String>::new();
        for (n, users, rules) in inputs {
            let mut credentials = Vec::with_capacity(users.len());
            for u in users {
                let grant_id: i64 = u.get("id");
                credentials.push(ProxyUser {
                    grant_id,
                    user_id: u.get("user_id"),
                    password: {
                        let user_id: i64 = u.get("user_id");
                        let raw = match decrypted.entry(user_id) {
                            std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
                            std::collections::hash_map::Entry::Vacant(e) => {
                                e.insert(secrets::open(&s, u.get("password"))?)
                            }
                        };
                        if n.protocol == "shadowsocks" {
                            ss_user_key(raw, &n.ss_method)
                        } else {
                            raw.clone()
                        }
                    },
                    expires_at: u.get::<DateTime<Utc>, _>("expires_at").timestamp(),
                })
            }
            wire.push(WireNode {
                rate_schedule: n.rate_schedule.0,
                protocol_options: crate::node_options::decrypt(
                    &s,
                    &n.protocol,
                    &n.protocol_options,
                )?,
                protocol: n.protocol,
                ss_method: n.ss_method,
                ss_obfs: n.ss_obfs,
                ss_host: n.ss_host,
                ss_server_key: if n.ss_server_key.is_empty() {
                    String::new()
                } else {
                    secrets::open(&s, &n.ss_server_key)?
                },
                rules,
                multiplier_bps: n.multiplier_bps,
                id: n.id,
                name: n.name,
                port: n.port as u16,
                server_name: n.sni,
                cert_mode: n.cert_mode,
                cert_domain: n.cert_domain,
                acme_email: n.acme_email,
                certificate: n.certificate,
                private_key: if n.private_key.is_empty() {
                    String::new()
                } else {
                    secrets::open(&s, &n.private_key)?
                },
                padding: serde_json::from_value(n.padding).unwrap_or_default(),
                users: credentials,
            });
        }
        let expires_at = wire
            .iter()
            .flat_map(|n| &n.users)
            .map(|u| u.expires_at)
            .min()
            .unwrap_or(i64::MAX);
        let revision = hex::encode(secrets::digest(
            &serde_json::to_string(&(&wire, doh_server, &restarts.0))
                .map_err(|_| Error(StatusCode::INTERNAL_SERVER_ERROR, "配置生成失败".into()))?,
        ));
        let bytes = serde_json::to_vec(&Desired {
            engine_restarts: Some(restarts.0),
            doh_server,
            lease_seconds: 60,
            nodes: wire,
            revision: revision.clone(),
        })
        .map_err(|_| Error(StatusCode::INTERNAL_SERVER_ERROR, "配置生成失败".into()))?;
        if bytes.len() > 8 * 1024 * 1024 {
            return Err(Error(
                StatusCode::SERVICE_UNAVAILABLE,
                "节点配置超出传输大小限制".into(),
            ));
        }
        Ok(crate::config_cache::Payload {
            revision,
            bytes: bytes.into(),
            expires_at,
        })
    })
    .await
    .map_err(|_| busy())??;
    // Do not label a configuration built across a concurrent edit with a newer epoch.
    if crate::config_cache::epoch(&s.db, id).await? != epoch
        || payload.expires_at <= Utc::now().timestamp()
    {
        return Err(busy());
    }
    if agent_identity(&s, &h).await? != id {
        return Err(crate::unauthorized());
    }
    sqlx::query("UPDATE servers SET desired_revision=$1 WHERE id=$2 AND desired_revision<>$1")
        .bind(&payload.revision)
        .bind(id)
        .execute(&s.db)
        .await?;
    s.configs.insert(id, epoch, payload.clone());
    Ok(payload.response(&h))
}

pub async fn heartbeat(
    State(mut s): State<App>,
    h: HeaderMap,
    Json(b): Json<Heartbeat>,
) -> Api<Json<Value>> {
    s.db = s.agent_db.clone();
    let id = agent_identity(&s, &h).await?;
    crate::auth::rate(&s, "agent-heartbeat", &id.to_string(), 60, 30).await?;
    heartbeat_inner(s, id, b, agent_token_hash(&h)?).await
}
pub(crate) async fn channel_heartbeat(mut s: App, h: HeaderMap, b: Heartbeat) -> Api<Json<Value>> {
    s.db = s.agent_db.clone();
    let id = agent_identity(&s, &h).await?;
    heartbeat_inner(s, id, b, agent_token_hash(&h)?).await
}
async fn heartbeat_inner(s: App, id: i64, b: Heartbeat, token: Vec<u8>) -> Api<Json<Value>> {
    let mut trace = s
        .channels
        .metrics
        .diagnostics
        .start(crate::diagnostics::Operation::Heartbeat, Some(id));
    trace.items = b.usage.len() as u64;
    let result = heartbeat_traced(s, id, b, &token, &trace).await;
    trace.finish(result.as_ref().map_or_else(|e| e.0.as_u16(), |_| 200));
    result
}
async fn heartbeat_traced(
    s: App,
    id: i64,
    mut b: Heartbeat,
    token: &[u8],
    trace: &crate::diagnostics::Trace,
) -> Api<Json<Value>> {
    if b.engines.as_ref().is_some_and(|r| {
        r.revision.len() > 64
            || r.states.iter().any(|(name, status)| {
                !matches!(name.as_str(), "sing-box" | "Xray")
                    || status.message.len() > 512
                    || status.restart < 0
            })
    }) {
        return Err(bad("内核状态无效"));
    }
    if b.usage.len() > 2000
        || b.error.len() > 2000
        || b.version.len() > 64
        || b.core_version.len() > 128
        || b.xray_version.len() > 128
        || b.revision.len() > 64
    {
        return Err(bad("上报内容超出限制"));
    }
    if b.timestamp > 0 {
        let server_now = chrono::Utc::now().timestamp();
        if (server_now - b.timestamp).abs() > 300 {
            return Err(bad("心跳时间戳偏差过大"));
        }
    }
    // Coalesce duplicates in one request before touching counters. A server lock serializes its runs;
    // ascending grant locks serialize shared-user charges across servers without lock-order cycles.
    let mut usage = std::collections::BTreeMap::new();
    for mut u in b.usage.drain(..) {
        let run = uuid::Uuid::parse_str(&u.run_id).map_err(|_| bad("计量批次无效"))?;
        u.run_id = run.to_string();
        if u.upload < 0
            || u.download < 0
            || u.upload > 1_125_899_906_842_624
            || u.download > 1_125_899_906_842_624
            || u.node_id < 0
            || !(0..=1000000).contains(&u.multiplier_bps)
        {
            return Err(bad("流量计数或倍率无效"));
        }
        if u.node_id == 0 {
            u.multiplier_bps = 10000;
        }
        let key = (u.grant_id, u.node_id, run);
        if let Some(old) = usage.get_mut(&key) {
            let old: &mut astriva_protocol::Usage = old;
            if old.multiplier_bps != u.multiplier_bps {
                return Err(bad("同一计量批次不能变更倍率"));
            }
            old.upload = old.upload.max(u.upload);
            old.download = old.download.max(u.download);
        } else {
            usage.insert(key, u);
        }
    }
    if b.network_tuning
        .as_ref()
        .is_some_and(|v| serde_json::to_vec(v).map_or(true, |b| b.len() > 8192))
    {
        return Err(bad("网络调优报告无效"));
    }
    let mut connection = trace.acquire(&s.db).await?;
    let sql_timer = trace.phase(crate::diagnostics::Phase::Sql);
    let mut tx = connection.begin().await?;
    let ids: Vec<i64> = usage.values().map(|u| u.grant_id).collect();
    let has_metered = !ids.is_empty() && sqlx::query_scalar::<_,bool>(
        "SELECT EXISTS(SELECT 1 FROM grants WHERE id=ANY($1) AND metered_rate>0 AND NOT metered_paused)"
    ).bind(&ids).fetch_one(&mut *tx).await?;
    if has_metered {
        crate::billing::lock(&mut tx).await?;
    }
    // Serialize reports and fence token rotation without blocking device-table
    // foreign-key KEY SHARE checks. Neither this transaction nor inventory updates
    // change the referenced server primary key.
    sqlx::query("SELECT id FROM servers WHERE id=$1 AND token_hash=$2 AND NOT deleted AND enabled FOR NO KEY UPDATE")
        .bind(id).bind(token).fetch_optional(&mut *tx).await?.ok_or_else(crate::unauthorized)?;
    if !usage.is_empty() {
        let input = json!(usage.values().collect::<Vec<_>>());
        let permission=sqlx::query("WITH input AS (SELECT * FROM jsonb_to_recordset($1) AS x(grant_id bigint,node_id bigint,multiplier_bps int)) SELECT NOT EXISTS(SELECT 1 FROM input x WHERE NOT EXISTS(SELECT 1 FROM server_grants sg WHERE sg.server_id=$2 AND sg.grant_id=x.grant_id)) AS grant_ok, NOT EXISTS(SELECT 1 FROM input x WHERE x.node_id>0 AND NOT EXISTS(SELECT 1 FROM node_grants ng WHERE ng.server_id=$2 AND ng.node_id=x.node_id AND ng.grant_id=x.grant_id AND ng.multiplier_bps=x.multiplier_bps)) AS node_ok").bind(&input).bind(id).fetch_one(&mut *tx).await?;
        if !permission.get::<bool, _>("grant_ok") {
            return Err(Error(
                StatusCode::FORBIDDEN,
                "不能上报未分配的用户流量".into(),
            ));
        }
        if !permission.get::<bool, _>("node_ok") {
            return Err(bad("节点流量未获授权"));
        }
        let locked = sqlx::query(
            "SELECT id,user_id,metered_rate FROM grants WHERE id=ANY($1) ORDER BY id FOR UPDATE",
        )
        .bind(&ids)
        .fetch_all(&mut *tx)
        .await?;
        let owners: std::collections::HashMap<i64, (i64, i64)> = locked
            .into_iter()
            .map(|r| (r.get("id"), (r.get("user_id"), r.get("metered_rate"))))
            .collect();
        sqlx::query("INSERT INTO usage_cursors(server_id,run_id,grant_id,node_id,multiplier_bps) SELECT $2,run_id,grant_id,node_id,multiplier_bps FROM jsonb_to_recordset($1) AS x(run_id uuid,grant_id bigint,node_id bigint,multiplier_bps int) WHERE NOT EXISTS(SELECT 1 FROM usage_cursors c WHERE c.server_id=$2 AND c.run_id=x.run_id AND c.grant_id=x.grant_id AND c.node_id=x.node_id) ON CONFLICT DO NOTHING").bind(&input).bind(id).execute(&mut *tx).await?;
        let rows=sqlx::query("SELECT c.* FROM usage_cursors c JOIN jsonb_to_recordset($1) AS x(run_id uuid,grant_id bigint,node_id bigint) ON c.server_id=$2 AND c.run_id=x.run_id AND c.grant_id=x.grant_id AND c.node_id=x.node_id").bind(&input).bind(id).fetch_all(&mut *tx).await?;
        let mut metered_users = std::collections::BTreeSet::new();
        let mut changes = Vec::with_capacity(rows.len());
        for old in rows {
            let gid: i64 = old.get("grant_id");
            let Some((user_id, rate)) = owners.get(&gid) else {
                return Err(bad("计量授权已不存在"));
            };
            let nid: i64 = old.get("node_id");
            let run: uuid::Uuid = old.get("run_id");
            let u = &usage[&(gid, nid, run)];
            if old.get::<i32, _>("multiplier_bps") != u.multiplier_bps {
                return Err(bad("同一计量批次不能变更倍率"));
            }
            let before_up: i64 = old.get("upload");
            let before_down: i64 = old.get("download");
            let up = u.upload.max(before_up);
            let down = u.download.max(before_down);
            let charge = |new: i64, before: i64| -> i64 {
                ((new as i128 * u.multiplier_bps as i128 / 10000)
                    - (before as i128 * u.multiplier_bps as i128 / 10000)) as i64
            };
            let raw_delta = (up - before_up) + (down - before_down);
            // Acknowledging a duplicate still commits server status, but must not
            // rewrite unchanged cursors (or produce extra WAL/dead tuples).
            if raw_delta == 0 {
                continue;
            }
            if raw_delta > 107_374_182_400 {
                tracing::warn!(
                    server_id = id,
                    grant_id = gid,
                    node_id = nid,
                    delta_bytes = raw_delta,
                    "large usage counter jump detected"
                );
            }
            let billed_up = charge(up, before_up);
            let billed_down = charge(down, before_down);
            if has_metered && *rate > 0 && (billed_up > 0 || billed_down > 0) {
                metered_users.insert(*user_id);
            }
            changes.push(json!({"run_id":run,"grant_id":gid,"node_id":nid,"user_id":user_id,"upload":up,"download":down,"delta_up":up-before_up,"delta_down":down-before_down,"billed_up":billed_up,"billed_down":billed_down}));
        }
        if !changes.is_empty() {
            // Use one day boundary for flushing, weighing and posting this report.
            let received: chrono::DateTime<Utc> = sqlx::query_scalar("SELECT clock_timestamp()")
                .fetch_one(&mut *tx)
                .await?;
            if !metered_users.is_empty() {
                sqlx::query("SELECT settle_metered_wallet(u,true) FROM unnest($1::bigint[]) x(u)
                    WHERE EXISTS (SELECT 1 FROM metered_unsettled_usage old
                      WHERE old.user_id=u AND old.metered_last_usage<date_trunc('day',$2::timestamptz,'Asia/Hong_Kong'))
                    ORDER BY u").bind(metered_users.iter().copied().collect::<Vec<_>>()).bind(received)
                    .execute(&mut *tx).await?;
            }
            sqlx::query("WITH input AS (SELECT * FROM jsonb_to_recordset($1) AS x(run_id uuid,grant_id bigint,node_id bigint,user_id bigint,upload bigint,download bigint,delta_up bigint,delta_down bigint,billed_up bigint,billed_down bigint)), charged AS (UPDATE grants g SET upload=g.upload+x.up,download=g.download+x.down,metered_last_usage=CASE WHEN g.metered_rate>0 AND NOT g.metered_paused THEN $4::timestamptz ELSE g.metered_last_usage END FROM (SELECT grant_id,sum(billed_up)::bigint up,sum(billed_down)::bigint down FROM input GROUP BY grant_id) x WHERE g.id=x.grant_id AND g.id=ANY($3::bigint[]) AND (x.up>0 OR x.down>0) RETURNING g.id), daily AS (INSERT INTO daily_usage(day,user_id,node_id,upload,download,billed_upload,billed_download) SELECT ($4::timestamptz AT TIME ZONE 'Asia/Hong_Kong')::date,user_id,node_id,sum(delta_up),sum(delta_down),sum(billed_up),sum(billed_down) FROM input WHERE delta_up>0 OR delta_down>0 GROUP BY user_id,node_id ORDER BY user_id,node_id ON CONFLICT(day,user_id,node_id) DO UPDATE SET upload=daily_usage.upload+EXCLUDED.upload,download=daily_usage.download+EXCLUDED.download,billed_upload=daily_usage.billed_upload+EXCLUDED.billed_upload,billed_download=daily_usage.billed_download+EXCLUDED.billed_download RETURNING user_id) UPDATE usage_cursors c SET upload=x.upload,download=x.download,updated_at=now() FROM input x WHERE c.server_id=$2 AND c.run_id=x.run_id AND c.grant_id=x.grant_id AND c.node_id=x.node_id").bind(json!(changes)).bind(id).bind(&ids).bind(received).execute(&mut *tx).await?;
            if !metered_users.is_empty() {
                sqlx::query("SELECT settle_metered_wallet(uid,false) FROM unnest($1::bigint[]) AS ids(uid) ORDER BY uid")
                .bind(metered_users.into_iter().collect::<Vec<_>>())
                .execute(&mut *tx)
                .await?;
            }
        }
    }
    if let Some(inventory) = &b.inventory {
        crate::servers::save_inventory(&mut tx, id, inventory).await?;
    }
    sqlx::query("DELETE FROM install_tickets WHERE server_id=$1")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("UPDATE servers SET last_seen=now(),agent_version=$1,core_version=$2,applied_revision=$3,running=$4,last_error=$5,network_tuning=COALESCE($7,network_tuning),xray_version=$8,report_queue=$9,doh_capable=$10,engine_report=$11 WHERE id=$6").bind(b.version).bind(b.core_version).bind(b.revision).bind(b.running).bind(b.error).bind(id).bind(b.network_tuning.map(sqlx::types::Json)).bind(b.xray_version).bind(b.report_queue.map(sqlx::types::Json)).bind(b.doh_capable).bind(b.engines.map(sqlx::types::Json)).execute(&mut *tx).await?;
    drop(sql_timer);
    let _commit = trace.phase(crate::diagnostics::Phase::Commit);
    tx.commit().await?;
    Ok(Json(json!({"ok":true})))
}

#[derive(Deserialize)]
pub struct Reorder {
    ids: Vec<i64>,
}
pub async fn reorder_nodes(
    State(s): State<App>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    h: HeaderMap,
    Json(b): Json<Reorder>,
) -> Api<Json<Value>> {
    let a = auth::admin(&s, &h, true).await?;
    let mut tx = s.db.begin().await?;
    let all: Vec<i64> =
        sqlx::query_scalar("SELECT id FROM nodes WHERE NOT deleted ORDER BY id FOR UPDATE")
            .fetch_all(&mut *tx)
            .await?;
    let mut submitted = b.ids.clone();
    submitted.sort();
    if submitted != all {
        return Err(bad("节点列表已变化，请刷新后排序"));
    }
    for (i, id) in b.ids.iter().enumerate() {
        sqlx::query("UPDATE nodes SET sort_order=$1 WHERE id=$2")
            .bind(i as i32)
            .bind(id)
            .execute(&mut *tx)
            .await?;
    }
    auth::event(
        &mut tx,
        Some(a.user.id),
        "node.reorder",
        None,
        &client_ip(&s, &h, peer),
    )
    .await?;
    tx.commit().await?;
    Ok(Json(json!({"ok":true})))
}

const SS_METHODS: [&str; 3] = [
    "2022-blake3-aes-128-gcm",
    "2022-blake3-aes-256-gcm",
    "2022-blake3-chacha20-poly1305",
];
fn default_transport() -> String {
    "tcp".into()
}
pub(crate) fn ss_user_key(password: &str, method: &str) -> String {
    use base64::Engine;
    let bytes = secrets::digest(&format!("YJunit SS2022 v1:{method}:{password}"));
    base64::engine::general_purpose::STANDARD
        .encode(&bytes[..if method == SS_METHODS[0] { 16 } else { 32 }])
}
pub(crate) fn ss_password(s: &App, n: &NodeRow, password: &str) -> Api<String> {
    let key = ss_user_key(password, &n.ss_method);
    if n.ss_method == SS_METHODS[2] {
        Ok(key)
    } else {
        Ok(format!("{}:{key}", secrets::open(s, &n.ss_server_key)?))
    }
}

fn protocol_label(protocol: &str) -> String {
    match protocol {
        "anytls" => "AnyTLS".into(),
        "shadowsocks" => "Shadowsocks".into(),
        _ => astriva_protocol::nodes::catalog()["protocols"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["id"] == protocol)
            .and_then(|p| p["label"].as_str())
            .unwrap_or(protocol)
            .to_owned(),
    }
}

fn subscription_info(g: &Value) -> String {
    if g["metered_rate"].as_i64().unwrap_or(0) > 0 {
        return format!("upload={}; download={}", g["upload"], g["download"]);
    }
    let mut info = format!(
        "upload={}; download={}; total={}",
        g["upload"], g["download"], g["quota_bytes"]
    );
    if g["one_time"] != true
        && let Some(expiry) = g["expires_at"]
            .as_str()
            .and_then(|v| DateTime::parse_from_rfc3339(v).ok())
    {
        info.push_str(&format!("; expire={}", expiry.timestamp()));
    }
    info
}
