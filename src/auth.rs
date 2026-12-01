use crate::{Api, App, Error, bad, client_ip, unauthorized};
use anyhow::{Result, ensure};
use argon2::{Argon2, PasswordHash, PasswordHasher, PasswordVerifier, password_hash::SaltString};
use axum::{
    Json,
    extract::{ConnectInfo, Path, State},
    http::{HeaderMap, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
};
use chrono::{DateTime, Utc};
use rand::{RngCore, rngs::OsRng};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use sqlx::{FromRow, PgPool, Row};
use std::{
    io::Write,
    net::SocketAddr,
    os::unix::fs::{OpenOptionsExt, PermissionsExt},
    path::PathBuf,
};
use uuid::Uuid;

#[derive(Serialize, FromRow)]
pub struct User {
    pub id: i64,
    pub email: String,
    pub name: String,
    pub role: String,
    pub enabled: bool,
    pub two_factor_enabled: bool,
    pub created_at: DateTime<Utc>,
    pub last_login_at: Option<DateTime<Utc>>,
    #[serde(skip)]
    pub password_hash: String,
}
pub struct Auth {
    pub user: User,
    pub session_id: Uuid,
    pub token: Vec<u8>,
    pub csrf: String,
}
pub fn random_token() -> String {
    let mut b = [0u8; 32];
    OsRng.fill_bytes(&mut b);
    hex::encode(b)
}
fn hash_token(t: &str) -> Vec<u8> {
    Sha256::digest(t.as_bytes()).to_vec()
}
pub async fn make_hash(password: String) -> Result<String> {
    password_job(move || {
        let salt = SaltString::generate(&mut OsRng);
        Argon2::default()
            .hash_password(password.as_bytes(), &salt)
            .map(|h| h.to_string())
            .map_err(|_| anyhow::anyhow!("Password hashing failed"))
    })
    .await?
}
pub async fn verify(password: String, hash: String) -> bool {
    password_job(move || {
        PasswordHash::new(&hash).is_ok_and(|h| {
            Argon2::default()
                .verify_password(password.as_bytes(), &h)
                .is_ok()
        })
    })
    .await
    .unwrap_or(false)
}
async fn password_job<T: Send + 'static>(job: impl FnOnce() -> T + Send + 'static) -> Result<T> {
    use std::sync::{Arc, OnceLock};
    static SLOTS: OnceLock<Arc<tokio::sync::Semaphore>> = OnceLock::new();
    let slots = SLOTS
        .get_or_init(|| {
            Arc::new(tokio::sync::Semaphore::new(
                crate::resources::password_jobs(),
            ))
        })
        .clone();
    password_job_with(slots, job).await
}
async fn password_job_with<T: Send + 'static>(
    slots: std::sync::Arc<tokio::sync::Semaphore>,
    job: impl FnOnce() -> T + Send + 'static,
) -> Result<T> {
    let permit = slots.acquire_owned().await?;
    Ok(tokio::task::spawn_blocking(move || {
        // spawn_blocking survives request cancellation. Its owned permit must too.
        let _permit = permit;
        job()
    })
    .await?)
}
pub fn email(s: &str) -> Api<String> {
    let s = s.trim().to_ascii_lowercase();
    let parts = s.split('@').collect::<Vec<_>>();
    if s.len() > 254
        || parts.len() != 2
        || parts[0].is_empty()
        || parts[0].len() > 64
        || !parts[1].contains('.')
        || parts[1].starts_with('.')
        || parts[1].ends_with('.')
        || s.bytes().any(|c| c <= 32 || c >= 127)
        || !parts[0]
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b".!#$%&'*+-/=?^_`{|}~".contains(&c))
        || !parts[1]
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b".-".contains(&c))
    {
        return Err(bad("请输入有效的邮箱地址"));
    }
    Ok(s)
}
pub fn name(s: &str) -> Api<String> {
    let s = s.trim();
    if !(2..=32).contains(&s.chars().count()) || s.chars().any(|c| c.is_control()) {
        return Err(bad("昵称需要 2–32 个字符"));
    }
    Ok(s.into())
}
pub fn password(s: &str) -> Api<()> {
    if !(12..=128).contains(&s.len()) || s.chars().any(|c| c.is_control()) {
        return Err(bad("密码需要 12–128 字节，且不能包含控制字符"));
    }
    Ok(())
}
fn cookie_name(s: &App) -> &str {
    if s.secure {
        "__Host-astriva-session"
    } else {
        "astriva-session"
    }
}
fn cookie(s: &App, token: &str, clear: bool) -> HeaderValue {
    HeaderValue::from_str(&format!(
        "{}={}; Path=/; HttpOnly; SameSite=Strict; Max-Age={}{}",
        cookie_name(s),
        token,
        if clear { 0 } else { 28800 },
        if s.secure { "; Secure" } else { "" }
    ))
    .expect("generated cookie")
}
pub async fn require(s: &App, h: &HeaderMap, write: bool) -> Api<Auth> {
    let token = h
        .get("cookie")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| {
            let legacy = if s.secure { "__Host-yjunit-session" } else { "yjunit-session" };
            // Prefer the new cookie, regardless of browser ordering, after account switching.
            [cookie_name(s), legacy].into_iter().find_map(|name| {
                v.split(';').find_map(|c| c.trim().split_once('=').filter(|(k, _)| *k == name).map(|(_, value)| value))
            })
        })
        .filter(|t| t.len() == 64 && t.bytes().all(|c| c.is_ascii_hexdigit()))
        .ok_or_else(unauthorized)?;
    let token = hash_token(token);
    let row=sqlx::query("SELECT u.*,s.id AS sid,s.csrf FROM sessions s JOIN users u ON u.id=s.user_id WHERE s.token_hash=$1 AND s.expires_at>now() AND u.enabled").bind(&token).fetch_optional(&s.db).await?.ok_or_else(unauthorized)?;
    let csrf: String = row.try_get("csrf")?;
    if write && h.get("x-csrf-token").and_then(|v| v.to_str().ok()) != Some(&csrf) {
        return Err(Error(
            StatusCode::FORBIDDEN,
            "操作校验已失效，请刷新页面".into(),
        ));
    }
    Ok(Auth {
        user: User::from_row(&row)?,
        session_id: row.try_get("sid")?,
        token,
        csrf,
    })
}
pub async fn admin(s: &App, h: &HeaderMap, write: bool) -> Api<Auth> {
    let a = require(s, h, write).await?;
    if a.user.role != "admin" {
        return Err(Error(StatusCode::FORBIDDEN, "需要管理员权限".into()));
    }
    Ok(a)
}
pub async fn support(s: &App, h: &HeaderMap, write: bool) -> Api<Auth> {
    let a = require(s, h, write).await?;
    if !matches!(a.user.role.as_str(), "admin" | "support") {
        return Err(Error(StatusCode::FORBIDDEN, "需要客服权限".into()));
    }
    Ok(a)
}
pub async fn rate(s: &App, scope: &str, who: &str, seconds: i64, max: i32) -> Api<()> {
    let now = Utc::now().timestamp();
    let end = (now / seconds + 1) * seconds;
    let key = format!("{scope}:{who}:{}", now / seconds);
    let hits:i32=sqlx::query_scalar("INSERT INTO rate_limits(key,hits,expires_at) VALUES($1,1,to_timestamp($2)) ON CONFLICT(key) DO UPDATE SET hits=rate_limits.hits+1 RETURNING hits").bind(key).bind(end as f64).fetch_one(&s.db).await?;
    if hits > max {
        return Err(Error(
            StatusCode::TOO_MANY_REQUESTS,
            "操作过于频繁，请稍后再试".into(),
        ));
    }
    Ok(())
}
/// Reserve actual delivery capacity in the same transaction as the queued code.
/// Missing accounts roll this back, while exhausted capacity responds uniformly.
pub async fn mail_budget(tx: &mut sqlx::Transaction<'_, sqlx::Postgres>, scope: &str) -> Api<()> {
    let window = Utc::now().timestamp() / 3600;
    let reserved: Option<i32> = sqlx::query_scalar("INSERT INTO rate_limits(key,hits,expires_at) VALUES($1,1,to_timestamp($2)) ON CONFLICT(key) DO UPDATE SET hits=rate_limits.hits+1 WHERE rate_limits.hits<200 RETURNING hits")
        .bind(format!("{scope}:all:{window}"))
        .bind(((window+1)*3600) as f64)
        .fetch_optional(&mut **tx).await?;
    if reserved.is_none() {
        return Err(Error(
            StatusCode::TOO_MANY_REQUESTS,
            "操作过于频繁，请稍后再试".into(),
        ));
    }
    Ok(())
}
pub async fn event(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    actor: Option<i64>,
    action: &str,
    target: Option<i64>,
    ip: &str,
) -> Api<()> {
    sqlx::query("INSERT INTO audit_events(actor_id,action,target_id,ip) VALUES($1,$2,$3,$4)")
        .bind(actor)
        .bind(action)
        .bind(target)
        .bind(ip)
        .execute(&mut **tx)
        .await?;
    Ok(())
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Register {
    #[serde(default)]
    tos_accepted: bool,
    pub email: String,
    pub name: String,
    pub password: String,
    pub password_confirm: String,
    #[serde(default)]
    pub invite_code: String,
    #[serde(default)]
    pub email_code: String,
    #[serde(default)]
    pub turnstile_token: String,
    #[serde(default)]
    pub image_captcha: crate::captcha::Proof,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Login {
    #[serde(default)]
    tos_accepted: bool,
    email: String,
    password: String,
    #[serde(default)]
    turnstile_token: String,
    #[serde(default)]
    image_captcha: crate::captcha::Proof,
}
async fn new_session(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    user: i64,
    ip: &str,
    h: &HeaderMap,
) -> Api<(String, String)> {
    let token = random_token();
    let csrf = random_token();
    let agent = h
        .get("user-agent")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("未知客户端")
        .chars()
        .take(256)
        .collect::<String>();
    sqlx::query(
        "INSERT INTO sessions(id,token_hash,user_id,csrf,ip,user_agent) VALUES($1,$2,$3,$4,$5,$6)",
    )
    .bind(Uuid::new_v4())
    .bind(hash_token(&token))
    .bind(user)
    .bind(&csrf)
    .bind(ip)
    .bind(agent)
    .execute(&mut **tx)
    .await?;
    sqlx::query("DELETE FROM sessions WHERE user_id=$1 AND id IN (SELECT id FROM sessions WHERE user_id=$1 ORDER BY created_at DESC OFFSET 10)").bind(user).execute(&mut **tx).await?;
    Ok((token, csrf))
}
pub async fn register(
    State(s): State<App>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    h: HeaderMap,
    Json(body): Json<Register>,
) -> Api<Response> {
    crate::terms::require_acceptance(&s, body.tos_accepted).await?;
    let ip = client_ip(&s, &h, peer);
    rate(&s, "register", &ip, 3600, 10).await?;
    rate(&s, "register-global", "all", 60, 30).await?;
    if body.password != body.password_confirm {
        return Err(bad("两次输入的密码不一致"));
    }
    let email = email(&body.email)?;
    let security = crate::security::load(&s).await?;
    crate::security::check_domain(&security, &email)?;
    crate::security::verify_captcha(
        &s,
        &security,
        &body.turnstile_token,
        &body.image_captcha,
        &ip,
        "register",
    )
    .await?;
    if security.email_verification {
        crate::security::check_code(&s, &email, &body.email_code).await?;
    }
    let name = name(&body.name)?;
    password(&body.password)?;
    let open: bool = sqlx::query_scalar("SELECT registration_open FROM site_settings")
        .fetch_one(&s.db)
        .await?;
    if !open {
        return Err(Error(
            StatusCode::FORBIDDEN,
            "当前已暂停注册，请稍后再来".into(),
        ));
    }
    let hash = make_hash(body.password).await?;
    let mut tx = s.db.begin().await?;
    let open: bool = sqlx::query_scalar("SELECT registration_open FROM site_settings FOR SHARE")
        .fetch_one(&mut *tx)
        .await?;
    if !open {
        return Err(Error(StatusCode::FORBIDDEN, "当前已暂停注册".into()));
    }
    let inviter = crate::security::consume_registration(
        &s,
        &mut tx,
        &email,
        &body.email_code,
        &body.invite_code,
    )
    .await?;
    let result = sqlx::query_as::<_, User>(
        "INSERT INTO users(email,name,password_hash,inviter_id) VALUES($1,$2,$3,$4) RETURNING *",
    )
    .bind(email)
    .bind(name)
    .bind(hash)
    .bind(inviter)
    .fetch_one(&mut *tx)
    .await;
    let user = match result {
        Err(sqlx::Error::Database(e)) if e.is_unique_violation() => {
            return Err(Error(
                StatusCode::CONFLICT,
                "该邮箱已注册，请直接登录".into(),
            ));
        }
        other => other?,
    };
    if inviter.is_some() {
        sqlx::query("UPDATE invite_codes SET used_by=COALESCE(used_by,$1),used_at=now(),use_count=use_count+1 WHERE code=$2")
            .bind(user.id)
            .bind(&body.invite_code)
            .execute(&mut *tx)
            .await?;
    }
    event(
        &mut tx,
        Some(user.id),
        "account.register",
        Some(user.id),
        &ip,
    )
    .await?;
    tx.commit().await?;
    Ok((
        StatusCode::CREATED,
        Json(json!({"user":user,"login_required":true})),
    )
        .into_response())
}
pub async fn login(
    State(s): State<App>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    h: HeaderMap,
    Json(body): Json<Login>,
) -> Api<Response> {
    crate::terms::require_acceptance(&s, body.tos_accepted).await?;
    let ip = client_ip(&s, &h, peer);
    rate(&s, "login-ip", &ip, 60, 30).await?;
    rate(&s, "login-global", "all", 60, 300).await?;
    crate::security::verify_captcha(
        &s,
        &crate::security::load(&s).await?,
        &body.turnstile_token,
        &body.image_captcha,
        &ip,
        "login",
    )
    .await?;
    let email = email(&body.email)?;
    rate(
        &s,
        "login-account",
        &hex::encode(hash_token(&email)),
        60,
        15,
    )
    .await?;
    if body.password.len() > 128 {
        return Err(bad("密码长度超出限制"));
    }
    let user = sqlx::query_as::<_, User>("SELECT * FROM users WHERE email=$1")
        .bind(email)
        .fetch_optional(&s.db)
        .await?;
    let hash = user
        .as_ref()
        .map(|u| u.password_hash.clone())
        .unwrap_or(s.dummy_hash.clone());
    let valid = verify(body.password, hash.clone()).await;
    if !valid || user.as_ref().is_none_or(|u| !u.enabled) {
        return Err(Error(
            StatusCode::UNAUTHORIZED,
            "邮箱或密码错误，或账户已停用".into(),
        ));
    }
    let user = user.expect("verified user");
    let mut tx = s.db.begin().await?;
    let current = sqlx::query_as::<_, User>("SELECT * FROM users WHERE id=$1 FOR UPDATE")
        .bind(user.id)
        .fetch_one(&mut *tx)
        .await?;
    if !current.enabled || current.password_hash != hash {
        return Err(unauthorized());
    }
    finish_login(&s, tx, user.id, &ip, &h, "account.login").await
}
/// Both authentication methods share session creation, cookies and login notifications.
pub(crate) async fn finish_login(
    s: &App,
    mut tx: sqlx::Transaction<'_, sqlx::Postgres>,
    uid: i64,
    ip: &str,
    h: &HeaderMap,
    event_name: &str,
) -> Api<Response> {
    let enabled: bool = sqlx::query_scalar("SELECT two_factor_enabled FROM users WHERE id=$1")
        .bind(uid)
        .fetch_one(&mut *tx)
        .await?;
    if enabled {
        return crate::two_factor::challenge(s, tx, uid, ip, h, event_name).await;
    }
    finish_verified_login(s, tx, uid, ip, h, event_name).await
}
pub(crate) async fn finish_verified_login(
    s: &App,
    mut tx: sqlx::Transaction<'_, sqlx::Postgres>,
    uid: i64,
    ip: &str,
    h: &HeaderMap,
    event_name: &str,
) -> Api<Response> {
    let user =
        sqlx::query_as::<_, User>("UPDATE users SET last_login_at=now() WHERE id=$1 RETURNING *")
            .bind(uid)
            .fetch_one(&mut *tx)
            .await?;
    let (token, csrf) = new_session(&mut tx, user.id, ip, h).await?;
    event(&mut tx, Some(user.id), event_name, Some(user.id), ip).await?;
    tx.commit().await?;
    if let Err(e) = crate::mail::queue(
        s,
        &user.email,
        "login",
        json!({"name":user.name,"ip":ip,"time":Utc::now().with_timezone(&chrono::FixedOffset::east_opt(28800).unwrap()).format("%Y-%m-%d %H:%M:%S HKT (UTC+8)").to_string()}),
        &format!("login-{}", uuid::Uuid::new_v4()),
    )
    .await
    {
        tracing::warn!(error=?e,"login mail queue failed");
    }
    Ok((
        [("set-cookie", cookie(s, &token, false))],
        Json(json!({"user":user,"csrf":csrf})),
    )
        .into_response())
}
pub async fn me(State(s): State<App>, h: HeaderMap) -> Api<Json<serde_json::Value>> {
    let a = require(&s, &h, false).await?;
    Ok(Json(json!({"user":a.user,"csrf":a.csrf})))
}
pub async fn logout(State(s): State<App>, h: HeaderMap) -> Api<Response> {
    let a = require(&s, &h, true).await?;
    sqlx::query("DELETE FROM sessions WHERE token_hash=$1")
        .bind(a.token)
        .execute(&s.db)
        .await?;
    Ok((
        [("set-cookie", cookie(&s, "", true))],
        Json(json!({"ok":true})),
    )
        .into_response())
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    name: String,
}
pub async fn profile(
    State(s): State<App>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    h: HeaderMap,
    Json(body): Json<Profile>,
) -> Api<Json<User>> {
    let a = require(&s, &h, true).await?;
    let mut tx = s.db.begin().await?;
    let user = sqlx::query_as::<_, User>("UPDATE users SET name=$1 WHERE id=$2 RETURNING *")
        .bind(name(&body.name)?)
        .bind(a.user.id)
        .fetch_one(&mut *tx)
        .await?;
    event(
        &mut tx,
        Some(a.user.id),
        "account.profile",
        Some(a.user.id),
        &client_ip(&s, &h, peer),
    )
    .await?;
    tx.commit().await?;
    Ok(Json(user))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Password {
    current: String,
    password: String,
}
pub async fn change_password(
    State(s): State<App>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    h: HeaderMap,
    Json(body): Json<Password>,
) -> Api<Response> {
    let a = require(&s, &h, true).await?;
    let ip = client_ip(&s, &h, peer);
    rate(&s, "password", &a.user.id.to_string(), 300, 6).await?;
    password(&body.password)?;
    if body.current.len() > 128 {
        return Err(bad("原密码错误"));
    }
    if !verify(body.current, a.user.password_hash.clone()).await {
        return Err(bad("原密码错误"));
    }
    let hash = make_hash(body.password).await?;
    let mut tx = s.db.begin().await?;
    let current: String =
        sqlx::query_scalar("SELECT password_hash FROM users WHERE id=$1 FOR UPDATE")
            .bind(a.user.id)
            .fetch_one(&mut *tx)
            .await?;
    if current != a.user.password_hash {
        return Err(unauthorized());
    }
    sqlx::query("UPDATE users SET password_hash=$1 WHERE id=$2")
        .bind(hash)
        .bind(a.user.id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM sessions WHERE user_id=$1")
        .bind(a.user.id)
        .execute(&mut *tx)
        .await?;
    event(
        &mut tx,
        Some(a.user.id),
        "account.password",
        Some(a.user.id),
        &ip,
    )
    .await?;
    tx.commit().await?;
    Ok((
        [("set-cookie", cookie(&s, "", true))],
        Json(json!({"ok":true})),
    )
        .into_response())
}
pub async fn sessions(State(s): State<App>, h: HeaderMap) -> Api<Json<serde_json::Value>> {
    let a = require(&s, &h, false).await?;
    let rows=sqlx::query("SELECT id,ip,user_agent,created_at,expires_at FROM sessions WHERE user_id=$1 AND expires_at>now() ORDER BY created_at DESC").bind(a.user.id).fetch_all(&s.db).await?;
    let data=rows.iter().map(|r|json!({"id":r.get::<Uuid,_>("id"),"ip":r.get::<String,_>("ip"),"user_agent":r.get::<String,_>("user_agent"),"created_at":r.get::<DateTime<Utc>,_>("created_at"),"expires_at":r.get::<DateTime<Utc>,_>("expires_at"),"current":r.get::<Uuid,_>("id")==a.session_id})).collect::<Vec<_>>();
    Ok(Json(json!({"items":data})))
}
pub async fn revoke(
    State(s): State<App>,
    h: HeaderMap,
    Path(id): Path<Uuid>,
) -> Api<Json<serde_json::Value>> {
    let a = require(&s, &h, true).await?;
    let n = sqlx::query("DELETE FROM sessions WHERE id=$1 AND user_id=$2")
        .bind(id)
        .bind(a.user.id)
        .execute(&s.db)
        .await?
        .rows_affected();
    if n == 0 {
        return Err(Error(StatusCode::NOT_FOUND, "会话不存在".into()));
    }
    Ok(Json(json!({"ok":true,"current":id==a.session_id})))
}
pub async fn revoke_all(
    State(s): State<App>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    h: HeaderMap,
) -> Api<Response> {
    let a = require(&s, &h, true).await?;
    let mut tx = s.db.begin().await?;
    sqlx::query("DELETE FROM sessions WHERE user_id=$1")
        .bind(a.user.id)
        .execute(&mut *tx)
        .await?;
    event(
        &mut tx,
        Some(a.user.id),
        "account.revoke_all",
        Some(a.user.id),
        &client_ip(&s, &h, peer),
    )
    .await?;
    tx.commit().await?;
    Ok((
        [("set-cookie", cookie(&s, "", true))],
        Json(json!({"ok":true})),
    )
        .into_response())
}
pub async fn init_admin(
    db: &PgPool,
    input: String,
    display: String,
    path: PathBuf,
    supplied_password: Option<String>,
    site_name: Option<String>,
) -> Result<()> {
    let email = email(&input).map_err(|e| anyhow::anyhow!(e.1))?;
    let name = name(&display).map_err(|e| anyhow::anyhow!(e.1))?;
    let mut tx = db.begin().await?;
    sqlx::query("SELECT pg_advisory_xact_lock(93716285)")
        .execute(&mut *tx)
        .await?;
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM users WHERE role='admin'")
        .fetch_one(&mut *tx)
        .await?;
    ensure!(
        count == 0,
        "An administrator already exists; credentials preserved"
    );
    let secret = supplied_password.unwrap_or_else(|| random_token()[..24].to_string());
    password(&secret).map_err(|e| anyhow::anyhow!(e.1))?;
    if let Some(site) = site_name {
        let site = self::name(&site).map_err(|e| anyhow::anyhow!(e.1))?;
        sqlx::query("UPDATE site_settings SET site_name=$1,version=version+1")
            .bind(site)
            .execute(&mut *tx)
            .await?;
    }
    let hash = make_hash(secret.clone()).await?;
    sqlx::query("INSERT INTO users(email,name,password_hash,role) VALUES($1,$2,$3,'admin')")
        .bind(&email)
        .bind(name)
        .bind(hash)
        .execute(&mut *tx)
        .await?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
        std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o700))?;
    }
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&path)?;
    write!(
        file,
        "Astriva 管理员登录信息\n管理员邮箱：{email}\n初始密码：{secret}\n请在账户安全中修改密码；文件只记录初始密码。\n"
    )?;
    file.sync_all()?;
    if let Err(e) = tx.commit().await {
        let _ = std::fs::remove_file(&path);
        return Err(e.into());
    }
    println!("Administrator created. Credentials: {}", path.display());
    Ok(())
}

#[cfg(test)]
mod concurrency_tests {
    use super::*;
    #[tokio::test]
    async fn cancelled_request_keeps_slot_until_password_work_finishes() {
        let pool = std::sync::Arc::new(tokio::sync::Semaphore::new(1));
        let worker_pool = pool.clone();
        let (started, ready) = tokio::sync::oneshot::channel();
        let (release, wait) = std::sync::mpsc::channel();
        let task = tokio::spawn(password_job_with(worker_pool, move || {
            let _ = started.send(());
            wait.recv().unwrap();
        }));
        ready.await.unwrap();
        task.abort();
        let _ = task.await;
        assert_eq!(
            pool.available_permits(),
            0,
            "cancelled HTTP request must not release running Argon2 work"
        );
        release.send(()).unwrap();
        let permit = tokio::time::timeout(std::time::Duration::from_secs(2), pool.acquire())
            .await
            .unwrap()
            .unwrap();
        drop(permit);
        assert_eq!(pool.available_permits(), 1);
    }
}
