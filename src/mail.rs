use crate::{Api, App, auth, bad, security};
use axum::{
    Json,
    extract::{Path, State},
    http::HeaderMap,
};
use lettre::{AsyncTransport, Message, message::MultiPart};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::Row;
use std::time::Duration;
pub async fn send(s: &App, to: &str, subject: &str, body: &str) -> Api<()> {
    let site: String = sqlx::query_scalar("SELECT site_name FROM site_settings")
        .fetch_one(&s.db)
        .await?;
    let origin = crate::domains::link_origin(s, &s.db).await?;
    let html = crate::mail_design::html(&site, subject, body, "notice", &json!({}), &origin);
    send_html(s, to, subject, body, &html).await
}
async fn send_html(s: &App, to: &str, subject: &str, body: &str, html: &str) -> Api<()> {
    let c = security::load(s).await?;
    let msg = Message::builder()
        .from(c.smtp_from.parse().map_err(|_| bad("发件人地址无效"))?)
        .to(to.parse().map_err(|_| bad("收件人地址无效"))?)
        .subject(subject)
        .multipart(MultiPart::alternative_plain_html(
            body.to_string(),
            html.to_string(),
        ))
        .map_err(|_| bad("邮件格式无效"))?;
    tokio::time::timeout(
        Duration::from_secs(20),
        security::transport(s, &c)?.send(msg),
    )
    .await
    .map_err(|_| bad("邮件投递超时"))?
    .map_err(|_| bad("SMTP 投递失败，请检查邮件配置"))?;
    Ok(())
}
fn substitute(text: &str, v: &Value) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(i) = rest.find("{{") {
        out.push_str(&rest[..i]);
        rest = &rest[i + 2..];
        if let Some(j) = rest.find("}}") {
            let key = rest[..j].trim();
            out.push_str(v[key].as_str().unwrap_or(""));
            rest = &rest[j + 2..]
        } else {
            out.push_str("{{");
            break;
        }
    }
    out.push_str(rest);
    out.replace("\\n", "\n")
}
struct Rendered {
    subject: String,
    body: String,
    html: String,
}
fn compose(
    origin: &str,
    kind: &str,
    site: &str,
    subject: &str,
    body: &str,
    mut vars: Value,
) -> Rendered {
    vars["site"] = json!(site);
    vars["url"] = json!(origin);
    let subject = substitute(subject, &vars).replace(['\r', '\n'], " ");
    let body = substitute(body, &vars);
    let html = crate::mail_design::html(site, &subject, &body, kind, &vars, origin);
    let body = format!(
        "{}\n\n{}",
        body,
        crate::mail_design::destination(kind, &vars, origin)
    );
    Rendered {
        subject,
        body,
        html,
    }
}
async fn render(s: &App, kind: &str, vars: Value) -> Api<Option<Rendered>> {
    let t = sqlx::query("SELECT * FROM mail_templates WHERE kind=$1")
        .bind(kind)
        .fetch_one(&s.db)
        .await?;
    if !t.get::<bool, _>("enabled")
        && !matches!(
            kind,
            "verification" | "password_reset" | "email_login" | "telegram_unlink"
        )
    {
        return Ok(None);
    }
    let site: String = sqlx::query_scalar("SELECT site_name FROM site_settings")
        .fetch_one(&s.db)
        .await?;
    Ok(Some(compose(
        &crate::domains::link_origin(s, &s.db).await?,
        kind,
        &site,
        t.get("subject"),
        t.get("body"),
        vars,
    )))
}
pub async fn send_template(s: &App, to: &str, kind: &str, vars: Value) -> Api<()> {
    if let Some(r) = render(s, kind, vars).await? {
        send_html(s, to, &r.subject, &r.body, &r.html).await?
    }
    Ok(())
}
pub async fn queue(s: &App, to: &str, kind: &str, vars: Value, dedupe: &str) -> Api<()> {
    crate::telegram::mail_event(s, to, kind, &vars, dedupe).await?;
    if security::load(s).await?.smtp_host.is_empty() {
        return Ok(());
    }
    if let Some(r) = render(s, kind, vars).await? {
        sqlx::query("INSERT INTO mail_jobs(dedupe,recipient,subject,body,html_body) VALUES($1,$2,$3,$4,$5) ON CONFLICT DO NOTHING").bind(dedupe).bind(to).bind(r.subject).bind(r.body).bind(r.html).execute(&s.db).await?;
    }
    Ok(())
}
/// Persist notifications with the billing transaction, independently of SMTP availability.
pub async fn queue_transaction(
    s: &App,
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    to: &str,
    kind: &str,
    vars: Value,
    dedupe: &str,
) -> Api<()> {
    crate::telegram::mail_transaction(tx, to, kind, &vars, dedupe).await?;
    let t = sqlx::query("SELECT subject,body FROM mail_templates WHERE kind=$1 AND enabled")
        .bind(kind)
        .fetch_optional(&mut **tx)
        .await?;
    if let Some(t) = t {
        let site: String = sqlx::query_scalar("SELECT site_name FROM site_settings")
            .fetch_one(&mut **tx)
            .await?;
        let origin = crate::domains::link_origin(s, &mut **tx).await?;
        let r = compose(&origin, kind, &site, t.get("subject"), t.get("body"), vars);
        sqlx::query("INSERT INTO mail_jobs(dedupe,recipient,subject,body,html_body) VALUES($1,$2,$3,$4,$5) ON CONFLICT DO NOTHING").bind(dedupe).bind(to).bind(r.subject).bind(r.body).bind(r.html).execute(&mut **tx).await?;
    }
    Ok(())
}
/// The message and its notification are committed together. A unique message ID deduplicates enqueueing.
pub async fn ticket_reply(
    s: &App,
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    message_id: i64,
) -> Api<()> {
    if security::load(s).await?.smtp_host.is_empty() {
        return Ok(());
    }
    let row = sqlx::query("SELECT u.email,u.name,t.id,t.subject,CASE WHEN m.body='' THEN '[图片]' ELSE m.body END AS body FROM ticket_messages m JOIN tickets t ON t.id=m.ticket_id JOIN users u ON u.id=t.user_id JOIN users author ON author.id=m.user_id WHERE m.id=$1 AND u.enabled AND author.role IN ('admin','support') AND m.user_id<>t.user_id").bind(message_id).fetch_optional(&mut **tx).await?;
    let Some(row) = row else { return Ok(()) };
    let template = sqlx::query(
        "SELECT subject,body FROM mail_templates WHERE kind='ticket_reply' AND enabled",
    )
    .fetch_optional(&mut **tx)
    .await?;
    let Some(t) = template else { return Ok(()) };
    let site: String = sqlx::query_scalar("SELECT site_name FROM site_settings")
        .fetch_one(&mut **tx)
        .await?;
    let vars = json!({"name":row.get::<String,_>("name"),"ticket_id":row.get::<i64,_>("id").to_string(),"ticket_subject":row.get::<String,_>("subject"),"reply":row.get::<String,_>("body")});
    let r = compose(
        &crate::domains::link_origin(s, &mut **tx).await?,
        "ticket_reply",
        &site,
        t.get("subject"),
        t.get("body"),
        vars,
    );
    sqlx::query("INSERT INTO mail_jobs(dedupe,recipient,subject,body,html_body) VALUES($1,$2,$3,$4,$5) ON CONFLICT DO NOTHING").bind(format!("ticket-reply-{message_id}")).bind(row.get::<String,_>("email")).bind(r.subject).bind(r.body).bind(r.html).execute(&mut **tx).await?;
    Ok(())
}
pub async fn preview(
    State(s): State<App>,
    h: HeaderMap,
    Path(kind): Path<String>,
    Json(b): Json<Template>,
) -> Api<Json<Value>> {
    auth::admin(&s, &h, true).await?;
    validate_template(&kind, &b)?;
    let exists: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM mail_templates WHERE kind=$1)")
            .bind(&kind)
            .fetch_one(&s.db)
            .await?;
    if !exists {
        return Err(bad("模板不存在"));
    }
    let site: String = sqlx::query_scalar("SELECT site_name FROM site_settings")
        .fetch_one(&s.db)
        .await?;
    let r = compose(
        &crate::domains::link_origin(&s, &s.db).await?,
        &kind,
        &site,
        &b.subject,
        &b.body,
        json!({"cycle":"月付","amount":"¥20.00","balance":"¥80.00","threshold":"¥100.00","order":"YJ202610280001","name":"示例用户","code":"268915","purpose":"验证邮箱","message":"感谢您的支持。站点服务运行正常，如需帮助，欢迎提交工单。","plan":"标准套餐","expires":"2026-12-31 23:59 HKT (UTC+8)","time":"2026-10-27 10:00 HKT (UTC+8)","ip":"192.0.2.10","ticket_id":"123","ticket_subject":"订阅使用咨询","reply":"您好，已收到您的问题。请在客户端更新订阅后重试，如果仍有问题，请继续在此工单中回复。"}),
    );
    Ok(Json(
        json!({"subject":r.subject,"text":r.body,"html":r.html}),
    ))
}

