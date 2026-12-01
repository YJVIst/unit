//! Password/email authentication creates a short-lived challenge, not a session.
//! All state changes serialize on the user row; proofs are consumed atomically.
use crate::{Api, App, auth, bad, client_ip, secrets};
use axum::{
    Json,
    extract::{ConnectInfo, Path, State},
    http::HeaderMap,
    response::{IntoResponse, Response},
};
use rand::{RngCore, rngs::OsRng};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::{Postgres, Row, Transaction};
use std::net::SocketAddr;
use totp_rs::{Builder, Secret, Totp};
type Tx<'a> = Transaction<'a, Postgres>;
const INVALID: &str = "二步验证码无效、已使用或已过期";
fn totp(secret: &str) -> Api<Totp> {
    Builder::new()
        .with_secret(Secret::try_from_base32(secret).map_err(|_| bad("验证器密钥无法读取"))?)
        .build()
        .map_err(|_| bad("验证器配置无法读取"))
}
fn user_agent(h: &HeaderMap) -> Vec<u8> {
    secrets::digest(
        h.get("user-agent")
            .and_then(|v| v.to_str().ok())
            .unwrap_or(""),
    )
}
pub(crate) async fn challenge(
    s: &App,
    mut tx: Tx<'_>,
    uid: i64,
    ip: &str,
    h: &HeaderMap,
    method: &str,
) -> Api<Response> {
    let token = auth::random_token();
    // Limit outstanding challenges even when an attacker knows the first factor.
    sqlx::query("DELETE FROM login_challenges WHERE user_id=$1 AND (expires_at<=now() OR token_hash IN (SELECT token_hash FROM login_challenges WHERE user_id=$1 ORDER BY expires_at DESC OFFSET 4))")
        .bind(uid).execute(&mut *tx).await?;
    let n=sqlx::query("INSERT INTO login_challenges(token_hash,user_id,password_hash,email,factor_version,ip,ua_hash,method) SELECT $1,u.id,u.password_hash,u.email,f.version,$3,$4,$5 FROM users u JOIN user_second_factors f ON f.user_id=u.id WHERE u.id=$2 AND u.enabled AND u.two_factor_enabled AND f.secret<>''")
        .bind(secrets::digest(&token)).bind(uid).bind(ip).bind(user_agent(h)).bind(method).execute(&mut *tx).await?.rows_affected();
    if n != 1 {
        return Err(bad("二步验证配置异常，请联系管理员"));
    }
    tx.commit().await?;
    let _ = s;
    Ok(
        Json(json!({"two_factor_required":true,"challenge":token,"expires_in":300}))
            .into_response(),
    )
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LoginProof {
    challenge: String,
    code: String,
}
pub async fn login(
    State(s): State<App>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    h: HeaderMap,
    Json(b): Json<LoginProof>,
) -> Api<Response> {
    let ip = client_ip(&s, &h, peer);
    auth::rate(&s, "two-factor-ip", &ip, 60, 30).await?;
    if b.challenge.len() != 64
        || !b.challenge.bytes().all(|v| v.is_ascii_hexdigit())
        || b.code.len() > 64
    {
        return Err(bad(INVALID));
    }
    let hash = secrets::digest(&b.challenge);
    let uid:Option<i64>=sqlx::query_scalar("SELECT user_id FROM login_challenges WHERE token_hash=$1 AND expires_at>now() AND attempts<5")
        .bind(&hash).fetch_optional(&s.db).await?;
    let uid = uid.ok_or_else(|| bad("登录验证已失效，请重新登录"))?;
    auth::rate(&s, "two-factor-account", &uid.to_string(), 300, 15).await?;
    let mut tx = s.db.begin().await?;
    let u = sqlx::query("SELECT * FROM users WHERE id=$1 FOR UPDATE")
        .bind(uid)
        .fetch_one(&mut *tx)
        .await?;
    let c=sqlx::query("UPDATE login_challenges SET attempts=attempts+1 WHERE token_hash=$1 AND expires_at>now() AND attempts<5 RETURNING *")
        .bind(&hash).fetch_optional(&mut *tx).await?.ok_or_else(||bad("登录验证已失效，请重新登录"))?;
    let version: Option<i64> =
        sqlx::query_scalar("SELECT version FROM user_second_factors WHERE user_id=$1")
            .bind(uid)
            .fetch_optional(&mut *tx)
            .await?;
    let current = u.get::<bool, _>("enabled")
        && u.get::<bool, _>("two_factor_enabled")
        && u.get::<String, _>("email") == c.get::<String, _>("email")
        && u.get::<String, _>("password_hash") == c.get::<String, _>("password_hash")
        && version == Some(c.get("factor_version"))
        && c.get::<String, _>("ip") == ip
        && c.get::<Vec<u8>, _>("ua_hash") == user_agent(&h);
    if !current || !consume(&s, &mut tx, uid, &b.code).await? {
        tx.commit().await?;
        return Err(bad(INVALID));
    }
    sqlx::query("DELETE FROM login_challenges WHERE token_hash=$1")
        .bind(hash)
        .execute(&mut *tx)
        .await?;
    let method: String = c.get("method");
    auth::finish_verified_login(&s, tx, uid, &ip, &h, &method).await
}
// Caller locks users first. TOTP time steps and backup codes are single-use.
async fn consume(s: &App, tx: &mut Tx<'_>, uid: i64, code: &str) -> Api<bool> {
    let f = sqlx::query("SELECT secret,last_counter FROM user_second_factors WHERE user_id=$1")
        .bind(uid)
        .fetch_optional(&mut **tx)
        .await?;
    let Some(f) = f else { return Ok(false) };
    let code = code.trim();
    if code.len() == 6 && code.bytes().all(|v| v.is_ascii_digit()) {
        let t = totp(&secrets::open(s, f.get("secret"))?)?;
        if let Some(counter) = t.check_current(code)
            && counter as i64 > f.get::<i64, _>("last_counter")
        {
            sqlx::query("UPDATE user_second_factors SET last_counter=$1 WHERE user_id=$2")
                .bind(counter as i64)
                .bind(uid)
                .execute(&mut **tx)
                .await?;
            return Ok(true);
        }
    } else {
        let value = code.replace('-', "").to_ascii_lowercase();
        if value.len() == 32 && value.bytes().all(|v| v.is_ascii_hexdigit()) {
            return Ok(sqlx::query("UPDATE second_factor_backups SET used_at=now() WHERE user_id=$1 AND digest=$2 AND used_at IS NULL")
                .bind(uid).bind(backup_hash(s,uid,&value)).execute(&mut **tx).await?.rows_affected()==1);
        }
    }
    Ok(false)
}
fn backup_hash(s: &App, uid: i64, code: &str) -> Vec<u8> {
    secrets::digest(&format!(
        "2fa-backup:{}:{uid}:{code}",
        hex::encode(s.data_key)
    ))
}
async fn new_backups(s: &App, tx: &mut Tx<'_>, uid: i64) -> Api<Vec<String>> {
    sqlx::query("DELETE FROM second_factor_backups WHERE user_id=$1")
        .bind(uid)
        .execute(&mut **tx)
        .await?;
    let mut codes = Vec::with_capacity(10);
    for _ in 0..10 {
        let mut raw = [0u8; 16];
        OsRng.fill_bytes(&mut raw);
        let value = hex::encode(raw);
        sqlx::query("INSERT INTO second_factor_backups(user_id,digest) VALUES($1,$2)")
            .bind(uid)
            .bind(backup_hash(s, uid, &value))
            .execute(&mut **tx)
            .await?;
        codes.push(
            value
                .as_bytes()
                .chunks(8)
                .map(|v| std::str::from_utf8(v).unwrap())
                .collect::<Vec<_>>()
                .join("-"),
        );
    }
    Ok(codes)
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Password {
    password: String,
}
async fn password(s: &App, h: &HeaderMap, password: String) -> Api<auth::Auth> {
    let a = auth::require(s, h, true).await?;
    auth::rate(s, "two-factor-settings", &a.user.id.to_string(), 300, 10).await?;
    if password.len() > 128 || !auth::verify(password, a.user.password_hash.clone()).await {
        return Err(bad("当前密码不正确"));
    }
    Ok(a)
}
async fn lock_user(tx: &mut Tx<'_>, a: &auth::Auth) -> Api<bool> {
    let u = sqlx::query(
        "SELECT password_hash,enabled,two_factor_enabled FROM users WHERE id=$1 FOR UPDATE",
    )
    .bind(a.user.id)
    .fetch_one(&mut **tx)
    .await?;
    let session: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM sessions WHERE id=$1 AND expires_at>now())",
    )
    .bind(a.session_id)
    .fetch_one(&mut **tx)
    .await?;
    if !session
        || !u.get::<bool, _>("enabled")
        || u.get::<String, _>("password_hash") != a.user.password_hash
    {
        return Err(crate::unauthorized());
    }
    Ok(u.get("two_factor_enabled"))
}
pub async fn status(State(s): State<App>, h: HeaderMap) -> Api<Json<Value>> {
    let a = auth::require(&s, &h, false).await?;
    let count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM second_factor_backups WHERE user_id=$1 AND used_at IS NULL",
    )
    .bind(a.user.id)
    .fetch_one(&s.db)
    .await?;
    Ok(Json(
        json!({"enabled":a.user.two_factor_enabled,"backup_remaining":count}),
    ))
}
pub async fn setup(
    State(s): State<App>,
    h: HeaderMap,
    Json(b): Json<Password>,
) -> Api<Json<Value>> {
    let a = password(&s, &h, b.password).await?;
    let mut tx = s.db.begin().await?;
    if lock_user(&mut tx, &a).await? {
        return Err(bad("已启用二步验证"));
    }
    let mut bytes = [0u8; 20];
    OsRng.fill_bytes(&mut bytes);
    let secret = Secret::from(bytes.to_vec());
    let encoded = secret.to_base32();
    let site: String = sqlx::query_scalar("SELECT site_name FROM site_settings")
        .fetch_one(&mut *tx)
        .await?;
    let t = Builder::new()
        .with_secret(secret)
        .with_account_name(a.user.email.replace(':', "_"))
        .with_issuer(Some(site.replace(':', "_")))
        .build()
        .map_err(|_| bad("验证器配置生成失败"))?;
    let qr = t.to_qr_base64().map_err(|_| bad("验证器二维码生成失败"))?;
    sqlx::query("INSERT INTO user_second_factors(user_id,pending_secret,pending_session,pending_until) VALUES($1,$2,$3,now()+interval '10 minutes') ON CONFLICT(user_id) DO UPDATE SET pending_secret=$2,pending_session=$3,pending_until=now()+interval '10 minutes'")
        .bind(a.user.id).bind(secrets::seal(&s,&encoded)?).bind(a.session_id).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(Json(
        json!({"secret":encoded,"qr":"data:image/png;base64,".to_owned()+&qr,"expires_in":600}),
    ))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Code {
    code: String,
}
pub async fn enable(State(s): State<App>, h: HeaderMap, Json(b): Json<Code>) -> Api<Json<Value>> {
    let a = auth::require(&s, &h, true).await?;
    auth::rate(&s, "two-factor-enable", &a.user.id.to_string(), 300, 10).await?;
    let mut tx = s.db.begin().await?;
    if lock_user(&mut tx, &a).await? {
        return Err(bad("已启用二步验证"));
    }
    let pending:Option<String>=sqlx::query_scalar("SELECT pending_secret FROM user_second_factors WHERE user_id=$1 AND pending_session=$2 AND pending_until>now()")
        .bind(a.user.id).bind(a.session_id).fetch_optional(&mut *tx).await?;
    let pending = pending.ok_or_else(|| bad("设置已过期，请重新生成验证器密钥"))?;
    if b.code.len() != 6 {
        return Err(bad(INVALID));
    }
    let counter = totp(&secrets::open(&s, &pending)?)?
        .check_current(&b.code)
        .ok_or_else(|| bad(INVALID))?;
    sqlx::query("UPDATE user_second_factors SET secret=$1,last_counter=$2,version=version+1,pending_secret='',pending_session=NULL,pending_until=NULL WHERE user_id=$3")
        .bind(pending).bind(counter as i64).bind(a.user.id).execute(&mut *tx).await?;
    sqlx::query("UPDATE users SET two_factor_enabled=true,edit_version=edit_version+1 WHERE id=$1")
        .bind(a.user.id)
        .execute(&mut *tx)
        .await?;
    let codes = new_backups(&s, &mut tx, a.user.id).await?;
    sqlx::query("DELETE FROM sessions WHERE user_id=$1 AND id<>$2")
        .bind(a.user.id)
        .bind(a.session_id)
        .execute(&mut *tx)
        .await?;
    auth::event(
        &mut tx,
        Some(a.user.id),
        "account.two_factor_enabled",
        Some(a.user.id),
        "",
    )
    .await?;
    tx.commit().await?;
    Ok(Json(json!({"enabled":true,"backup_codes":codes})))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Change {
    password: String,
    code: String,
}
pub async fn disable(
    State(s): State<App>,
    h: HeaderMap,
    Json(b): Json<Change>,
) -> Api<Json<Value>> {
    let a = password(&s, &h, b.password).await?;
    let mut tx = s.db.begin().await?;
    if !lock_user(&mut tx, &a).await? {
        return Err(bad("尚未启用二步验证"));
    }
    if b.code.len() > 64 || !consume(&s, &mut tx, a.user.id, &b.code).await? {
        return Err(bad(INVALID));
    }
    clear(&mut tx, a.user.id).await?;
    sqlx::query("DELETE FROM sessions WHERE user_id=$1 AND id<>$2")
        .bind(a.user.id)
        .bind(a.session_id)
        .execute(&mut *tx)
        .await?;
    auth::event(
        &mut tx,
        Some(a.user.id),
        "account.two_factor_disabled",
        Some(a.user.id),
        "",
    )
    .await?;
    tx.commit().await?;
    Ok(Json(json!({"enabled":false})))
}
pub async fn backups(
    State(s): State<App>,
    h: HeaderMap,
    Json(b): Json<Change>,
) -> Api<Json<Value>> {
    let a = password(&s, &h, b.password).await?;
    let mut tx = s.db.begin().await?;
    if !lock_user(&mut tx, &a).await? {
        return Err(bad("尚未启用二步验证"));
    }
    if b.code.len() > 64 || !consume(&s, &mut tx, a.user.id, &b.code).await? {
        return Err(bad(INVALID));
    }
    let codes = new_backups(&s, &mut tx, a.user.id).await?;
    auth::event(
        &mut tx,
        Some(a.user.id),
        "account.two_factor_backups",
        Some(a.user.id),
        "",
    )
    .await?;
    tx.commit().await?;
    Ok(Json(json!({"backup_codes":codes})))
}
async fn clear(tx: &mut Tx<'_>, uid: i64) -> Api<()> {
    sqlx::query(
        "UPDATE users SET two_factor_enabled=false,edit_version=edit_version+1 WHERE id=$1",
    )
    .bind(uid)
    .execute(&mut **tx)
    .await?;
    sqlx::query("UPDATE user_second_factors SET secret='',version=version+1,last_counter=-1,pending_secret='',pending_session=NULL,pending_until=NULL WHERE user_id=$1").bind(uid).execute(&mut **tx).await?;
    sqlx::query("DELETE FROM second_factor_backups WHERE user_id=$1")
        .bind(uid)
        .execute(&mut **tx)
        .await?;
    sqlx::query("DELETE FROM login_challenges WHERE user_id=$1")
        .bind(uid)
        .execute(&mut **tx)
        .await?;
    Ok(())
}
pub async fn admin_disable(
    State(s): State<App>,
    h: HeaderMap,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    Path(id): Path<i64>,
    Json(b): Json<Password>,
) -> Api<Json<Value>> {
    let a = auth::admin(&s, &h, true).await?;
    auth::rate(&s, "two-factor-admin", &a.user.id.to_string(), 300, 10).await?;
    if id == a.user.id {
        return Err(bad("请在账户安全中关闭自己的二步验证"));
    }
    if b.password.len() > 128 || !auth::verify(b.password, a.user.password_hash.clone()).await {
        return Err(bad("管理员密码不正确"));
    }
    let mut tx = s.db.begin().await?;
    // Lock both accounts in deterministic order, then recheck admin identity.
    sqlx::query("SELECT id FROM users WHERE id=ANY($1) ORDER BY id FOR UPDATE")
        .bind(vec![id, a.user.id])
        .fetch_all(&mut *tx)
        .await?;
    lock_user(&mut tx, &a).await?;
    let role: String = sqlx::query_scalar("SELECT role FROM users WHERE id=$1")
        .bind(a.user.id)
        .fetch_one(&mut *tx)
        .await?;
    if role != "admin" {
        return Err(crate::unauthorized());
    }
    let on: Option<bool> = sqlx::query_scalar(
        "SELECT two_factor_enabled FROM users WHERE id=$1 AND deleted_at IS NULL",
    )
    .bind(id)
    .fetch_optional(&mut *tx)
    .await?;
    if on != Some(true) {
        return Err(bad("用户不存在或未启用二步验证"));
    }
    clear(&mut tx, id).await?;
    sqlx::query("DELETE FROM sessions WHERE user_id=$1")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    auth::event(
        &mut tx,
        Some(a.user.id),
        "admin.two_factor_disabled",
        Some(id),
        &client_ip(&s, &h, peer),
    )
    .await?;
    tx.commit().await?;
    Ok(Json(json!({"ok":true})))
}

#[cfg(test)]
mod tests {
    #[test]
    fn rfc6238_sha1_six_digits_and_time_window() {
        let t = super::totp("GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ").unwrap();
        assert_eq!(t.generate(59).to_string(), "287082");
        assert_eq!(t.generate(1111111109).to_string(), "081804");
        assert_eq!(t.check("287082", 59), Some(1));
        assert_eq!(t.check("287082", 121), None);
        assert_eq!(t.check("287082' OR 1=1", 59), None);
    }
}
