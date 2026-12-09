use crate::{
    Api, App, Error,
    auth::{self, User},
    bad, client_ip,
};
use axum::{
    Json,
    extract::{ConnectInfo, Path, Query, State},
    http::{HeaderMap, StatusCode},
};
use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{FromRow, Row};
use std::net::SocketAddr;

#[derive(Serialize, Deserialize, FromRow)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    site_name: String,
    registration_open: bool,
    announcement: String,
    version: i64,
    #[serde(default)]
    tos_enabled: bool,
    #[serde(default)]
    tos_url: String,
}
pub async fn health(State(s): State<App>) -> Api<Json<Value>> {
    sqlx::query("SELECT 1").execute(&s.db).await?;
    Ok(Json(json!({"status":"ok"})))
}
pub async fn public(State(s): State<App>) -> Api<Json<Value>> {
    let v = sqlx::query_as::<_, Settings>(
        "SELECT site_name,registration_open,announcement,version,tos_enabled,tos_url FROM site_settings",
    )
    .fetch_one(&s.db)
    .await?;
    let appearance = crate::operations::load(&s).await?;
    Ok(Json(
        json!({"site_name":v.site_name,"registration_open":v.registration_open,"tos_enabled":v.tos_enabled,"tos_url":v.tos_url,"security":crate::security::public(&s).await?,"appearance":{"theme":appearance.theme,"icon":appearance.icon}}),
    ))
}
pub async fn member_site(State(s): State<App>, h: HeaderMap) -> Api<Json<Value>> {
    auth::require(&s, &h, false).await?;
    let announcement: String = sqlx::query_scalar("SELECT announcement FROM site_settings")
        .fetch_one(&s.db)
        .await?;
    Ok(Json(json!({"announcement":announcement})))
}
pub async fn settings(State(s): State<App>, h: HeaderMap) -> Api<Json<Settings>> {
    auth::admin(&s, &h, false).await?;
    Ok(Json(
        sqlx::query_as(
            "SELECT site_name,registration_open,announcement,version,tos_enabled,tos_url FROM site_settings",
        )
        .fetch_one(&s.db)
        .await?,
    ))
}
pub async fn save_settings(
    State(s): State<App>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    h: HeaderMap,
    Json(mut body): Json<Settings>,
) -> Api<Json<Settings>> {
    let a = auth::admin(&s, &h, true).await?;
    body.tos_url = crate::terms::validate_url(&body.tos_url)?;
    body.site_name = auth::name(&body.site_name)?;
    if body.announcement.chars().count() > 500
        || body
            .announcement
            .chars()
            .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
    {
        return Err(bad("公告最多 500 个字符"));
    }
    let mut tx = s.db.begin().await?;
    let value=sqlx::query_as::<_,Settings>("UPDATE site_settings SET site_name=$1,registration_open=$2,announcement=$3,tos_enabled=$5,tos_url=$6,version=version+1 WHERE version=$4 RETURNING site_name,registration_open,announcement,version,tos_enabled,tos_url").bind(body.site_name).bind(body.registration_open).bind(body.announcement).bind(body.version).bind(body.tos_enabled).bind(body.tos_url).fetch_optional(&mut *tx).await?.ok_or_else(||Error(StatusCode::CONFLICT,"设置已被其他窗口更新，请刷新后重试".into()))?;
    auth::event(
        &mut tx,
        Some(a.user.id),
        "site.settings",
        None,
        &client_ip(&s, &h, peer),
    )
    .await?;
    tx.commit().await?;
    Ok(Json(value))
}
pub async fn stats(State(s): State<App>, h: HeaderMap) -> Api<Json<Value>> {
    auth::admin(&s, &h, false).await?;
    let r=sqlx::query("SELECT count(*) AS total,count(*) FILTER(WHERE role='user') AS members,count(*) FILTER(WHERE enabled) AS active,count(*) FILTER(WHERE NOT enabled) AS disabled,count(*) FILTER(WHERE created_at>=(date_trunc('day',now() AT TIME ZONE 'Asia/Hong_Kong') AT TIME ZONE 'Asia/Hong_Kong')) AS today FROM users WHERE deleted_at IS NULL").fetch_one(&s.db).await?;
    let queues=sqlx::query("SELECT ((SELECT count(*) FROM mail_jobs WHERE status IN('pending','sending','migration_wait'))+(SELECT count(*) FROM email_codes WHERE NOT delivered AND delivery_attempts<3 AND attempts<5 AND expires_at>now() AND encrypted_code<>'')+(SELECT count(*) FROM email_logins c JOIN users u ON u.id=c.user_id WHERE NOT c.delivered AND c.delivery_attempts<3 AND c.attempts<5 AND c.expires_at>now() AND u.enabled AND c.email=u.email AND c.password_hash=u.password_hash)+(SELECT count(*) FROM password_recoveries c JOIN users u ON u.id=c.user_id WHERE NOT c.delivered AND c.delivery_attempts<3 AND c.attempts<5 AND c.expires_at>now() AND u.enabled AND c.email=u.email AND c.password_hash=u.password_hash)+(SELECT count(*) FROM telegram_unlinks c JOIN users u ON u.id=c.user_id WHERE NOT c.delivered AND c.delivery_attempts<3 AND c.attempts<5 AND c.expires_at>now() AND u.enabled AND c.email=u.email AND c.password_hash=u.password_hash)) AS mail, (SELECT count(*) FROM nodes WHERE NOT deleted) AS nodes, ((SELECT count(*) FROM servers WHERE NOT deleted AND deploy_state='installing')+(SELECT count(*) FROM server_updates su JOIN servers s ON s.id=su.server_id WHERE NOT s.deleted AND su.state IN('pending','running'))) AS service, (SELECT count(*) FROM payment_attempts WHERE status='review') AS payment_reviews")
        .fetch_one(&s.db).await?;
    let sessions:i64=sqlx::query_scalar("SELECT count(*) FROM sessions s JOIN users u ON s.user_id=u.id WHERE s.expires_at>now() AND u.enabled").fetch_one(&s.db).await?;
    let trend=sqlx::query("SELECT d::date AS day,(SELECT COALESCE(sum(amount_cents+fee_cents),0)::bigint FROM orders WHERE status='paid' AND (paid_at AT TIME ZONE 'Asia/Hong_Kong')>=d AND (paid_at AT TIME ZONE 'Asia/Hong_Kong')<d+interval '1 day') AS count FROM generate_series(date_trunc('day',now() AT TIME ZONE 'Asia/Hong_Kong')-interval '6 days',date_trunc('day',now() AT TIME ZONE 'Asia/Hong_Kong'),interval '1 day') AS d ORDER BY d").fetch_all(&s.db).await?;
    let pending_tickets: i64 =
        sqlx::query_scalar("SELECT count(*) FROM tickets WHERE status='open'")
            .fetch_one(&s.db)
            .await?;
    let month_traffic:i64 = sqlx::query_scalar("SELECT COALESCE(sum(upload+download),0)::bigint FROM daily_usage WHERE day>=date_trunc('month',now() AT TIME ZONE 'Asia/Hong_Kong')::date AND day<(date_trunc('month',now() AT TIME ZONE 'Asia/Hong_Kong')+interval '1 month')::date").fetch_one(&s.db).await?;
    let recent = sqlx::query_as::<_, User>(
        "SELECT * FROM users WHERE deleted_at IS NULL ORDER BY created_at DESC LIMIT 5",
    )
    .fetch_all(&s.db)
    .await?;
    let events: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM audit_events WHERE created_at>=now()-interval '24 hours'",
    )
    .fetch_one(&s.db)
    .await?;
    let v: bool = sqlx::query_scalar("SELECT registration_open FROM site_settings")
        .fetch_one(&s.db)
        .await?;
    Ok(Json(
        json!({"doh_enabled":sqlx::query_scalar::<_,bool>("SELECT enabled FROM builtin_doh_settings").fetch_one(&s.db).await?,"total":r.get::<i64,_>("total"),"mail_queue":queues.get::<i64,_>("mail"),"total_nodes":queues.get::<i64,_>("nodes"),"service_queue":queues.get::<i64,_>("service"),"payment_reviews":queues.get::<i64,_>("payment_reviews"),"pending_tickets":pending_tickets,"month_traffic":month_traffic,"members":r.get::<i64,_>("members"),"active":r.get::<i64,_>("active"),"disabled":r.get::<i64,_>("disabled"),"today":r.get::<i64,_>("today"),"sessions":sessions,"events":events,"registration_open":v,"trend":trend.iter().map(|v|json!({"day":v.get::<NaiveDate,_>("day"),"count":v.get::<i64,_>("count")})).collect::<Vec<_>>(),"recent":recent,"version":env!("CARGO_PKG_VERSION"),"uptime_seconds":s.started.elapsed().as_secs()}),
    ))
}
#[derive(Deserialize, Default)]
pub struct ListQuery {
    page: Option<i64>,
    page_size: Option<i64>,
    q: Option<String>,
    status: Option<String>,
    plan_id: Option<i64>,
    action: Option<String>,
    from: Option<NaiveDate>,
    to: Option<NaiveDate>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UserSearch {
    q: String,
}
impl UserSearch {
    pub(crate) async fn filters(self, s: &App) -> Api<(String, Option<Vec<u8>>)> {
        let value = self.q.trim();
        if value.len() > 2048 {
            return Err(bad("搜索内容过长"));
        }
        if !value.contains("://") && !value.contains("/subscribe/") && !value.starts_with('/') {
            return Ok((value.to_owned(), None));
        }
        let invalid = || bad("请粘贴本站完整的订阅链接");
        let url = reqwest::Url::parse(value).map_err(|_| invalid())?;
        if !matches!(url.scheme(), "https" | "http")
            || !url.username().is_empty()
            || url.password().is_some()
            || value.contains('\\')
            || value.chars().any(char::is_whitespace)
        {
            return Err(invalid());
        }
        let token = url.path().strip_prefix("/subscribe/").ok_or_else(invalid)?;
        if token.len() != 64 || !token.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(invalid());
        }
        let origin = url.origin();
        let primary = reqwest::Url::parse(&s.origin).is_ok_and(|site| site.origin() == origin);
        if !primary && !crate::domains::allowed(s, Some(&origin.ascii_serialization())).await {
            return Err(invalid());
        }
        Ok((String::new(), Some(crate::secrets::digest(token))))
    }
}

