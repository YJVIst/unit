//! Telegram binding, signed webhooks and transactional notification delivery.
use crate::{Api, App, auth, bad, secrets, security};
use axum::{
    Json,
    extract::{Path, State},
    http::HeaderMap,
};
use rand::Rng;
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::{Postgres, Row, Transaction};
use std::time::Duration;
type Tx<'a> = Transaction<'a, Postgres>;
fn money(n: i64) -> String {
    format!("¥{}.{:02}", n / 100, n % 100)
}
fn clipped(s: &str) -> String {
    s.chars().take(3500).collect()
}
async fn call(s: &App, token: &str, method: &str, body: Value) -> Api<Value> {
    let mut base = "https://api.telegram.org".to_string();
    // An isolated loopback *_test database may use the protocol simulator; never production.
    if let Ok(test) = std::env::var("ASTRIVA_TELEGRAM_TEST_API") {
        let u = reqwest::Url::parse(&test).map_err(|_| bad("测试 Telegram 地址无效"))?;
        if !s.origin.starts_with("http://127.0.0.1:")
            || !s
                .db
                .connect_options()
                .get_database()
                .unwrap_or("")
                .ends_with("_test")
            || u.scheme() != "http"
            || u.host_str() != Some("127.0.0.1")
        {
            return Err(bad("Telegram 测试地址仅允许隔离的本机测试实例"));
        }
        base = test.trim_end_matches('/').to_owned();
    }
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(12))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|_| bad("Telegram 客户端初始化失败"))?;
    let mut r = client
        .post(format!("{base}/bot{token}/{method}"))
        .json(&body)
        .send()
        .await
        .map_err(|_| bad("Telegram 请求失败，请检查令牌或网络"))?;
    let mut bytes = Vec::new();
    while let Some(chunk) = r.chunk().await.map_err(|_| bad("Telegram 响应读取失败"))? {
        if bytes.len() + chunk.len() > 131072 {
            return Err(bad("Telegram 响应过大"));
        }
        bytes.extend_from_slice(&chunk);
    }
    let v: Value = serde_json::from_slice(&bytes).map_err(|_| bad("Telegram 响应无效"))?;
    if v["ok"] != true {
        return Err(bad(
            "Telegram 拒绝请求，请检查机器人令牌、Webhook HTTPS 地址或聊天权限",
        ));
    }
    Ok(v["result"].clone())
}
fn base_url(base: &str, origin: &str) -> Api<String> {
    let text = if base.trim().is_empty() {
        origin
    } else {
        base.trim()
    };
    let u = reqwest::Url::parse(text).map_err(|_| bad("Webhook Base URL 无效"))?;
    if u.scheme() != "https"
        || u.host_str().is_none()
        || !u.username().is_empty()
        || u.password().is_some()
        || u.query().is_some()
        || u.fragment().is_some()
        || !matches!(u.port_or_known_default(), Some(443 | 80 | 88 | 8443))
    {
        return Err(bad(
            "Webhook Base URL 必须为不含账号、查询参数和片段的 HTTPS 基础地址，端口须为 443、80、88 或 8443",
        ));
    }
    if u.path().contains("/api/telegram/webhook") {
        return Err(bad("这里只填写基础地址，无需填写 Webhook 回调路径"));
    }
    Ok(text.trim_end_matches('/').to_owned())
}
pub async fn settings(State(s): State<App>, h: HeaderMap) -> Api<Json<Value>> {
    auth::admin(&s, &h, false).await?;
    let r = sqlx::query("SELECT * FROM telegram_settings")
        .fetch_one(&s.db)
        .await?;
    let base: String = r.get("base_url");
    let root = if base.is_empty() {
        s.origin.clone()
    } else {
        base.clone()
    };
    let path: String = r.get("hook_path");
    let failures: i64 =
        sqlx::query_scalar("SELECT count(*) FROM telegram_jobs WHERE status='failed'")
            .fetch_one(&s.db)
            .await?;
    Ok(Json(
        json!({"enabled":r.get::<bool,_>("enabled"),"guide":r.get::<bool,_>("guide"),"base_url":base,"effective_base_url":root,"using_site_url":base.is_empty(),"has_token":!r.get::<String,_>("token").is_empty(),"username":r.get::<String,_>("username"),"bot_id":r.get::<Option<i64>,_>("bot_id"),"webhook_url":if path.is_empty(){String::new()}else{format!("{root}/api/telegram/webhook/{path}")},"version":r.get::<i64,_>("version"),"failed_notifications":failures}),
    ))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    enabled: bool,
    guide: bool,
    #[serde(default)]
    token: String,
    #[serde(default)]
    base_url: String,
    version: i64,
}
pub async fn save(State(s): State<App>, h: HeaderMap, Json(b): Json<Config>) -> Api<Json<Value>> {
    let a = auth::admin(&s, &h, true).await?;
    let mut tx = s.db.begin().await?;
    sqlx::query("SELECT pg_advisory_xact_lock(738124)")
        .execute(&mut *tx)
        .await?;
    let old = sqlx::query("SELECT * FROM telegram_settings FOR UPDATE")
        .fetch_one(&mut *tx)
        .await?;
    if old.get::<i64, _>("version") != b.version {
        return Err(bad("Telegram 设置已变化，请刷新后重试"));
    }
    let stored: String = old.get("token");
    let token = if b.token.trim().is_empty() {
        if stored.is_empty() {
            String::new()
        } else {
            secrets::open(&s, &stored)?
        }
    } else {
        b.token.trim().to_owned()
    };
    if !token.is_empty()
        && !(token.split_once(':').is_some_and(|(id, key)| {
            !id.is_empty()
                && id.bytes().all(|c| c.is_ascii_digit())
                && (20..=120).contains(&key.len())
                && key
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"_-".contains(&c))
        }))
    {
        return Err(bad("机器人令牌格式无效"));
    }
    let root = if b.enabled || !b.base_url.trim().is_empty() {
        base_url(&b.base_url, &s.origin)?
    } else {
        s.origin.clone()
    };
    let path = auth::random_token();
    let secret = auth::random_token();
    let mut bot: Option<i64> = old.get("bot_id");
    let mut username: String = old.get("username");
    if b.enabled {
        if token.is_empty() {
            return Err(bad("请填写机器人令牌"));
        }
        let me = call(&s, &token, "getMe", json!({})).await?;
        bot = me["id"].as_i64().filter(|n| *n > 0);
        username = me["username"].as_str().unwrap_or("").into();
        if bot.is_none() || me["is_bot"] != true || username.is_empty() {
            return Err(bad("机器人身份校验失败"));
        }
        call(&s,&token,"setWebhook",json!({"url":format!("{root}/api/telegram/webhook/{path}"),"secret_token":secret,"allowed_updates":["message"],"drop_pending_updates":false})).await?;
    } else if old.get::<bool, _>("enabled") && !stored.is_empty() {
        call(
            &s,
            &secrets::open(&s, &stored)?,
            "deleteWebhook",
            json!({"drop_pending_updates":false}),
        )
        .await?;
    }
    sqlx::query("UPDATE telegram_settings SET enabled=$1,guide=$2,token=$3,base_url=$4,bot_id=$5,username=$6,hook_path=$7,hook_secret=$8,version=version+1,configured_at=now()")
 .bind(b.enabled).bind(b.guide).bind(if token.is_empty(){String::new()}else{secrets::seal(&s,&token)?}).bind(b.base_url.trim().trim_end_matches('/')).bind(bot).bind(username).bind(path).bind(secrets::seal(&s,&secret)?).execute(&mut *tx).await?;
    auth::event(&mut tx, Some(a.user.id), "telegram.settings", None, "").await?;
    tx.commit().await?;
    settings(State(s), h).await
}
pub async fn me(State(s): State<App>, h: HeaderMap) -> Api<Json<Value>> {
    let a = auth::require(&s, &h, false).await?;
    let c = sqlx::query("SELECT enabled,guide,bot_id,username FROM telegram_settings")
        .fetch_one(&s.db)
        .await?;
    let binding: Option<Value> = sqlx::query_scalar(
        "SELECT to_jsonb(b)-'user_id' FROM telegram_bindings b WHERE user_id=$1",
    )
    .bind(a.user.id)
    .fetch_optional(&s.db)
    .await?;
    Ok(Json(
        json!({"enabled":c.get::<bool,_>("enabled"),"guide":c.get::<bool,_>("guide"),"bot_id":c.get::<Option<i64>,_>("bot_id"),"bot_username":c.get::<String,_>("username"),"binding":binding}),
    ))
}
pub async fn bind_key(State(s): State<App>, h: HeaderMap) -> Api<Json<Value>> {
    let a = auth::require(&s, &h, true).await?;
    auth::rate(&s, "telegram-bind", &a.user.id.to_string(), 60, 5).await?;
    let mut tx = s.db.begin().await?;
    let c = sqlx::query("SELECT bot_id,username FROM telegram_settings WHERE enabled FOR SHARE")
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(|| bad("Telegram 尚未启用"))?;
    sqlx::query("SELECT id FROM users WHERE id=$1 FOR UPDATE")
        .bind(a.user.id)
        .execute(&mut *tx)
        .await?;
    let exists: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM telegram_bindings WHERE user_id=$1)")
            .bind(a.user.id)
            .fetch_one(&mut *tx)
            .await?;
    if exists {
        return Err(bad("请先通过邮箱验证码解除现有绑定"));
    }
    let key = auth::random_token();
    sqlx::query("INSERT INTO telegram_bind_keys(user_id,bot_id,token_hash) VALUES($1,$2,$3) ON CONFLICT(user_id) DO UPDATE SET bot_id=$2,token_hash=$3,expires_at=now()+interval '10 minutes'").bind(a.user.id).bind(c.get::<i64,_>("bot_id")).bind(secrets::digest(&key)).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(Json(
        json!({"key":key,"url":format!("https://t.me/{}?start={key}",c.get::<String,_>("username")),"expires_in":600}),
    ))
}
async fn enqueue(
    tx: &mut Tx<'_>,
    uid: i64,
    body: &str,
    key: &str,
    ticket: Option<i64>,
    admin: bool,
) -> Api<()> {
    sqlx::query("INSERT INTO telegram_jobs(user_id,bot_id,telegram_id,body,dedupe,ticket_id,admin_required) SELECT b.user_id,b.bot_id,b.telegram_id,$2,$3||':'||b.user_id::text,$4,$5 FROM telegram_bindings b JOIN users u ON u.id=b.user_id JOIN telegram_settings c ON c.bot_id=b.bot_id AND c.enabled WHERE b.user_id=$1 AND u.enabled AND u.deleted_at IS NULL AND (NOT $5 OR u.role='admin') ON CONFLICT(dedupe) DO NOTHING").bind(uid).bind(clipped(body)).bind(key).bind(ticket).bind(admin).execute(&mut **tx).await?;
    Ok(())
}
async fn ack(tx: &mut Tx<'_>, bot: i64, chat: i64, text: &str, update: i64) -> Api<()> {
    sqlx::query("INSERT INTO telegram_jobs(bot_id,telegram_id,body,dedupe) VALUES($1,$2,$3,$4) ON CONFLICT DO NOTHING").bind(bot).bind(chat).bind(text).bind(format!("ack:{bot}:{update}")).execute(&mut **tx).await?;
    Ok(())
}
fn mail_text(kind: &str, v: &Value) -> Option<String> {
    let get = |k: &str| v[k].as_str().unwrap_or("");
    Some(match kind {
        "login" => format!(
            "账户登录提醒\n时间：{}\nIP：{}\n如非本人操作，请修改密码并退出其他会话。",
            get("time"),
            get("ip")
        ),
        "notice" => format!("站点通知\n{}", get("message")),
        "expiry" => format!(
            "套餐即将到期\n套餐：{}\n到期时间：{}",
            get("plan"),
            get("expires")
        ),
        "metered_low" => format!(
            "按量套餐余额提醒\n可用余额 {}，已达到您设置的 {} 提醒线。余额用尽后节点将暂停。",
            get("balance"),
            get("threshold")
        ),
        "traffic" => format!("流量提醒\n套餐「{}」本期流量已使用至少 80%。", get("plan")),
        "auto_renew_success" => format!(
            "自动续费成功\n套餐：{}\n周期：{}\n扣款：{}\n账户余额：{}\n新的到期时间：{}\n订单号：{}",
            get("plan"),
            get("cycle"),
            get("amount"),
            get("balance"),
            get("expires"),
            get("order")
        ),
        "auto_renew_attention" => format!(
            "自动续费提醒\n套餐：{}\n{}\n到期时间：{}",
            get("plan"),
            get("message"),
            get("expires")
        ),
        _ => return None,
    })
}
pub async fn mail_transaction(
    tx: &mut Tx<'_>,
    to: &str,
    kind: &str,
    vars: &Value,
    dedupe: &str,
) -> Api<()> {
    if let Some(text) = mail_text(kind, vars) {
        let uid: Option<i64> = sqlx::query_scalar(
            "SELECT id FROM users WHERE email=$1 AND enabled AND deleted_at IS NULL",
        )
        .bind(to)
        .fetch_optional(&mut **tx)
        .await?;
        if let Some(uid) = uid {
            enqueue(tx, uid, &text, &format!("mail:{dedupe}"), None, false).await?;
        }
    }
    Ok(())
}
pub async fn mail_event(s: &App, to: &str, kind: &str, vars: &Value, dedupe: &str) -> Api<()> {
    if mail_text(kind, vars).is_none() {
        return Ok(());
    }
    let mut tx = s.db.begin().await?;
    mail_transaction(&mut tx, to, kind, vars, dedupe).await?;
    tx.commit().await?;
    Ok(())
}
pub async fn expired(tx: &mut Tx<'_>, uid: i64, gid: i64) -> Api<()> {
    enqueue(
        tx,
        uid,
        "套餐已到期，订阅授权已撤销。请登录面板选择套餐后重新获取订阅。",
        &format!("expired:{gid}"),
        None,
        false,
    )
    .await
}
pub async fn purchase(tx: &mut Tx<'_>, id: i64) -> Api<()> {
    let o=sqlx::query("SELECT o.*,u.email FROM orders o JOIN users u ON u.id=o.user_id WHERE o.id=$1 AND o.status='paid'").bind(id).fetch_one(&mut **tx).await?;
    let text = format!(
        "购买成功\n订单：{}\n套餐：{}\n支付金额：{}",
        o.get::<String, _>("number"),
        o.get::<String, _>("plan_name"),
        money(o.get::<i64, _>("amount_cents") + o.get::<i64, _>("fee_cents"))
    );
    if !o.get::<bool, _>("auto_renew") {
        enqueue(
            tx,
            o.get("user_id"),
            &text,
            &format!("purchase:{id}"),
            None,
            false,
        )
        .await?;
    }
    let admins: Vec<i64> = sqlx::query_scalar(
        "SELECT id FROM users WHERE role='admin' AND enabled AND deleted_at IS NULL",
    )
    .fetch_all(&mut **tx)
    .await?;
    for uid in admins {
        enqueue(
            tx,
            uid,
            &format!(
                "用户订单支付成功\n用户：{}\n{text}",
                o.get::<String, _>("email")
            ),
            &format!("admin-purchase:{id}"),
            None,
            true,
        )
        .await?;
    }
    Ok(())
}
/// Enqueue once per alert opening, in the same transaction as the alert/action.
/// Existing open alerts are updated without calling this function. The version
/// distinguishes a later reopening from a retry of the same occurrence.
pub async fn doh_alert(tx: &mut Tx<'_>, id: i64) -> Api<()> {
    let r = sqlx::query("SELECT a.id,a.version,a.rule_name,a.kind,a.window_minutes,a.threshold,a.value,a.action,a.note,u.name,u.email,to_char(a.last_seen AT TIME ZONE 'Asia/Hong_Kong','YYYY-MM-DD HH24:MI:SS') AS occurred_at FROM doh_alerts a JOIN users u ON u.id=a.user_id CROSS JOIN builtin_doh_settings d WHERE a.id=$1 AND d.enabled")
        .bind(id).fetch_optional(&mut **tx).await?;
    let Some(r) = r else { return Ok(()) };
    let kind = match r.get::<&str, _>("kind") {
        "distinct_ips" => "来源 IP 数",
        "distinct_networks" => "来源网段数",
        "distinct_agents" => "客户端 UA 数",
        "queries" => "查询次数",
        "failures" => "失败次数",
        "nxdomain" => "不存在域名查询次数",
        _ => "观测值",
    };
    let action = match r.get::<&str, _>("action") {
        "freeze" => "已冻结订阅与 DoH 令牌",
        "disable_user" => "已停用账户",
        _ => "仅告警",
    };
    let note: &str = r.get("note");
    let body = format!(
        "DoH 异常告警 #{}\n用户：{}\n邮箱：{}\n规则：{}\n统计窗口：{} 分钟\n{}：{}（阈值：{}）\n处理结果：{}{}\n时间：{} HKT",
        id,
        r.get::<&str, _>("name"),
        r.get::<&str, _>("email"),
        r.get::<&str, _>("rule_name"),
        r.get::<i32, _>("window_minutes"),
        kind,
        r.get::<i64, _>("value"),
        r.get::<i64, _>("threshold"),
        action,
        if note.is_empty() {
            String::new()
        } else {
            format!("\n备注：{note}")
        },
        r.get::<&str, _>("occurred_at"),
    );
    // Only current, enabled administrators bound to the active bot receive
    // these messages. The delivery worker rechecks role/binding before sending.
    sqlx::query("INSERT INTO telegram_jobs(user_id,bot_id,telegram_id,body,dedupe,admin_required) SELECT u.id,b.bot_id,b.telegram_id,$1,$2||':'||u.id::text,true FROM users u JOIN telegram_bindings b ON b.user_id=u.id JOIN telegram_settings c ON c.bot_id=b.bot_id AND c.enabled WHERE u.role='admin' AND u.enabled AND u.deleted_at IS NULL ON CONFLICT(dedupe) DO NOTHING")
        .bind(clipped(&body)).bind(format!("doh-alert:{id}:{}", r.get::<i64, _>("version")))
        .execute(&mut **tx).await?;
    Ok(())
}

