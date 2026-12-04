use crate::{Api, App, auth, bad, client_ip, secrets};
use axum::{
    Json,
    extract::{ConnectInfo, State},
    http::HeaderMap,
};
use lettre::{AsyncSmtpTransport, Tokio1Executor, transport::smtp::authentication::Credentials};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::Row;
use std::{net::SocketAddr, time::Duration};
#[derive(Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CaptchaProvider {
    #[default]
    Turnstile,
    RecaptchaV2,
    RecaptchaV3,
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct GoogleKeys {
    pub site_key: String,
    pub secret: String,
}

impl GoogleKeys {
    fn prepare(&mut self, app: &App, previous: &Self) -> Api<()> {
        self.site_key = self.site_key.trim().to_owned();
        if self.site_key.len() > 256 || self.secret.len() > 2048 {
            return Err(bad("reCAPTCHA 密钥长度超出范围"));
        }
        self.secret = if self.secret.trim().is_empty() {
            if self.site_key != previous.site_key && !self.site_key.is_empty() {
                return Err(bad("更换 reCAPTCHA Site Key 时请同时填写配对的 Secret Key"));
            }
            previous.secret.clone()
        } else {
            secrets::seal(app, self.secret.trim())?
        };
        Ok(())
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub image_captcha_enabled: bool,
    pub email_verification: bool,
    pub disallow_alias: bool,
    pub invite_required: bool,
    pub invite_reusable: bool,
    pub email_whitelist: Vec<String>,
    pub captcha_provider: CaptchaProvider,
    pub recaptcha_v2: GoogleKeys,
    pub recaptcha_v3: GoogleKeys,
    pub recaptcha_min_score: f64,
    pub turnstile_enabled: bool,
    pub turnstile_register: bool,
    pub turnstile_login: bool,
    pub turnstile_site_key: String,
    pub turnstile_secret: String,
    pub smtp_host: String,
    pub smtp_port: u16,
    pub smtp_security: String,
    pub smtp_username: String,
    pub smtp_password: String,
    pub smtp_from: String,
    pub invite_code_limit: i64,
    pub commission_bps: i64,
    pub commission_first_only: bool,
    pub withdrawal_enabled: bool,
    pub withdrawal_methods: Vec<String>,
}
impl Default for Config {
    fn default() -> Self {
        Self {
            image_captcha_enabled: false,
            email_verification: false,
            disallow_alias: false,
            invite_required: false,
            invite_reusable: false,
            email_whitelist: vec![],
            // Legacy configurations without the master switch keep their existing scope gates.
            captcha_provider: CaptchaProvider::Turnstile,
            recaptcha_v2: GoogleKeys::default(),
            recaptcha_v3: GoogleKeys::default(),
            recaptcha_min_score: 0.5,
            turnstile_enabled: true,
            turnstile_register: false,
            turnstile_login: false,
            turnstile_site_key: String::new(),
            turnstile_secret: String::new(),
            smtp_host: String::new(),
            smtp_port: 465,
            smtp_security: "tls".into(),
            smtp_username: String::new(),
            smtp_password: String::new(),
            smtp_from: String::new(),
            invite_code_limit: 5,
            commission_bps: 0,
            commission_first_only: false,
            withdrawal_enabled: false,
            withdrawal_methods: vec![],
        }
    }
}
pub async fn load(s: &App) -> Api<Config> {
    let v: Value = sqlx::query_scalar("SELECT config FROM security_settings")
        .fetch_one(&s.db)
        .await?;
    serde_json::from_value(v).map_err(|_| bad("安全配置无法读取"))
}
impl Config {
    fn captcha_keys(&self) -> (&str, &str) {
        match self.captcha_provider {
            CaptchaProvider::Turnstile => (&self.turnstile_site_key, &self.turnstile_secret),
            CaptchaProvider::RecaptchaV2 => {
                (&self.recaptcha_v2.site_key, &self.recaptcha_v2.secret)
            }
            CaptchaProvider::RecaptchaV3 => {
                (&self.recaptcha_v3.site_key, &self.recaptcha_v3.secret)
            }
        }
    }
}
fn public_config(c: &Config) -> Value {
    json!({"captcha_provider":c.captcha_provider,"captcha_site_key":c.captcha_keys().0,"image_captcha_enabled":c.image_captcha_enabled,"email_verification":c.email_verification,"invite_required":c.invite_required,"email_whitelist":c.email_whitelist,"turnstile_enabled":c.turnstile_enabled,"turnstile_register":c.turnstile_enabled&&c.turnstile_register,"turnstile_login":c.turnstile_enabled&&c.turnstile_login,"turnstile_site_key":c.turnstile_site_key,"turnstile_recovery":c.turnstile_enabled&&(c.turnstile_login||c.turnstile_register),"email_login":!c.smtp_host.is_empty()&&!c.smtp_from.is_empty(),"password_recovery":!c.smtp_host.is_empty()&&!c.smtp_from.is_empty()})
}
pub async fn public(s: &App) -> Api<Value> {
    Ok(public_config(&load(s).await?))
}
fn redacted(mut c: Config, version: i64) -> Value {
    let smtp = !c.smtp_password.is_empty();
    let ts = !c.turnstile_secret.is_empty();
    let v2 = !c.recaptcha_v2.secret.is_empty();
    let v3 = !c.recaptcha_v3.secret.is_empty();
    c.recaptcha_v2.secret.clear();
    c.recaptcha_v3.secret.clear();
    c.smtp_password.clear();
    c.turnstile_secret.clear();
    json!({"config":c,"version":version,"has_smtp_password":smtp,"has_turnstile_secret":ts,"has_recaptcha_v2_secret":v2,"has_recaptcha_v3_secret":v3})
}
pub async fn settings(State(s): State<App>, h: HeaderMap) -> Api<Json<Value>> {
    auth::admin(&s, &h, false).await?;
    let row = sqlx::query("SELECT config,version FROM security_settings")
        .fetch_one(&s.db)
        .await?;
    let c: Config = serde_json::from_value(row.get("config")).map_err(|_| bad("配置无效"))?;
    Ok(Json(redacted(c, row.get("version"))))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Save {
    config: serde_json::Map<String, Value>,
    version: i64,
}
pub async fn save(
    State(s): State<App>,
    h: HeaderMap,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    Json(mut b): Json<Save>,
) -> Api<Json<Value>> {
    let a = auth::admin(&s, &h, true).await?;
    let mut tx = s.db.begin().await?;
    let row = sqlx::query("SELECT config,version FROM security_settings FOR UPDATE")
        .fetch_one(&mut *tx)
        .await?;
    if b.version != row.get::<i64, _>("version") {
        return Err(bad("配置已变化，请刷新后重试"));
    }
    let old: Config = serde_json::from_value(row.get("config")).map_err(|_| bad("配置无效"))?;
    // Older settings clients can save unrelated sections without resetting Google's protection.
    let previous = redacted(old.clone(), b.version);
    for field in [
        "captcha_provider",
        "recaptcha_v2",
        "recaptcha_v3",
        "recaptcha_min_score",
    ] {
        if !b.config.contains_key(field) {
            b.config
                .insert(field.into(), previous["config"][field].clone());
        }
    }
    let mut c: Config = serde_json::from_value(Value::Object(b.config))
        .map_err(|_| bad("安全配置或验证码类型无效"))?;
    c.recaptcha_v2.prepare(&s, &old.recaptcha_v2)?;
    c.recaptcha_v3.prepare(&s, &old.recaptcha_v3)?;
    if !(0.0..=1.0).contains(&c.recaptcha_min_score) {
        return Err(bad("reCAPTCHA v3 最低评分须介于 0 和 1 之间"));
    }
    if !(0..=100).contains(&c.invite_code_limit)
        || !(0..=10000).contains(&c.commission_bps)
        || c.email_whitelist.len() > 100
        || c.smtp_username.len() > 254
        || c.smtp_password.len() > 1024
        || c.turnstile_secret.len() > 2048
        || c.turnstile_site_key.len() > 256
    {
        return Err(bad("配置超出范围"));
    }
    for domain in &mut c.email_whitelist {
        *domain = domain.trim().trim_start_matches('@').to_ascii_lowercase();
        if !crate::certificates::host(domain)
            || !domain.contains('.')
            || domain.parse::<std::net::IpAddr>().is_ok()
        {
            return Err(bad("邮箱白名单请输入完整域名，不支持通配符"));
        }
    }
    c.email_whitelist.sort();
    c.email_whitelist.dedup();
    c.smtp_password = if c.smtp_password.is_empty() {
        old.smtp_password
    } else {
        secrets::seal(&s, &c.smtp_password)?
    };
    c.turnstile_secret = if c.turnstile_secret.is_empty() {
        old.turnstile_secret
    } else {
        secrets::seal(&s, &c.turnstile_secret)?
    };
    if !c.smtp_host.is_empty() {
        if !crate::certificates::host(&c.smtp_host)
            || c.smtp_port == 0
            || !["tls", "starttls"].contains(&c.smtp_security.as_str())
        {
            return Err(bad("邮件服务器或加密设置无效"));
        }
        auth::email(&c.smtp_from)?;
    }
    if c.email_verification && (c.smtp_host.is_empty() || c.smtp_from.is_empty()) {
        return Err(bad("请先配置邮件服务器"));
    }
    let (site_key, secret) = c.captcha_keys();
    if c.turnstile_enabled && (site_key.is_empty() || secret.is_empty()) {
        return Err(bad("启用人机验证需要 Site Key 和 Secret Key"));
    }
    c.withdrawal_methods.sort();
    c.withdrawal_methods.dedup();
    if c.withdrawal_methods
        .iter()
        .any(|m| !["alipay", "usdt"].contains(&m.as_str()))
        || (c.withdrawal_enabled && c.withdrawal_methods.is_empty())
    {
        return Err(bad("请选择支持的提现方式"));
    }
    let v = serde_json::to_value(&c).map_err(|_| bad("配置无效"))?;
    sqlx::query("UPDATE security_settings SET config=$1,version=version+1")
        .bind(v)
        .execute(&mut *tx)
        .await?;
    auth::event(
        &mut tx,
        Some(a.user.id),
        "site.security_settings",
        None,
        &client_ip(&s, &h, peer),
    )
    .await?;
    tx.commit().await?;
    Ok(Json(redacted(c, b.version + 1)))
}
pub async fn verify_captcha(
    s: &App,
    c: &Config,
    token: &str,
    proof: &crate::captcha::Proof,
    ip: &str,
    action: &str,
) -> Api<()> {
    crate::captcha::verify(s, c, proof, ip, action).await?;

    let enabled = if action == "password_reset" {
        c.turnstile_login || c.turnstile_register
    } else if action == "login" {
        c.turnstile_login
    } else {
        c.turnstile_register
    };
    if !c.turnstile_enabled || !enabled {
        return Ok(());
    }
    if token.is_empty() || token.len() > 16384 {
        return Err(bad("请完成人机验证"));
    }
    let secret = secrets::open(s, c.captcha_keys().1)?;
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(12))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|_| bad("验证服务不可用"))?;
    let request = match c.captcha_provider {
        CaptchaProvider::Turnstile => client
            .post("https://challenges.cloudflare.com/turnstile/v0/siteverify")
            .json(&json!({"secret":secret,"response":token,"remoteip":ip})),
        _ => client
            .post("https://www.google.com/recaptcha/api/siteverify")
            .form(&[
                ("secret", secret.as_str()),
                ("response", token),
                ("remoteip", ip),
            ]),
    };
    let r = request
        .send()
        .await
        .map_err(|_| bad("人机验证服务不可用，请稍后重试"))?;
    if !r.status().is_success() {
        return Err(bad("人机验证服务不可用，请稍后重试"));
    }
    let v: Value = r.json().await.map_err(|_| bad("人机验证响应无效"))?;
    let host = url::Url::parse(&s.origin)
        .ok()
        .and_then(|v| v.host_str().map(str::to_owned))
        .unwrap_or_default();
    let valid_host = v["hostname"] == host
        || match v["hostname"].as_str() {
            Some(h) if crate::certificates::host(h) && !h.contains(':') => {
                crate::domains::allowed(s, Some(&format!("https://{h}"))).await
            }
            _ => false,
        };
    if !valid_host || !valid_result(c, &v, action) {
        return Err(bad("人机验证失败或已过期，请重新验证"));
    }
    Ok(())
}
fn valid_result(c: &Config, result: &Value, action: &str) -> bool {
    if result["success"] != true
        || (!result["error-codes"].is_null()
            && !result["error-codes"].as_array().is_some_and(Vec::is_empty))
    {
        return false;
    }
    match c.captcha_provider {
        CaptchaProvider::Turnstile => result["action"] == action,
        CaptchaProvider::RecaptchaV2 => result.get("score").is_none(),
        CaptchaProvider::RecaptchaV3 => {
            result["action"] == action
                && result["score"]
                    .as_f64()
                    .is_some_and(|score| (c.recaptcha_min_score..=1.0).contains(&score))
        }
    }
}
pub fn check_domain(c: &Config, email: &str) -> Api<()> {
    if c.disallow_alias {
        let (local, domain) = email.split_once('@').unwrap_or(("", ""));
        if local.contains('+')
            || (["gmail.com", "googlemail.com"].contains(&domain)
                && (local.contains('.') || domain == "googlemail.com"))
        {
            return Err(bad(
                "不允许使用邮箱别名；Gmail 请使用不含点号的 gmail.com 主地址",
            ));
        }
    }
    let domain = email.rsplit('@').next().unwrap_or("");
    if !c.email_whitelist.is_empty() && !c.email_whitelist.iter().any(|v| v == domain) {
        return Err(bad("该邮箱后缀不在允许注册的白名单中"));
    }
    Ok(())
}
pub fn transport(s: &App, c: &Config) -> Api<AsyncSmtpTransport<Tokio1Executor>> {
    if c.smtp_host.is_empty() {
        return Err(bad("邮件服务器尚未配置"));
    }
    let b = if c.smtp_security == "starttls" {
        AsyncSmtpTransport::<Tokio1Executor>::starttls_relay(&c.smtp_host)
    } else {
        AsyncSmtpTransport::<Tokio1Executor>::relay(&c.smtp_host)
    }
    .map_err(|_| bad("邮件 TLS 配置无效"))?;
    let mut b = b.port(c.smtp_port).timeout(Some(Duration::from_secs(15)));
    if !c.smtp_username.is_empty() {
        b = b.credentials(Credentials::new(
            c.smtp_username.clone(),
            secrets::open(s, &c.smtp_password)?,
        ))
    }
    Ok(b.build())
}
#[derive(Deserialize)]
pub struct TestMail {
    recipient: String,
}
pub async fn smtp_test(
    State(s): State<App>,
    h: HeaderMap,
    Json(b): Json<TestMail>,
) -> Api<Json<Value>> {
    let a = auth::admin(&s, &h, true).await?;
    auth::rate(&s, "smtp-test", &a.user.id.to_string(), 60, 3).await?;
    let recipient = auth::email(&b.recipient)?;
    crate::mail::send(
        &s,
        &recipient,
        "Astriva 测试邮件",
        "这是一封实际发送的测试邮件。收到此邮件表示 SMTP 投递已成功。请同时检查垃圾邮件目录。",
    )
    .await?;
    Ok(Json(
        json!({"ok":true,"message":"SMTP 已接受投递，请检查收件箱与垃圾邮件"}),
    ))
}
pub fn code_hash(s: &App, email: &str, code: &str) -> Vec<u8> {
    secrets::digest(&format!("{}:{email}:{code}", hex::encode(s.data_key)))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SendCode {
    email: String,
    #[serde(default)]
    turnstile_token: String,
    #[serde(default)]
    image_captcha: crate::captcha::Proof,
    #[serde(default)]
    invite_code: String,
}
pub async fn send_code(
    State(s): State<App>,
    h: HeaderMap,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    Json(b): Json<SendCode>,
) -> Api<Json<Value>> {
    let ip = client_ip(&s, &h, peer);
    auth::rate(&s, "email-ip", &ip, 3600, 15).await?;
    auth::rate(&s, "email-global", "all", 3600, 200).await?;
    let email = auth::email(&b.email)?;
    let c = load(&s).await?;
    check_domain(&c, &email)?;
    let open: bool = sqlx::query_scalar("SELECT registration_open FROM site_settings")
        .fetch_one(&s.db)
        .await?;
    if !open || !c.email_verification {
        return Err(bad("当前未开放邮箱验证码注册"));
    }
    verify_captcha(
        &s,
        &c,
        &b.turnstile_token,
        &b.image_captcha,
        &ip,
        "register",
    )
    .await?;
    if c.invite_required {
        let valid:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM invite_codes c JOIN users u ON u.id=c.owner_id WHERE c.code=$1 AND (c.used_by IS NULL OR $2) AND u.enabled AND u.deleted_at IS NULL)").bind(&b.invite_code).bind(c.invite_reusable).fetch_one(&s.db).await?;
        if !valid {
            return Err(bad("请填写有效邀请码"));
        }
    }
    auth::rate(&s, "email-send", &email, 60, 1).await?;
    use rand::Rng;
    let code = format!("{:06}", rand::thread_rng().gen_range(0..1_000_000));
    let hash = code_hash(&s, &email, &code);
    let sealed = secrets::seal(&s, &code)?;
    // Identical public response and no SMTP work for either account state.
    sqlx::query("INSERT INTO email_codes(email,code_hash,expires_at,encrypted_code,delivered) SELECT $1,$2,now()+interval '10 minutes',$3,false WHERE NOT EXISTS(SELECT 1 FROM users WHERE email=$1) ON CONFLICT(email) DO UPDATE SET code_hash=$2,expires_at=now()+interval '10 minutes',attempts=0,encrypted_code=$3,delivery_attempts=0,next_delivery=now(),delivered=false")
        .bind(&email).bind(hash).bind(sealed).execute(&s.db).await?;
    Ok(Json(json!({"ok":true})))
}
pub async fn registration_tick(s: &App) -> Api<()> {
    sqlx::query("DELETE FROM email_codes WHERE expires_at<=now()")
        .execute(&s.db)
        .await?;
    for _ in 0..10 {
        // Atomically lease a bounded batch. No database lock is held during SMTP.
        let row = sqlx::query("UPDATE email_codes SET delivery_attempts=delivery_attempts+1,next_delivery=now()+interval '30 seconds' WHERE email=(SELECT email FROM email_codes WHERE NOT delivered AND delivery_attempts<3 AND next_delivery<=now() AND expires_at>now() AND attempts<5 AND encrypted_code<>'' ORDER BY next_delivery FOR UPDATE SKIP LOCKED LIMIT 1) RETURNING email,code_hash,encrypted_code")
            .fetch_optional(&s.db).await?;
        let Some(row) = row else { break };
        let email: String = row.get("email");
        let hash: Vec<u8> = row.get("code_hash");
        let code = secrets::open(s, row.get("encrypted_code"))?;
        let result = crate::mail::send_template(
            s,
            &email,
            "verification",
            json!({"code":code,"purpose":"注册"}),
        )
        .await;
        if result.is_ok() {
            // A delayed send cannot mark a newer challenge as delivered.
            sqlx::query("UPDATE email_codes SET delivered=true,encrypted_code='' WHERE email=$1 AND code_hash=$2")
                .bind(email).bind(hash).execute(&s.db).await?;
        } else {
            tracing::warn!("registration email delivery failed; retries are bounded by expiry");
        }
    }
    Ok(())
}
pub async fn check_code(s: &App, email: &str, code: &str) -> Api<()> {
    let hash = code_hash(s, email, code);
    let valid:Option<bool>=sqlx::query_scalar("UPDATE email_codes SET attempts=attempts+1 WHERE email=$1 AND expires_at>now() AND attempts<5 RETURNING code_hash=$2").bind(email).bind(hash).fetch_optional(&s.db).await?;
    if valid != Some(true) {
        return Err(bad("邮箱验证码错误、过期或尝试次数已用尽"));
    }
    Ok(())
}
pub async fn consume_registration(
    s: &App,
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    email: &str,
    code: &str,
    invite: &str,
) -> Api<Option<i64>> {
    let v: Value = sqlx::query_scalar("SELECT config FROM security_settings FOR SHARE")
        .fetch_one(&mut **tx)
        .await?;
    let c: Config = serde_json::from_value(v).map_err(|_| bad("配置无效"))?;
    check_domain(&c, email)?;
    if c.disallow_alias && alias_exists(tx, email, 0).await? {
        return Err(bad("该邮箱主地址或别名已注册"));
    }
    if c.email_verification {
        let n=sqlx::query("DELETE FROM email_codes WHERE email=$1 AND code_hash=$2 AND expires_at>now() AND attempts<=5").bind(email).bind(code_hash(s,email,code)).execute(&mut **tx).await?.rows_affected();
        if n == 0 {
            return Err(bad("邮箱验证码无效，请重新获取"));
        }
    }
    if invite.is_empty() {
        if c.invite_required {
            return Err(bad("当前注册需要邀请码"));
        }
        return Ok(None);
    }
    let owner:Option<i64>=sqlx::query_scalar("SELECT c.owner_id FROM invite_codes c JOIN users u ON u.id=c.owner_id WHERE c.code=$1 AND (c.used_by IS NULL OR $2) AND u.enabled AND u.deleted_at IS NULL FOR UPDATE OF c").bind(invite).bind(c.invite_reusable).fetch_optional(&mut **tx).await?;
    owner.map(Some).ok_or_else(|| bad("邀请码不存在或已使用"))
}

