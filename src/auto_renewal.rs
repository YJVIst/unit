use crate::{Api, App, auth, bad, billing};
use axum::{Json, extract::State, http::HeaderMap};
use chrono::{DateTime, Duration, Utc};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::{Postgres, Row, Transaction};

fn buy(plan: i64, cycle: &str) -> billing::Buy {
    billing::Buy {
        plan_id: plan,
        cycle: cycle.into(),
        coupon: String::new(),
        idempotency: Some(uuid::Uuid::new_v4()),
        expected_amount_cents: None,
        user_version: None,
    }
}
fn money(cents: i64) -> String {
    format!("¥{}.{:02}", cents / 100, cents % 100)
}
fn date(t: DateTime<Utc>) -> String {
    t.with_timezone(&chrono::FixedOffset::east_opt(28800).unwrap())
        .format("%Y-%m-%d %H:%M HKT")
        .to_string()
}
fn cycle_name(cycle: &str) -> &str {
    match cycle {
        "quarterly" => "季付",
        "half_yearly" => "半年付",
        "yearly" => "年付",
        _ => "月付",
    }
}

pub async fn get(State(s): State<App>, h: HeaderMap) -> Api<Json<Value>> {
    let a = auth::require(&s, &h, false).await?;
    let mut tx = s.db.begin().await?;
    billing::lock(&mut tx).await?;
    let pref: Option<Value> =
        sqlx::query_scalar("SELECT to_jsonb(r) FROM auto_renewals r WHERE user_id=$1")
            .bind(a.user.id)
            .fetch_optional(&mut *tx)
            .await?;
    let g = sqlx::query("SELECT g.*,p.name,p.prices,p.renewals_paused FROM grants g JOIN plans p ON p.id=g.plan_id WHERE g.user_id=$1 AND g.enabled AND NOT g.one_time AND g.expires_at>now() FOR UPDATE OF g").bind(a.user.id).fetch_optional(&mut *tx).await?;
    let mut result = pref.unwrap_or(
        json!({"enabled":false,"cycle":"monthly","version":0,"status":"disabled","message":""}),
    );
    let balance: i64 = sqlx::query_scalar("SELECT available_balance(u) FROM users u WHERE id=$1")
        .bind(a.user.id)
        .fetch_one(&mut *tx)
        .await?;
    result["balance_cents"] = json!(balance);
    result["plan"] = Value::Null;
    result["amount_cents"] = Value::Null;
    if let Some(g) = g {
        let plan: i64 = g.get("plan_id");
        let expiry: DateTime<Utc> = g.get("expires_at");
        result["plan"] = json!({"id":plan,"name":g.get::<String,_>("name"),"prices":g.get::<Value,_>("prices"),"renewals_paused":g.get::<bool,_>("renewals_paused"),"expires_at":expiry,"scheduled_at":expiry-Duration::days(1)});
        let cycle = result["cycle"].as_str().unwrap_or("monthly");
        match billing::quote(&s, &mut tx, a.user.id, &buy(plan, cycle)).await {
            Ok(q) => {
                result["amount_cents"] = json!(q.amount_cents);
                result["shortfall_cents"] = json!((q.amount_cents - balance).max(0));
            }
            Err(e) if e.0.is_client_error() => result["quote_error"] = json!(e.1),
            Err(e) => return Err(e),
        }
    }
    Ok(Json(result))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Setting {
    enabled: bool,
    cycle: String,
    version: i64,
}
pub async fn save(State(s): State<App>, h: HeaderMap, Json(b): Json<Setting>) -> Api<Json<Value>> {
    let a = auth::require(&s, &h, true).await?;
    if !["monthly", "quarterly", "half_yearly", "yearly"].contains(&b.cycle.as_str()) {
        return Err(bad("请选择有效的续费周期"));
    }
    let mut tx = s.db.begin().await?;
    billing::lock(&mut tx).await?;
    let version: Option<i64> =
        sqlx::query_scalar("SELECT version FROM auto_renewals WHERE user_id=$1 FOR UPDATE")
            .bind(a.user.id)
            .fetch_optional(&mut *tx)
            .await?;
    if version.unwrap_or(0) != b.version {
        return Err(bad("自动续费设置已变化，请刷新后重试"));
    }
    if b.enabled {
        let plan: Option<i64> = sqlx::query_scalar(
            "SELECT plan_id FROM grants WHERE user_id=$1 AND enabled AND NOT one_time AND expires_at>now()",
        )
        .bind(a.user.id)
        .fetch_optional(&mut *tx)
        .await?;
        let plan = plan.ok_or_else(|| bad("当前没有有效套餐，请先购买套餐"))?;
        let q = billing::quote(&s, &mut tx, a.user.id, &buy(plan, &b.cycle)).await?;
        if q.kind != "renew" {
            return Err(bad("当前套餐无法续费"));
        }
    }
    sqlx::query("INSERT INTO auto_renewals(user_id,enabled,cycle,status) VALUES($1,$2,$3,$4) ON CONFLICT(user_id) DO UPDATE SET enabled=EXCLUDED.enabled,cycle=EXCLUDED.cycle,status=EXCLUDED.status,message='',version=auto_renewals.version+1,next_attempt_at=now()").bind(a.user.id).bind(b.enabled).bind(b.cycle).bind(if b.enabled {"waiting"} else {"disabled"}).execute(&mut *tx).await?;
    auth::event(
        &mut tx,
        Some(a.user.id),
        if b.enabled {
            "auto_renew.enable"
        } else {
            "auto_renew.disable"
        },
        None,
        "",
    )
    .await?;
    tx.commit().await?;
    get(State(s), h).await
}

async fn state(
    tx: &mut Transaction<'_, Postgres>,
    uid: i64,
    status: &str,
    message: &str,
    next: DateTime<Utc>,
    expiry: Option<DateTime<Utc>>,
    plan: Option<i64>,
) -> Api<()> {
    sqlx::query("UPDATE auto_renewals SET status=$2,message=$3,next_attempt_at=$4,last_attempt_at=now(),observed_expiry=$5,observed_plan_id=$6 WHERE user_id=$1").bind(uid).bind(status).bind(message).bind(next).bind(expiry).bind(plan).execute(&mut **tx).await?;
    Ok(())
}
/// One transaction covers the order, balance debit, grant extension, and notification outbox.
async fn attempt(s: &App, uid: i64) -> Api<()> {
    let mut tx = s.db.begin().await?;
    billing::lock(&mut tx).await?;
    let pref = sqlx::query("SELECT r.*,u.email,u.name,available_balance(u) AS balance_cents FROM auto_renewals r JOIN users u ON u.id=r.user_id WHERE r.user_id=$1 AND r.enabled AND u.enabled AND NOT u.subscription_frozen AND u.deleted_at IS NULL FOR UPDATE OF r").bind(uid).fetch_optional(&mut *tx).await?;
    let Some(pref) = pref else { return Ok(()) };
    let g = sqlx::query("SELECT g.*,p.name,p.renewals_paused FROM grants g JOIN plans p ON p.id=g.plan_id WHERE g.user_id=$1 AND g.enabled FOR UPDATE OF g").bind(uid).fetch_optional(&mut *tx).await?;
    let now = Utc::now();
    let Some(g) = g else {
        state(
            &mut tx,
            uid,
            "no_plan",
            "当前没有有效套餐，自动续费未执行",
            now + Duration::days(1),
            None,
            None,
        )
        .await?;
        tx.commit().await?;
        return Ok(());
    };
    if g.get::<bool, _>("one_time") {
        sqlx::query("UPDATE auto_renewals SET enabled=false,status='disabled',message='一次性流量套餐无需自动续费',version=version+1 WHERE user_id=$1").bind(uid).execute(&mut *tx).await?;
        tx.commit().await?;
        return Ok(());
    }
    let expiry: DateTime<Utc> = g.get("expires_at");
    let plan: i64 = g.get("plan_id");
    // Recheck after locking: another worker or a manual renewal may already have extended it.
    if pref.get::<DateTime<Utc>, _>("next_attempt_at") > now
        && pref.get::<Option<DateTime<Utc>>, _>("observed_expiry") == Some(expiry)
        && pref.get::<Option<i64>, _>("observed_plan_id") == Some(plan)
    {
        return Ok(());
    }
    if expiry <= now {
        state(
            &mut tx,
            uid,
            "expired",
            "套餐已到期，自动续费已停止，请手动购买",
            now + Duration::days(1),
            Some(expiry),
            Some(plan),
        )
        .await?;
        tx.commit().await?;
        return Ok(());
    }
    if g.get::<bool, _>("renewals_paused") {
        state(&mut tx, uid, "paused", "该套餐已暂停续费", expiry, Some(expiry), Some(plan)).await?;
        tx.commit().await?;
        return Ok(());
    }
    if expiry > now + Duration::days(1) {
        let status: String = pref.get("status");
        let message: String = pref.get("message");
        state(
            &mut tx,
            uid,
            if status == "renewed" {
                "renewed"
            } else {
                "waiting"
            },
            if status == "renewed" {
                &message
            } else {
                "尚未到自动续费时间"
            },
            expiry - Duration::days(1),
            Some(expiry),
            Some(plan),
        )
        .await?;
        tx.commit().await?;
        return Ok(());
    }
    let pending: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM orders WHERE user_id=$1 AND status='pending')",
    )
    .bind(uid)
    .fetch_one(&mut *tx)
    .await?;
    let cycle: String = pref.get("cycle");
    let q = billing::quote(s, &mut tx, uid, &buy(plan, &cycle)).await;
    let (status, message) = if pending {
        (
            "pending_order",
            "存在待支付订单，请先支付或取消；自动续费暂未扣款".to_owned(),
        )
    } else {
        match q {
            Err(e) if e.0.is_client_error() => {
                ("unavailable", format!("无法自动续费：{}。请手动处理", e.1))
            }
            Err(e) => return Err(e),
            Ok(q) => {
                let balance: i64 = pref.get("balance_cents");
                if balance < q.amount_cents {
                    (
                        "insufficient",
                        format!(
                            "续费需 {}，可用余额 {}，还差 {}。请在到期前充值，系统每 2 小时重试",
                            money(q.amount_cents),
                            money(balance),
                            money(q.amount_cents - balance)
                        ),
                    )
                } else {
                    let mut b = buy(plan, &cycle);
                    b.expected_amount_cents = Some(q.amount_cents);
                    let o = billing::create_in_transaction(s, &mut tx, uid, b, None).await?;
                    let id = o["id"]
                        .as_i64()
                        .ok_or_else(|| bad("自动续费订单创建失败"))?;
                    let order = sqlx::query("SELECT * FROM orders WHERE id=$1 FOR UPDATE")
                        .bind(id)
                        .fetch_one(&mut *tx)
                        .await?;
                    if !billing::applicable(&mut tx, &order).await? {
                        return Err(bad("套餐授权已变化，稍后重新检查"));
                    }
                    billing::ledger(&mut tx, uid, -q.amount_cents, "purchase", id).await?;
                    sqlx::query("UPDATE orders SET auto_renew=true WHERE id=$1")
                        .bind(id)
                        .execute(&mut *tx)
                        .await?;
                    billing::fulfill(s, &mut tx, &order).await?;
                    sqlx::query(
                        "UPDATE orders SET auto_renew=true,balance_cents=amount_cents WHERE id=$1",
                    )
                    .bind(id)
                    .execute(&mut *tx)
                    .await?;
                    let new_expiry: DateTime<Utc> = sqlx::query_scalar(
                        "SELECT expires_at FROM grants WHERE user_id=$1 AND enabled",
                    )
                    .bind(uid)
                    .fetch_one(&mut *tx)
                    .await?;
                    let message = format!(
                        "自动续费成功，已扣余额 {}，到期时间 {}",
                        money(q.amount_cents),
                        date(new_expiry)
                    );
                    state(
                        &mut tx,
                        uid,
                        "renewed",
                        &message,
                        new_expiry - Duration::days(1),
                        Some(new_expiry),
                        Some(plan),
                    )
                    .await?;
                    sqlx::query("UPDATE auto_renewals SET last_order_id=$2 WHERE user_id=$1")
                        .bind(uid)
                        .bind(id)
                        .execute(&mut *tx)
                        .await?;
                    crate::mail::queue_transaction(s,&mut tx,pref.get("email"),"auto_renew_success",json!({"name":pref.get::<String,_>("name"),"plan":g.get::<String,_>("name"),"cycle":cycle_name(&cycle),"amount":money(q.amount_cents),"balance":money(balance-q.amount_cents),"expires":date(new_expiry),"order":o["number"]}),&format!("auto-renew-success-{id}")).await?;
                    tx.commit().await?;
                    return Ok(());
                }
            }
        }
    };
    state(
        &mut tx,
        uid,
        status,
        &message,
        (now + Duration::hours(2)).min(expiry),
        Some(expiry),
        Some(plan),
    )
    .await?;
    crate::mail::queue_transaction(s,&mut tx,pref.get("email"),"auto_renew_attention",json!({"name":pref.get::<String,_>("name"),"plan":g.get::<String,_>("name"),"expires":date(expiry),"message":message}),&format!("auto-renew-{uid}-{plan}-{}-{status}",expiry.timestamp_micros())).await?;
    tx.commit().await?;
    Ok(())
}
pub async fn run(s: &App) -> Api<()> {
    let ids: Vec<i64> = sqlx::query_scalar("SELECT r.user_id FROM auto_renewals r JOIN users u ON u.id=r.user_id LEFT JOIN grants g ON g.user_id=r.user_id AND g.enabled WHERE r.enabled AND u.enabled AND NOT u.subscription_frozen AND u.deleted_at IS NULL AND (r.next_attempt_at<=now() OR r.observed_expiry IS DISTINCT FROM g.expires_at OR r.observed_plan_id IS DISTINCT FROM g.plan_id) ORDER BY r.next_attempt_at,r.user_id LIMIT 100").fetch_all(&s.db).await?;
    for uid in ids {
        if let Err(e) = attempt(s, uid).await {
            tracing::error!(user_id=uid,error=?e,"automatic renewal failed; transaction rolled back");
        }
    }
    Ok(())
}
