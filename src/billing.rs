use crate::{Api, App, auth, bad, secrets};
use axum::{
    Json,
    extract::{Path, RawQuery, State},
    http::HeaderMap,
};
use chrono::{DateTime, Months, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{Postgres, Row, Transaction, postgres::PgRow};
use std::collections::BTreeMap;
type Tx<'a> = Transaction<'a, Postgres>;
pub async fn lock(tx: &mut Tx<'_>) -> Api<()> {
    sqlx::query("SELECT pg_advisory_xact_lock(738121)")
        .execute(&mut **tx)
        .await?;
    Ok(())
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Buy {
    pub(crate) plan_id: i64,
    pub(crate) cycle: String,
    #[serde(default)]
    pub(crate) coupon: String,
    #[serde(default)]
    pub(crate) idempotency: Option<uuid::Uuid>,
    pub(crate) expected_amount_cents: Option<i64>,
    pub(crate) user_version: Option<i64>,
}
#[derive(Serialize)]
pub(crate) struct Quote {
    base_cents: i64,
    discount_cents: i64,
    credit_cents: i64,
    proration: Value,
    pub(crate) amount_cents: i64,
    pub(crate) kind: String,
    months: i32,
    coupon_id: Option<i64>,
    coupon_kind: Option<String>,
    coupon_uses_slot: bool,
    coupon_locked: bool,
    expected_grant: Option<i64>,
    plan_name: String,
    quota_bytes: i64,
}
fn time_value(
    principal: i64,
    start: DateTime<Utc>,
    end: DateTime<Utc>,
    expiry: DateTime<Utc>,
    at: DateTime<Utc>,
) -> i64 {
    let total = (end - start).num_milliseconds();
    if total <= 0 || principal <= 0 {
        return 0;
    }
    let left = (end.min(expiry) - at).num_milliseconds().clamp(0, total);
    (i128::from(principal) * i128::from(left) / i128::from(total)) as i64
}
fn remaining_at(g: &PgRow, at: DateTime<Utc>) -> i64 {
    if g.get::<bool, _>("one_time") {
        return g.get("credit_cents");
    }
    time_value(
        g.get("credit_cents"),
        g.get("credit_start"),
        g.get("credit_end"),
        g.get("expires_at"),
        at,
    )
}
pub fn remaining(g: &PgRow) -> i64 {
    remaining_at(g, Utc::now())
}
fn traffic_value(value: i64, quota: i64, upload: i64, download: i64) -> i64 {
    if quota <= 0 || value <= 0 {
        return 0;
    }
    let unused = quota
        .saturating_sub(upload.max(0).saturating_add(download.max(0)))
        .clamp(0, quota);
    (i128::from(value) * i128::from(unused) / i128::from(quota)) as i64
}
fn prorated_at(g: &PgRow, at: DateTime<Utc>) -> i64 {
    traffic_value(
        remaining_at(g, at),
        g.get("quota_bytes"),
        g.get("upload"),
        g.get("download"),
    )
}
fn credit_basis(g: &PgRow) -> Value {
    json!({"principal_cents":g.get::<i64,_>("credit_cents"),"start":g.get::<DateTime<Utc>,_>("credit_start"),"end":g.get::<DateTime<Utc>,_>("credit_end"),"expiry":g.get::<DateTime<Utc>,_>("expires_at"),"quota_bytes":g.get::<i64,_>("quota_bytes")})
}
const STALE_ORDER: &str = "原套餐用量、授权或订单有效期已变化，订单已取消；已抵扣余额已退回，请重新下单。第三方款项若随后到账，将转入账户余额。";
pub(crate) async fn quote(_s: &App, tx: &mut Tx<'_>, uid: i64, b: &Buy) -> Api<Quote> {
    let months = match b.cycle.as_str() {
        "monthly" => 1,
        "quarterly" => 3,
        "half_yearly" => 6,
        "yearly" => 12,
        "reset" | "one_time" => 0,
        _ => return Err(bad("不支持的周期")),
    };
    let p = sqlx::query("SELECT * FROM plans WHERE id=$1 AND enabled FOR SHARE")
        .bind(b.plan_id)
        .fetch_optional(&mut **tx)
        .await?
        .ok_or_else(|| bad("套餐已停止服务"))?;
    let g = sqlx::query(
        "SELECT * FROM grants WHERE user_id=$1 AND enabled AND expires_at>now() FOR UPDATE",
    )
    .bind(uid)
    .fetch_optional(&mut **tx)
    .await?;
    if p.get::<i64, _>("metered_rate") > 0 {
        return Err(bad("按量套餐请使用钱包开通，无需购买周期或重置流量"));
    }
    let reset = b.cycle == "reset";
    let one_time = b.cycle == "one_time";
    let same_plan = g
        .as_ref()
        .is_some_and(|g| g.get::<i64, _>("plan_id") == b.plan_id);
    let same = same_plan
        && g.as_ref()
            .is_some_and(|g| reset || g.get::<bool, _>("one_time") == one_time);
    if same && one_time {
        return Err(bad(
            "当前已是此一次性流量套餐，请使用重置流量或选择其他套餐",
        ));
    }
    if !p.get::<bool, _>("listed") && !same_plan {
        return Err(bad("该套餐已下架，仅支持原套餐用户续费或重置"));
    }
    if reset && (!same || g.as_ref().unwrap().get::<DateTime<Utc>, _>("expires_at") <= Utc::now()) {
        return Err(bad("仅可重置当前未到期套餐"));
    }
    let kind = if reset {
        "reset"
    } else if same {
        "renew"
    } else if g.is_some() {
        "change"
    } else {
        "new"
    };
    let prices: Value = p.get("prices");
    if kind == "renew" && p.get::<bool, _>("renewals_paused") {
        return Err(bad("该套餐已暂停续费"));
    }
    let base = prices[&b.cycle]
        .as_i64()
        .ok_or_else(|| bad("该套餐未提供此周期价格"))?;
    let mut discount = 0;
    let mut coupon_id = None;
    let mut coupon_kind = None;
    let mut coupon_uses_slot = false;
    let inherited = if kind == "renew" {
        g.as_ref()
            .and_then(|g| g.get::<Option<i64>, _>("coupon_id"))
    } else {
        None
    };
    let inherited_coupon = if let Some(id) = inherited {
        sqlx::query("SELECT * FROM coupons WHERE id=$1 AND enabled AND kind IN ('recurring','renewal_recurring') AND (cardinality(plan_ids)=0 OR $2=ANY(plan_ids)) AND (cardinality(cycles)=0 OR $3=ANY(cycles)) FOR UPDATE")
            .bind(id).bind(b.plan_id).bind(&b.cycle).fetch_optional(&mut **tx).await?
    } else {
        None
    };
    let coupon_locked = inherited_coupon.is_some();
    if coupon_locked && !b.coupon.trim().is_empty() {
        return Err(bad("当前续费已享有长期优惠，不支持再填写优惠券"));
    }
    let coupon = if !b.coupon.trim().is_empty() {
        if b.coupon.len() > 64 {
            return Err(bad("优惠码过长"));
        }
        Some(
            sqlx::query("SELECT * FROM coupons WHERE code=$1 FOR UPDATE")
                .bind(b.coupon.trim().to_uppercase())
                .fetch_optional(&mut **tx)
                .await?
                .ok_or_else(|| bad("优惠券不存在"))?,
        )
    } else {
        inherited_coupon
    };
    if let Some(c) = coupon {
        let cid: i64 = c.get("id");
        let category: String = c.get("kind");
        let recurring = matches!(category.as_str(), "recurring" | "renewal_recurring");
        let renewal = recurring && inherited == Some(cid) && kind == "renew";
        let plans: Vec<i64> = c.get("plan_ids");
        let cycles: Vec<String> = c.get("cycles");
        if reset
            || (one_time
                && matches!(
                    category.as_str(),
                    "first_month" | "renewal" | "renewal_recurring"
                ))
            || (matches!(category.as_str(), "renewal" | "renewal_recurring") && kind != "renew")
            || !c.get::<bool, _>("enabled")
            || !plans.is_empty() && !plans.contains(&b.plan_id)
            || !cycles.is_empty() && !cycles.contains(&b.cycle)
            || !renewal
                && (c.get::<DateTime<Utc>, _>("starts_at") > Utc::now()
                    || c.get::<DateTime<Utc>, _>("expires_at") <= Utc::now())
        {
            return Err(bad("优惠券不适用于此订单或已失效"));
        }
        if !renewal {
            let uses=sqlx::query("SELECT count(*) total,count(*) FILTER(WHERE user_id=$2) mine FROM orders WHERE coupon_id=$1 AND coupon_uses_slot AND (status='paid' OR status='pending' AND expires_at>now())").bind(cid).bind(uid).fetch_one(&mut **tx).await?;
            if uses.get::<i64, _>("total") >= i64::from(c.get::<i32, _>("max_uses"))
                || uses.get::<i64, _>("mine") >= i64::from(c.get::<i32, _>("per_user"))
            {
                return Err(bad("优惠券使用次数已达上限"));
            }
        }
        if category == "first_month" {
            let purchased:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM orders WHERE user_id=$1 AND status='paid' AND (months>0 OR cycle='one_time'))").bind(uid).fetch_one(&mut **tx).await?;
            if purchased {
                return Err(bad("首月优惠仅适用于首次购买套餐"));
            }
        }
        let basis = if category == "first_month" {
            base / i64::from(months)
        } else {
            base
        };
        discount = basis * i64::from(c.get::<i32, _>("discount_bps")) / 10000;
        coupon_id = Some(cid);
        coupon_kind = Some(category);
        coupon_uses_slot = !renewal;
    }
    let at = Utc::now();
    let enabled = kind == "change" && operation_config(tx).await?.proration;
    let available = g
        .as_ref()
        .filter(|_| enabled)
        .map(|g| prorated_at(g, at))
        .unwrap_or(0);
    let credit = available.min(base - discount);
    let proration = if kind == "change" {
        let g = g.as_ref().unwrap();
        let old_name: String = sqlx::query_scalar("SELECT name FROM plans WHERE id=$1")
            .bind(g.get::<i64, _>("plan_id"))
            .fetch_one(&mut **tx)
            .await?;
        json!({"enabled":enabled,"at":at,"source_grant":g.get::<i64,_>("id"),"source_plan":old_name,"basis":credit_basis(g),"remaining_value_cents":remaining_at(g,at),"upload":g.get::<i64,_>("upload"),"download":g.get::<i64,_>("download"),"available_cents":available,"applied_cents":credit,"capped":available>credit})
    } else {
        json!({})
    };
    Ok(Quote {
        base_cents: base,
        discount_cents: discount,
        credit_cents: credit,
        proration,
        amount_cents: base - discount - credit,
        kind: kind.into(),
        months,
        coupon_id,
        coupon_kind,
        coupon_uses_slot,
        coupon_locked,
        expected_grant: g.as_ref().map(|g| g.get("id")),
        plan_name: p.get("name"),
        quota_bytes: p.get("traffic_bytes"),
    })
}
pub async fn preview(State(s): State<App>, h: HeaderMap, Json(b): Json<Buy>) -> Api<Json<Value>> {
    let a = auth::require(&s, &h, true).await?;
    auth::rate(&s, "quote", &a.user.id.to_string(), 60, 60).await?;
    let mut tx = s.db.begin().await?;
    lock(&mut tx).await?;
    let q = quote(&s, &mut tx, a.user.id, &b).await?;
    Ok(Json(json!(q)))
}
pub async fn create(State(s): State<App>, h: HeaderMap, Json(b): Json<Buy>) -> Api<Json<Value>> {
    let a = auth::require(&s, &h, true).await?;
    auth::rate(&s, "orders", &a.user.id.to_string(), 60, 15).await?;
    create_for(s, a.user.id, b, None).await
}
pub async fn admin_create(
    State(s): State<App>,
    h: HeaderMap,
    Path(id): Path<i64>,
    Json(b): Json<Buy>,
) -> Api<Json<Value>> {
    let a = auth::admin(&s, &h, true).await?;
    create_for(s, id, b, Some(a.user.id)).await
}
pub async fn admin_preview(
    State(s): State<App>,
    h: HeaderMap,
    Path(id): Path<i64>,
    Json(b): Json<Buy>,
) -> Api<Json<Value>> {
    auth::admin(&s, &h, true).await?;
    let mut tx = s.db.begin().await?;
    lock(&mut tx).await?;
    let exists: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM users WHERE id=$1 AND enabled AND deleted_at IS NULL)",
    )
    .bind(id)
    .fetch_one(&mut *tx)
    .await?;
    if !exists {
        return Err(bad("用户不存在或已停用"));
    }
    let mut result = json!(quote(&s, &mut tx, id, &b).await?);
    let version: i64 = sqlx::query_scalar("SELECT edit_version FROM users WHERE id=$1")
        .bind(id)
        .fetch_one(&mut *tx)
        .await?;
    result["user_version"] = json!(version);
    Ok(Json(result))
}
async fn create_for(s: App, uid: i64, b: Buy, actor: Option<i64>) -> Api<Json<Value>> {
    let mut tx = s.db.begin().await?;
    lock(&mut tx).await?;
    crate::operations::expire_grants(&s, &mut tx, Some(uid)).await?;
    let o = create_in_transaction(&s, &mut tx, uid, b, actor).await?;
    tx.commit().await?;
    Ok(Json(o))
}
/// Caller holds the billing lock; creation and payment can commit atomically.
pub(crate) async fn create_in_transaction(
    s: &App,
    tx: &mut Tx<'_>,
    uid: i64,
    b: Buy,
    actor: Option<i64>,
) -> Api<Value> {
    let key = b.idempotency.ok_or_else(|| bad("缺少订单请求标识"))?;
    if let Some(old) = sqlx::query_scalar::<_, Value>(
        "SELECT to_jsonb(o) FROM orders o WHERE user_id=$1 AND idempotency=$2",
    )
    .bind(uid)
    .bind(key)
    .fetch_optional(&mut **tx)
    .await?
    {
        if old["plan_id"] != b.plan_id
            || old["cycle"] != b.cycle
            || old["requested_coupon"] != b.coupon.trim().to_uppercase()
            || b.expected_amount_cents
                .is_some_and(|v| old["amount_cents"] != v)
        {
            return Err(bad("请求标识已用于其他订单"));
        }
        return Ok(old);
    }
    let pending: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM orders WHERE user_id=$1 AND status='pending')",
    )
    .bind(uid)
    .fetch_one(&mut **tx)
    .await?;
    if pending {
        return Err(bad("请先支付或取消现有待支付订单"));
    }
    let q = quote(s, tx, uid, &b).await?;
    if b.expected_amount_cents
        .is_some_and(|amount| amount != q.amount_cents)
    {
        return Err(bad("订单金额已变化，请重新选择周期确认"));
    }
    if let Some(version) = b.user_version {
        let actual: i64 = sqlx::query_scalar("SELECT edit_version FROM users WHERE id=$1")
            .bind(uid)
            .fetch_one(&mut **tx)
            .await?;
        if version != actual {
            return Err(bad("用户资料已变化，请重新打开订单分配"));
        }
    }

    let inviter: Option<i64> = sqlx::query_scalar(
        "SELECT inviter_id FROM users WHERE id=$1 AND enabled AND deleted_at IS NULL",
    )
    .bind(uid)
    .fetch_optional(&mut **tx)
    .await?
    .ok_or_else(|| bad("账户已停用"))?;
    let config = security_config(tx).await?;
    let prior: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM orders WHERE user_id=$1 AND status='paid' AND (months>0 OR cycle='one_time') AND amount_cents>0)").bind(uid).fetch_one(&mut **tx).await?;
    let rate: Option<Option<i64>> = if let Some(iid) = inviter {
        sqlx::query_scalar(
            "SELECT commission_bps FROM users WHERE id=$1 AND enabled AND deleted_at IS NULL",
        )
        .bind(iid)
        .fetch_optional(&mut **tx)
        .await?
    } else {
        None
    };
    let commission =
        if (q.months > 0 || b.cycle == "one_time") && !(config.commission_first_only && prior) {
            rate.map(|v| q.amount_cents * v.unwrap_or(config.commission_bps) / 10000)
                .unwrap_or(0)
        } else {
            0
        };
    let number = order_number();
    let o:Value=sqlx::query_scalar("INSERT INTO orders(number,user_id,plan_id,plan_name,kind,cycle,amount_cents,quota_bytes,months,inviter_id,commission_cents,commission_status,idempotency,base_cents,discount_cents,credit_cents,coupon_id,expected_grant,commission_first_only,assigned_by,coupon_kind,coupon_uses_slot,proration_snapshot,requested_coupon) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18,$19,$20,$21,$22,$23,$24) RETURNING to_jsonb(orders)").bind(number).bind(uid).bind(b.plan_id).bind(q.plan_name).bind(q.kind).bind(b.cycle).bind(q.amount_cents).bind(q.quota_bytes).bind(q.months).bind(inviter).bind(commission).bind(if commission>0{"pending"}else{"none"}).bind(key).bind(q.base_cents).bind(q.discount_cents).bind(q.credit_cents).bind(q.coupon_id).bind(q.expected_grant).bind(config.commission_first_only).bind(actor).bind(q.coupon_kind).bind(q.coupon_uses_slot).bind(q.proration).bind(b.coupon.trim().to_uppercase()).fetch_one(&mut **tx).await?;
    if let Some(actor) = actor {
        auth::event(tx, Some(actor), "admin.assign_order", o["id"].as_i64(), "").await?;
    }
    Ok(o)
}
pub async fn ledger(tx: &mut Tx<'_>, uid: i64, delta: i64, kind: &str, order: i64) -> Api<()> {
    crate::metered::flush(tx, uid).await?;
    let after:Option<i64>=sqlx::query_scalar("UPDATE users SET balance_cents=balance_cents+$1,edit_version=edit_version+1 WHERE id=$2 AND balance_cents+$1 BETWEEN 0 AND 100000000000 RETURNING balance_cents").bind(delta).bind(uid).fetch_optional(&mut **tx).await?;
    let after = after.ok_or_else(|| bad("余额不足或余额超出上限"))?;
    sqlx::query("INSERT INTO balance_ledger(user_id,delta_cents,balance_after,kind,order_id) VALUES($1,$2,$3,$4,$5)").bind(uid).bind(delta).bind(after).bind(kind).bind(order).execute(&mut **tx).await?;
    Ok(())
}
pub(crate) async fn applicable(tx: &mut Tx<'_>, o: &PgRow) -> Api<bool> {
    let uid: i64 = o.get("user_id");
    if o.get::<String, _>("kind") == "topup" {
        return Ok(true);
    }
    let Some(plan) = o.get::<Option<i64>, _>("plan_id") else {
        return Ok(false);
    };
    let ok: bool = sqlx::query_scalar(
        "SELECT u.enabled AND p.enabled AND (p.listed OR $3 IN('renew','reset'))
         AND ($3 <> 'renew' OR NOT p.renewals_paused) FROM users u CROSS JOIN plans p WHERE u.id=$1 AND p.id=$2",
    )
    .bind(uid)
    .bind(plan)
    .bind(o.get::<String,_>("kind"))
    .fetch_optional(&mut **tx)
    .await?.unwrap_or(false);
    // Keep the grant locked through validation and fulfillment, including against traffic reports.
    let g = sqlx::query(
        "SELECT * FROM grants WHERE user_id=$1 AND enabled AND expires_at>now() FOR UPDATE",
    )
    .bind(uid)
    .fetch_optional(&mut **tx)
    .await?;
    let gid = g.as_ref().map(|g| g.get::<i64, _>("id"));
    if !ok || gid != o.get::<Option<i64>, _>("expected_grant") {
        return Ok(false);
    }
    // An administrator can switch a grant's billing mode without replacing its ID.
    if o.get::<i32, _>("months") > 0 {
        let extends_current = g.as_ref().is_some_and(|g| {
            g.get::<i64, _>("plan_id") == plan && !g.get::<bool, _>("one_time")
        });
        if extends_current != (o.get::<String, _>("kind") == "renew") {
            return Ok(false);
        }
    }
    let credit = o.get::<i64, _>("credit_cents");
    if credit == 0 {
        return Ok(true);
    }
    let Some(g) = g else {
        return Ok(false);
    };
    let snapshot: Value = o.get("proration_snapshot");
    if snapshot.get("basis").is_some() {
        if snapshot["enabled"] != true || snapshot["basis"] != credit_basis(&g) {
            return Ok(false);
        }
        let Some(at) = snapshot["at"]
            .as_str()
            .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
        else {
            return Ok(false);
        };
        Ok(credit <= prorated_at(&g, at.with_timezone(&Utc)))
    } else {
        // Old orders used whole seconds and two-stage rounding; retain a one-cent tolerance.
        Ok(credit <= prorated_at(&g, o.get("created_at")).saturating_add(1))
    }
}
pub(crate) async fn fulfill(s: &App, tx: &mut Tx<'_>, o: &PgRow) -> Api<()> {
    let uid: i64 = o.get("user_id");
    if o.get::<String, _>("kind") == "topup" {
        ledger(tx, uid, o.get("amount_cents"), "topup", o.get("id")).await?;
        sqlx::query("UPDATE orders SET status='paid',paid_at=now() WHERE id=$1")
            .bind(o.get::<i64, _>("id"))
            .execute(&mut **tx)
            .await?;
        auth::event(tx, Some(uid), "order.topup", Some(o.get("id")), "").await?;
        crate::telegram::purchase(tx, o.get("id")).await?;
        return Ok(());
    }
    crate::metered::flush(tx, uid).await?;
    let plan: i64 = o.get("plan_id");
    let months: i32 = o.get("months");
    let reset = o.get::<String, _>("cycle") == "reset";
    let purchased_one_time = o.get::<String, _>("cycle") == "one_time";
    let g = sqlx::query(
        "SELECT * FROM grants WHERE user_id=$1 AND enabled AND expires_at>now() FOR UPDATE",
    )
    .bind(uid)
    .fetch_optional(&mut **tx)
    .await?;
    let same = g.as_ref().is_some_and(|g| {
        g.get::<i64, _>("plan_id") == plan
            && (reset || g.get::<bool, _>("one_time") == purchased_one_time)
    });
    let one_time =
        purchased_one_time || (reset && g.as_ref().is_some_and(|g| g.get::<bool, _>("one_time")));
    let now = Utc::now();
    let expiry = if reset {
        let g = g.as_ref().ok_or_else(|| bad("没有可重置的套餐"))?;
        if !same || g.get::<DateTime<Utc>, _>("expires_at") <= now {
            return Err(bad("套餐已变更或到期"));
        }
        g.get::<DateTime<Utc>, _>("expires_at")
    } else if one_time {
        never_expires()
    } else {
        let base = g
            .as_ref()
            .filter(|_| same)
            .map(|g| g.get::<DateTime<Utc>, _>("expires_at").max(now))
            .unwrap_or(now);
        base.checked_add_months(Months::new(months as u32))
            .ok_or_else(|| bad("到期时间超出范围"))?
    };
    let coupon_kind: Option<String> = o.get("coupon_kind");
    let recurring: Option<i64> =
        if reset || (same && matches!(coupon_kind.as_deref(), None | Some("renewal"))) {
            g.as_ref().and_then(|g| g.get("coupon_id"))
        } else if matches!(
            coupon_kind.as_deref(),
            Some("recurring" | "renewal_recurring")
        ) {
            o.get("coupon_id")
        } else {
            None
        };
    let credit = if reset && one_time {
        o.get::<i64, _>("amount_cents")
    } else if reset {
        g.as_ref()
            .map(|g| {
                let quota = g.get::<i64, _>("quota_bytes").max(1);
                let unused = (quota - g.get::<i64, _>("upload") - g.get::<i64, _>("download"))
                    .clamp(0, quota);
                (remaining(g) as i128 * unused as i128 / quota as i128) as i64
            })
            .unwrap_or(0)
    } else {
        g.as_ref().filter(|_| same).map(remaining).unwrap_or(0)
            + o.get::<i64, _>("amount_cents")
            + o.get::<i64, _>("credit_cents")
    };
    if same && months > 0 && !one_time {
        let g = g.as_ref().unwrap();
        sqlx::query("UPDATE grants SET expires_at=$1,credit_cents=$2,credit_start=now(),credit_end=$1,coupon_id=$3 WHERE id=$4").bind(expiry).bind(credit).bind(recurring).bind(g.get::<i64,_>("id")).execute(&mut **tx).await?;
    } else {
        sqlx::query("UPDATE grants SET enabled=false WHERE user_id=$1 AND enabled")
            .bind(uid)
            .execute(&mut **tx)
            .await?;
        crate::commerce::ensure_credentials(s, tx, uid).await?;
        let anchor = if reset {
            g.as_ref().unwrap().get("reset_anchor")
        } else {
            now
        };
        let (idx, next) = grant_reset_schedule(tx, one_time, anchor, now).await?;
        sqlx::query("INSERT INTO grants(user_id,plan_id,quota_bytes,expires_at,reset_anchor,reset_index,next_reset_at,credit_cents,credit_start,credit_end,coupon_id,one_time) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$4,$10,$11)").bind(uid).bind(plan).bind(o.get::<i64,_>("quota_bytes")).bind(expiry).bind(anchor).bind(idx).bind(next).bind(credit).bind(now).bind(if reset{g.as_ref().and_then(|g|g.get::<Option<i64>,_>("coupon_id"))}else if one_time{None}else{recurring}).bind(one_time).execute(&mut **tx).await?;
    }
    if one_time {
        disable_one_time_renewal(tx, uid).await?;
    }
    let mut commission: i64 = o.get("commission_cents");
    let id: i64 = o.get("id");
    if commission > 0 {
        let eligible: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM users WHERE id=$1 AND enabled AND deleted_at IS NULL)",
        )
        .bind(o.get::<Option<i64>, _>("inviter_id"))
        .fetch_one(&mut **tx)
        .await?;
        let prior:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM orders WHERE user_id=$1 AND id<>$2 AND status='paid' AND (months>0 OR cycle='one_time') AND amount_cents>0)").bind(uid).bind(id).fetch_one(&mut **tx).await?;
        if !eligible || o.get::<bool, _>("commission_first_only") && prior {
            commission = 0;
        }
        if commission > 0 {
            ledger(tx, o.get("inviter_id"), commission, "commission", id).await?;
        }
        sqlx::query("UPDATE orders SET commission_cents=$1 WHERE id=$2")
            .bind(commission)
            .bind(id)
            .execute(&mut **tx)
            .await?;
    }
    sqlx::query("UPDATE users SET edit_version=edit_version+1 WHERE id=$1")
        .bind(uid)
        .execute(&mut **tx)
        .await?;
    sqlx::query("UPDATE orders SET status='paid',paid_at=now(),commission_status=CASE WHEN commission_cents>0 THEN 'credited' ELSE 'none' END WHERE id=$1").bind(id).execute(&mut **tx).await?;
    auth::event(tx, Some(uid), "order.pay", Some(id), "").await?;
    crate::telegram::purchase(tx, id).await?;
    Ok(())
}
pub async fn pay(State(s): State<App>, h: HeaderMap, Path(id): Path<i64>) -> Api<Json<Value>> {
    let a = auth::require(&s, &h, true).await?;
    let mut tx = s.db.begin().await?;
    lock(&mut tx).await?;
    let o = sqlx::query("SELECT * FROM orders WHERE id=$1 AND user_id=$2 FOR UPDATE")
        .bind(id)
        .bind(a.user.id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(|| bad("订单不存在"))?;
    if o.get::<String, _>("status") == "paid" {
        return Ok(Json(json!({"ok":true})));
    }
    if o.get::<String, _>("status") != "pending"
        || o.get::<DateTime<Utc>, _>("expires_at") <= Utc::now()
        || !applicable(&mut tx, &o).await?
    {
        if o.get::<String, _>("status") == "pending" {
            cancel_with_reason(&mut tx, id, STALE_ORDER).await?;
            tx.commit().await?;
        }
        return Err(bad(STALE_ORDER));
    }
    if o.get::<String, _>("kind") == "topup" {
        return Err(bad("充值订单仅支持第三方支付"));
    }
    let started: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM payment_attempts WHERE order_id=$1)")
            .bind(id)
            .fetch_one(&mut *tx)
            .await?;
    if started {
        return Err(bad("该订单已发起第三方支付，请继续支付或取消订单"));
    }
    ledger(
        &mut tx,
        a.user.id,
        -o.get::<i64, _>("amount_cents"),
        "purchase",
        id,
    )
    .await?;
    sqlx::query("UPDATE orders SET balance_cents=amount_cents WHERE id=$1")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    fulfill(&s, &mut tx, &o).await?;
    tx.commit().await?;
    Ok(Json(json!({"ok":true})))
}
pub async fn cancel_inner(tx: &mut Tx<'_>, id: i64) -> Api<()> {
    let o = sqlx::query("SELECT user_id,status FROM orders WHERE id=$1 FOR UPDATE")
        .bind(id)
        .fetch_one(&mut **tx)
        .await?;
    if o.get::<String, _>("status") == "paid" {
        return Err(bad("已支付订单不能取消"));
    }
    if o.get::<String, _>("status") != "pending" {
        return Ok(());
    }
    let held:Option<i64>=sqlx::query_scalar("UPDATE payment_attempts SET status='cancelled' WHERE order_id=$1 AND status='pending' RETURNING held_cents").bind(id).fetch_optional(&mut **tx).await?;
    if let Some(held) = held
        && held > 0
    {
        ledger(tx, o.get("user_id"), held, "payment_release", id).await?
    }
    sqlx::query("UPDATE orders SET status='cancelled',commission_status=CASE WHEN commission_cents>0 THEN 'cancelled' ELSE 'none' END WHERE id=$1").bind(id).execute(&mut **tx).await?;
    Ok(())
}
pub(crate) async fn cancel_with_reason(tx: &mut Tx<'_>, id: i64, reason: &str) -> Api<()> {
    cancel_inner(tx, id).await?;
    sqlx::query("UPDATE orders SET cancel_reason=$1 WHERE id=$2 AND status='cancelled' AND cancel_reason=''").bind(reason).bind(id).execute(&mut **tx).await?;
    Ok(())
}
pub async fn cancel(State(s): State<App>, h: HeaderMap, Path(id): Path<i64>) -> Api<Json<Value>> {
    let a = auth::require(&s, &h, true).await?;
    let mut tx = s.db.begin().await?;
    lock(&mut tx).await?;
    let own: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM orders WHERE id=$1 AND user_id=$2)")
            .bind(id)
            .bind(a.user.id)
            .fetch_one(&mut *tx)
            .await?;
    if !own {
        return Err(bad("订单不存在"));
    }
    cancel_inner(&mut tx, id).await?;
    tx.commit().await?;
    Ok(Json(json!({"ok":true})))
}
pub async fn expire(s: &App) -> Api<()> {
    let mut tx = s.db.begin().await?;
    lock(&mut tx).await?;
    let ids: Vec<i64> = sqlx::query_scalar(
        "SELECT id FROM orders WHERE status='pending' AND expires_at<=now() ORDER BY id",
    )
    .fetch_all(&mut *tx)
    .await?;
    for id in ids {
        cancel_with_reason(&mut tx, id, "订单支付超时，已退回锁定余额").await?
    }
    tx.commit().await?;
    Ok(())
}
pub async fn methods(State(s): State<App>, h: HeaderMap) -> Api<Json<Value>> {
    let a = auth::require(&s, &h, false).await?;
    let items: Vec<Value> = if a.user.role == "admin" {
        sqlx::query_scalar("SELECT (to_jsonb(m)-'secret')||jsonb_build_object('has_secret',true) FROM payment_methods m ORDER BY id").fetch_all(&s.db).await?
    } else {
        sqlx::query_scalar("SELECT jsonb_build_object('id',id,'name',name,'type',type,'fee_bps',fee_bps) FROM payment_methods WHERE enabled ORDER BY id").fetch_all(&s.db).await?
    };
    Ok(Json(json!({"items":items})))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Method {
    name: String,
    r#type: String,
    gateway: String,
    callback_domain: Option<String>,
    pid: String,
    secret: String,
    enabled: bool,
    #[serde(default)]
    fee_bps: Option<i32>,
    #[serde(default)]
    version: i64,
}
pub async fn save_method(
    State(s): State<App>,
    h: HeaderMap,
    Path(id): Path<i64>,
    Json(mut b): Json<Method>,
) -> Api<Json<Value>> {
    let a = auth::admin(&s, &h, true).await?;
    auth::name(&b.name)?;
    if b.fee_bps.is_some_and(|v| !(0..=10000).contains(&v)) {
        return Err(bad("支付手续费需为 0–100%，最多两位小数"));
    }
    let mut url = url::Url::parse(b.gateway.trim()).map_err(|_| bad("支付网关地址无效"))?;
    if url.scheme() != "https"
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || !b.pid.bytes().all(|v| v.is_ascii_digit())
        || b.pid.is_empty()
        || b.pid.len() > 32
        || b.secret.len() > 256
        || !["alipay", "wxpay"].contains(&b.r#type.as_str())
    {
        return Err(bad(
            "请输入 HTTPS 支付接口、数字商户 ID 和支付宝/微信支付方式",
        ));
    }
    if !url.path().ends_with("submit.php") {
        let path = format!("{}/submit.php", url.path().trim_end_matches('/'));
        url.set_path(&path)
    }
    b.gateway = url.to_string();
    let callback_domain = match b.callback_domain.as_deref().map(str::trim) {
        None => None,
        Some("") => Some(String::new()),
        Some(domain) => Some(crate::domains::normalize(domain)?),
    };
    let mut tx = s.db.begin().await?;
    if id == 0 {
        if b.secret.is_empty() {
            return Err(bad("请输入商户密钥"));
        }
        sqlx::query("INSERT INTO payment_methods(name,type,gateway,pid,secret,enabled,fee_bps,callback_domain) VALUES($1,$2,$3,$4,$5,$6,$7,$8)")
            .bind(b.name).bind(b.r#type).bind(b.gateway).bind(b.pid)
            .bind(secrets::seal(&s, &b.secret)?).bind(b.enabled).bind(b.fee_bps.unwrap_or(0))
            .bind(callback_domain.unwrap_or_default()).execute(&mut *tx).await?;
    } else {
        let old: String = sqlx::query_scalar(
            "SELECT secret FROM payment_methods WHERE id=$1 AND version=$2 FOR UPDATE",
        )
        .bind(id)
        .bind(b.version)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(|| bad("配置已变化，请刷新"))?;
        let secret = if b.secret.is_empty() {
            old
        } else {
            secrets::seal(&s, &b.secret)?
        };
        sqlx::query("UPDATE payment_methods SET name=$1,type=$2,gateway=$3,pid=$4,secret=$5,enabled=$6,fee_bps=COALESCE($8,fee_bps),callback_domain=COALESCE($9,callback_domain),version=version+1 WHERE id=$7")
            .bind(b.name).bind(b.r#type).bind(b.gateway).bind(b.pid).bind(secret)
            .bind(b.enabled).bind(id).bind(b.fee_bps).bind(callback_domain).execute(&mut *tx).await?;
    }
    auth::event(&mut tx, Some(a.user.id), "payment.configure", Some(id), "").await?;
    tx.commit().await?;
    Ok(Json(json!({"ok":true})))
}
pub fn sign(p: &BTreeMap<String, String>, key: &str) -> String {
    use md5::{Digest, Md5};
    let pairs = p
        .iter()
        .filter(|(k, v)| !v.is_empty() && k.as_str() != "sign" && k.as_str() != "sign_type")
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join("&");
    hex::encode(Md5::digest(format!("{pairs}{key}").as_bytes()))
}
fn money(n: i64) -> String {
    format!("{}.{:02}", n / 100, n % 100)
}
fn cents(s: &str) -> Option<i64> {
    let mut p = s.split('.');
    let a = p.next()?;
    let b = p.next().unwrap_or("");
    if a.is_empty()
        || a.len() > 10
        || b.len() > 2
        || p.next().is_some()
        || !a.bytes().chain(b.bytes()).all(|v| v.is_ascii_digit())
    {
        return None;
    }
    Some(
        a.parse::<i64>().ok()?.checked_mul(100)?
            + match b.len() {
                0 => 0,
                1 => b.parse::<i64>().ok()? * 10,
                _ => b.parse().ok()?,
            },
    )
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Checkout {
    method_id: i64,
    use_balance: bool,
    #[serde(default)]
    expected_external_cents: Option<i64>,
}
fn payment_fee(amount: i64, bps: i32) -> i64 {
    // Integer cents and basis points, round half up once per order.
    ((amount as i128 * bps as i128 + 5000) / 10000) as i64
}
fn payment_url(s: &App, o: &PgRow, p: &PgRow) -> Api<String> {
    let c: Value = p.get("config");
    let key = secrets::open(s, c["secret"].as_str().ok_or_else(|| bad("支付配置损坏"))?)?;
    let callback_origin = c["callback_domain"]
        .as_str()
        .filter(|v| !v.is_empty())
        .unwrap_or(&s.origin);
    let mut fields = BTreeMap::new();
    for (k, v) in [
        ("pid", c["pid"].as_str().unwrap().into()),
        ("type", c["type"].as_str().unwrap().into()),
        ("out_trade_no", p.get::<String, _>("external_number")),
        ("notify_url", format!("{callback_origin}/payment/notify")),
        (
            "return_url",
            format!("{}/app/orders?payment=return", s.origin),
        ),
        ("name", o.get::<String, _>("number")),
        ("money", money(p.get("amount_cents"))),
    ] {
        fields.insert(k.into(), v);
    }
    fields.insert("sign".into(), sign(&fields, &key));
    fields.insert("sign_type".into(), "MD5".into());
    let mut url =
        url::Url::parse(c["gateway"].as_str().unwrap()).map_err(|_| bad("支付网关地址无效"))?;
    url.query_pairs_mut().extend_pairs(fields);
    Ok(url.to_string())
}
pub async fn checkout(
    State(s): State<App>,
    h: HeaderMap,
    Path(id): Path<i64>,
    Json(b): Json<Checkout>,
) -> Api<Json<Value>> {
    let a = auth::require(&s, &h, true).await?;
    auth::rate(&s, "checkout", &a.user.id.to_string(), 60, 15).await?;
    let mut tx = s.db.begin().await?;
    lock(&mut tx).await?;
    let o = sqlx::query("SELECT * FROM orders WHERE id=$1 AND user_id=$2 FOR UPDATE")
        .bind(id)
        .bind(a.user.id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(|| bad("订单不存在"))?;
    if o.get::<String, _>("status") != "pending"
        || o.get::<DateTime<Utc>, _>("expires_at") <= Utc::now()
        || !applicable(&mut tx, &o).await?
    {
        if o.get::<String, _>("status") == "pending" {
            cancel_with_reason(&mut tx, id, STALE_ORDER).await?;
            tx.commit().await?;
        }
        return Err(bad(STALE_ORDER));
    }
    if let Some(p) = sqlx::query("SELECT * FROM payment_attempts WHERE order_id=$1")
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?
    {
        if p.get::<String, _>("status") != "pending" {
            return Err(bad("支付已结束"));
        }
        if p.get::<i64, _>("method_id") != b.method_id {
            return Err(bad(
                "订单已锁定原支付方式；请继续原方式，或取消订单后重新选择",
            ));
        }
        let url = payment_url(&s, &o, &p)?;
        return Ok(Json(
            json!({"url":url,"held_cents":p.get::<i64,_>("held_cents"),"external_cents":p.get::<i64,_>("amount_cents"),"fee_cents":p.get::<i64,_>("fee_cents"),"fee_bps":p.get::<i32,_>("fee_bps")}),
        ));
    }
    let balance: i64 = sqlx::query_scalar("SELECT available_balance(u) FROM users u WHERE id=$1 FOR UPDATE")
        .bind(a.user.id)
        .fetch_one(&mut *tx)
        .await?;
    let amount: i64 = o.get("amount_cents");
    let held = if b.use_balance && o.get::<String, _>("kind") != "topup" {
        balance.min(amount)
    } else {
        0
    };
    if held == amount {
        if b.expected_external_cents.is_some_and(|v| v != 0) {
            return Err(bad("支付金额已变化，请刷新后确认"));
        }
        ledger(&mut tx, a.user.id, -amount, "purchase", id).await?;
        sqlx::query("UPDATE orders SET balance_cents=$1 WHERE id=$2")
            .bind(amount)
            .bind(id)
            .execute(&mut *tx)
            .await?;
        fulfill(&s, &mut tx, &o).await?;
        tx.commit().await?;
        return Ok(Json(json!({"paid":true})));
    }
    let c: Value =
        sqlx::query_scalar("SELECT to_jsonb(m) FROM payment_methods m WHERE id=$1 AND enabled")
            .bind(b.method_id)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or_else(|| bad("支付方式已停用"))?;
    let fee_bps = if o.get::<String, _>("kind") == "topup" {
        0
    } else {
        c["fee_bps"].as_i64().unwrap_or(0) as i32
    };
    let fee = payment_fee(amount, fee_bps);
    let external = amount - held + fee;
    if b.expected_external_cents.is_some_and(|v| v != external)
        || (fee > 0 && b.expected_external_cents.is_none())
    {
        return Err(bad("支付金额已变化，请刷新后确认手续费与应付金额"));
    }
    if held > 0 {
        ledger(&mut tx, a.user.id, -held, "payment_hold", id).await?
    }
    let p=sqlx::query("INSERT INTO payment_attempts(id,order_id,method_id,config,amount_cents,held_cents,fee_bps,fee_cents,external_number) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9) RETURNING *").bind(uuid::Uuid::new_v4()).bind(id).bind(b.method_id).bind(c).bind(external).bind(held).bind(fee_bps).bind(fee).bind(format!("{:032}",uuid::Uuid::new_v4().as_u128()%10u128.pow(32))).fetch_one(&mut *tx).await?;
    sqlx::query(
        "UPDATE orders SET balance_cents=$1,external_cents=$2,fee_bps=$4,fee_cents=$5 WHERE id=$3",
    )
    .bind(held)
    .bind(external)
    .bind(id)
    .bind(fee_bps)
    .bind(fee)
    .execute(&mut *tx)
    .await?;
    let url = payment_url(&s, &o, &p)?;
    tx.commit().await?;
    Ok(Json(
        json!({"url":url,"held_cents":held,"external_cents":external,"fee_cents":fee,"fee_bps":fee_bps}),
    ))
}
fn verify_notification(
    s: &App,
    fields: &BTreeMap<String, String>,
    p: &sqlx::postgres::PgRow,
) -> Api<()> {
    let c: Value = p.get("config");
    let signature = sign(
        fields,
        &secrets::open(s, c["secret"].as_str().ok_or_else(|| bad("fail"))?)?,
    );
    let actual = fields.get("sign").ok_or_else(|| bad("fail"))?;
    let equal = actual.len() == signature.len()
        && actual
            .bytes()
            .zip(signature.bytes())
            .fold(0u8, |a, (x, y)| a | (x ^ y))
            == 0;
    if !equal
        || fields.get("sign_type").is_some_and(|v| v != "MD5")
        || fields.get("pid").map(String::as_str) != c["pid"].as_str()
        || !matches!(
            fields.get("type").map(String::as_str),
            Some("alipay" | "wxpay" | "qqpay")
        )
        || p.get::<Option<String>, _>("actual_type")
            .is_some_and(|v| Some(&v) != fields.get("type"))
        || fields.get("trade_status").map(String::as_str) != Some("TRADE_SUCCESS")
        || fields.get("money").and_then(|v| cents(v)) != Some(p.get("amount_cents"))
    {
        return Err(bad("fail"));
    }
    Ok(())
}
pub async fn notify(State(s): State<App>, RawQuery(raw): RawQuery) -> Api<&'static str> {
    let raw = raw.ok_or_else(|| bad("fail"))?;
    if raw.len() > 8192 {
        return Err(bad("fail"));
    }
    let mut fields = BTreeMap::new();
    for (k, v) in url::form_urlencoded::parse(raw.as_bytes()) {
        if fields.insert(k.into_owned(), v.into_owned()).is_some() {
            return Err(bad("fail"));
        }
    }
    let reference = fields
        .get("out_trade_no")
        .filter(|v| !v.is_empty() && v.len() <= 64)
        .ok_or_else(|| bad("fail"))?;
    let reference = if reference.contains('-') {
        uuid::Uuid::parse_str(reference)
            .map_err(|_| bad("fail"))?
            .simple()
            .to_string()
    } else {
        reference.clone()
    };
    // Reject malformed and unauthenticated callbacks before entering the shared
    // accounting transaction. Verify again after locking to avoid stale snapshots.
    for key in ["sign", "pid", "type", "trade_status", "money", "trade_no"] {
        if fields
            .get(key)
            .is_none_or(|v| v.is_empty() || v.len() > 128)
        {
            return Err(bad("fail"));
        }
    }
    if fields["sign"].len() != 32 || !fields["sign"].bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(bad("fail"));
    }
    let snapshot = sqlx::query("SELECT * FROM payment_attempts WHERE external_number=$1")
        .bind(reference)
        .fetch_optional(&s.db)
        .await?
        .ok_or_else(|| bad("fail"))?;
    verify_notification(&s, &fields, &snapshot)?;
    let id: uuid::Uuid = snapshot.get("id");
    let mut tx = s.db.begin().await?;
    sqlx::query("SET LOCAL lock_timeout = '2s'")
        .execute(&mut *tx)
        .await?;
    sqlx::query("SET LOCAL statement_timeout = '5s'")
        .execute(&mut *tx)
        .await?;
    lock(&mut tx).await?;
    let p = sqlx::query("SELECT * FROM payment_attempts WHERE id=$1 FOR UPDATE")
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(|| bad("fail"))?;
    verify_notification(&s, &fields, &p)?;
    let trade = fields
        .get("trade_no")
        .filter(|v| !v.is_empty() && v.len() <= 128)
        .ok_or_else(|| bad("fail"))?;
    let status: String = p.get("status");
    if ["paid", "credited", "review", "refunded"].contains(&status.as_str()) {
        if p.get::<Option<String>, _>("trade_no").as_ref() != Some(trade) {
            return Err(bad("fail"));
        }
        return Ok("success");
    }
    if status == "manual" {
        // Administrator already fulfilled this exact external amount. A verified late callback records the receipt only.
        sqlx::query(
            "UPDATE payment_attempts SET status='paid',trade_no=$1,settled_at=now(),actual_type=$3 WHERE id=$2",
        )
        .bind(trade)
        .bind(id)
        .bind(&fields["type"])
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        return Ok("success");
    }
    let oid: i64 = p.get("order_id");
    let o = sqlx::query("SELECT * FROM orders WHERE id=$1 FOR UPDATE")
        .bind(oid)
        .fetch_one(&mut *tx)
        .await?;
    let uid: i64 = o.get("user_id");
    let deleted: bool =
        sqlx::query_scalar("SELECT deleted_at IS NOT NULL FROM users WHERE id=$1 FOR UPDATE")
            .bind(uid)
            .fetch_one(&mut *tx)
            .await?;
    if deleted {
        cancel_with_reason(&mut tx, oid, STALE_ORDER).await?;
        sqlx::query("UPDATE payment_attempts SET status='review',trade_no=$1,settled_at=now(),actual_type=$2,review_reason='账户已删除，到账款项等待人工退款' WHERE id=$3")
            .bind(trade).bind(&fields["type"]).bind(id).execute(&mut *tx).await?;
        auth::event(&mut tx, None, "payment.review", Some(oid), "").await?;
        tx.commit().await?;
        return Ok("success");
    }
    let current = applicable(&mut tx, &o).await?;
    let reset_ok = if o.get::<String, _>("kind") == "reset" {
        sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS(SELECT 1 FROM grants WHERE id=$1 AND enabled AND expires_at>now())",
        )
        .bind(o.get::<Option<i64>, _>("expected_grant"))
        .fetch_one(&mut *tx)
        .await?
    } else {
        true
    };
    let apply = status == "pending"
        && o.get::<String, _>("status") == "pending"
        && current
        && reset_ok
        && o.get::<DateTime<Utc>, _>("expires_at") > Utc::now();
    if apply {
        fulfill(&s, &mut tx, &o).await?;
    } else {
        cancel_with_reason(&mut tx, oid, STALE_ORDER).await?;
        ledger(
            &mut tx,
            uid,
            p.get("amount_cents"),
            "late_payment_credit",
            oid,
        )
        .await?;
    }
    sqlx::query("UPDATE payment_attempts SET status=$1,trade_no=$2,settled_at=now(),actual_type=$4 WHERE id=$3")
        .bind(if apply { "paid" } else { "credited" })
        .bind(trade)
        .bind(id)
        .bind(&fields["type"])
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok("success")
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Coupon {
    code: String,
    name: String,
    kind: String,
    discount_bps: i32,
    plan_ids: Vec<i64>,
    cycles: Option<Vec<String>>,
    max_uses: i32,
    per_user: i32,
    starts_at: DateTime<Utc>,
    expires_at: DateTime<Utc>,
    enabled: bool,
}
pub async fn coupons(State(s): State<App>, h: HeaderMap) -> Api<Json<Value>> {
    auth::admin(&s, &h, false).await?;
    let items:Vec<Value>=sqlx::query_scalar("SELECT to_jsonb(c)||jsonb_build_object('used',(SELECT count(*) FROM orders WHERE coupon_id=c.id AND status='paid' AND coupon_uses_slot)) FROM coupons c ORDER BY id DESC").fetch_all(&s.db).await?;
    Ok(Json(json!({"items":items})))
}
pub async fn save_coupon(
    State(s): State<App>,
    h: HeaderMap,
    Path(id): Path<i64>,
    Json(mut b): Json<Coupon>,
) -> Api<Json<Value>> {
    let a = auth::admin(&s, &h, true).await?;
    b.code = b.code.trim().to_uppercase();
    auth::name(&b.name)?;
    if b.code.len() < 3
        || b.code.len() > 64
        || !b
            .code
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'-')
        || !["first_month", "recurring", "renewal", "renewal_recurring"].contains(&b.kind.as_str())
        || !(1..=10000).contains(&b.discount_bps)
        || !(1..=1000000).contains(&b.max_uses)
        || !(1..=10000).contains(&b.per_user)
        || b.expires_at <= b.starts_at
        || b.plan_ids.len() > 1000
    {
        return Err(bad("优惠券参数无效"));
    }
    let mut tx = s.db.begin().await?;
    lock(&mut tx).await?;
    let mut cycles = match b.cycles {
        Some(cycles) => cycles,
        None if id == 0 => Vec::new(),
        None => sqlx::query_scalar("SELECT cycles FROM coupons WHERE id=$1")
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or_else(|| bad("优惠券不存在"))?,
    };
    cycles.sort();
    cycles.dedup();
    if cycles.iter().any(|cycle| {
        !matches!(
            cycle.as_str(),
            "monthly" | "quarterly" | "half_yearly" | "yearly" | "one_time"
        )
    }) {
        return Err(bad("优惠券适用周期无效"));
    }
    if b.kind != "recurring" && cycles.iter().any(|cycle| cycle == "one_time") {
        return Err(bad("首月券和续费券仅适用于周期套餐"));
    }
    if b.enabled && !b.plan_ids.is_empty() {
        let offered: Vec<String> = sqlx::query_scalar("SELECT DISTINCT cycle FROM plans CROSS JOIN LATERAL jsonb_object_keys(prices) AS p(cycle) WHERE id=ANY($1) AND NOT deleted AND cycle <> 'reset' AND (cycle <> 'one_time' OR $2 = 'recurring')")
            .bind(&b.plan_ids).bind(&b.kind).fetch_all(&mut *tx).await?;
        if offered.is_empty() || cycles.iter().any(|cycle| !offered.contains(cycle)) {
            return Err(bad("请为所选套餐选择可购买且适用于此券的周期"));
        }
    }
    let duplicate: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM coupons WHERE code=$1 AND id<>$2)")
            .bind(&b.code)
            .bind(id)
            .fetch_one(&mut *tx)
            .await?;
    if duplicate {
        return Err(bad("优惠码已存在"));
    }
    if id == 0 {
        sqlx::query("INSERT INTO coupons(code,name,kind,discount_bps,plan_ids,max_uses,per_user,starts_at,expires_at,enabled,cycles) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11)").bind(b.code).bind(b.name).bind(b.kind).bind(b.discount_bps).bind(b.plan_ids).bind(b.max_uses).bind(b.per_user).bind(b.starts_at).bind(b.expires_at).bind(b.enabled).bind(cycles).execute(&mut *tx).await?;
    } else {
        let changed = sqlx::query("UPDATE coupons SET code=$1,name=$2,kind=$3,discount_bps=$4,plan_ids=$5,max_uses=$6,per_user=$7,starts_at=$8,expires_at=$9,enabled=$10,cycles=$12 WHERE id=$11").bind(b.code).bind(b.name).bind(b.kind).bind(b.discount_bps).bind(b.plan_ids).bind(b.max_uses).bind(b.per_user).bind(b.starts_at).bind(b.expires_at).bind(b.enabled).bind(id).bind(cycles).execute(&mut *tx).await?;
        if changed.rows_affected() == 0 {
            return Err(bad("优惠券不存在"));
        }
    }
    auth::event(&mut tx, Some(a.user.id), "coupon.save", Some(id), "").await?;
    tx.commit().await?;
    Ok(Json(json!({"ok":true})))
}
pub(crate) async fn operation_config(tx: &mut Tx<'_>) -> Api<crate::operations::Config> {
    let v: Value = sqlx::query_scalar("SELECT config FROM operation_settings")
        .fetch_one(&mut **tx)
        .await?;
    serde_json::from_value(v).map_err(|_| bad("运营配置无效"))
}
pub(crate) async fn security_config(tx: &mut Tx<'_>) -> Api<crate::security::Config> {
    let v: Value = sqlx::query_scalar("SELECT config FROM security_settings")
        .fetch_one(&mut **tx)
        .await?;
    serde_json::from_value(v).map_err(|_| bad("安全配置无效"))
}

/// Decimal-only public order references; existing stored numbers remain unchanged.
pub fn order_number() -> String {
    format!(
        "{}{:018}",
        Utc::now().format("%Y%m%d%H%M%S"),
        rand::random::<u64>() % 1_000_000_000_000_000_000
    )
}

/// Internal compatibility sentinel; user-facing expiry is null for one-time grants.
pub fn never_expires() -> DateTime<Utc> {
    DateTime::parse_from_rfc3339("9999-12-31T00:00:00Z")
        .unwrap()
        .with_timezone(&Utc)
}

pub(crate) fn one_time_only(prices: &Value) -> bool {
    prices["one_time"].is_number()
        && !["monthly", "quarterly", "half_yearly", "yearly"]
            .iter()
            .any(|&cycle| prices[cycle].is_number())
}

pub(crate) async fn grant_reset_schedule(
    tx: &mut Tx<'_>,
    one_time: bool,
    anchor: DateTime<Utc>,
    now: DateTime<Utc>,
) -> Api<(i32, DateTime<Utc>)> {
    if one_time {
        return Ok((0, never_expires()));
    }
    Ok(crate::operations::next_reset(
        anchor,
        now,
        &operation_config(tx).await?.reset_mode,
    ))
}

pub(crate) async fn disable_one_time_renewal(tx: &mut Tx<'_>, uid: i64) -> Api<()> {
    sqlx::query("UPDATE auto_renewals SET enabled=false,status='disabled',message='一次性流量套餐无需自动续费',version=version+1 WHERE user_id=$1")
        .bind(uid).execute(&mut **tx).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fees_use_integer_cents_and_round_once() {
        assert_eq!(payment_fee(10000, 350), 350);
        assert_eq!(payment_fee(101, 250), 3);
        assert_eq!(payment_fee(1, 4999), 0);
        assert_eq!(payment_fee(1, 5000), 1);
        assert_eq!(payment_fee(100_000_000, 10000), 100_000_000);
        assert_eq!(payment_fee(0, 350), 0);
    }
    #[test]
    fn proration_boundaries_and_shortened_expiry() {
        let start = DateTime::from_timestamp(1_700_000_000, 0).unwrap();
        let end = start + chrono::Duration::days(30);
        let half = start + chrono::Duration::days(15);
        assert_eq!(time_value(10000, start, end, end, half), 5000);
        assert_eq!(time_value(10000, start, end, half, start), 5000);
        assert_eq!(time_value(10000, start, end, half, half), 0);
        assert_eq!(time_value(10000, start, start, end, start), 0);
        assert_eq!(time_value(0, start, end, end, start), 0);
        assert_eq!(traffic_value(5000, 100, 25, 25), 2500);
        assert_eq!(traffic_value(5000, 100, i64::MAX, 1), 0);
        assert_eq!(traffic_value(5000, 0, 0, 0), 0);
        assert_eq!(traffic_value(i64::MAX, i64::MAX, 0, 0), i64::MAX);
        assert_eq!(time_value(i64::MAX, start, end, end, start), i64::MAX);
    }
    #[test]
    fn money_exact() {
        assert_eq!(cents("1.01"), Some(101));
        assert_eq!(cents("1.001"), None);
        assert_eq!(cents("1e2"), None);
        assert_eq!(cents("-1"), None);
        assert_eq!(cents("0"), Some(0));
    }
    #[test]
    fn signing() {
        let p = BTreeMap::from([
            ("a".into(), "0".into()),
            ("b".into(), "中文&x".into()),
            ("empty".into(), "".into()),
            ("sign".into(), "ignored".into()),
        ]);
        use md5::{Digest, Md5};
        assert_eq!(
            sign(&p, "secret"),
            hex::encode(Md5::digest("a=0&b=中文&xsecret"))
        );
    }
}