pub async fn alias_exists(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    email: &str,
    exclude: i64,
) -> Api<bool> {
    Ok(sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM users WHERE id<>$2 AND (CASE WHEN split_part(email,'@',2) IN('gmail.com','googlemail.com') THEN replace(split_part(split_part(email,'@',1),'+',1),'.','')||'@gmail.com' ELSE split_part(split_part(email,'@',1),'+',1)||'@'||split_part(email,'@',2) END)=$1)").bind(email).bind(exclude).fetch_one(&mut **tx).await?)
}

#[cfg(test)]
mod recaptcha_tests {
    use super::*;

    #[test]
    fn google_results_match_the_configured_version_action_and_score() {
        let mut c = Config {
            captcha_provider: CaptchaProvider::RecaptchaV3,
            ..Config::default()
        };
        let ok = json!({"success":true, "action":"login", "score":0.5});
        assert!(valid_result(&c, &ok, "login"));
        assert!(!valid_result(&c, &ok, "register"));
        for change in [
            json!({"score":0.4}),
            json!({"score":1.1}),
            json!({"score":null}),
            json!({"success":false}),
            json!({"error-codes":["over-quota"]}),
        ] {
            let mut v = ok.clone();
            v.as_object_mut()
                .unwrap()
                .extend(change.as_object().unwrap().clone());
            assert!(!valid_result(&c, &v, "login"));
        }
        c.captcha_provider = CaptchaProvider::RecaptchaV2;
        assert!(valid_result(&c, &json!({"success":true}), "register"));
        assert!(!valid_result(&c, &ok, "login"));
    }
    #[test]
    fn google_secrets_remain_server_side() {
        let c = Config {
            recaptcha_v2: GoogleKeys {
                site_key: "public".into(),
                secret: "private-two".into(),
            },
            recaptcha_v3: GoogleKeys {
                site_key: "public-three".into(),
                secret: "private-three".into(),
            },
            captcha_provider: CaptchaProvider::RecaptchaV2,
            ..Config::default()
        };
        assert_eq!(public_config(&c)["captcha_site_key"], "public");
        for output in [public_config(&c), redacted(c, 1)] {
            assert!(!output.to_string().contains("private-"));
        }
    }
}

#[cfg(test)]
mod master_switch_tests {
    #[test]
    fn legacy_scopes_and_master_gate() {
        let mut c: super::Config =
            serde_json::from_value(serde_json::json!({"turnstile_login":true})).unwrap();
        assert!(c.turnstile_enabled);
        assert_eq!(super::public_config(&c)["turnstile_login"], true);
        c.turnstile_enabled = false;
        c.image_captcha_enabled = true;
        let p = super::public_config(&c);
        assert_eq!(p["turnstile_login"], false);
        assert_eq!(p["turnstile_register"], false);
        assert_eq!(p["turnstile_recovery"], false);
        assert_eq!(p["image_captcha_enabled"], true);
        c.turnstile_enabled = true;
        assert_eq!(super::public_config(&c)["turnstile_recovery"], true);
        assert!(!c.turnstile_register);
    }
}
