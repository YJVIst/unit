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
