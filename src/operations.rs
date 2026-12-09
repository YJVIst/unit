use crate::{Api, App, auth, bad};
use axum::{
    Json,
    extract::{Path, Query, State},
    http::HeaderMap,
};
use chrono::{DateTime, Datelike, Months, TimeZone, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::Row;
#[derive(Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub theme: String,
    pub icon: String,
    pub allow_rotate: bool,
    pub reset_mode: String,
    pub proration: bool,
}
impl Default for Config {
    fn default() -> Self {
        Self {
            theme: "default".into(),
            icon: String::new(),
            allow_rotate: true,
            reset_mode: "anniversary".into(),
            proration: false,
        }
    }
}
pub async fn load(s: &App) -> Api<Config> {
    let v: Value = sqlx::query_scalar("SELECT config FROM operation_settings")
        .fetch_one(&s.db)
        .await?;
    serde_json::from_value(v).map_err(|_| bad("站点运营配置无效"))
}
pub async fn settings(State(s): State<App>, h: HeaderMap) -> Api<Json<Value>> {
    auth::admin(&s, &h, false).await?;
    let r = sqlx::query("SELECT config,version FROM operation_settings")
        .fetch_one(&s.db)
        .await?;
    Ok(Json(
        json!({"config":load(&s).await?,"version":r.get::<i64,_>("version")}),
    ))
}
#[derive(Deserialize)]
pub struct Settings {
    config: Config,
    version: i64,
}
pub async fn save(State(s): State<App>, h: HeaderMap, Json(b): Json<Settings>) -> Api<Json<Value>> {
    let a = auth::admin(&s, &h, true).await?;
    if b.config.theme != "default"
        || !["anniversary", "calendar"].contains(&b.config.reset_mode.as_str())
    {
        return Err(bad("皮肤或重置方式无效"));
    }
    if !b.config.icon.is_empty() {
        use base64::Engine;
        let (prefix, data) = b
            .config
            .icon
            .split_once(',')
            .ok_or_else(|| bad("图标格式无效"))?;
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(data)
            .map_err(|_| bad("图标格式无效"))?;
        if bytes.len() > 65536
            || !(prefix == "data:image/png;base64" && bytes.starts_with(b"\x89PNG\r\n\x1a\n")
                || prefix == "data:image/jpeg;base64" && bytes.starts_with(&[255, 216, 255])
                || prefix == "data:image/webp;base64"
                    && bytes.starts_with(b"RIFF")
                    && bytes.get(8..12) == Some(b"WEBP"))
        {
            return Err(bad("请上传 64 KiB 内的 PNG、JPEG 或 WebP 图标"));
        }
    }
    let mut tx = s.db.begin().await?;
    sqlx::query("SELECT pg_advisory_xact_lock(738121)")
        .execute(&mut *tx)
        .await?;
    let old: Value =
        sqlx::query_scalar("SELECT config FROM operation_settings WHERE version=$1 FOR UPDATE")
            .bind(b.version)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or_else(|| bad("配置已变化，请刷新"))?;
    if old["reset_mode"].as_str().unwrap_or("anniversary") != b.config.reset_mode {
        let rows = sqlx::query("SELECT id,reset_anchor FROM grants WHERE enabled AND NOT one_time")
            .fetch_all(&mut *tx)
            .await?;
        for g in rows {
            let (idx, next) = next_reset(g.get("reset_anchor"), Utc::now(), &b.config.reset_mode);
            sqlx::query("UPDATE grants SET reset_index=$1,next_reset_at=$2 WHERE id=$3")
                .bind(idx)
                .bind(next)
                .bind(g.get::<i64, _>("id"))
                .execute(&mut *tx)
                .await?;
        }
    }
    sqlx::query("UPDATE operation_settings SET config=$1,version=version+1")
        .bind(json!(b.config))
        .execute(&mut *tx)
        .await?;
    auth::event(&mut tx, Some(a.user.id), "site.operations", None, "").await?;
    tx.commit().await?;
    Ok(Json(json!({"ok":true})))
}
pub fn next_reset(anchor: DateTime<Utc>, now: DateTime<Utc>, mode: &str) -> (i32, DateTime<Utc>) {
    // Billing days use Asia/Hong_Kong (UTC+8); retain the original day across short months.
    let zone = chrono::FixedOffset::east_opt(8 * 3600).unwrap();
    let a = anchor.with_timezone(&zone);
    let n = now.with_timezone(&zone);
    if mode == "calendar" {
        let start = zone
            .with_ymd_and_hms(n.year(), n.month(), 1, 0, 0, 0)
            .unwrap();
        return (1, (start + Months::new(1)).with_timezone(&Utc));
    }
    let mut i = ((n.year() - a.year()) * 12 + n.month() as i32 - a.month() as i32).max(1);
    loop {
        let t = a
            .checked_add_months(Months::new(i as u32))
            .unwrap()
            .with_timezone(&Utc);
        if t > now {
            return (i, t);
        }
        i += 1;
    }
}
// Caller holds the billing lock. Revocation and credential rotation are one transaction.
pub(crate) async fn expire_grants(
    s: &App,
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    user: Option<i64>,
) -> Api<()> {
    let expired = sqlx::query("SELECT id,user_id FROM grants WHERE enabled AND expires_at<=now() AND ($1::bigint IS NULL OR user_id=$1) ORDER BY id FOR UPDATE")
        .bind(user).fetch_all(&mut **tx).await?;
    for g in expired {
        let gid: i64 = g.get("id");
        let uid: i64 = g.get("user_id");
        let pending: Vec<i64> = sqlx::query_scalar(
            "SELECT id FROM orders WHERE expected_grant=$1 AND status='pending' ORDER BY id",
        )
        .bind(gid)
        .fetch_all(&mut **tx)
        .await?;
        for id in pending {
            crate::billing::cancel_with_reason(
                tx,
                id,
                "原套餐已到期，关联订单已取消；已抵扣余额已退回",
            )
            .await?;
        }
        sqlx::query("UPDATE grants SET enabled=false WHERE id=$1")
            .bind(gid)
            .execute(&mut **tx)
            .await?;
        let token = auth::random_token();
        sqlx::query(
            "UPDATE proxy_credentials SET token=$1,token_hash=$2,password=$3 WHERE user_id=$4",
        )
        .bind(crate::secrets::seal(s, &token)?)
        .bind(crate::secrets::digest(&token))
        .bind(crate::secrets::seal(s, &uuid::Uuid::new_v4().to_string())?)
        .bind(uid)
        .execute(&mut **tx)
        .await?;
        sqlx::query("DELETE FROM online_devices WHERE user_id=$1")
            .bind(uid)
            .execute(&mut **tx)
            .await?;
        sqlx::query("DELETE FROM node_online WHERE user_id=$1")
            .bind(uid)
            .execute(&mut **tx)
            .await?;
        sqlx::query("UPDATE users SET edit_version=edit_version+1 WHERE id=$1")
            .bind(uid)
            .execute(&mut **tx)
            .await?;
        crate::telegram::expired(tx, uid, gid).await?;
        auth::event(tx, None, "grant.expired", Some(uid), "").await?;
    }
    Ok(())
}
pub async fn reset_due(s: &App) -> Api<()> {
    let c = load(s).await?;
    let mut tx = s.db.begin().await?;
    sqlx::query("SELECT pg_advisory_xact_lock(738121)")
        .execute(&mut *tx)
        .await?;
    expire_grants(s, &mut tx, None).await?;
    let rows=sqlx::query("SELECT * FROM grants WHERE enabled AND NOT one_time AND expires_at>now() AND next_reset_at<=now() FOR UPDATE").fetch_all(&mut *tx).await?;
    for g in rows {
        let (idx, next) = next_reset(g.get("reset_anchor"), Utc::now(), &c.reset_mode);
        sqlx::query("UPDATE grants SET enabled=false WHERE id=$1")
            .bind(g.get::<i64, _>("id"))
            .execute(&mut *tx)
            .await?;
        sqlx::query("INSERT INTO grants(user_id,plan_id,quota_bytes,expires_at,reset_anchor,reset_index,next_reset_at,credit_cents,credit_start,credit_end,coupon_id) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11)").bind(g.get::<i64,_>("user_id")).bind(g.get::<i64,_>("plan_id")).bind(g.get::<i64,_>("quota_bytes")).bind(g.get::<DateTime<Utc>,_>("expires_at")).bind(g.get::<DateTime<Utc>,_>("reset_anchor")).bind(idx).bind(next).bind(g.get::<i64,_>("credit_cents")).bind(g.get::<DateTime<Utc>,_>("credit_start")).bind(g.get::<DateTime<Utc>,_>("credit_end")).bind(g.get::<Option<i64>,_>("coupon_id")).execute(&mut *tx).await?;
        // Carry pending order reference over a scheduled reset: same subscription, no new purchase.
        let new: i64 = sqlx::query_scalar("SELECT id FROM grants WHERE user_id=$1 AND enabled")
            .bind(g.get::<i64, _>("user_id"))
            .fetch_one(&mut *tx)
            .await?;
        sqlx::query(
            "UPDATE orders SET expected_grant=$1 WHERE expected_grant=$2 AND status='pending'",
        )
        .bind(new)
        .bind(g.get::<i64, _>("id"))
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(())
}
#[derive(Deserialize)]
pub struct Range {
    pub range: Option<String>,
}
pub async fn overview(
    State(s): State<App>,
    h: HeaderMap,
    Query(q): Query<Range>,
) -> Api<Json<Value>> {
    auth::admin(&s, &h, false).await?;
    let (days, end) = match q.range.as_deref().unwrap_or("today") {
        "today" => (0, 0),
        "yesterday" => (1, 1),
        "7d" => (6, 0),
        _ => return Err(bad("日期范围无效")),
    };
    let nodes:Vec<Value>=sqlx::query_scalar("SELECT jsonb_build_object('id',n.id,'name',n.name,'bytes',sum(d.upload+d.download)) FROM daily_usage d JOIN nodes n ON n.id=d.node_id AND NOT n.deleted WHERE day BETWEEN (now() AT TIME ZONE 'Asia/Hong_Kong')::date-$1 AND (now() AT TIME ZONE 'Asia/Hong_Kong')::date-$2 GROUP BY n.id ORDER BY sum(d.upload+d.download) DESC,n.id LIMIT 5").bind(days).bind(end).fetch_all(&s.db).await?;
    let users:Vec<Value>=sqlx::query_scalar("SELECT jsonb_build_object('id',u.id,'name',u.name,'email',u.email,'bytes',sum(d.billed_upload+d.billed_download)) FROM daily_usage d JOIN users u ON u.id=d.user_id WHERE day BETWEEN (now() AT TIME ZONE 'Asia/Hong_Kong')::date-$1 AND (now() AT TIME ZONE 'Asia/Hong_Kong')::date-$2 GROUP BY u.id ORDER BY sum(d.billed_upload+d.billed_download) DESC,u.id LIMIT 5").bind(days).bind(end).fetch_all(&s.db).await?;
    let income:Value=sqlx::query_scalar("SELECT jsonb_build_object('today',COALESCE(sum(amount_cents+fee_cents) FILTER(WHERE (paid_at AT TIME ZONE 'Asia/Hong_Kong')::date=(now() AT TIME ZONE 'Asia/Hong_Kong')::date),0),'month',COALESCE(sum(amount_cents+fee_cents) FILTER(WHERE date_trunc('month',paid_at AT TIME ZONE 'Asia/Hong_Kong')=date_trunc('month',now() AT TIME ZONE 'Asia/Hong_Kong')),0),'total',COALESCE(sum(amount_cents+fee_cents),0),'external',(SELECT COALESCE(sum(amount_cents),0) FROM payment_attempts WHERE status IN('paid','credited')),'commission',COALESCE(sum(commission_cents),0)) FROM orders WHERE status='paid'").fetch_one(&s.db).await?;
    let trend:Vec<Value>=sqlx::query_scalar("SELECT jsonb_build_object('day',d::date,'cents',COALESCE((SELECT sum(amount_cents+fee_cents) FROM orders WHERE status='paid' AND (paid_at AT TIME ZONE 'Asia/Hong_Kong')::date=d::date),0)) FROM generate_series((now() AT TIME ZONE 'Asia/Hong_Kong')::date-29,(now() AT TIME ZONE 'Asia/Hong_Kong')::date,interval '1 day') d").fetch_all(&s.db).await?;
    Ok(Json(
        json!({"nodes":nodes,"users":users,"income":income,"trend":trend}),
    ))
}
#[derive(Deserialize)]
pub struct Month {
    month: Option<String>,
}
pub async fn traffic(
    State(s): State<App>,
    h: HeaderMap,
    Query(q): Query<Month>,
) -> Api<Json<Value>> {
    let a = auth::require(&s, &h, false).await?;
    traffic_for(&s, a.user.id, q).await
}
pub(crate) async fn traffic_for(s: &App, uid: i64, q: Month) -> Api<Json<Value>> {
    let month = q.month.unwrap_or_else(|| {
        (Utc::now() + chrono::Duration::hours(8))
            .format("%Y-%m")
            .to_string()
    });
    let start = chrono::NaiveDate::parse_from_str(&format!("{month}-01"), "%Y-%m-%d")
        .map_err(|_| bad("月份无效"))?;
    let rows:Vec<Value>=sqlx::query_scalar("SELECT jsonb_build_object('day',day,'upload',sum(upload),'download',sum(download),'billed',sum(billed_upload+billed_download)) FROM daily_usage WHERE user_id=$1 AND day>=$2 AND day<($2::date+interval '1 month') GROUP BY day ORDER BY day").bind(uid).bind(start).fetch_all(&s.db).await?;
    let total:i64=sqlx::query_scalar("SELECT COALESCE(sum(billed_upload+billed_download),0)::bigint FROM daily_usage WHERE user_id=$1 AND day>=date_trunc('month',now() AT TIME ZONE 'Asia/Hong_Kong')::date").bind(uid).fetch_one(&s.db).await?;
    Ok(Json(
        json!({"items":rows,"month":month,"current_month_bytes":total}),
    ))
}
// These collections contain only bounded, plain-text content. No HTML is interpreted.
pub async fn documents(State(s): State<App>, h: HeaderMap) -> Api<Json<Value>> {
    let a = auth::require(&s, &h, false).await?;
    let items: Vec<Value> = sqlx::query_scalar(
        "SELECT jsonb_build_object('id',id,'title',title,'published',published,'sort_order',sort_order,'updated_at',updated_at) FROM documents WHERE published OR $1 ORDER BY sort_order,id",
    )
    .bind(a.user.role == "admin")
    .fetch_all(&s.db)
    .await?;
    Ok(Json(json!({"items":items})))
}
pub async fn document(State(s): State<App>, h: HeaderMap, Path(id): Path<i64>) -> Api<Json<Value>> {
    let a = auth::require(&s, &h, false).await?;
    let item: Option<Value> =
        sqlx::query_scalar("SELECT (to_jsonb(d)-'legacy_line_breaks') || jsonb_build_object('body',
            CASE WHEN legacy_line_breaks THEN replace(body,chr(92)||'n',chr(10)) ELSE body END)
            FROM documents d WHERE id=$1 AND (published OR $2)")
            .bind(id)
            .bind(a.user.role == "admin")
            .fetch_optional(&s.db)
            .await?;
    Ok(Json(item.ok_or_else(|| {
        crate::Error(axum::http::StatusCode::NOT_FOUND, "文档不存在".into())
    })?))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Document {
    title: String,
    body: String,
    published: bool,
    sort_order: i32,
}
pub async fn save_document(
    State(s): State<App>,
    h: HeaderMap,
    Path(id): Path<i64>,
    Json(b): Json<Document>,
) -> Api<Json<Value>> {
    let a = auth::admin(&s, &h, true).await?;
    if b.title.trim().is_empty() || b.title.chars().count() > 120 || b.body.len() > 60000 {
        return Err(bad("文档标题或内容过长"));
    }
    let mut tx = s.db.begin().await?;
    let id = if id == 0 {
        sqlx::query_scalar("INSERT INTO documents(title,body,published,sort_order) VALUES($1,$2,$3,$4) RETURNING id").bind(b.title).bind(b.body).bind(b.published).bind(b.sort_order).fetch_one(&mut *tx).await?
    } else {
        sqlx::query("UPDATE documents SET title=$1,body=$2,published=$3,sort_order=$4,legacy_line_breaks=legacy_line_breaks AND body=$2,updated_at=now() WHERE id=$5").bind(b.title).bind(b.body).bind(b.published).bind(b.sort_order).bind(id).execute(&mut *tx).await?;
        id
    };
    auth::event(&mut tx, Some(a.user.id), "document.save", Some(id), "").await?;
    tx.commit().await?;
    Ok(Json(json!({"id":id})))
}
#[derive(Deserialize, Default)]
pub struct TicketQuery {
    page_size: Option<i64>,
    status: Option<String>,
    page: Option<i64>,
    scope: Option<String>,
}
pub async fn tickets(
    State(s): State<App>,
    h: HeaderMap,
    Query(q): Query<TicketQuery>,
) -> Api<Json<Value>> {
    let a = auth::require(&s, &h, false).await?;
    let admin = a.user.role == "admin" && q.scope.as_deref() != Some("mine");
    let status = q.status.as_deref().unwrap_or("all");
    if !["all", "processing", "closed"].contains(&status) {
        return Err(bad("工单筛选无效"));
    }
    let counts: Value=sqlx::query_scalar("SELECT jsonb_build_object('all',count(*),'processing',count(*) FILTER(WHERE status<>'closed'),'closed',count(*) FILTER(WHERE status='closed')) FROM tickets WHERE user_id=$1 OR $2").bind(a.user.id).bind(admin).fetch_one(&s.db).await?;
    let total = counts[status].as_i64().unwrap_or(0);
    let size = crate::api::page_size(q.page_size, 24)?;
    let page = q
        .page
        .unwrap_or(1)
        .clamp(1, ((total + size - 1) / size).max(1));
    let items:Vec<Value>=sqlx::query_scalar("SELECT to_jsonb(t)||jsonb_build_object('email',u.email,'withdrawal',(SELECT to_jsonb(w)-'idempotency' FROM withdrawals w WHERE w.ticket_id=t.id)) FROM tickets t JOIN users u ON u.id=t.user_id WHERE (t.user_id=$1 OR $2) AND ($3='all' OR ($3='processing' AND t.status<>'closed') OR ($3='closed' AND t.status='closed')) ORDER BY CASE WHEN $2 THEN t.priority ELSE 0 END DESC,t.updated_at DESC,t.id DESC LIMIT $5 OFFSET $4").bind(a.user.id).bind(admin).bind(status).bind((page-1)*size).bind(size).fetch_all(&s.db).await?;
    Ok(Json(
        json!({"items":items,"counts":counts,"total":total,"page":page,"page_size":size,"can_create":a.user.role!="admin"}),
    ))
}
fn normal_priority() -> i16 {
    1
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ticket {
    #[serde(default = "normal_priority")]
    priority: i16,
    #[serde(default)]
    subject: String,
    body: String,
    image: Option<String>,
    #[serde(default)]
    close: bool,
}
#[derive(Deserialize, Default)]
pub struct ThreadQuery {
    before: Option<i64>,
}
pub async fn ticket(
    State(s): State<App>,
    h: HeaderMap,
    Path(id): Path<i64>,
    Query(q): Query<ThreadQuery>,
) -> Api<Json<Value>> {
    let a = auth::require(&s, &h, false).await?;
    let row: Value =
        sqlx::query_scalar("SELECT to_jsonb(t) FROM tickets t WHERE id=$1 AND (user_id=$2 OR $3)")
            .bind(id)
            .bind(a.user.id)
            .bind(a.user.role == "admin")
            .fetch_optional(&s.db)
            .await?
            .ok_or_else(|| bad("工单不存在"))?;
    let mut messages:Vec<Value>=sqlx::query_scalar("SELECT to_jsonb(m)||jsonb_build_object('name',u.name,'role',u.role,'has_image',EXISTS(SELECT 1 FROM ticket_images i WHERE i.message_id=m.id)) FROM ticket_messages m JOIN users u ON u.id=m.user_id WHERE ticket_id=$1 AND ($2::bigint IS NULL OR m.id<$2) ORDER BY m.id DESC LIMIT 101").bind(id).bind(q.before).fetch_all(&s.db).await?;
    let has_earlier = messages.len() > 100;
    messages.truncate(100);
    messages.reverse();
    let withdrawal: Option<Value> = sqlx::query_scalar(
        "SELECT to_jsonb(w)-'idempotency' FROM withdrawals w WHERE ticket_id=$1",
    )
    .bind(id)
    .fetch_optional(&s.db)
    .await?;
    Ok(Json(
        json!({"ticket":row,"messages":messages,"withdrawal":withdrawal,"viewer_id":a.user.id,"has_earlier":has_earlier}),
    ))
}
pub async fn reply(
    State(s): State<App>,
    h: HeaderMap,
    Path(id): Path<i64>,
    request: axum::extract::Request,
) -> Api<Json<Value>> {
    let a = auth::require(&s, &h, true).await?;
    auth::rate(&s, "ticket", &a.user.id.to_string(), 3600, 60).await?;
    let b: Ticket = crate::ticket_images::input(request, &s).await?;
    let has_content = !b.body.trim().is_empty() || b.image.is_some();
    if b.image.is_some() {
        crate::ticket_images::check_rate(&s, a.user.id, &a.user.role).await?;
    }
    if !(0..=2).contains(&b.priority)
        || b.body.len() > 8000
        || (!b.close && !has_content)
        || b.subject.chars().count() > 120
    {
        return Err(bad("请填写有效的工单内容（最多 8000 字节）"));
    }
    let mut tx = s.db.begin().await?;
    let id = if id == 0 {
        if a.user.role == "admin" {
            return Err(crate::Error(
                axum::http::StatusCode::FORBIDDEN,
                "管理员不能新建工单".into(),
            ));
        }
        if b.close || b.subject.trim().is_empty() {
            return Err(bad("请填写工单主题"));
        }
        sqlx::query_scalar(
            "INSERT INTO tickets(user_id,subject,priority) VALUES($1,$2,$3) RETURNING id",
        )
        .bind(a.user.id)
        .bind(b.subject.trim())
        .bind(b.priority)
        .fetch_one(&mut *tx)
        .await?
    } else {
        let status: String = sqlx::query_scalar(
            "SELECT status FROM tickets WHERE id=$1 AND (user_id=$2 OR $3) FOR UPDATE",
        )
        .bind(id)
        .bind(a.user.id)
        .bind(a.user.role == "admin")
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(|| bad("工单不存在"))?;
        if status == "closed" {
            return Err(bad("工单已关闭，请新建工单"));
        }
        id
    };
    if has_content {
        let message_id: i64 = sqlx::query_scalar(
            "INSERT INTO ticket_messages(ticket_id,user_id,body) VALUES($1,$2,$3) RETURNING id",
        )
        .bind(id)
        .bind(a.user.id)
        .bind(if b.body.trim().is_empty() { "" } else { &b.body })
        .fetch_one(&mut *tx)
        .await?;
        crate::ticket_images::store(&mut tx, id, message_id, b.image).await?;
        crate::telegram::ticket_message(&mut tx, message_id).await?;
        if a.user.role == "admin" {
            crate::mail::ticket_reply(&s, &mut tx, message_id).await?;
        }
    }
    sqlx::query("UPDATE tickets SET status=$1,updated_at=now() WHERE id=$2")
        .bind(if b.close {
            "closed"
        } else if a.user.role == "admin" {
            "answered"
        } else {
            "open"
        })
        .bind(id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(Json(json!({"id":id})))
}
pub async fn rules(State(s): State<App>, h: HeaderMap) -> Api<Json<Value>> {
    auth::admin(&s, &h, false).await?;
    let items: Vec<Value> =
        sqlx::query_scalar("SELECT to_jsonb(r) FROM access_rules r ORDER BY id")
            .fetch_all(&s.db)
            .await?;
    Ok(Json(json!({"items":items})))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rule {
    name: String,
    kind: String,
    values: Vec<String>,
    node_ids: Vec<i64>,
    enabled: bool,
}
pub async fn save_rule(
    State(s): State<App>,
    h: HeaderMap,
    Path(id): Path<i64>,
    Json(mut b): Json<Rule>,
) -> Api<Json<Value>> {
    let a = auth::admin(&s, &h, true).await?;
    auth::name(&b.name)?;
    if ![
        "domain",
        "domain_suffix",
        "domain_regex",
        "payload_regex",
        "port",
    ]
    .contains(&b.kind.as_str())
        || b.values.is_empty()
        || b.values.len() > 500
        || b.node_ids.len() > 1000
    {
        return Err(bad("规则类型或数量无效"));
    }
    let value_count = b.values.len();
    for v in &mut b.values {
        *v = v.trim().to_string();
        if b.kind.ends_with("regex") {
            if v.len() > 2048 || value_count > 32 {
                return Err(bad("正则最多 32 条，每条不超过 2048 字节"));
            }
            regex::RegexBuilder::new(v)
                .size_limit(256 * 1024)
                .build()
                .map_err(|_| bad("正则表达式无效或过于复杂（不支持回溯引用和前后查找）"))?;
            continue;
        }
        *v = v.to_lowercase();
        if b.kind == "port" {
            if v.parse::<u16>().ok().is_none_or(|p| p == 0) {
                return Err(bad("端口必须为 1–65535"));
            }
        } else if !crate::certificates::host(v)
            || !v.contains('.')
            || v.parse::<std::net::IpAddr>().is_ok()
        {
            return Err(bad("域名规则请填写完整域名或后缀，不含协议与通配符"));
        }
    }
    let mut tx = s.db.begin().await?;
    let count: i64 =
        sqlx::query_scalar("SELECT count(*) FROM nodes WHERE id=ANY($1) AND NOT deleted")
            .bind(&b.node_ids)
            .fetch_one(&mut *tx)
            .await?;
    if count != b.node_ids.len() as i64 {
        return Err(bad("指定节点已不存在"));
    }
    if id == 0 {
        sqlx::query(
            "INSERT INTO access_rules(name,kind,values,node_ids,enabled) VALUES($1,$2,$3,$4,$5)",
        )
        .bind(b.name)
        .bind(b.kind)
        .bind(json!(b.values))
        .bind(b.node_ids)
        .bind(b.enabled)
        .execute(&mut *tx)
        .await?;
    } else {
        sqlx::query(
            "UPDATE access_rules SET name=$1,kind=$2,values=$3,node_ids=$4,enabled=$5 WHERE id=$6",
        )
        .bind(b.name)
        .bind(b.kind)
        .bind(json!(b.values))
        .bind(b.node_ids)
        .bind(b.enabled)
        .bind(id)
        .execute(&mut *tx)
        .await?;
    }
    auth::event(&mut tx, Some(a.user.id), "access_rule.save", Some(id), "").await?;
    tx.commit().await?;
    Ok(Json(json!({"ok":true})))
}
pub async fn delete_rule(
    State(s): State<App>,
    h: HeaderMap,
    Path(id): Path<i64>,
) -> Api<Json<Value>> {
    let a = auth::admin(&s, &h, true).await?;
    let mut tx = s.db.begin().await?;
    sqlx::query("DELETE FROM access_rules WHERE id=$1")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    auth::event(&mut tx, Some(a.user.id), "access_rule.delete", Some(id), "").await?;
    tx.commit().await?;
    Ok(Json(json!({"ok":true})))
}
// Acquire the same ticket row lock as replies; recheck after locking so a
// concurrent user reply cannot be silently closed. Multiple workers skip locks.
pub async fn close_unanswered(s: &App) -> Api<()> {
    sqlx::query(
        "WITH due AS (
            SELECT t.id FROM tickets t
            WHERE t.status='answered' AND t.updated_at <= now() - interval '72 hours'
              AND NOT EXISTS (SELECT 1 FROM withdrawals w WHERE w.ticket_id=t.id AND w.status='pending')
            ORDER BY t.updated_at,t.id LIMIT 100 FOR UPDATE OF t SKIP LOCKED
         ), closed AS (
            UPDATE tickets t SET status='closed',updated_at=now()
            FROM due WHERE t.id=due.id RETURNING t.id
         )
         INSERT INTO audit_events(action,target_id,ip)
         SELECT 'ticket.auto_close',id,'' FROM closed",
    )
    .execute(&s.db)
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn anniversaries_retain_day() {
        let a = Utc.with_ymd_and_hms(2025, 1, 31, 4, 0, 0).unwrap();
        let (_, feb) = next_reset(a, a, "anniversary");
        assert_eq!(feb, Utc.with_ymd_and_hms(2025, 2, 28, 4, 0, 0).unwrap());
        let (_, march) = next_reset(a, feb, "anniversary");
        assert_eq!(march, Utc.with_ymd_and_hms(2025, 3, 31, 4, 0, 0).unwrap());
    }
    #[test]
    fn calendar_uses_local_midnight() {
        let a = Utc.with_ymd_and_hms(2026, 10, 27, 8, 0, 0).unwrap();
        assert_eq!(
            next_reset(a, a, "calendar").1,
            Utc.with_ymd_and_hms(2026, 10, 31, 16, 0, 0).unwrap()
        );
    }
}
