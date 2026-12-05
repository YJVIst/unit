use crate::{Api, App, auth, bad, billing};
use axum::{
    Json,
    extract::{Path, State},
    http::HeaderMap,
};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::Row;
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Topup {
    amount_cents: i64,
    idempotency: uuid::Uuid,
}
pub async fn topup(State(s): State<App>, h: HeaderMap, Json(b): Json<Topup>) -> Api<Json<Value>> {
    let a = auth::require(&s, &h, true).await?;
    if !(300..=10000000).contains(&b.amount_cents) {
        return Err(bad("充值金额须为 3–100000 元"));
    }
    auth::rate(&s, "topup", &a.user.id.to_string(), 60, 15).await?;
    let mut tx = s.db.begin().await?;
    billing::lock(&mut tx).await?;
    if let Some(o) = sqlx::query_scalar::<_, Value>(
        "SELECT to_jsonb(o) FROM orders o WHERE user_id=$1 AND idempotency=$2",
    )
    .bind(a.user.id)
    .bind(b.idempotency)
    .fetch_optional(&mut *tx)
    .await?
    {
        if o["kind"] != "topup" || o["amount_cents"] != b.amount_cents {
            return Err(bad("请求标识已用于其他订单"));
        }
        return Ok(Json(o));
    }
    let pending: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM orders WHERE user_id=$1 AND status='pending')",
    )
    .bind(a.user.id)
    .fetch_one(&mut *tx)
    .await?;
    if pending {
        return Err(bad("请先支付或取消现有待支付订单"));
    }
    let number = billing::order_number();
    let o:Value=sqlx::query_scalar("INSERT INTO orders(number,user_id,plan_name,kind,cycle,amount_cents,base_cents,quota_bytes,months,idempotency) VALUES($1,$2,'余额充值','topup','once',$3,$3,0,0,$4) RETURNING to_jsonb(orders)").bind(number).bind(a.user.id).bind(b.amount_cents).bind(b.idempotency).fetch_one(&mut *tx).await?;
    tx.commit().await?;
    Ok(Json(o))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Withdraw {
    method: String,
    destination: String,
    #[serde(default)]
    chain: String,
    expected_cents: i64,
    idempotency: uuid::Uuid,
}
fn validate_destination(method: &str, destination: &str, chain: &str) -> bool {
    match method {
        "alipay" => {
            chain.is_empty()
                && (6..=20).contains(&destination.len())
                && destination
                    .trim_start_matches('+')
                    .bytes()
                    .all(|b| b.is_ascii_digit())
        }
        "usdt" => match chain {
            "TRC20" => {
                destination.len() == 34
                    && destination.starts_with('T')
                    && destination.bytes().all(|b| {
                        b"123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz".contains(&b)
                    })
            }
            "ERC20" | "BEP20" => {
                destination.len() == 42
                    && destination.starts_with("0x")
                    && destination[2..].bytes().all(|b| b.is_ascii_hexdigit())
            }
            _ => false,
        },
        _ => false,
    }
}
pub async fn withdraw(
    State(s): State<App>,
    h: HeaderMap,
    Json(mut b): Json<Withdraw>,
) -> Api<Json<Value>> {
    let a = auth::require(&s, &h, true).await?;
    b.destination = b.destination.trim().to_string();
    b.chain = b.chain.trim().to_uppercase();
    if !validate_destination(&b.method, &b.destination, &b.chain) {
        return Err(bad("收款手机号或 USDT 地址/交易链格式无效"));
    }
    let mut tx = s.db.begin().await?;
    billing::lock(&mut tx).await?;
    if let Some(w) = sqlx::query_scalar::<_, Value>(
        "SELECT to_jsonb(w)-'idempotency' FROM withdrawals w WHERE user_id=$1 AND idempotency=$2",
    )
    .bind(a.user.id)
    .bind(b.idempotency)
    .fetch_optional(&mut *tx)
    .await?
    {
        if w["method"] != b.method
            || w["destination"] != b.destination
            || w["chain"] != b.chain
            || w["amount_cents"] != b.expected_cents
        {
            return Err(bad("请求标识已用于其他提现"));
        }
        return Ok(Json(w));
    }
    let c = billing::security_config(&mut tx).await?;
    if !c.withdrawal_enabled || !c.withdrawal_methods.contains(&b.method) {
        return Err(bad("此提现方式尚未开放"));
    }
    crate::metered::flush(&mut tx, a.user.id).await?;
    let balance: i64 =
        sqlx::query_scalar("SELECT balance_cents FROM users WHERE id=$1 AND enabled FOR UPDATE")
            .bind(a.user.id)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or_else(|| bad("账户已停用"))?;
    if balance <= 0 {
        return Err(bad("没有可提现余额"));
    }
    if balance != b.expected_cents {
        return Err(bad("余额已变化，请刷新并重新确认提现金额"));
    }
    let tid: i64 = sqlx::query_scalar(
        "INSERT INTO tickets(user_id,subject) VALUES($1,'余额提现申请') RETURNING id",
    )
    .bind(a.user.id)
    .fetch_one(&mut *tx)
    .await?;
    let w:Value=sqlx::query_scalar("INSERT INTO withdrawals(user_id,ticket_id,amount_cents,method,destination,chain,idempotency) VALUES($1,$2,$3,$4,$5,$6,$7) RETURNING to_jsonb(withdrawals)-'idempotency'").bind(a.user.id).bind(tid).bind(balance).bind(&b.method).bind(&b.destination).bind(&b.chain).bind(b.idempotency).fetch_one(&mut *tx).await?;
    sqlx::query("UPDATE users SET balance_cents=0,edit_version=edit_version+1 WHERE id=$1")
        .bind(a.user.id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO balance_ledger(user_id,delta_cents,balance_after,kind,withdrawal_id) VALUES($1,$2,0,'withdrawal_hold',$3)").bind(a.user.id).bind(-balance).bind(w["id"].as_i64()).execute(&mut *tx).await?;
    let message = format!(
        "提现金额：{}.{:02} 元（CNY）\n方式：{}\n收款信息：{}\n交易链：{}\n余额已转入待审核提现。USDT 的实际兑换金额与汇率由管理员核对后在工单确认。",
        balance / 100,
        balance % 100,
        b.method,
        b.destination,
        b.chain
    );
    let message_id: i64 = sqlx::query_scalar(
        "INSERT INTO ticket_messages(ticket_id,user_id,body) VALUES($1,$2,$3) RETURNING id",
    )
    .bind(tid)
    .bind(a.user.id)
    .bind(message)
    .fetch_one(&mut *tx)
    .await?;
    crate::telegram::ticket_message(&mut tx, message_id).await?;
    auth::event(
        &mut tx,
        Some(a.user.id),
        "withdrawal.create",
        w["id"].as_i64(),
        "",
    )
    .await?;
    tx.commit().await?;
    Ok(Json(w))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Decision {
    status: String,
    reason: String,
    #[serde(default)]
    reference: String,
}
pub async fn settle_withdrawal(
    State(s): State<App>,
    h: HeaderMap,
    Path(id): Path<i64>,
    Json(b): Json<Decision>,
) -> Api<Json<Value>> {
    let a = auth::admin(&s, &h, true).await?;
    if !["paid", "rejected"].contains(&b.status.as_str())
        || b.reason.trim().len() < 3
        || b.reason.len() > 2000
        || b.reference.len() > 200
        || b.status == "paid" && b.reference.trim().is_empty()
    {
        return Err(bad("请填写处理说明；确认打款还须填写交易凭证"));
    }
    let mut tx = s.db.begin().await?;
    billing::lock(&mut tx).await?;
    let w = sqlx::query("SELECT * FROM withdrawals WHERE id=$1 FOR UPDATE")
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(|| bad("提现不存在"))?;
    let status: String = w.get("status");
    if status == b.status {
        return Ok(Json(json!({"ok":true})));
    }
    if status != "pending" {
        return Err(bad("提现已经处理，不能重复变更"));
    }
    let uid: i64 = w.get("user_id");
    let tid: i64 = w.get("ticket_id");
    if b.status == "rejected" {
        crate::metered::flush(&mut tx, uid).await?;
        let amount: i64 = w.get("amount_cents");
        let after:i64=sqlx::query_scalar("UPDATE users SET balance_cents=balance_cents+$1,edit_version=edit_version+1 WHERE id=$2 RETURNING balance_cents").bind(amount).bind(uid).fetch_one(&mut *tx).await?;
        sqlx::query("INSERT INTO balance_ledger(user_id,delta_cents,balance_after,kind,withdrawal_id,actor_id) VALUES($1,$2,$3,'withdrawal_return',$4,$5)").bind(uid).bind(amount).bind(after).bind(id).bind(a.user.id).execute(&mut *tx).await?;
    }
    sqlx::query("UPDATE withdrawals SET status=$1,reference=$2,reason=$3,actor_id=$4,settled_at=now() WHERE id=$5").bind(&b.status).bind(&b.reference).bind(&b.reason).bind(a.user.id).bind(id).execute(&mut *tx).await?;
    sqlx::query("UPDATE tickets SET status='closed',updated_at=now() WHERE id=$1")
        .bind(tid)
        .execute(&mut *tx)
        .await?;
    let message_id: i64 = sqlx::query_scalar(
        "INSERT INTO ticket_messages(ticket_id,user_id,body) VALUES($1,$2,$3) RETURNING id",
    )
    .bind(tid)
    .bind(a.user.id)
    .bind(format!(
        "{}\n{}\n凭证：{}",
        if b.status == "paid" {
            "管理员已确认打款"
        } else {
            "提现已驳回，金额退回余额"
        },
        b.reason,
        b.reference
    ))
    .fetch_one(&mut *tx)
    .await?;
    crate::mail::ticket_reply(&s, &mut tx, message_id).await?;
    crate::telegram::ticket_message(&mut tx, message_id).await?;
    auth::event(&mut tx, Some(a.user.id), "withdrawal.settle", Some(id), "").await?;
    tx.commit().await?;
    Ok(Json(json!({"ok":true})))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settlement {
    status: String,
    reason: String,
    #[serde(default)]
    reference: String,
    external_cents: i64,
}
pub async fn settle_order(
    State(s): State<App>,
    h: HeaderMap,
    Path(id): Path<i64>,
    Json(b): Json<Settlement>,
) -> Api<Json<Value>> {
    let a = auth::admin(&s, &h, true).await?;
    if !["paid", "cancelled"].contains(&b.status.as_str())
        || b.reason.trim().len() < 3
        || b.reason.len() > 2000
        || b.reference.len() > 200
        || b.status == "paid" && b.reference.trim().is_empty()
    {
        return Err(bad("请填写处理原因与收款凭证"));
    }
    let mut tx = s.db.begin().await?;
    billing::lock(&mut tx).await?;
    let o = sqlx::query("SELECT * FROM orders WHERE id=$1 FOR UPDATE")
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(|| bad("订单不存在"))?;
    let status: String = o.get("status");
    if status == b.status {
        return Ok(Json(json!({"ok":true})));
    }
    if status != "pending" {
        return Err(bad("已结算或取消的订单不能手工重开"));
    }
    if b.status == "cancelled" {
        billing::cancel_inner(&mut tx, id).await?;
    } else {
        if o.get::<chrono::DateTime<chrono::Utc>, _>("expires_at") <= chrono::Utc::now()
            || !billing::applicable(&mut tx, &o).await?
        {
            billing::cancel_with_reason(
                &mut tx,
                id,
                "套餐、折抵金额或订单有效期已变化，订单已取消",
            )
            .await?;
            tx.commit().await?;
            return Err(bad(
                "订单已失效并取消，请核对实际到账后重新处理，不能继续开通此订单",
            ));
        }
        let held: Option<i64> = sqlx::query_scalar(
            "SELECT held_cents FROM payment_attempts WHERE order_id=$1 AND status='pending'",
        )
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?;
        let external =
            o.get::<i64, _>("amount_cents") + o.get::<i64, _>("fee_cents") - held.unwrap_or(0);
        if b.external_cents != external {
            return Err(bad("确认的外部收款金额与订单剩余应付不一致"));
        }
        sqlx::query("INSERT INTO manual_settlements(order_id,actor_id,amount_cents,reference,reason) VALUES($1,$2,$3,$4,$5)").bind(id).bind(a.user.id).bind(external).bind(&b.reference).bind(&b.reason).execute(&mut *tx).await?;
        sqlx::query(
            "UPDATE payment_attempts SET status='manual' WHERE order_id=$1 AND status='pending'",
        )
        .bind(id)
        .execute(&mut *tx)
        .await?;
        sqlx::query("UPDATE orders SET external_cents=$1 WHERE id=$2")
            .bind(external)
            .bind(id)
            .execute(&mut *tx)
            .await?;
        billing::fulfill(&s, &mut tx, &o).await?;
    }
    sqlx::query(
        "INSERT INTO audit_events(actor_id,action,target_id,ip,details) VALUES($1,$2,$3,'',$4)",
    )
    .bind(a.user.id)
    .bind(format!("order.manual.{}", b.status))
    .bind(id)
    .bind(json!({"reason":b.reason,"reference":b.reference,"external_cents":b.external_cents}))
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Json(json!({"ok":true})))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn withdrawal_addresses() {
        assert!(validate_destination("alipay", "13800138000", ""));
        assert!(!validate_destination("alipay", "abc", ""));
        assert!(validate_destination(
            "usdt",
            "T111111111111111111111111111111111",
            "TRC20"
        ));
        assert!(!validate_destination("usdt", "T111", "TRC20"));
        assert!(validate_destination(
            "usdt",
            "0x1111111111111111111111111111111111111111",
            "ERC20"
        ));
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RefundReview {
    reference: String,
}
/// Records an already completed external refund; never sends money to a provider.
pub async fn resolve_payment(
    State(s): State<App>,
    h: HeaderMap,
    Path(id): Path<i64>,
    Json(b): Json<RefundReview>,
) -> Api<Json<Value>> {
    let a = auth::admin(&s, &h, true).await?;
    let reference = b.reference.trim();
    if reference.len() < 3 || reference.len() > 200 || reference.chars().any(char::is_control) {
        return Err(bad("请填写有效的退款凭证或商户退款流水号（3–200 字节）"));
    }
    let mut tx = s.db.begin().await?;
    billing::lock(&mut tx).await?;
    let p = sqlx::query(
        "SELECT status,refund_reference FROM payment_attempts WHERE order_id=$1 FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| bad("支付记录不存在"))?;
    if p.get::<String, _>("status") == "refunded"
        && p.get::<String, _>("refund_reference") == reference
    {
        return Ok(Json(json!({"ok":true})));
    }
    if p.get::<String, _>("status") != "review" {
        return Err(bad("该收款已处理或无需人工退款"));
    }
    sqlx::query("UPDATE payment_attempts SET status='refunded',refund_reference=$2,resolved_by=$3,resolved_at=now() WHERE order_id=$1")
        .bind(id).bind(reference).bind(a.user.id).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO audit_events(actor_id,action,target_id,ip,details) VALUES($1,'payment.refund_confirm',$2,'',$3)")
        .bind(a.user.id).bind(id).bind(json!({"reference":reference})).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(Json(json!({"ok":true})))
}
