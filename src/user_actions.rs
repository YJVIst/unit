use crate::{Api, App, auth, bad, billing, client_ip, operations, secrets};
use axum::{
    Json,
    extract::{ConnectInfo, Path, Query, State},
    http::HeaderMap,
};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::{Row, postgres::PgRow};
use std::net::SocketAddr;
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Confirm {
    version: i64,
    #[serde(default)]
    email: String,
    grant_id: Option<i64>,
}
async fn lock_user(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    id: i64,
    version: i64,
) -> Api<PgRow> {
    billing::lock(tx).await?;
    let u = sqlx::query("SELECT * FROM users WHERE id=$1 AND deleted_at IS NULL FOR UPDATE")
        .bind(id)
        .fetch_optional(&mut **tx)
        .await?
        .ok_or_else(|| bad("用户不存在或已删除"))?;
    if u.get::<i64, _>("edit_version") != version {
        return Err(bad("用户资料已变化，请关闭窗口后重新操作"));
    }
    Ok(u)
}
async fn exists(s: &App, id: i64) -> Api<()> {
    if !sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS(SELECT 1 FROM users WHERE id=$1 AND deleted_at IS NULL)",
    )
    .bind(id)
    .fetch_one(&s.db)
    .await?
    {
        return Err(bad("用户不存在或已删除"));
    }
    Ok(())
}
pub async fn subscription(
    State(s): State<App>,
    h: HeaderMap,
    Path(id): Path<i64>,
) -> Api<Json<Value>> {
    auth::admin(&s, &h, false).await?;
    exists(&s, id).await?;
    let token: String = sqlx::query_scalar("SELECT token FROM proxy_credentials WHERE user_id=$1")
        .bind(id)
        .fetch_optional(&s.db)
        .await?
        .ok_or_else(|| bad("用户尚未开通订阅，请先分配并完成套餐订单"))?;
    Ok(Json(
        json!({"url":format!("{}/subscribe/{}",crate::domains::link_origin(&s, &s.db).await?,secrets::open(&s,&token)?)}),
    ))
}
pub async fn doh(State(s): State<App>, h: HeaderMap, Path(id): Path<i64>) -> Api<Json<Value>> {
    auth::admin(&s,&h,false).await?;
    exists(&s,id).await?;
    let status=crate::doh_resolver::user_status(&s,id).await?;
    if !status["url"].is_string() {return Err(bad("该用户没有可用的私有 DoH 授权，请检查套餐、冻结状态与解析服务配置"));}
    Ok(Json(json!({"url":status["url"]})))
}
pub async fn rotate(
    State(s): State<App>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    h: HeaderMap,
    Path(id): Path<i64>,
    Json(b): Json<Confirm>,
) -> Api<Json<Value>> {
    let a = auth::admin(&s, &h, true).await?;
    let mut tx = s.db.begin().await?;
    lock_user(&mut tx, id, b.version).await?;
    let token = auth::random_token();
    let result = sqlx::query(
        "UPDATE proxy_credentials SET token=$1,token_hash=$2,password=$3 WHERE user_id=$4",
    )
    .bind(secrets::seal(&s, &token)?)
    .bind(secrets::digest(&token))
    .bind(secrets::seal(&s, &uuid::Uuid::new_v4().to_string())?)
    .bind(id)
    .execute(&mut *tx)
    .await?;
    if result.rows_affected() == 0 {
        return Err(bad("用户尚无订阅凭据"));
    }
    sqlx::query("UPDATE users SET edit_version=edit_version+1 WHERE id=$1")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    auth::event(
        &mut tx,
        Some(a.user.id),
        "admin.subscription_rotate",
        Some(id),
        &client_ip(&s, &h, peer),
    )
    .await?;
    let origin = crate::domains::link_origin(&s, &mut *tx).await?;
    tx.commit().await?;
    Ok(Json(
        json!({"ok":true,"url":format!("{origin}/subscribe/{token}")}),
    ))
}
pub async fn reset_traffic(
    State(s): State<App>,
    h: HeaderMap,
    Path(id): Path<i64>,
    Json(b): Json<Confirm>,
) -> Api<Json<Value>> {
    let a = auth::admin(&s, &h, true).await?;
    let mut tx = s.db.begin().await?;
    lock_user(&mut tx, id, b.version).await?;
    let g = sqlx::query("SELECT * FROM grants WHERE user_id=$1 AND enabled FOR UPDATE")
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(|| bad("没有可重置的套餐"))?;
    let gid: i64 = g.get("id");
    if b.grant_id != Some(gid) {
        return Err(bad("套餐已变化，请重新打开确认窗口"));
    }
    if g.get::<chrono::DateTime<chrono::Utc>, _>("expires_at") <= chrono::Utc::now() {
        return Err(bad("套餐已到期，请先续费"));
    }
    if g.get::<i64, _>("metered_rate") > 0 {
        return Err(bad("按量套餐按实际流量扣款，无需重置"));
    }
    let quota: i64 = g.get("quota_bytes");
    let used = g
        .get::<i64, _>("upload")
        .saturating_add(g.get::<i64, _>("download"));
    let credit = ((billing::remaining(&g) as i128) * (quota - used).clamp(0, quota) as i128
        / quota.max(1) as i128) as i64;
    sqlx::query("UPDATE grants SET enabled=false WHERE id=$1")
        .bind(gid)
        .execute(&mut *tx)
        .await?;
    let next:i64=sqlx::query_scalar("INSERT INTO grants(user_id,plan_id,quota_bytes,expires_at,reset_anchor,reset_index,next_reset_at,credit_cents,credit_start,credit_end,coupon_id,one_time) SELECT user_id,plan_id,quota_bytes,expires_at,reset_anchor,reset_index,next_reset_at,$2,now(),expires_at,coupon_id,one_time FROM grants WHERE id=$1 RETURNING id").bind(gid).bind(credit).fetch_one(&mut *tx).await?;
    sqlx::query("DELETE FROM online_devices WHERE user_id=$1")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("UPDATE users SET edit_version=edit_version+1 WHERE id=$1")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO audit_events(actor_id,action,target_id,ip,details) VALUES($1,'admin.traffic_reset',$2,'',$3)").bind(a.user.id).bind(id).bind(json!({"previous_grant":gid,"new_grant":next,"used_bytes":used})).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(Json(json!({"ok":true,"grant_id":next})))
}
pub async fn delete(
    State(s): State<App>,
    h: HeaderMap,
    Path(id): Path<i64>,
    Json(b): Json<Confirm>,
) -> Api<Json<Value>> {
    let a = auth::admin(&s, &h, true).await?;
    if id == a.user.id {
        return Err(bad("不能删除当前登录账户"));
    }
    let mut tx = s.db.begin().await?;
    let u = lock_user(&mut tx, id, b.version).await?;
    if b.email.trim() != u.get::<String, _>("email") {
        return Err(bad("请输入该用户的完整邮箱确认删除"));
    }
    if u.get::<String,_>("role")=="admin" && !sqlx::query_scalar::<_,bool>("SELECT EXISTS(SELECT 1 FROM users WHERE id<>$1 AND role='admin' AND enabled AND deleted_at IS NULL)").bind(id).fetch_one(&mut *tx).await?{return Err(bad("必须保留至少一位启用的管理员"));}
    let pending:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM orders WHERE user_id=$1 AND status='pending') OR EXISTS(SELECT 1 FROM withdrawals WHERE user_id=$1 AND status='pending')").bind(id).fetch_one(&mut *tx).await?;
    if pending || u.get::<i64, _>("balance_cents") != 0 {
        return Err(bad(
            "请先处理该用户的待支付订单、提现申请及账户余额，再删除用户",
        ));
    }
    sqlx::query("UPDATE users SET enabled=false,deleted_at=now(),name='已删除用户',email='deleted-'||id||'@users.invalid',password_hash='',commission_bps=NULL,inviter_id=NULL,edit_version=edit_version+1 WHERE id=$1").bind(id).execute(&mut *tx).await?;
    sqlx::query("UPDATE users SET inviter_id=NULL,edit_version=edit_version+1 WHERE inviter_id=$1 AND deleted_at IS NULL").bind(id).execute(&mut *tx).await?;
    for q in [
        "DELETE FROM sessions WHERE user_id=$1",
        "DELETE FROM proxy_credentials WHERE user_id=$1",
        "DELETE FROM online_devices WHERE user_id=$1",
        "DELETE FROM invite_codes WHERE owner_id=$1 AND used_by IS NULL",
        "UPDATE grants SET enabled=false WHERE user_id=$1",
    ] {
        sqlx::query(q).bind(id).execute(&mut *tx).await?;
    }
    sqlx::query("INSERT INTO audit_events(actor_id,action,target_id,ip,details) VALUES($1,'admin.user_delete',$2,'',$3)").bind(a.user.id).bind(id).bind(json!({"email":b.email,"history_retained":true})).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(Json(json!({"ok":true})))
}
#[derive(Deserialize)]
pub struct Page {
    page: Option<i64>,
}
pub async fn invitations(
    State(s): State<App>,
    h: HeaderMap,
    Path(id): Path<i64>,
    Query(q): Query<Page>,
) -> Api<Json<Value>> {
    auth::admin(&s, &h, false).await?;
    exists(&s, id).await?;
    let page = q.page.unwrap_or(1).clamp(1, 1000000);
    let total: i64 =
        sqlx::query_scalar("SELECT count(*) FROM users WHERE inviter_id=$1 AND deleted_at IS NULL")
            .bind(id)
            .fetch_one(&s.db)
            .await?;
    let items:Vec<Value>=sqlx::query_scalar("SELECT jsonb_build_object('id',u.id,'name',u.name,'email',u.email,'created_at',u.created_at,'paid_cents',(SELECT COALESCE(sum(amount_cents),0) FROM orders WHERE user_id=u.id AND months>0 AND status='paid'),'commission_cents',(SELECT COALESCE(sum(commission_cents),0) FROM orders WHERE user_id=u.id AND inviter_id=$1 AND commission_status='credited')) FROM users u WHERE inviter_id=$1 AND deleted_at IS NULL ORDER BY id DESC LIMIT 20 OFFSET $2").bind(id).bind((page-1)*20).fetch_all(&s.db).await?;
    Ok(Json(
        json!({"items":items,"total":total,"page":page,"page_size":20}),
    ))
}
pub async fn traffic(
    State(s): State<App>,
    h: HeaderMap,
    Path(id): Path<i64>,
    Query(q): Query<operations::Month>,
) -> Api<Json<Value>> {
    auth::admin(&s, &h, false).await?;
    exists(&s, id).await?;
    operations::traffic_for(&s, id, q).await
}
