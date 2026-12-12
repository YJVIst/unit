use crate::{Api, App, auth, bad, billing, commerce};
use axum::{Json, extract::State, http::HeaderMap};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::{Postgres, Row, Transaction, postgres::PgRow};

/// All callers hold the billing transaction lock. The snapshot is also used
/// for final reports that arrive after the customer changes plans.
pub async fn activate(
    s: &App,
    tx: &mut Transaction<'_, Postgres>,
    uid: i64,
    plan: &PgRow,
) -> Api<i64> {
    flush(tx, uid).await?;
    let balance: i64 =
        sqlx::query_scalar("SELECT balance_cents FROM users WHERE id=$1 AND enabled FOR UPDATE")
            .bind(uid)
            .fetch_optional(&mut **tx)
            .await?
            .ok_or_else(|| bad("用户已停用"))?;
    if balance < plan.get::<i64, _>("metered_min") {
        return Err(bad("钱包余额未达到套餐的最低开通余额，请先充值"));
    }
    if !plan.get::<bool, _>("enabled") {
        return Err(bad("套餐已停止服务"));
    }
    let pending: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM orders WHERE user_id=$1 AND kind<>'topup' AND status='pending')")
        .bind(uid).fetch_one(&mut **tx).await?;
    if pending {
        return Err(bad("请先完成或取消待支付的套餐订单"));
    }
    commerce::ensure_credentials(s, tx, uid).await?;
    sqlx::query("UPDATE grants SET enabled=false WHERE user_id=$1 AND enabled")
        .bind(uid)
        .execute(&mut **tx)
        .await?;
    sqlx::query("UPDATE auto_renewals SET enabled=false,status='disabled',message='按流量计费无需自动续费',version=version+1 WHERE user_id=$1")
        .bind(uid).execute(&mut **tx).await?;
    Ok(sqlx::query_scalar("INSERT INTO grants(user_id,plan_id,plan_name,quota_bytes,one_time,expires_at,next_reset_at,reset_index,metered_rate,metered_min)
        VALUES($1,$2,$3,1,true,$4,$4,0,$5,$6) RETURNING id")
        .bind(uid).bind(plan.get::<i64,_>("id")).bind(plan.get::<String,_>("name"))
        .bind(billing::never_expires()).bind(plan.get::<i64,_>("metered_rate"))
        .bind(plan.get::<i64,_>("metered_min")).fetch_one(&mut **tx).await?)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Selection {
    plan_id: Option<i64>,
    version: Option<i64>,
    expected_grant: Option<i64>,
}
pub async fn select(
    State(s): State<App>,
    h: HeaderMap,
    Json(b): Json<Selection>,
) -> Api<Json<Value>> {
    let uid = auth::require(&s, &h, true).await?.user.id;
    let mut tx = s.db.begin().await?;
    billing::lock(&mut tx).await?;
    let current = sqlx::query("SELECT id,plan_id,metered_rate FROM grants WHERE user_id=$1 AND enabled AND expires_at>now() FOR UPDATE")
        .bind(uid).fetch_optional(&mut *tx).await?;
    if current.as_ref().map(|g| g.get::<i64, _>("id")) != b.expected_grant {
        return Err(bad("当前套餐已变化，请刷新后确认"));
    }
    let action = if let Some(pid) = b.plan_id {
        if current
            .as_ref()
            .is_some_and(|g| g.get::<i64, _>("plan_id") == pid)
        {
            return Err(bad("当前已经使用此套餐"));
        }
        let plan=sqlx::query("SELECT * FROM plans WHERE id=$1 AND listed AND enabled AND NOT deleted AND metered_rate>0 FOR SHARE")
            .bind(pid).fetch_optional(&mut *tx).await?.ok_or_else(|| bad("此套餐已无法开通"))?;
        if Some(plan.get::<i64, _>("version")) != b.version {
            return Err(bad("套餐条款已变化，请刷新后确认"));
        }
        if sqlx::query_scalar::<_, bool>("SELECT subscription_frozen FROM users WHERE id=$1")
            .bind(uid)
            .fetch_one(&mut *tx)
            .await?
        {
            return Err(bad("订阅已冻结，请联系管理员"));
        }
        activate(&s, &mut tx, uid, &plan).await?;
        "metered.activate"
    } else {
        let grant = current
            .filter(|g| g.get::<i64, _>("metered_rate") > 0)
            .ok_or_else(|| bad("没有可停用的按量套餐"))?;
        flush(&mut tx, uid).await?;
        sqlx::query("UPDATE grants SET enabled=false WHERE id=$1")
            .bind(grant.get::<i64, _>("id"))
            .execute(&mut *tx)
            .await?;
        "metered.stop"
    };
    sqlx::query("UPDATE users SET edit_version=edit_version+1 WHERE id=$1")
        .bind(uid)
        .execute(&mut *tx)
        .await?;
    auth::event(&mut tx, Some(uid), action, Some(uid), "").await?;
    tx.commit().await?;
    Ok(Json(json!({"ok":true})))
}

/// Settle all reported usage before another wallet or subscription operation.
/// Like the report path, callers hold billing::lock until commit.
pub(crate) async fn flush(tx: &mut Transaction<'_, Postgres>, uid: i64) -> Api<()> {
    sqlx::query("SELECT settle_metered_wallet($1,true)")
        .bind(uid)
        .execute(&mut **tx)
        .await?;
    Ok(())
}

pub(crate) async fn settle_idle(s: &App) -> Api<()> {
    let ids: Vec<i64> = sqlx::query_scalar(
        "SELECT s.user_id FROM metered_unsettled_usage s JOIN users u ON u.id=s.user_id
         GROUP BY s.user_id,u.metered_remainder
         HAVING max(s.metered_last_usage) <= now()-interval '5 minutes'
            AND sum(s.billed_bytes*s.metered_rate)+u.metered_remainder>=1073741824
         ORDER BY max(s.metered_last_usage),s.user_id LIMIT 128",
    )
    .fetch_all(&s.db)
    .await?;
    if ids.is_empty() {
        return Ok(());
    }
    let mut tx = s.db.begin().await?;
    billing::lock(&mut tx).await?;
    // A heartbeat or wallet operation may have won the lock since the scan.
    sqlx::query(
        "SELECT settle_metered_wallet(s.user_id,true) FROM metered_unsettled_usage s
         JOIN users u ON u.id=s.user_id WHERE s.user_id=ANY($1)
         GROUP BY s.user_id,u.metered_remainder
         HAVING max(s.metered_last_usage)<=now()-interval '5 minutes'
            AND sum(s.billed_bytes*s.metered_rate)+u.metered_remainder>=1073741824
         ORDER BY s.user_id",
    )
    .bind(&ids)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Limits {
    expected_grant: i64,
    version: i64,
    daily_cents: i64,
    monthly_cents: i64,
    alert_cents: i64,
}

pub async fn save_limits(
    State(s): State<App>,
    h: HeaderMap,
    Json(b): Json<Limits>,
) -> Api<Json<Value>> {
    let uid = auth::require(&s, &h, true).await?.user.id;
    if [b.daily_cents, b.monthly_cents, b.alert_cents]
        .iter()
        .any(|v| !(0..=100_000_000_000).contains(v))
    {
        return Err(bad("每项金额应在 0 到 10 亿元之间"));
    }
    let mut tx = s.db.begin().await?;
    billing::lock(&mut tx).await?;
    let version: Option<i64> = sqlx::query_scalar(
        "SELECT coalesce(l.version,0) FROM users u JOIN grants g ON g.user_id=u.id
         LEFT JOIN metered_limits l ON l.user_id=u.id
         WHERE u.id=$1 AND u.enabled AND NOT u.subscription_frozen AND g.id=$2 AND g.enabled
           AND g.metered_rate>0 AND g.expires_at>now() FOR UPDATE OF u,g",
    )
    .bind(uid)
    .bind(b.expected_grant)
    .fetch_optional(&mut *tx)
    .await?;
    if version != Some(b.version) {
        return Err(bad("套餐或保护设置已变化，请刷新后重试"));
    }
    // Lock in the previous terms before lowering a cap or changing plans.
    flush(&mut tx, uid).await?;
    sqlx::query(
        "INSERT INTO metered_limits(user_id,daily_cents,monthly_cents,alert_cents)
        VALUES($1,$2,$3,$4) ON CONFLICT(user_id) DO UPDATE SET daily_cents=$2,monthly_cents=$3,
        alert_cents=$4,version=metered_limits.version+1",
    )
    .bind(uid)
    .bind(b.daily_cents)
    .bind(b.monthly_cents)
    .bind(b.alert_cents)
    .execute(&mut *tx)
    .await?;
    sqlx::query("SELECT refresh_metered_access($1)")
        .bind(uid)
        .execute(&mut *tx)
        .await?;
    auth::event(&mut tx, Some(uid), "metered.limits", Some(uid), "").await?;
    tx.commit().await?;
    Ok(Json(json!({"ok":true})))
}

pub async fn summary(s: &App, uid: i64) -> Api<Value> {
    Ok(sqlx::query_scalar("WITH wallet AS MATERIALIZED (
        SELECT u.balance_cents,available_balance(u) AS available,metered_today() AS today,
          (SELECT (max(metered_last_usage) AT TIME ZONE 'Asia/Hong_Kong')::date
           FROM metered_unsettled_usage WHERE user_id=u.id) AS pending_day
        FROM users u WHERE u.id=$1
    ), costs AS (
        SELECT -delta_cents AS cents,coalesce(metered_day,(created_at AT TIME ZONE 'Asia/Hong_Kong')::date) AS day
        FROM balance_ledger WHERE user_id=$1 AND kind='metered_usage'
        UNION ALL
        SELECT balance_cents-available,coalesce(pending_day,today) FROM wallet WHERE balance_cents>available
    )
    SELECT jsonb_build_object('version',coalesce(l.version,0),'daily_cents',coalesce(l.daily_cents,0),
        'monthly_cents',coalesce(l.monthly_cents,0),'alert_cents',coalesce(l.alert_cents,0),
        'balance_cents',w.available,'pending_cents',w.balance_cents-w.available,
        'today_cents',coalesce(c.today_cost,0),'month_cents',coalesce(c.month_cost,0),
        'total_cents',coalesce(c.total,0),'estimate_days',
        round(w.available::numeric*least(7,1+w.today-c.first_day)/nullif(c.recent,0),1))
    FROM wallet w LEFT JOIN metered_limits l ON l.user_id=$1
    CROSS JOIN LATERAL (SELECT sum(cents) AS total,min(day) AS first_day,
        sum(cents) FILTER(WHERE day=w.today) AS today_cost,
        sum(cents) FILTER(WHERE day>=date_trunc('month',w.today)::date) AS month_cost,
        sum(cents) FILTER(WHERE day>w.today-7) AS recent FROM costs) c")
        .bind(uid).fetch_one(&s.db).await?)
}

/// Only period-limited grants can resume on the clock. Wallet pauses still
/// require the minimum top-up, and a fresh grant fences delayed reports.
pub(crate) async fn refresh(s: &App) -> Api<()> {
    let ids:Vec<i64> = sqlx::query_scalar("SELECT user_id FROM grants WHERE enabled
        AND metered_limit<>'' AND metered_resume_on<=metered_today() ORDER BY metered_resume_on,user_id LIMIT 256")
        .fetch_all(&s.db).await?;
    if ids.is_empty() {
        return Ok(());
    }
    let mut tx = s.db.begin().await?;
    billing::lock(&mut tx).await?;
    sqlx::query(
        "SELECT refresh_metered_access(user_id) FROM grants WHERE user_id=ANY($1)
        AND enabled AND metered_limit<>'' AND metered_resume_on<=metered_today() ORDER BY user_id",
    )
    .bind(&ids)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}