pub async fn search_users(
    State(s): State<App>,
    h: HeaderMap,
    Query(mut query): Query<ListQuery>,
    Json(search): Json<UserSearch>,
) -> Api<Json<Value>> {
    auth::admin(&s, &h, true).await?;
    let (keyword, token_hash) = search.filters(&s).await?;
    query.q = Some(keyword);
    list_users(&s, query, token_hash).await
}
pub async fn users(
    State(s): State<App>,
    h: HeaderMap,
    Query(query): Query<ListQuery>,
) -> Api<Json<Value>> {
    auth::admin(&s, &h, false).await?;
    list_users(&s, query, None).await
}
async fn list_users(s: &App, query: ListQuery, token_hash: Option<Vec<u8>>) -> Api<Json<Value>> {
    let size = page_size(query.page_size, 15)?;
    let page = query.page.unwrap_or(1).clamp(1, 1000000);
    let q = query.q.unwrap_or_default();
    if q.len() > 200 {
        return Err(bad("搜索内容过长"));
    };
    let enabled = match query.status.as_deref() {
        Some("active") => Some(true),
        Some("disabled") => Some(false),
        _ => None,
    };
    let plan = query.plan_id;
    if plan.is_some_and(|p| p < 0) {
        return Err(bad("套餐筛选无效"));
    }
    let filter = " FROM users WHERE deleted_at IS NULL AND ($4::bytea IS NULL OR id=(SELECT user_id FROM proxy_credentials WHERE token_hash=$4)) AND position(lower($1) in lower(email||' '||name))>0 AND ($2::boolean IS NULL OR enabled=$2) AND ($3::bigint IS NULL OR ($3=0 AND NOT EXISTS(SELECT 1 FROM grants g WHERE g.user_id=users.id AND g.enabled AND g.expires_at>now())) OR EXISTS(SELECT 1 FROM grants g WHERE g.user_id=users.id AND g.enabled AND g.expires_at>now() AND g.plan_id=$3))";
    let total: i64 = sqlx::query_scalar(&format!("SELECT count(*){filter}"))
        .bind(&q)
        .bind(enabled)
        .bind(plan)
        .bind(token_hash.as_deref())
        .fetch_one(&s.db)
        .await?;
    let rows:Vec<Value>=sqlx::query_scalar(&format!("SELECT (to_jsonb(users)-'password_hash')||jsonb_build_object('available_balance_cents',available_balance(users),'online_devices',(SELECT count(DISTINCT ip) FROM online_devices WHERE user_id=users.id AND admitted AND last_seen>now()-interval '15 seconds'),'grant',(SELECT grant_public(g)||jsonb_build_object('plan_name',p.name) FROM grants g JOIN plans p ON p.id=g.plan_id WHERE g.user_id=users.id AND g.enabled AND g.expires_at>now())){filter} ORDER BY id DESC LIMIT $5 OFFSET $6")).bind(q).bind(enabled).bind(plan).bind(token_hash).bind(size).bind((page-1)*size).fetch_all(&s.db).await?;
    Ok(Json(
        json!({"items":rows,"total":total,"page":page,"page_size":size}),
    ))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreateUser {
    email: String,
    name: String,
    password: String,
}
pub async fn create_user(
    State(s): State<App>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    h: HeaderMap,
    Json(body): Json<CreateUser>,
) -> Api<Json<User>> {
    let a = auth::admin(&s, &h, true).await?;
    auth::rate(&s, "admin-create", &a.user.id.to_string(), 60, 15).await?;
    let email = auth::email(&body.email)?;
    let name = auth::name(&body.name)?;
    auth::password(&body.password)?;
    let hash = auth::make_hash(body.password).await?;
    let mut tx = s.db.begin().await?;
    let res = sqlx::query_as::<_, User>(
        "INSERT INTO users(email,name,password_hash) VALUES($1,$2,$3) RETURNING *",
    )
    .bind(email)
    .bind(name)
    .bind(hash)
    .fetch_one(&mut *tx)
    .await;
    let user = match res {
        Err(sqlx::Error::Database(e)) if e.is_unique_violation() => {
            return Err(Error(StatusCode::CONFLICT, "该邮箱已存在".into()));
        }
        v => v?,
    };
    auth::event(
        &mut tx,
        Some(a.user.id),
        "admin.create_user",
        Some(user.id),
        &client_ip(&s, &h, peer),
    )
    .await?;
    tx.commit().await?;
    Ok(Json(user))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Status {
    enabled: bool,
}
pub async fn set_status(
    State(s): State<App>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    h: HeaderMap,
    Path(id): Path<i64>,
    Json(body): Json<Status>,
) -> Api<Json<Value>> {
    let a = auth::admin(&s, &h, true).await?;
    let mut tx = s.db.begin().await?;
    crate::billing::lock(&mut tx).await?;
    let user = sqlx::query_as::<_, User>(
        "SELECT * FROM users WHERE id=$1 AND deleted_at IS NULL FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| Error(StatusCode::NOT_FOUND, "用户不存在".into()))?;
    if user.role == "admin" {
        return Err(bad("此入口不能停用管理员账户"));
    }
    sqlx::query("UPDATE users SET enabled=$1,edit_version=edit_version+1 WHERE id=$2")
        .bind(body.enabled)
        .bind(id)
        .execute(&mut *tx)
        .await?;
    if !body.enabled {
        sqlx::query("DELETE FROM sessions WHERE user_id=$1")
            .bind(id)
            .execute(&mut *tx)
            .await?;
    }
    auth::event(
        &mut tx,
        Some(a.user.id),
        if body.enabled {
            "admin.enable_user"
        } else {
            "admin.disable_user"
        },
        Some(id),
        &client_ip(&s, &h, peer),
    )
    .await?;
    tx.commit().await?;
    Ok(Json(json!({"ok":true})))
}
pub async fn audit(
    State(s): State<App>,
    h: HeaderMap,
    Query(query): Query<ListQuery>,
) -> Api<Json<Value>> {
    auth::admin(&s, &h, false).await?;
    let size = page_size(query.page_size, 20)?;
    let page = query.page.unwrap_or(1).clamp(1, 1000000);
    let q = query.q.unwrap_or_default();
    let action = query.action.unwrap_or_default();
    if q.len() > 200 || action.len() > 100 || query.from.zip(query.to).is_some_and(|(a, b)| a > b) {
        return Err(bad("筛选条件无效"));
    }
    let filter = " FROM audit_events e LEFT JOIN users u ON u.id=e.actor_id WHERE ($1='' OR position(lower($1) in lower(COALESCE(u.name,'')||' '||COALESCE(u.email,'')||' '||e.ip||' '||e.action||' '||COALESCE(e.target_id::text,'')))>0) AND ($2='' OR e.action=$2) AND ($3::date IS NULL OR e.created_at>=($3::date::timestamp AT TIME ZONE 'Asia/Hong_Kong')) AND ($4::date IS NULL OR e.created_at<(($4::date+1)::timestamp AT TIME ZONE 'Asia/Hong_Kong'))";
    let total: i64 = sqlx::query_scalar(&format!("SELECT count(*){filter}"))
        .bind(&q)
        .bind(&action)
        .bind(query.from)
        .bind(query.to)
        .fetch_one(&s.db)
        .await?;
    let rows=sqlx::query(&format!("SELECT e.*,u.name AS actor_name,u.email AS actor_email{filter} ORDER BY e.id DESC LIMIT $6 OFFSET $5")).bind(q).bind(action).bind(query.from).bind(query.to).bind((page-1)*size).bind(size).fetch_all(&s.db).await?;
    let actions: Vec<String> =
        sqlx::query_scalar("SELECT DISTINCT action FROM audit_events ORDER BY action")
            .fetch_all(&s.db)
            .await?;
    let items=rows.iter().map(|r|json!({"id":r.get::<i64,_>("id"),"action":r.get::<String,_>("action"),"actor_name":r.get::<Option<String>,_>("actor_name"),"actor_email":r.get::<Option<String>,_>("actor_email"),"target_id":r.get::<Option<i64>,_>("target_id"),"ip":r.get::<String,_>("ip"),"details":r.get::<Value,_>("details"),"created_at":r.get::<DateTime<Utc>,_>("created_at")})).collect::<Vec<_>>();
    Ok(Json(
        json!({"items":items,"total":total,"page":page,"page_size":size,"actions":actions}),
    ))
}

pub(crate) fn page_size(value: Option<i64>, default: i64) -> Api<i64> {
    match value {
        None => Ok(default),
        Some(n) if [20, 50, 100, 200, 500].contains(&n) => Ok(n),
        _ => Err(bad("每页数量须为 20、50、100、200 或 500")),
    }
}