pub async fn subscription_alert(tx: &mut Tx<'_>, id: i64) -> Api<()> {
    let r = sqlx::query("SELECT a.id,a.version,a.rule_name,a.kind,a.window_minutes,a.threshold,a.value,a.action,a.note,u.name,u.email,to_char(a.last_seen AT TIME ZONE 'Asia/Hong_Kong','YYYY-MM-DD HH24:MI:SS') AS occurred_at FROM subscription_alerts a JOIN users u ON u.id=a.user_id WHERE a.id=$1")
        .bind(id).fetch_optional(&mut **tx).await?;
    let Some(r) = r else { return Ok(()) };
    let kind = match r.get::<&str, _>("kind") {
        "distinct_ips" => "来源 IP 数",
        "distinct_networks" => "来源网段数",
        "distinct_agents" => "客户端 UA 数",
        "requests" => "拉取次数",
        "failures" => "失败次数",
        "blocked" => "防火墙拦截次数",
        _ => "观测值",
    };
    let action = match r.get::<&str, _>("action") {
        "freeze" => "已冻结订阅及关联令牌",
        "disable_user" => "已停用账户",
        _ => "仅告警",
    };
    let note: &str = r.get("note");
    let body = format!(
        "订阅异常告警 #{}\n用户：{}\n邮箱：{}\n规则：{}\n统计窗口：{} 分钟\n{}：{}（阈值：{}）\n处理结果：{}{}\n时间：{} HKT",
        id,
        r.get::<&str, _>("name"),
        r.get::<&str, _>("email"),
        r.get::<&str, _>("rule_name"),
        r.get::<i32, _>("window_minutes"),
        kind,
        r.get::<i64, _>("value"),
        r.get::<i64, _>("threshold"),
        action,
        if note.is_empty() {
            String::new()
        } else {
            format!("\n备注：{note}")
        },
        r.get::<&str, _>("occurred_at"),
    );
    // Only current, enabled administrators bound to the active bot receive
    // these messages. The delivery worker rechecks role/binding before sending.
    sqlx::query("INSERT INTO telegram_jobs(user_id,bot_id,telegram_id,body,dedupe,admin_required) SELECT u.id,b.bot_id,b.telegram_id,$1,$2||':'||u.id::text,true FROM users u JOIN telegram_bindings b ON b.user_id=u.id JOIN telegram_settings c ON c.bot_id=b.bot_id AND c.enabled WHERE u.role='admin' AND u.enabled AND u.deleted_at IS NULL ON CONFLICT(dedupe) DO NOTHING")
        .bind(clipped(&body)).bind(format!("subscription-alert:{id}:{}", r.get::<i64, _>("version")))
        .execute(&mut **tx).await?;
    Ok(())
}

