//! Purpose-bound, short-lived recovery codes; delivery is asynchronous and encrypted at rest.
use crate::{Api, App, auth, bad, client_ip, secrets, security};
use axum::{
    Json,
    extract::{ConnectInfo, State},
    http::HeaderMap,
};
use rand::Rng;
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::Row;
use std::net::SocketAddr;

const INVALID: &str = "邮箱或验证码无效、已过期或尝试次数已用尽，请重新获取验证码";
fn digest(s: &App, email: &str, code: &str) -> Vec<u8> {
    security::code_hash(s, &format!("password-reset:{email}"), code)
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    email: String,
    #[serde(default)]
    turnstile_token: String,
    #[serde(default)]
    image_captcha: crate::captcha::Proof,
}
pub async fn request(
    State(s): State<App>,
    h: HeaderMap,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    Json(b): Json<Request>,
) -> Api<Json<Value>> {
    let ip = client_ip(&s, &h, peer);
    auth::rate(&s, "recovery-send-ip", &ip, 3600, 15).await?;
    let email = auth::email(&b.email)?;
    let config = security::load(&s).await?;
    if config.smtp_host.is_empty() || config.smtp_from.is_empty() {
        return Err(bad("本站暂未配置找回密码邮件，请联系管理员"));
    }
    security::verify_captcha(
        &s,
        &config,
        &b.turnstile_token,
        &b.image_captcha,
        &ip,
        "password_reset",
    )
    .await?;
    let key = hex::encode(secrets::digest(&email));
    auth::rate(&s, "recovery-send-minute", &key, 60, 1).await?;
    auth::rate(&s, "recovery-send-account", &key, 3600, 5).await?;
    let code = format!("{:06}", rand::thread_rng().gen_range(0..1_000_000));
    let hash = digest(&s, &email, &code);
    let sealed = secrets::seal(&s, &code)?;
    // No SMTP call in the request: disabled, missing and existing accounts get the same response.
    // Do not apply registration whitelist/invitation rules to an existing account.
    let mut tx = s.db.begin().await?;
    auth::mail_budget(&mut tx, "recovery-send-global").await?;
    let user =
        sqlx::query("SELECT id,password_hash FROM users WHERE email=$1 AND enabled FOR UPDATE")
            .bind(&email)
            .fetch_optional(&mut *tx)
            .await?;
    if let Some(u) = user {
        sqlx::query("INSERT INTO password_recoveries(user_id,email,password_hash,code_hash,encrypted_code) VALUES($1,$2,$3,$4,$5) ON CONFLICT(user_id) DO UPDATE SET email=$2,password_hash=$3,code_hash=$4,encrypted_code=$5,expires_at=now()+interval '10 minutes',attempts=0,delivery_attempts=0,next_delivery=now(),delivered=false")
            .bind(u.get::<i64,_>("id")).bind(&email).bind(u.get::<String,_>("password_hash")).bind(hash).bind(sealed).execute(&mut *tx).await?;
        tx.commit().await?;
    }
    Ok(Json(
        json!({"ok":true,"message":"如果该邮箱对应可用账户，将收到找回密码验证码。请检查收件箱及垃圾邮件，验证码 10 分钟内有效。"}),
    ))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Reset {
    email: String,
    code: String,
    password: String,
    password_confirm: String,
    #[serde(default)]
    turnstile_token: String,
    #[serde(default)]
    image_captcha: crate::captcha::Proof,
}
pub async fn reset(
    State(s): State<App>,
    h: HeaderMap,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    Json(b): Json<Reset>,
) -> Api<Json<Value>> {
    let ip = client_ip(&s, &h, peer);
    auth::rate(&s, "recovery-reset-ip", &ip, 600, 30).await?;
    auth::rate(&s, "recovery-reset-global", "all", 60, 150).await?;
    let email = auth::email(&b.email)?;
    auth::rate(
        &s,
        "recovery-reset-account",
        &hex::encode(secrets::digest(&email)),
        600,
        15,
    )
    .await?;
    auth::password(&b.password)?;
    if b.password != b.password_confirm {
        return Err(bad("两次输入的密码不一致"));
    }
    if b.code.len() != 6 || !b.code.bytes().all(|c| c.is_ascii_digit()) {
        return Err(bad(INVALID));
    }
    security::verify_captcha(
        &s,
        &security::load(&s).await?,
        &b.turnstile_token,
        &b.image_captcha,
        &ip,
        "password_reset",
    )
    .await?;
    let mut tx = s.db.begin().await?;
    // Serialize with password/email/admin edits and login's final credential check.
    let user =
        sqlx::query("SELECT id,password_hash FROM users WHERE email=$1 AND enabled FOR UPDATE")
            .bind(&email)
            .fetch_optional(&mut *tx)
            .await?;
    let Some(user) = user else {
        return Err(bad(INVALID));
    };
    let uid = user.get::<i64, _>("id");
    let valid:Option<bool>=sqlx::query_scalar("UPDATE password_recoveries SET attempts=attempts+1 WHERE user_id=$1 AND email=$2 AND password_hash=$3 AND expires_at>now() AND attempts<5 RETURNING code_hash=$4")
        .bind(uid).bind(&email).bind(user.get::<String,_>("password_hash")).bind(digest(&s,&email,&b.code)).fetch_optional(&mut *tx).await?;
    if valid != Some(true) {
        // Persist failed attempts. Rolling this transaction back would permit unlimited guesses.
        tx.commit().await?;
        return Err(bad(INVALID));
    }
    let password_hash = auth::make_hash(b.password).await?;
    sqlx::query("UPDATE users SET password_hash=$1,edit_version=edit_version+1 WHERE id=$2")
        .bind(password_hash)
        .bind(uid)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM password_recoveries WHERE user_id=$1")
        .bind(uid)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM email_changes WHERE user_id=$1")
        .bind(uid)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM sessions WHERE user_id=$1")
        .bind(uid)
        .execute(&mut *tx)
        .await?;
    auth::event(
        &mut tx,
        Some(uid),
        "account.password_recovered",
        Some(uid),
        &ip,
    )
    .await?;
    tx.commit().await?;
    Ok(Json(json!({"ok":true,"login_required":true})))
}
/// A separate worker avoids delaying recovery mail behind bulk notices. Leases survive restarts.
pub async fn tick(s: &App) -> Api<()> {
    sqlx::query("DELETE FROM password_recoveries WHERE expires_at<=now() OR attempts>=5")
        .execute(&s.db)
        .await?;
    for _ in 0..10 {
        let row=sqlx::query("UPDATE password_recoveries r SET delivery_attempts=delivery_attempts+1,next_delivery=now()+interval '30 seconds' WHERE user_id=(SELECT p.user_id FROM password_recoveries p JOIN users u ON u.id=p.user_id WHERE NOT p.delivered AND p.delivery_attempts<3 AND p.next_delivery<=now() AND p.expires_at>now() AND p.attempts<5 AND u.enabled AND u.email=p.email AND u.password_hash=p.password_hash ORDER BY p.next_delivery FOR UPDATE OF p SKIP LOCKED LIMIT 1) RETURNING *").fetch_optional(&s.db).await?;
        let Some(r) = row else { break };
        let sealed: String = r.get("encrypted_code");
        let code = secrets::open(s, &sealed)?;
        let result =
            crate::mail::send_template(s, r.get("email"), "password_reset", json!({"code":code}))
                .await;
        if result.is_ok() {
            sqlx::query("UPDATE password_recoveries SET delivered=true,encrypted_code='' WHERE user_id=$1 AND code_hash=$2").bind(r.get::<i64,_>("user_id")).bind(r.get::<Vec<u8>,_>("code_hash")).execute(&s.db).await?;
        } else {
            tracing::warn!(
                "password recovery email delivery failed; pending attempts are bounded by expiry"
            );
        }
    }
    Ok(())
}