pub async fn templates(State(s): State<App>, h: HeaderMap) -> Api<Json<Value>> {
    auth::admin(&s, &h, false).await?;
    let items: Vec<Value> =
        sqlx::query_scalar("SELECT to_jsonb(m) FROM mail_templates m ORDER BY kind")
            .fetch_all(&s.db)
            .await?;
    let jobs:Vec<Value>=sqlx::query_scalar("SELECT jsonb_build_object('id',id,'recipient',recipient,'subject',subject,'status',status,'attempts',attempts,'last_error',last_error,'created_at',created_at) FROM mail_jobs ORDER BY id DESC LIMIT 50").fetch_all(&s.db).await?;
    let plans: Vec<Value> = sqlx::query_scalar("SELECT jsonb_build_object('id',id,'name',name,'enabled',enabled) FROM plans WHERE NOT deleted ORDER BY id")
        .fetch_all(&s.db).await?;
    Ok(Json(
        json!({"items":items,"jobs":jobs,"notice_plans":plans}),
    ))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Template {
    subject: String,
    body: String,
    enabled: bool,
}
fn validate_template(kind: &str, b: &Template) -> Api<()> {
    if b.subject.is_empty()
        || b.subject.len() > 200
        || b.subject.contains(['\r', '\n'])
        || b.body.is_empty()
        || b.body.len() > 16000
        || matches!(
            kind,
            "verification" | "password_reset" | "email_login" | "telegram_unlink"
        ) && !b.body.contains("{{code}}")
    {
        return Err(bad("邮件模板无效；验证码模板必须含 {{code}}"));
    }
    Ok(())
}
pub async fn save_template(
    State(s): State<App>,
    h: HeaderMap,
    Path(kind): Path<String>,
    Json(b): Json<Template>,
) -> Api<Json<Value>> {
    let a = auth::admin(&s, &h, true).await?;
    validate_template(&kind, &b)?;
    let mut tx = s.db.begin().await?;
    let n = sqlx::query("UPDATE mail_templates SET subject=$1,body=$2,enabled=$3 WHERE kind=$4")
        .bind(b.subject)
        .bind(b.body)
        .bind(
            if matches!(
                kind.as_str(),
                "verification" | "password_reset" | "email_login" | "telegram_unlink"
            ) {
                true
            } else {
                b.enabled
            },
        )
        .bind(&kind)
        .execute(&mut *tx)
        .await?
        .rows_affected();
    if n == 0 {
        return Err(bad("模板不存在"));
    }
    auth::event(&mut tx, Some(a.user.id), "mail.template", None, "").await?;
    tx.commit().await?;
    Ok(Json(json!({"ok":true})))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Notice {
    pub message: String,
    pub idempotency: uuid::Uuid,
    #[serde(default)]
    pub audience: NoticeAudience,
    pub fingerprint: Option<String>,
}
#[derive(Default, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum NoticeScope {
    #[default]
    All,
    Plans,
    NoPlan,
}
#[derive(Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct NoticeAudience {
    #[serde(default)]
    scope: NoticeScope,
    #[serde(default)]
    plan_ids: Vec<i64>,
}
impl NoticeAudience {
    fn normalize(&mut self) -> Api<()> {
        if self.plan_ids.len() > 500 || self.plan_ids.iter().any(|id| *id <= 0) {
            return Err(bad("套餐选择无效，最多选择 500 个套餐"));
        }
        self.plan_ids.sort_unstable();
        self.plan_ids.dedup();
        if (self.scope == NoticeScope::Plans) == self.plan_ids.is_empty() {
            return Err(bad("指定套餐时请选择至少一个套餐，其他范围不能包含套餐"));
        }
        Ok(())
    }
}
async fn notice_recipients(
    db: &mut sqlx::PgConnection,
    audience: &NoticeAudience,
) -> Api<Vec<sqlx::postgres::PgRow>> {
    if audience.scope == NoticeScope::Plans {
        let n: i64 =
            sqlx::query_scalar("SELECT count(*) FROM plans WHERE id=ANY($1) AND NOT deleted")
                .bind(&audience.plan_ids)
                .fetch_one(&mut *db)
                .await?;
        if n != audience.plan_ids.len() as i64 {
            return Err(bad("所选套餐已删除或不存在，请刷新后重新选择"));
        }
    }
    // Exhausted or frozen subscriptions still belong to their unexpired plan.
    // Expired/revoked grants and deleted plans count as no plan; an off-sale or
    // disabled plan remains selectable for notifying its existing subscribers.
    let scope = match audience.scope {
        NoticeScope::All => "all",
        NoticeScope::Plans => "plans",
        NoticeScope::NoPlan => "no_plan",
    };
    Ok(sqlx::query("SELECT u.id,u.name,u.email FROM users u WHERE u.enabled AND u.deleted_at IS NULL AND ($1='all' OR ($1='plans' AND EXISTS(SELECT 1 FROM grants g JOIN plans p ON p.id=g.plan_id WHERE g.user_id=u.id AND g.enabled AND NOT p.deleted AND (g.one_time OR g.expires_at>now()) AND g.plan_id=ANY($2))) OR ($1='no_plan' AND NOT EXISTS(SELECT 1 FROM grants g JOIN plans p ON p.id=g.plan_id WHERE g.user_id=u.id AND g.enabled AND NOT p.deleted AND (g.one_time OR g.expires_at>now())))) ORDER BY u.id")
        .bind(scope).bind(&audience.plan_ids).fetch_all(db).await?)
}
fn notice_fingerprint(users: &[sqlx::postgres::PgRow]) -> String {
    let snapshot: Vec<Value> = users
        .iter()
        .map(|u| {
            json!([
                u.get::<i64, _>("id"),
                u.get::<String, _>("name"),
                u.get::<String, _>("email")
            ])
        })
        .collect();
    hex::encode(crate::secrets::digest(&json!(snapshot).to_string()))
}
pub async fn notice_preview(
    State(s): State<App>,
    h: HeaderMap,
    Json(mut audience): Json<NoticeAudience>,
) -> Api<Json<Value>> {
    auth::admin(&s, &h, true).await?;
    audience.normalize()?;
    let mut db = s.db.acquire().await?;
    let users = notice_recipients(&mut db, &audience).await?;
    Ok(Json(
        json!({"count":users.len(),"fingerprint":notice_fingerprint(&users)}),
    ))
}
pub async fn notice(
    State(s): State<App>,
    h: HeaderMap,
    Json(mut b): Json<Notice>,
) -> Api<Json<Value>> {
    let a = auth::admin(&s, &h, true).await?;
    if b.message.trim().is_empty() || b.message.len() > 8000 {
        return Err(bad("通知内容无效"));
    }
    b.audience.normalize()?;
    let audience = json!(b.audience);
    let mut tx = s.db.begin().await?;
    let inserted = sqlx::query("INSERT INTO mail_notice_batches(id,actor_id,message,audience) VALUES($1,$2,$3,$4) ON CONFLICT DO NOTHING")
        .bind(b.idempotency).bind(a.user.id).bind(&b.message).bind(&audience).execute(&mut *tx).await?.rows_affected();
    if inserted == 0 {
        let old = sqlx::query(
            "SELECT actor_id,message,queued,audience FROM mail_notice_batches WHERE id=$1",
        )
        .bind(b.idempotency)
        .fetch_one(&mut *tx)
        .await?;
        if old.get::<i64, _>("actor_id") != a.user.id
            || old.get::<String, _>("message") != b.message
            || old.get::<Value, _>("audience") != audience
        {
            return Err(bad("通知批次已用于其他内容或发送范围，请重新创建通知"));
        }
        return Ok(Json(json!({"queued":old.get::<i64,_>("queued")})));
    }
    let users = notice_recipients(&mut tx, &b.audience).await?;
    if users.is_empty() {
        return Err(bad("所选范围没有可发送的启用账户"));
    }
    if b.fingerprint
        .as_ref()
        .is_some_and(|v| *v != notice_fingerprint(&users))
    {
        return Err(crate::Error(
            axum::http::StatusCode::CONFLICT,
            "收件人信息已变化，请刷新收件人数后重新确认".into(),
        ));
    }
    if b.audience.scope != NoticeScope::All && b.fingerprint.is_none() {
        return Err(bad("请先预览收件人数再发送"));
    }
    auth::rate(&s, "notice", &a.user.id.to_string(), 3600, 3).await?;
    for u in &users {
        queue_transaction(
            &s,
            &mut tx,
            u.get("email"),
            "notice",
            json!({"name":u.get::<String,_>("name"),"message":b.message}),
            &format!("notice-{}-{}", b.idempotency, u.get::<i64, _>("id")),
        )
        .await?;
    }
    sqlx::query("UPDATE mail_notice_batches SET queued=$2 WHERE id=$1")
        .bind(b.idempotency)
        .bind(users.len() as i64)
        .execute(&mut *tx)
        .await?;
    auth::event(
        &mut tx,
        Some(a.user.id),
        "mail.notice",
        None,
        &json!({"audience":audience,"recipients":users.len()}).to_string(),
    )
    .await?;
    tx.commit().await?;
    Ok(Json(json!({"queued":users.len()})))
}
pub async fn retry(State(s): State<App>, h: HeaderMap, Path(id): Path<i64>) -> Api<Json<Value>> {
    let a = auth::admin(&s, &h, true).await?;
    let mut tx = s.db.begin().await?;
    let changed=sqlx::query("UPDATE mail_jobs SET status='pending',attempts=0,next_at=now(),last_error='' WHERE id=$1 AND status='failed'").bind(id).execute(&mut *tx).await?.rows_affected();
    if changed == 0 {
        return Err(bad("邮件不存在或已不处于失败状态，请刷新后重试"));
    }
    auth::event(&mut tx, Some(a.user.id), "mail.retry", Some(id), "").await?;
    tx.commit().await?;
    Ok(Json(json!({"ok":true})))
}
pub async fn tick(s: &App) -> Api<()> {
    // A crash after the last claim must produce a visible terminal state.
    sqlx::query("UPDATE mail_jobs SET status='failed',last_error='投递次数已用尽；上次投递结果未确认，请核对收件情况后重试' WHERE status IN('pending','sending') AND attempts>=5 AND next_at<=now()")
        .execute(&s.db).await?;
    // Check the spendable balance, including unposted cents. The notification
    // and its daily dedupe marker must commit together, even with two workers.
    let alerts = sqlx::query(
        "SELECT l.user_id,l.alert_cents,l.version,u.email,u.name,available_balance(u) AS balance,
        metered_today()::text AS day FROM metered_limits l JOIN users u ON u.id=l.user_id
        JOIN grants g ON g.user_id=u.id AND g.enabled JOIN plans p ON p.id=g.plan_id
        WHERE l.alert_cents>0 AND l.alert_day IS DISTINCT FROM metered_today() AND u.enabled
        AND NOT u.subscription_frozen AND g.metered_rate>0 AND g.expires_at>now() AND p.enabled
        AND available_balance(u)<=l.alert_cents ORDER BY l.user_id LIMIT 128",
    )
    .fetch_all(&s.db)
    .await?;
    for row in alerts {
        let uid: i64 = row.get("user_id");
        let day: &str = row.get("day");
        let mut tx = s.db.begin().await?;
        let marked=sqlx::query("UPDATE metered_limits SET alert_day=metered_today() WHERE user_id=$1
             AND version=$2 AND alert_day IS DISTINCT FROM metered_today() AND metered_today()::text=$3")
             .bind(uid).bind(row.get::<i64,_>("version")).bind(day).execute(&mut *tx).await?.rows_affected();
        if marked > 0 {
            let money = |n: i64| format!("¥{}.{:02}", n / 100, n % 100);
            queue_transaction(
                s,
                &mut tx,
                row.get("email"),
                "metered_low",
                json!({"name":row.get::<String,_>("name"),"balance":money(row.get("balance")),
                  "threshold":money(row.get("alert_cents"))}),
                &format!("metered-low-{uid}-{day}"),
            )
            .await?;
        }
        tx.commit().await?;
    }
    let rows=sqlx::query("SELECT g.*,u.email,u.name,p.name AS plan_name FROM grants g JOIN users u ON u.id=g.user_id JOIN plans p ON p.id=g.plan_id WHERE g.enabled AND u.enabled AND p.enabled AND g.expires_at>now() AND g.metered_rate=0 AND (g.expires_at<now()+interval '3 days' OR g.upload+g.download>=g.quota_bytes*0.8)").fetch_all(&s.db).await?;
    for g in rows {
        let expiry: chrono::DateTime<chrono::Utc> = g.get("expires_at");
        for (kind, yes, key) in [
            (
                "expiry",
                expiry < chrono::Utc::now() + chrono::Duration::days(3),
                expiry.timestamp(),
            ),
            (
                "traffic",
                g.get::<i64, _>("upload") + g.get::<i64, _>("download")
                    >= g.get::<i64, _>("quota_bytes") * 8 / 10,
                g.get("id"),
            ),
        ] {
            if yes {
                queue(s,g.get("email"),kind,json!({"name":g.get::<String,_>("name"),"plan":g.get::<String,_>("plan_name"),"expires":if g.get::<bool,_>("one_time"){"无到期时间".into()}else{expiry.with_timezone(&chrono::FixedOffset::east_opt(28800).unwrap()).format("%Y-%m-%d %H:%M HKT (UTC+8)").to_string()}}),&format!("{kind}-{}-{key}",g.get::<i64,_>("user_id"))).await?
            }
        }
    }
    // Lease claims permit recovery after a process crash. SMTP itself is at-least-once.
    for _ in 0..10 {
        let job=sqlx::query("UPDATE mail_jobs SET status='sending',attempts=attempts+1,next_at=now()+interval '2 minutes' WHERE id=(SELECT id FROM mail_jobs WHERE status IN('pending','sending') AND next_at<=now() AND attempts<5 ORDER BY id FOR UPDATE SKIP LOCKED LIMIT 1) RETURNING *").fetch_optional(&s.db).await?;
        let Some(j) = job else { break };
        let html: String = j.get("html_body");
        let result = if html.is_empty() {
            send(s, j.get("recipient"), j.get("subject"), j.get("body")).await
        } else {
            send_html(
                s,
                j.get("recipient"),
                j.get("subject"),
                j.get("body"),
                &html,
            )
            .await
        };
        let ok = result.is_ok();
        sqlx::query(
            "UPDATE mail_jobs SET status=$1,next_at=now()+interval '5 minutes',last_error=$3 WHERE id=$2 AND status='sending' AND attempts=$4",
        )
        .bind(if ok {
            "sent"
        } else if j.get::<i32, _>("attempts") >= 5 {
            "failed"
        } else {
            "pending"
        })
        .bind(j.get::<i64, _>("id"))
        .bind(if ok { "" } else { "SMTP 投递失败，请检查邮件配置或稍后重试" })
        .bind(j.get::<i32, _>("attempts"))
        .execute(&s.db)
        .await?;
    }
    Ok(())
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Change {
    email: String,
    password: String,
    #[serde(default)]
    code: String,
}
pub async fn change_code(
    State(s): State<App>,
    h: HeaderMap,
    Json(b): Json<Change>,
) -> Api<Json<Value>> {
    let a = auth::require(&s, &h, true).await?;
    auth::rate(&s, "change-email", &a.user.id.to_string(), 3600, 5).await?;
    if b.password.len() > 128 || !auth::verify(b.password, a.user.password_hash).await {
        return Err(bad("当前密码错误"));
    }
    let email = auth::email(&b.email)?;
    security::check_domain(&security::load(&s).await?, &email)?;
    let exists: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM users WHERE email=$1)")
        .bind(&email)
        .fetch_one(&s.db)
        .await?;
    if exists {
        return Err(bad("邮箱已使用"));
    }
    use rand::Rng;
    let code = format!("{:06}", rand::thread_rng().gen_range(0..1_000_000));
    let hash = security::code_hash(&s, &format!("change:{}:{email}", a.user.id), &code);
    sqlx::query("INSERT INTO email_changes(user_id,email,code_hash,expires_at) VALUES($1,$2,$3,now()+interval '10 minutes') ON CONFLICT(user_id) DO UPDATE SET email=$2,code_hash=$3,expires_at=now()+interval '10 minutes',attempts=0").bind(a.user.id).bind(&email).bind(&hash).execute(&s.db).await?;
    if let Err(e) = send_template(
        &s,
        &email,
        "verification",
        json!({"code":code,"purpose":"修改账户邮箱"}),
    )
    .await
    {
        sqlx::query("DELETE FROM email_changes WHERE user_id=$1 AND code_hash=$2")
            .bind(a.user.id)
            .bind(hash)
            .execute(&s.db)
            .await?;
        return Err(e);
    }
    Ok(Json(json!({"ok":true})))
}
pub async fn change_email(
    State(s): State<App>,
    h: HeaderMap,
    Json(b): Json<Change>,
) -> Api<Json<Value>> {
    let a = auth::require(&s, &h, true).await?;
    auth::rate(&s, "change-email-confirm", &a.user.id.to_string(), 3600, 15).await?;
    if b.password.len() > 128 || !auth::verify(b.password, a.user.password_hash.clone()).await {
        return Err(bad("当前密码错误"));
    }
    let email = auth::email(&b.email)?;
    security::check_domain(&security::load(&s).await?, &email)?;
    let hash = security::code_hash(&s, &format!("change:{}:{email}", a.user.id), &b.code);
    let valid:Option<bool>=sqlx::query_scalar("UPDATE email_changes SET attempts=attempts+1 WHERE user_id=$1 AND email=$2 AND expires_at>now() AND attempts<5 RETURNING code_hash=$3").bind(a.user.id).bind(&email).bind(&hash).fetch_optional(&s.db).await?;
    if valid != Some(true) {
        return Err(bad("验证码错误或已过期"));
    }
    let mut tx = s.db.begin().await?;
    sqlx::query("SELECT pg_advisory_xact_lock(738121)")
        .execute(&mut *tx)
        .await?;
    let n=sqlx::query("DELETE FROM email_changes WHERE user_id=$1 AND email=$2 AND code_hash=$3 AND expires_at>now() AND attempts<=5").bind(a.user.id).bind(&email).bind(hash).execute(&mut *tx).await?.rows_affected();
    if n == 0 {
        return Err(bad("验证码已使用"));
    }
    let current = sqlx::query("SELECT password_hash,enabled FROM users WHERE id=$1 FOR UPDATE")
        .bind(a.user.id)
        .fetch_one(&mut *tx)
        .await?;
    if !current.get::<bool, _>("enabled")
        || current.get::<String, _>("password_hash") != a.user.password_hash
    {
        return Err(bad("账户信息已变化，请重新登录"));
    }
    let config: Value = sqlx::query_scalar("SELECT config FROM security_settings FOR SHARE")
        .fetch_one(&mut *tx)
        .await?;
    let c: security::Config = serde_json::from_value(config).map_err(|_| bad("配置无效"))?;
    security::check_domain(&c, &email)?;
    if c.disallow_alias && security::alias_exists(&mut tx, &email, a.user.id).await? {
        return Err(bad("该邮箱主地址或别名已注册"));
    }
    let exists: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM users WHERE email=$1)")
        .bind(&email)
        .fetch_one(&mut *tx)
        .await?;
    if exists {
        return Err(bad("邮箱已使用"));
    }
    sqlx::query("UPDATE users SET email=$1,edit_version=edit_version+1 WHERE id=$2")
        .bind(&email)
        .bind(a.user.id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM sessions WHERE user_id=$1")
        .bind(a.user.id)
        .execute(&mut *tx)
        .await?;
    auth::event(
        &mut tx,
        Some(a.user.id),
        "account.email",
        Some(a.user.id),
        "",
    )
    .await?;
    tx.commit().await?;
    Ok(Json(json!({"ok":true,"reauthenticate":true})))
}
