use crate::{Api, App, auth, bad, client_ip, secrets};
use axum::{
    Json,
    extract::{ConnectInfo, Path, Query, State},
    http::HeaderMap,
};
use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::Row;
use std::net::SocketAddr;
const USER_VIEW: &str = "SELECT (to_jsonb(u)-'password_hash')||jsonb_build_object('available_balance_cents',available_balance(u),'inviter_email',(SELECT email FROM users WHERE id=u.inviter_id),'grant',(SELECT grant_public(g)||jsonb_build_object('plan_name',p.name) FROM grants g JOIN plans p ON p.id=g.plan_id WHERE g.user_id=u.id AND g.enabled AND g.expires_at>now()),'online_devices',(SELECT count(DISTINCT ip) FROM online_devices WHERE user_id=u.id AND admitted AND last_seen>now()-interval '15 seconds')) FROM users u";
pub async fn user_detail(
    State(s): State<App>,
    h: HeaderMap,
    Path(id): Path<i64>,
) -> Api<Json<Value>> {
    auth::admin(&s, &h, false).await?;
    Ok(Json(
        sqlx::query_scalar::<_, Value>(&format!(
            "{USER_VIEW} WHERE u.id=$1 AND u.deleted_at IS NULL"
        ))
        .bind(id)
        .fetch_optional(&s.db)
        .await?
        .ok_or_else(|| bad("用户不存在"))?,
    ))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UserEdit {
    pub name: String,
    pub email: String,
    #[serde(default)]
    pub password: String,
    pub inviter_email: String,
    pub commission_bps: Option<i64>,
    pub balance_cents: i64,
    pub expected_balance_cents: Option<i64>,
    pub enabled: bool,
    pub subscription_frozen: Option<bool>,
    pub role: String,
    pub device_limit: Option<i32>,
    pub plan_id: Option<i64>,
    pub quota_bytes: Option<i64>,
    pub used_bytes: Option<i64>,
    pub expires_at: Option<DateTime<Utc>>,
    pub one_time: Option<bool>,
    pub version: i64,
}
pub async fn edit_user(
    State(s): State<App>,
    h: HeaderMap,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    Path(id): Path<i64>,
    Json(b): Json<UserEdit>,
) -> Api<Json<Value>> {
    let a = auth::admin(&s, &h, true).await?;
    let email = auth::email(&b.email)?;
    let name = auth::name(&b.name)?;
    if !["admin", "user", "support"].contains(&b.role.as_str())
        || !(0..=100_000_000_000).contains(&b.balance_cents)
        || b.device_limit.is_some_and(|n| !(0..=10000).contains(&n))
        || b.commission_bps.is_some_and(|n| !(0..=10000).contains(&n))
        || b.used_bytes
            .is_some_and(|n| !(0..=1_125_899_906_842_624).contains(&n))
    {
        return Err(bad("账户参数超出范围"));
    }
    let hash = if b.password.is_empty() {
        None
    } else {
        auth::password(&b.password)?;
        Some(auth::make_hash(b.password).await?)
    };
    let mut tx = s.db.begin().await?;
    sqlx::query("SELECT pg_advisory_xact_lock(738121)")
        .execute(&mut *tx)
        .await?;
    let old = sqlx::query("SELECT * FROM users WHERE id=$1 AND deleted_at IS NULL FOR UPDATE")
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(|| bad("用户不存在"))?;
    if old.get::<i64, _>("edit_version") != b.version {
        return Err(bad("用户已被其他管理员修改，请重新打开设置"));
    }
    if old.get::<String, _>("role") == "admin" && (!b.enabled || b.role != "admin") {
        let count: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM users WHERE role='admin' AND enabled AND id<>$1",
        )
        .bind(id)
        .fetch_one(&mut *tx)
        .await?;
        if count == 0 {
            return Err(bad("必须保留至少一位启用的管理员"));
        }
    }
    let inviter = if b.inviter_email.trim().is_empty() {
        None
    } else {
        let email = auth::email(&b.inviter_email)?;
        let iid: i64 =
            sqlx::query_scalar("SELECT id FROM users WHERE email=$1 AND deleted_at IS NULL")
                .bind(email)
                .fetch_optional(&mut *tx)
                .await?
                .ok_or_else(|| bad("邀请人邮箱不存在"))?;
        let cycle:bool=sqlx::query_scalar("WITH RECURSIVE chain AS (SELECT id,inviter_id FROM users WHERE id=$1 UNION SELECT u.id,u.inviter_id FROM users u JOIN chain c ON u.id=c.inviter_id) SELECT EXISTS(SELECT 1 FROM chain WHERE id=$2)").bind(iid).bind(id).fetch_one(&mut *tx).await?;
        if cycle {
            return Err(bad("邀请关系不能形成循环或指向自己"));
        }
        Some(iid)
    };
    let existing: Option<i64> =
        sqlx::query_scalar("SELECT id FROM users WHERE email=$1 AND id<>$2")
            .bind(&email)
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?;
    if existing.is_some() {
        return Err(bad("邮箱已被使用"));
    }
    crate::metered::flush(&mut tx, id).await?;
    let previous_balance: i64 = sqlx::query_scalar("SELECT balance_cents FROM users WHERE id=$1")
        .bind(id).fetch_one(&mut *tx).await?;
    // Old clients edit the posted balance. New clients edit the available balance
    // shown when the form opened. An unrelated edit must never refund pending usage.
    let original_balance = b.expected_balance_cents.unwrap_or_else(|| old.get("balance_cents"));
    let target_balance = if b.balance_cents == original_balance {
        previous_balance
    } else {
        if b.expected_balance_cents.is_some_and(|n| n != previous_balance) {
            return Err(bad("可用余额已变化，请刷新后重新确认调整金额"));
        }
        b.balance_cents
    };
    sqlx::query("UPDATE users SET name=$1,email=$2,password_hash=COALESCE($3,password_hash),inviter_id=$4,balance_cents=$5,enabled=$6,role=$7,device_limit=$8,commission_bps=$10,edit_version=edit_version+1 WHERE id=$9").bind(name).bind(&email).bind(&hash).bind(inviter).bind(target_balance).bind(b.enabled).bind(&b.role).bind(b.device_limit).bind(id).bind(b.commission_bps).execute(&mut *tx).await?;
    if previous_balance != target_balance {
        sqlx::query("INSERT INTO balance_ledger(user_id,delta_cents,balance_after,kind,actor_id) VALUES($1,$2,$3,'admin_adjustment',$4)").bind(id).bind(target_balance-previous_balance).bind(target_balance).bind(a.user.id).execute(&mut *tx).await?;
    }
    if !b.enabled
        || hash.is_some()
        || email != old.get::<String, _>("email")
        || b.role != old.get::<String, _>("role")
    {
        sqlx::query("DELETE FROM sessions WHERE user_id=$1")
            .bind(id)
            .execute(&mut *tx)
            .await?;
    }
    if let Some(frozen) = b.subscription_frozen {
        crate::subscription_freeze::apply(&s, &mut tx, id, frozen).await?;
    }
    let current = sqlx::query("SELECT * FROM grants WHERE user_id=$1 AND enabled FOR UPDATE")
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?;
    if let Some(plan_id) = b.plan_id {
        let p = sqlx::query("SELECT * FROM plans WHERE id=$1 AND NOT deleted FOR SHARE")
            .bind(plan_id)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or_else(|| bad("套餐不存在"))?;
        if p.get::<i64, _>("metered_rate") > 0 {
            if b.quota_bytes.is_some() || b.used_bytes.is_some() || b.expires_at.is_some() {
                return Err(bad("按量套餐的用量由节点上报结算"));
            }
            if !current.as_ref().is_some_and(|g| g.get::<i64, _>("plan_id") == plan_id) {
                crate::metered::activate(&s, &mut tx, id, &p).await?;
            }
        } else {
            let quota = b.quota_bytes.unwrap_or(p.get("traffic_bytes"));
            if !(1..=1_125_899_906_842_624).contains(&quota) {
                return Err(bad("套餐流量无效"));
            }
            let same_grant = current
                .as_ref()
                .filter(|g| g.get::<i64, _>("plan_id") == plan_id);
            let one_time = b.one_time.unwrap_or_else(|| match same_grant {
                Some(g) => g.get("one_time"),
                None => crate::billing::one_time_only(&p.get("prices")),
            });
            let expires = if one_time {
                crate::billing::never_expires()
            } else {
                b.expires_at.ok_or_else(|| bad("请选择到期时间"))?
            };
            if let Some(g) = same_grant {
                let mode_changed = g.get::<bool, _>("one_time") != one_time;
                let anchor = if mode_changed {
                    Utc::now()
                } else {
                    g.get("reset_anchor")
                };
                let (index, next) = if one_time || mode_changed {
                    crate::billing::grant_reset_schedule(&mut tx, one_time, anchor, anchor).await?
                } else {
                    (g.get("reset_index"), g.get("next_reset_at"))
                };
                sqlx::query("UPDATE grants SET quota_bytes=$1,expires_at=$2,upload=CASE WHEN $3::bigint IS NULL THEN upload ELSE 0 END,download=COALESCE($3,download),one_time=$5,next_reset_at=$6,reset_anchor=$7,reset_index=$8 WHERE id=$4").bind(quota).bind(expires).bind(b.used_bytes).bind(g.get::<i64,_>("id")).bind(one_time).bind(next).bind(anchor).bind(index).execute(&mut *tx).await?;
            } else {
                sqlx::query("UPDATE grants SET enabled=false WHERE user_id=$1")
                    .bind(id)
                    .execute(&mut *tx)
                    .await?;
                ensure_credentials(&s, &mut tx, id).await?;
                let anchor = Utc::now();
                let (index, next) =
                    crate::billing::grant_reset_schedule(&mut tx, one_time, anchor, anchor).await?;
                sqlx::query("INSERT INTO grants(user_id,plan_id,quota_bytes,download,expires_at,one_time,next_reset_at,reset_anchor,reset_index) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9)").bind(id).bind(plan_id).bind(quota).bind(b.used_bytes.unwrap_or(0)).bind(expires).bind(one_time).bind(next).bind(anchor).bind(index).execute(&mut *tx).await?;
            }
            if one_time {
                crate::billing::disable_one_time_renewal(&mut tx, id).await?;
            }
        }
    } else {
        sqlx::query("UPDATE grants SET enabled=false WHERE user_id=$1 AND enabled")
            .bind(id)
            .execute(&mut *tx)
            .await?;
    }
    auth::event(
        &mut tx,
        Some(a.user.id),
        "admin.user_settings",
        Some(id),
        &client_ip(&s, &h, peer),
    )
    .await?;
    tx.commit().await?;
    Ok(Json(json!({"ok":true})))
}
pub async fn ensure_credentials(
    s: &App,
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    id: i64,
) -> Api<()> {
    let token = auth::random_token();
    sqlx::query("INSERT INTO proxy_credentials(user_id,password,token,token_hash) VALUES($1,$2,$3,$4) ON CONFLICT(user_id) DO NOTHING").bind(id).bind(secrets::seal(s,&uuid::Uuid::new_v4().to_string())?).bind(secrets::seal(s,&token)?).bind(secrets::digest(&token)).execute(&mut **tx).await?;
    Ok(())
}
#[derive(Deserialize, Default)]
pub struct Page {
    page_size: Option<i64>,
    page: Option<i64>,
    q: Option<String>,
    status: Option<String>,
    user_id: Option<i64>,
}
async fn order_list(s: &App, uid: Option<i64>, q: Page) -> Api<Json<Value>> {
    let size = crate::api::page_size(q.page_size, 20)?;
    let page = q.page.unwrap_or(1).clamp(1, 100000);
    let query = q.q.unwrap_or_default();
    if query.len() > 200 {
        return Err(bad("搜索过长"));
    }
    let status = q.status.filter(|v| !v.is_empty());
    let filter = " WHERE ($1::bigint IS NULL OR o.user_id=$1) AND ($2::text IS NULL OR o.status=$2 OR ($2='review' AND EXISTS(SELECT 1 FROM payment_attempts WHERE order_id=o.id AND status='review'))) AND position(lower($3) in lower(o.number||' '||u.email||' '||o.plan_name))>0";
    let total: i64 = sqlx::query_scalar(&format!(
        "SELECT count(*) FROM orders o JOIN users u ON u.id=o.user_id {filter}"
    ))
    .bind(uid)
    .bind(&status)
    .bind(&query)
    .fetch_one(&s.db)
    .await?;
    let rows:Vec<Value>=sqlx::query_scalar(&format!("SELECT (to_jsonb(o)-'idempotency')||jsonb_build_object('email',u.email,'payment_method_id',(SELECT method_id FROM payment_attempts WHERE order_id=o.id),'payment_method_name',(SELECT config->>'name' FROM payment_attempts WHERE order_id=o.id),'payment_status',(SELECT status FROM payment_attempts WHERE order_id=o.id),'payment_review',(SELECT jsonb_build_object('reason',review_reason,'amount_cents',amount_cents,'trade_no',trade_no,'reference',refund_reference) FROM payment_attempts WHERE order_id=o.id AND status IN('review','refunded'))) FROM orders o JOIN users u ON u.id=o.user_id {filter} ORDER BY o.id DESC LIMIT $5 OFFSET $4")).bind(uid).bind(status).bind(query).bind((page-1)*size).bind(size).fetch_all(&s.db).await?;
    Ok(Json(
        json!({"items":rows,"total":total,"page":page,"page_size":size}),
    ))
}
pub async fn admin_orders(
    State(s): State<App>,
    h: HeaderMap,
    Query(q): Query<Page>,
) -> Api<Json<Value>> {
    auth::admin(&s, &h, false).await?;
    order_list(&s, q.user_id, q).await
}
pub async fn my_orders(
    State(s): State<App>,
    h: HeaderMap,
    Query(q): Query<Page>,
) -> Api<Json<Value>> {
    let a = auth::require(&s, &h, false).await?;
    order_list(&s, Some(a.user.id), q).await
}
pub async fn wallet(State(s): State<App>, h: HeaderMap) -> Api<Json<Value>> {
    let a = auth::require(&s, &h, false).await?;
    let (posted, balance): (i64, i64) = sqlx::query_as("SELECT balance_cents,available_balance(u) FROM users u WHERE id=$1")
        .bind(a.user.id)
        .fetch_one(&s.db)
        .await?;
    let items: Vec<Value> = sqlx::query_scalar(
        "SELECT to_jsonb(l) FROM balance_ledger l WHERE user_id=$1 ORDER BY id DESC LIMIT 100",
    )
    .bind(a.user.id)
    .fetch_all(&s.db)
    .await?;
    let c = crate::security::load(&s).await?;
    let withdrawals:Vec<Value>=sqlx::query_scalar("SELECT to_jsonb(w)-'idempotency' FROM withdrawals w WHERE user_id=$1 ORDER BY id DESC LIMIT 100").bind(a.user.id).fetch_all(&s.db).await?;
    Ok(Json(
        json!({"balance_cents":balance,"metered_pending_cents":posted-balance,"items":items,"withdrawal_enabled":c.withdrawal_enabled,"withdrawal_methods":c.withdrawal_methods,"withdrawals":withdrawals}),
    ))
}
pub async fn invitations(State(s): State<App>, h: HeaderMap) -> Api<Json<Value>> {
    let a = auth::require(&s, &h, false).await?;
    let c = crate::security::load(&s).await?;
    let custom: Option<i64> = sqlx::query_scalar("SELECT commission_bps FROM users WHERE id=$1")
        .bind(a.user.id)
        .fetch_one(&s.db)
        .await?;
    let codes:Vec<Value>=sqlx::query_scalar("SELECT jsonb_build_object('code',code,'used',used_by IS NOT NULL AND NOT $2,'use_count',use_count,'created_at',created_at) FROM invite_codes WHERE owner_id=$1 ORDER BY created_at DESC LIMIT 500").bind(a.user.id).bind(c.invite_reusable).fetch_all(&s.db).await?;
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM users WHERE inviter_id=$1")
        .bind(a.user.id)
        .fetch_one(&s.db)
        .await?;
    let earned:i64=sqlx::query_scalar("SELECT COALESCE(sum(delta_cents),0)::bigint FROM balance_ledger WHERE user_id=$1 AND kind='commission'").bind(a.user.id).fetch_one(&s.db).await?;
    Ok(Json(
        json!({"codes":codes,"invited":count,"earned_cents":earned,"commission_bps":custom.unwrap_or(c.commission_bps),"commission_first_only":c.commission_first_only,"code_limit":c.invite_code_limit,"reusable":c.invite_reusable}),
    ))
}
#[derive(Deserialize)]
pub struct Generate {
    count: i64,
}
pub async fn generate(
    State(s): State<App>,
    h: HeaderMap,
    Json(b): Json<Generate>,
) -> Api<Json<Value>> {
    let a = auth::require(&s, &h, true).await?;
    let mut tx = s.db.begin().await?;
    let settings: crate::security::Config = serde_json::from_value(
        sqlx::query_scalar::<_, Value>("SELECT config FROM security_settings FOR SHARE")
            .fetch_one(&mut *tx)
            .await?,
    )
    .map_err(|_| bad("安全配置无法读取"))?;
    sqlx::query("SELECT id FROM users WHERE id=$1 FOR UPDATE")
        .bind(a.user.id)
        .execute(&mut *tx)
        .await?;
    let total: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM invite_codes WHERE owner_id=$1 AND (used_by IS NULL OR $2)",
    )
    .bind(a.user.id)
    .bind(settings.invite_reusable)
    .fetch_one(&mut *tx)
    .await?;
    if b.count < 1 || b.count > 100 || total + b.count > settings.invite_code_limit {
        return Err(bad("生成数量超过可用邀请码上限"));
    }
    for _ in 0..b.count {
        sqlx::query("INSERT INTO invite_codes(code,owner_id) VALUES($1,$2)")
            .bind(&auth::random_token()[..24])
            .bind(a.user.id)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(Json(json!({"ok":true})))
}