pub async fn ticket_message(tx: &mut Tx<'_>, mid: i64) -> Api<()> {
    let r=sqlx::query("SELECT CASE WHEN m.body='' THEN '[图片]' ELSE m.body END AS body,m.user_id AS author,t.id,t.subject,t.user_id,u.email FROM ticket_messages m JOIN tickets t ON t.id=m.ticket_id JOIN users u ON u.id=t.user_id WHERE m.id=$1").bind(mid).fetch_one(&mut **tx).await?;
    let id: i64 = r.get("id");
    let owner: i64 = r.get("user_id");
    let author: i64 = r.get("author");
    let text = format!(
        "工单 #{} · {}\n{}\n\n{}",
        id,
        r.get::<String, _>("subject"),
        if owner == author {
            "工单已提交，等待管理员处理"
        } else {
            "工单收到回复"
        },
        r.get::<String, _>("body")
    );
    enqueue(tx, owner, &text, &format!("ticket:{mid}"), Some(id), false).await?;
    let admins: Vec<i64> = sqlx::query_scalar(
        "SELECT id FROM users WHERE role='admin' AND enabled AND deleted_at IS NULL AND id<>$1",
    )
    .bind(author)
    .fetch_all(&mut **tx)
    .await?;
    for uid in admins {
        enqueue(
            tx,
            uid,
            &format!(
                "工单 #{} · {}\n用户：{}\n{}\n\n直接回复此条通知的文字，可回复该工单。",
                id,
                r.get::<String, _>("subject"),
                r.get::<String, _>("email"),
                r.get::<String, _>("body")
            ),
            &format!("admin-ticket:{mid}"),
            Some(id),
            true,
        )
        .await?;
    }
    Ok(())
}
pub async fn webhook(
    State(s): State<App>,
    Path(path): Path<String>,
    h: HeaderMap,
    Json(v): Json<Value>,
) -> Api<Json<Value>> {
    let mut tx = s.db.begin().await?;
    let c = sqlx::query("SELECT * FROM telegram_settings WHERE enabled AND hook_path=$1 FOR SHARE")
        .bind(path)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(crate::unauthorized)?;
    let given = h
        .get("x-telegram-bot-api-secret-token")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    if secrets::digest(given) != secrets::digest(&secrets::open(&s, c.get("hook_secret"))?) {
        return Err(crate::unauthorized());
    }
    let bot: i64 = c.get("bot_id");
    let update = v["update_id"]
        .as_i64()
        .filter(|v| *v >= 0)
        .ok_or_else(|| bad("Telegram 更新无效"))?;
    let n = sqlx::query(
        "INSERT INTO telegram_updates(bot_id,update_id) VALUES($1,$2) ON CONFLICT DO NOTHING",
    )
    .bind(bot)
    .bind(update)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if n == 0 {
        return Ok(Json(json!({"ok":true})));
    }
    let m = &v["message"];
    let chat = m["chat"]["id"].as_i64().unwrap_or(0);
    let sender = m["from"]["id"].as_i64().unwrap_or(0);
    if m["chat"]["type"] != "private" || chat <= 0 || chat != sender || m["from"]["is_bot"] == true
    {
        tx.commit().await?;
        return Ok(Json(json!({"ok":true})));
    }
    let text = m["text"].as_str().unwrap_or("");
    let username = m["from"]["username"]
        .as_str()
        .unwrap_or("")
        .chars()
        .take(64)
        .collect::<String>();
    if let Some(key) = text
        .strip_prefix("/start ")
        .or_else(|| text.strip_prefix("/bind "))
    {
        let candidate:Option<i64>=sqlx::query_scalar("SELECT user_id FROM telegram_bind_keys WHERE token_hash=$1 AND bot_id=$2 AND expires_at>now()").bind(secrets::digest(key.trim())).bind(bot).fetch_optional(&mut *tx).await?;
        let mut result = "绑定密钥无效或已过期，请在面板账户安全中重新生成。";
        if let Some(uid) = candidate {
            let active: bool = sqlx::query_scalar(
                "SELECT enabled AND deleted_at IS NULL FROM users WHERE id=$1 FOR UPDATE",
            )
            .bind(uid)
            .fetch_one(&mut *tx)
            .await?;
            let valid:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM telegram_bind_keys WHERE user_id=$1 AND token_hash=$2 AND bot_id=$3 AND expires_at>now())").bind(uid).bind(secrets::digest(key.trim())).bind(bot).fetch_one(&mut *tx).await?;
            if active && valid {
                let inserted=sqlx::query("INSERT INTO telegram_bindings(user_id,bot_id,telegram_id,username) VALUES($1,$2,$3,$4) ON CONFLICT DO NOTHING").bind(uid).bind(bot).bind(chat).bind(&username).execute(&mut *tx).await?.rows_affected();
                if inserted == 1 {
                    sqlx::query("DELETE FROM telegram_bind_keys WHERE user_id=$1")
                        .bind(uid)
                        .execute(&mut *tx)
                        .await?;
                    auth::event(&mut tx, Some(uid), "telegram.bind", Some(chat), "").await?;
                    result = "绑定成功。";
                } else {
                    result = "该面板账户或 Telegram 账户已有绑定，请先在面板中验证邮箱并解绑。";
                }
            }
        }
        ack(&mut tx, bot, chat, result, update).await?;
    } else if let Some(reply_id) = m["reply_to_message"]["message_id"].as_i64() {
        let candidate: Option<i64> = sqlx::query_scalar(
            "SELECT user_id FROM telegram_bindings WHERE bot_id=$1 AND telegram_id=$2",
        )
        .bind(bot)
        .bind(chat)
        .fetch_optional(&mut *tx)
        .await?;
        if let Some(uid) = candidate {
            sqlx::query("SELECT id FROM users WHERE id=$1 FOR SHARE")
                .bind(uid)
                .execute(&mut *tx)
                .await?;
        }
        let admin:Option<i64>=sqlx::query_scalar("SELECT b.user_id FROM telegram_bindings b JOIN users u ON u.id=b.user_id WHERE b.bot_id=$1 AND b.telegram_id=$2 AND u.enabled AND u.deleted_at IS NULL AND u.role='admin' FOR SHARE OF b").bind(bot).bind(chat).fetch_optional(&mut *tx).await?;
        let mut result = "无法提交回复，请确认工单通知及账户权限。";
        if let Some(uid) = admin {
            let ticket:Option<i64>=sqlx::query_scalar("SELECT ticket_id FROM telegram_jobs WHERE bot_id=$1 AND telegram_id=$2 AND message_id=$3 AND user_id=$4 AND admin_required AND status='sent' AND ticket_id IS NOT NULL LIMIT 1").bind(bot).bind(chat).bind(reply_id).bind(uid).fetch_optional(&mut *tx).await?;
            if let Some(tid) = ticket {
                let status: String =
                    sqlx::query_scalar("SELECT status FROM tickets WHERE id=$1 FOR UPDATE")
                        .bind(tid)
                        .fetch_one(&mut *tx)
                        .await?;
                if status == "closed" {
                    result = "工单已关闭，未提交回复。";
                } else if !text.trim().is_empty() && text.len() <= 8000 {
                    let mid:i64=sqlx::query_scalar("INSERT INTO ticket_messages(ticket_id,user_id,body) VALUES($1,$2,$3) RETURNING id").bind(tid).bind(uid).bind(text.trim()).fetch_one(&mut *tx).await?;
                    sqlx::query(
                        "UPDATE tickets SET status='answered',updated_at=now() WHERE id=$1",
                    )
                    .bind(tid)
                    .execute(&mut *tx)
                    .await?;
                    crate::mail::ticket_reply(&s, &mut tx, mid).await?;
                    ticket_message(&mut tx, mid).await?;
                    auth::event(&mut tx, Some(uid), "telegram.ticket_reply", Some(tid), "").await?;
                    result = "回复已提交到工单。";
                }
            }
        }
        ack(&mut tx, bot, chat, result, update).await?;
    } else {
        ack(
            &mut tx,
            bot,
            chat,
            "请在面板「账户安全」中生成绑定链接。",
            update,
        )
        .await?;
    }
    sqlx::query("UPDATE telegram_bindings SET username=$3 WHERE bot_id=$1 AND telegram_id=$2")
        .bind(bot)
        .bind(chat)
        .bind(username)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(Json(json!({"ok":true})))
}
fn unlink_hash(s: &App, uid: i64, code: &str) -> Vec<u8> {
    security::code_hash(s, &format!("telegram-unlink:{uid}"), code)
}
pub async fn unlink_request(State(s): State<App>, h: HeaderMap) -> Api<Json<Value>> {
    let a = auth::require(&s, &h, true).await?;
    auth::rate(&s, "telegram-unlink-minute", &a.user.id.to_string(), 60, 1).await?;
    auth::rate(&s, "telegram-unlink-hour", &a.user.id.to_string(), 3600, 5).await?;
    let config = security::load(&s).await?;
    if config.smtp_host.is_empty() || config.smtp_from.is_empty() {
        return Err(bad("请先配置邮件服务，解绑必须验证账户邮箱"));
    }
    let mut tx = s.db.begin().await?;
    let u = sqlx::query("SELECT email,password_hash FROM users WHERE id=$1 AND enabled FOR UPDATE")
        .bind(a.user.id)
        .fetch_one(&mut *tx)
        .await?;
    let b = sqlx::query("SELECT * FROM telegram_bindings WHERE user_id=$1 FOR UPDATE")
        .bind(a.user.id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(|| bad("尚未绑定 Telegram"))?;
    let code = format!("{:06}", rand::thread_rng().gen_range(0..1_000_000));
    sqlx::query("INSERT INTO telegram_unlinks(user_id,email,password_hash,bot_id,telegram_id,code_hash,encrypted_code) VALUES($1,$2,$3,$4,$5,$6,$7) ON CONFLICT(user_id) DO UPDATE SET email=$2,password_hash=$3,bot_id=$4,telegram_id=$5,code_hash=$6,encrypted_code=$7,expires_at=now()+interval '10 minutes',attempts=0,delivery_attempts=0,next_delivery=now(),delivered=false").bind(a.user.id).bind(u.get::<String,_>("email")).bind(u.get::<String,_>("password_hash")).bind(b.get::<i64,_>("bot_id")).bind(b.get::<i64,_>("telegram_id")).bind(unlink_hash(&s,a.user.id,&code)).bind(secrets::seal(&s,&code)?).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(Json(
        json!({"ok":true,"message":"解绑验证码已安排发送至账户邮箱，10 分钟内有效。"}),
    ))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Unlink {
    code: String,
}
pub async fn unlink(State(s): State<App>, h: HeaderMap, Json(b): Json<Unlink>) -> Api<Json<Value>> {
    let a = auth::require(&s, &h, true).await?;
    auth::rate(
        &s,
        "telegram-unlink-confirm",
        &a.user.id.to_string(),
        600,
        15,
    )
    .await?;
    if b.code.len() != 6 || !b.code.bytes().all(|v| v.is_ascii_digit()) {
        return Err(bad("请填写 6 位解绑邮箱验证码"));
    }
    let mut tx = s.db.begin().await?;
    sqlx::query("SELECT id FROM users WHERE id=$1 FOR UPDATE")
        .bind(a.user.id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("SELECT user_id FROM telegram_bindings WHERE user_id=$1 FOR UPDATE")
        .bind(a.user.id)
        .fetch_optional(&mut *tx)
        .await?;
    let valid:Option<bool>=sqlx::query_scalar("UPDATE telegram_unlinks r SET attempts=attempts+1 FROM users u,telegram_bindings b WHERE r.user_id=$1 AND u.id=r.user_id AND b.user_id=r.user_id AND u.email=r.email AND u.password_hash=r.password_hash AND b.bot_id=r.bot_id AND b.telegram_id=r.telegram_id AND r.expires_at>now() AND r.attempts<5 RETURNING r.code_hash=$2").bind(a.user.id).bind(unlink_hash(&s,a.user.id,&b.code)).fetch_optional(&mut *tx).await?;
    if valid != Some(true) {
        tx.commit().await?;
        return Err(bad("解绑验证码无效、已过期或尝试次数已用尽，请重新获取"));
    }
    for query in [
        "DELETE FROM telegram_bindings WHERE user_id=$1",
        "DELETE FROM telegram_bind_keys WHERE user_id=$1",
        "DELETE FROM telegram_unlinks WHERE user_id=$1",
        "UPDATE telegram_jobs SET status='cancelled' WHERE user_id=$1 AND status IN('pending','sending')",
    ] {
        sqlx::query(query).bind(a.user.id).execute(&mut *tx).await?;
    }
    auth::event(&mut tx, Some(a.user.id), "telegram.unbind", None, "").await?;
    tx.commit().await?;
    Ok(Json(json!({"ok":true})))
}
pub async fn code_tick(s: &App) -> Api<()> {
    sqlx::query("DELETE FROM telegram_unlinks WHERE expires_at<=now() OR attempts>=5")
        .execute(&s.db)
        .await?;
    sqlx::query("DELETE FROM telegram_bind_keys WHERE expires_at<=now()")
        .execute(&s.db)
        .await?;
    for _ in 0..5 {
        let r=sqlx::query("UPDATE telegram_unlinks r SET delivery_attempts=delivery_attempts+1,next_delivery=now()+interval '30 seconds' WHERE user_id=(SELECT p.user_id FROM telegram_unlinks p JOIN users u ON u.id=p.user_id WHERE NOT p.delivered AND p.delivery_attempts<3 AND p.next_delivery<=now() AND p.expires_at>now() AND p.attempts<5 AND u.enabled AND u.email=p.email AND u.password_hash=p.password_hash ORDER BY p.next_delivery FOR UPDATE OF p SKIP LOCKED LIMIT 1) RETURNING *").fetch_optional(&s.db).await?;
        let Some(r) = r else { break };
        let code = secrets::open(s, r.get("encrypted_code"))?;
        if crate::mail::send_template(s, r.get("email"), "telegram_unlink", json!({"code":code}))
            .await
            .is_ok()
        {
            sqlx::query("UPDATE telegram_unlinks SET delivered=true,encrypted_code='' WHERE user_id=$1 AND code_hash=$2").bind(r.get::<i64,_>("user_id")).bind(r.get::<Vec<u8>,_>("code_hash")).execute(&s.db).await?;
        }
    }
    Ok(())
}
pub async fn tick(s: &App) -> Api<()> {
    for _ in 0..10 {
        let c = sqlx::query("SELECT token,bot_id FROM telegram_settings WHERE enabled")
            .fetch_optional(&s.db)
            .await?;
        let Some(c) = c else { return Ok(()) };
        let bot: i64 = c.get("bot_id");
        let mut tx = s.db.begin().await?;
        let job=sqlx::query("SELECT * FROM telegram_jobs WHERE bot_id=$1 AND status IN('pending','sending') AND next_at<=now() AND attempts<5 ORDER BY id LIMIT 1").bind(bot).fetch_optional(&mut *tx).await?;
        let Some(job) = job else { break };
        let id: i64 = job.get("id");
        if let Some(uid) = job.get::<Option<i64>, _>("user_id") {
            sqlx::query("SELECT id FROM users WHERE id=$1 FOR SHARE")
                .bind(uid)
                .execute(&mut *tx)
                .await?;
            let row=sqlx::query("SELECT u.enabled,u.role,u.deleted_at FROM telegram_bindings b JOIN users u ON u.id=b.user_id WHERE b.user_id=$1 AND b.bot_id=$2 AND b.telegram_id=$3 FOR SHARE OF b").bind(uid).bind(bot).bind(job.get::<i64,_>("telegram_id")).fetch_optional(&mut *tx).await?;
            if row.is_none_or(|r| {
                !r.get::<bool, _>("enabled")
                    || r.get::<Option<chrono::DateTime<chrono::Utc>>, _>("deleted_at")
                        .is_some()
                    || (job.get::<bool, _>("admin_required")
                        && r.get::<String, _>("role") != "admin")
            }) {
                sqlx::query("UPDATE telegram_jobs SET status='cancelled' WHERE id=$1 AND status IN('pending','sending')")
                    .bind(id)
                    .execute(&mut *tx)
                    .await?;
                tx.commit().await?;
                continue;
            }
        }
        let claim:Option<i64> = sqlx::query_scalar("SELECT id FROM telegram_jobs WHERE id=$1 AND status IN('pending','sending') AND next_at<=now() AND attempts<5 FOR UPDATE SKIP LOCKED").bind(id).fetch_optional(&mut *tx).await?;
        if claim.is_none() {
            continue;
        }
        let site: String = sqlx::query_scalar("SELECT site_name FROM site_settings")
            .fetch_one(&mut *tx)
            .await?;
        let result=call(s,&secrets::open(s,c.get("token"))?,"sendMessage",json!({"chat_id":job.get::<i64,_>("telegram_id"),"text":clipped(&format!("{site}\n\n{}",job.get::<String,_>("body"))),"link_preview_options":{"is_disabled":true}})).await;
        match result {
            Ok(v) => {
                let mid = v["message_id"]
                    .as_i64()
                    .ok_or_else(|| bad("Telegram 未返回消息编号"))?;
                sqlx::query("UPDATE telegram_jobs SET status='sent',message_id=$2,attempts=attempts+1,error='' WHERE id=$1").bind(id).bind(mid).execute(&mut *tx).await?;
            }
            Err(_) => {
                sqlx::query("UPDATE telegram_jobs SET attempts=attempts+1,status=CASE WHEN attempts>=4 THEN 'failed' ELSE 'pending' END,next_at=now()+interval '1 minute',error='Telegram 投递失败，请检查机器人与聊天权限' WHERE id=$1").bind(id).execute(&mut *tx).await?;
            }
        }
        tx.commit().await?;
    }
    Ok(())
}
