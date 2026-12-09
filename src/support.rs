//! Deliberately separate, least-privilege support APIs. Never expose credential-bearing rows.
use crate::{Api, App, auth, bad};
use axum::{
    Json,
    extract::{Path, Query, State},
    http::HeaderMap,
};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::Row;

pub(crate) const CUSTOMER_TICKET: &str = "u.role='user' AND u.deleted_at IS NULL AND NOT EXISTS(SELECT 1 FROM withdrawals w WHERE w.ticket_id=t.id)";
#[derive(Deserialize, Default)]
pub struct Page {
    page: Option<i64>,
    page_size: Option<i64>,
    q: Option<String>,
    status: Option<String>,
}
fn paging(q: &Page, total: i64) -> Api<(i64, i64)> {
    let size = crate::api::page_size(q.page_size, 20)?;
    Ok((
        q.page
            .unwrap_or(1)
            .clamp(1, ((total + size - 1) / size).max(1)),
        size,
    ))
}
pub async fn overview(State(s): State<App>, h: HeaderMap) -> Api<Json<Value>> {
    auth::support(&s, &h, false).await?;
    let counts:Value=sqlx::query_scalar(&format!("SELECT jsonb_build_object('pending',count(*) FILTER(WHERE t.status='open'),'answered',count(*) FILTER(WHERE t.status='answered'),'closed',count(*) FILTER(WHERE t.status='closed')) FROM tickets t JOIN users u ON u.id=t.user_id WHERE {CUSTOMER_TICKET}")).fetch_one(&s.db).await?;
    Ok(Json(counts))
}
pub async fn search_users(
    State(s): State<App>,
    h: HeaderMap,
    Query(mut q): Query<Page>,
    Json(search): Json<crate::api::UserSearch>,
) -> Api<Json<Value>> {
    auth::support(&s, &h, true).await?;
    let (keyword, token_hash) = search.filters(&s).await?;
    q.q = Some(keyword);
    list_users(&s, q, token_hash).await
}
pub async fn users(State(s): State<App>, h: HeaderMap, Query(q): Query<Page>) -> Api<Json<Value>> {
    auth::support(&s, &h, false).await?;
    list_users(&s, q, None).await
}
async fn list_users(s: &App, q: Page, token_hash: Option<Vec<u8>>) -> Api<Json<Value>> {
    let keyword = q.q.as_deref().unwrap_or("").trim();
    if keyword.len() > 254 {
        return Err(bad("搜索内容过长"));
    }
    let filter = "u.role='user' AND u.deleted_at IS NULL AND ($2::bytea IS NULL OR u.id=(SELECT user_id FROM proxy_credentials WHERE token_hash=$2)) AND ($1='' OR strpos(lower(u.email),lower($1))>0 OR strpos(lower(u.name),lower($1))>0)";
    let total: i64 = sqlx::query_scalar(&format!("SELECT count(*) FROM users u WHERE {filter}"))
        .bind(keyword)
        .bind(token_hash.as_deref())
        .fetch_one(&s.db)
        .await?;
    let (page, size) = paging(&q, total)?;
    let items:Vec<Value>=sqlx::query_scalar(&format!("SELECT jsonb_build_object('id',u.id,'email',u.email,'name',u.name,'enabled',u.enabled,'subscription_frozen',u.subscription_frozen,'created_at',u.created_at) FROM users u WHERE {filter} ORDER BY u.id DESC LIMIT $3 OFFSET $4")).bind(keyword).bind(token_hash).bind(size).bind((page-1)*size).fetch_all(&s.db).await?;
    Ok(Json(
        json!({"items":items,"total":total,"page":page,"page_size":size}),
    ))
}
pub async fn user(State(s): State<App>, h: HeaderMap, Path(id): Path<i64>) -> Api<Json<Value>> {
    let a = auth::support(&s, &h, false).await?;
    let row:Value=sqlx::query_scalar("SELECT jsonb_build_object('id',u.id,'email',u.email,'name',u.name,'enabled',u.enabled,'subscription_frozen',u.subscription_frozen,'created_at',u.created_at,'grant',(SELECT jsonb_build_object('plan_name',p.name,'quota_bytes',g.quota_bytes,'upload',g.upload,'download',g.download,'expires_at',CASE WHEN g.one_time THEN NULL ELSE g.expires_at END,'one_time',g.one_time,'metered_rate',g.metered_rate) FROM grants g JOIN plans p ON p.id=g.plan_id WHERE g.user_id=u.id AND g.enabled AND (g.one_time OR g.expires_at>now()))) FROM users u WHERE u.id=$1 AND u.role='user' AND u.deleted_at IS NULL").bind(id).fetch_optional(&s.db).await?.ok_or_else(||bad("用户不存在"))?;
    let orders:Vec<Value>=sqlx::query_scalar("SELECT jsonb_build_object('id',id,'number',number,'plan_name',plan_name,'kind',kind,'cycle',cycle,'amount_cents',amount_cents,'fee_cents',fee_cents,'status',status,'created_at',created_at,'paid_at',paid_at) FROM orders WHERE user_id=$1 ORDER BY id DESC LIMIT 20").bind(id).fetch_all(&s.db).await?;
    let mut tx = s.db.begin().await?;
    auth::event(&mut tx, Some(a.user.id), "support.user.view", Some(id), "").await?;
    tx.commit().await?;
    Ok(Json(json!({"user":row,"orders":orders})))
}
pub async fn tickets(
    State(s): State<App>,
    h: HeaderMap,
    Query(q): Query<Page>,
) -> Api<Json<Value>> {
    auth::support(&s, &h, false).await?;
    let status = q.status.as_deref().unwrap_or("processing");
    if !["all", "processing", "closed"].contains(&status) {
        return Err(bad("工单筛选无效"));
    }
    let counts:Value=sqlx::query_scalar(&format!("SELECT jsonb_build_object('all',count(*),'processing',count(*) FILTER(WHERE t.status<>'closed'),'closed',count(*) FILTER(WHERE t.status='closed')) FROM tickets t JOIN users u ON u.id=t.user_id WHERE {CUSTOMER_TICKET}")).fetch_one(&s.db).await?;
    let total = counts[status].as_i64().unwrap_or(0);
    let (page, size) = paging(&q, total)?;
    let items:Vec<Value>=sqlx::query_scalar(&format!("SELECT jsonb_build_object('id',t.id,'user_id',t.user_id,'subject',t.subject,'status',t.status,'priority',t.priority,'created_at',t.created_at,'updated_at',t.updated_at,'email',u.email) FROM tickets t JOIN users u ON u.id=t.user_id WHERE {CUSTOMER_TICKET} AND ($1='all' OR ($1='processing' AND t.status<>'closed') OR ($1='closed' AND t.status='closed')) ORDER BY t.priority DESC,t.updated_at DESC,t.id DESC LIMIT $2 OFFSET $3")).bind(status).bind(size).bind((page-1)*size).fetch_all(&s.db).await?;
    Ok(Json(
        json!({"items":items,"counts":counts,"total":total,"page":page,"page_size":size,"can_create":false}),
    ))
}
#[derive(Deserialize, Default)]
pub struct Thread {
    before: Option<i64>,
}
pub async fn ticket(
    State(s): State<App>,
    h: HeaderMap,
    Path(id): Path<i64>,
    Query(q): Query<Thread>,
) -> Api<Json<Value>> {
    let a = auth::support(&s, &h, false).await?;
    let row:Value=sqlx::query_scalar(&format!("SELECT jsonb_build_object('id',t.id,'user_id',t.user_id,'subject',t.subject,'status',t.status,'priority',t.priority,'created_at',t.created_at,'updated_at',t.updated_at) FROM tickets t JOIN users u ON u.id=t.user_id WHERE t.id=$1 AND {CUSTOMER_TICKET}")).bind(id).fetch_optional(&s.db).await?.ok_or_else(||bad("工单不存在或需管理员处理"))?;
    let mut messages:Vec<Value>=sqlx::query_scalar("SELECT jsonb_build_object('id',m.id,'user_id',m.user_id,'body',m.body,'created_at',m.created_at,'name',u.name,'role',u.role,'has_image',EXISTS(SELECT 1 FROM ticket_images i WHERE i.message_id=m.id)) FROM ticket_messages m JOIN users u ON u.id=m.user_id WHERE m.ticket_id=$1 AND ($2::bigint IS NULL OR m.id<$2) ORDER BY m.id DESC LIMIT 101").bind(id).bind(q.before).fetch_all(&s.db).await?;
    let more = messages.len() > 100;
    messages.truncate(100);
    messages.reverse();
    Ok(Json(
        json!({"ticket":row,"messages":messages,"viewer_id":a.user.id,"has_earlier":more}),
    ))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Reply {
    body: String,
    image: Option<String>,
    #[serde(default)]
    close: bool,
}
pub async fn reply(
    State(s): State<App>,
    h: HeaderMap,
    Path(id): Path<i64>,
    request: axum::extract::Request,
) -> Api<Json<Value>> {
    let a = auth::support(&s, &h, true).await?;
    auth::rate(&s, "support-reply", &a.user.id.to_string(), 3600, 600).await?;
    let b: Reply = crate::ticket_images::input(request, &s).await?;
    let has_content = !b.body.trim().is_empty() || b.image.is_some();
    if b.image.is_some() {
        crate::ticket_images::check_rate(&s, a.user.id, &a.user.role).await?;
    }
    if b.body.len() > 8000 || (!b.close && !has_content) {
        return Err(bad("请填写有效的工单内容（最多 8000 字节）"));
    }
    let mut tx = s.db.begin().await?;
    // Serialize role revocation with staff writes; no stale permission across the transaction.
    let allowed = sqlx::query("SELECT role,enabled FROM users WHERE id=$1 FOR SHARE")
        .bind(a.user.id)
        .fetch_one(&mut *tx)
        .await?;
    if !allowed.get::<bool, _>("enabled")
        || !matches!(
            allowed.get::<String, _>("role").as_str(),
            "admin" | "support"
        )
    {
        return Err(crate::Error(
            axum::http::StatusCode::FORBIDDEN,
            "客服权限已撤销".into(),
        ));
    }
    let status:String=sqlx::query_scalar(&format!("SELECT t.status FROM tickets t JOIN users u ON u.id=t.user_id WHERE t.id=$1 AND {CUSTOMER_TICKET} FOR UPDATE OF t")).bind(id).fetch_optional(&mut *tx).await?.ok_or_else(||bad("工单不存在或需管理员处理"))?;
    if status == "closed" {
        return Err(bad("工单已关闭"));
    }
    if has_content {
        let mid: i64 = sqlx::query_scalar(
            "INSERT INTO ticket_messages(ticket_id,user_id,body) VALUES($1,$2,$3) RETURNING id",
        )
        .bind(id)
        .bind(a.user.id)
        .bind(b.body.trim())
        .fetch_one(&mut *tx)
        .await?;
        crate::ticket_images::store(&mut tx, id, mid, b.image).await?;
        crate::telegram::ticket_message(&mut tx, mid).await?;
        crate::mail::ticket_reply(&s, &mut tx, mid).await?;
    }
    sqlx::query("UPDATE tickets SET status=$1,updated_at=now() WHERE id=$2")
        .bind(if b.close { "closed" } else { "answered" })
        .bind(id)
        .execute(&mut *tx)
        .await?;
    auth::event(
        &mut tx,
        Some(a.user.id),
        if b.close {
            "support.ticket.close"
        } else {
            "support.ticket.reply"
        },
        Some(id),
        "",
    )
    .await?;
    tx.commit().await?;
    Ok(Json(json!({"id":id})))
}
