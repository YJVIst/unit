#![forbid(unsafe_code)]
mod agent_channel;
mod api;
mod auth;
mod auto_renewal;
mod backup_crypto;
mod billing;
mod builtin_doh;
mod captcha;
mod certificates;
mod commerce;
mod communications;
mod config_cache;
mod devices;
mod diagnostics;
mod doh_acme;
mod doh_admin;
mod doh_dns;
mod doh_firewall;
mod doh_monitor;
mod doh_probe;
mod doh_remote;
mod doh_resolver;
mod domains;
mod egern;
mod email_login;
mod geo_database;
mod mail;
mod mail_design;
mod maintenance;
mod metered;
mod network;
mod node_options;
mod node_subscriptions;
mod operations;
mod private_doh;
mod provision;
mod recovery;
mod resources;
mod secrets;
mod security;
mod server_updates;
mod servers;
mod subscription_access;
mod subscription_freeze;
mod subscription_monitor;
mod subscriptions;
mod support;
mod telegram;
mod terms;
mod ticket_images;
mod two_factor;
mod user_actions;
mod v2rayng;
mod wallet;
use anyhow::{Context, Result, ensure};
use axum::{
    Router,
    extract::{DefaultBodyLimit, Request, State},
    http::{HeaderMap, HeaderValue, StatusCode},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, patch, post},
};
use clap::{Parser, Subcommand};
use serde_json::json;
use sqlx::{PgPool, postgres::PgPoolOptions};
use std::{
    net::{IpAddr, SocketAddr},
    path::PathBuf,
    sync::Arc,
    time::Instant,
};

#[derive(Parser)]
#[command(version)]
struct Cli {
    #[arg(long, env = "DATABASE_URL", hide_env_values = true)]
    database_url: Option<String>,
    #[command(subcommand)]
    command: Option<Command>,
}
#[derive(Subcommand)]
enum Command {
    /// Apply embedded database migrations without starting background workers.
    Migrate,
    BackupCrypto {
        #[arg(long)]
        input: PathBuf,
        #[arg(long)]
        output: PathBuf,
        #[arg(long)]
        decrypt: bool,
    },
    Serve {
        #[arg(long, env = "ASTRIVA_LISTEN", default_value = "127.0.0.1:18220")]
        listen: SocketAddr,
        #[arg(long, env = "ASTRIVA_ORIGIN")]
        origin: String,
        #[arg(long, env = "ASTRIVA_TRUST_PROXY", default_value = "false")]
        trust_proxy: bool,
        /// Explicit opt-in for direct HTTP, intended for an administrator-managed reverse proxy.
        #[arg(long, env = "ASTRIVA_ALLOW_HTTP", default_value = "false")]
        allow_http: bool,
    },
    InitAdmin {
        #[arg(long)]
        email: String,
        #[arg(long, default_value = "管理员")]
        name: String,
        /// Read the administrator password from standard input; never from command arguments.
        #[arg(long)]
        password_stdin: bool,
        #[arg(long)]
        site_name: Option<String>,
        #[arg(long, default_value = "/var/lib/astriva/管理员登录信息.txt")]
        credentials: PathBuf,
    },
}
#[derive(Clone)]
pub struct App {
    pub db: PgPool,
    pub agent_db: PgPool,
    pub admission_db: PgPool,
    pub control_db: PgPool,
    pub channels: Arc<agent_channel::Hub>,
    pub configs: Arc<config_cache::Cache>,
    pub subscription_access: Arc<subscription_access::Cache>,
    pub subscription_monitor: Arc<subscription_monitor::Runtime>,
    pub doh: Arc<doh_resolver::Runtime>,
    pub data_key: [u8; 32],
    pub origin: String,
    pub secure: bool,
    pub trust_proxy: bool,
    pub dummy_hash: String,
    pub started: Instant,
}
#[derive(Debug)]
pub struct Error(pub StatusCode, pub String);
pub type Api<T> = std::result::Result<T, Error>;
impl IntoResponse for Error {
    fn into_response(self) -> Response {
        (self.0, axum::Json(json!({"error":self.1}))).into_response()
    }
}
impl From<sqlx::Error> for Error {
    fn from(e: sqlx::Error) -> Self {
        tracing::error!(error=%e,"database operation failed");
        let busy = matches!(e, sqlx::Error::PoolTimedOut | sqlx::Error::PoolClosed)
            || e.as_database_error()
                .and_then(|e| e.code())
                .is_some_and(|c| c == "57014" || c == "55P03");
        Self(
            if busy {
                StatusCode::SERVICE_UNAVAILABLE
            } else {
                StatusCode::INTERNAL_SERVER_ERROR
            },
            "服务暂时不可用，请稍后重试".into(),
        )
    }
}
impl From<anyhow::Error> for Error {
    fn from(e: anyhow::Error) -> Self {
        tracing::error!(error=%e,"operation failed");
        Self(
            StatusCode::INTERNAL_SERVER_ERROR,
            "服务暂时不可用，请稍后重试".into(),
        )
    }
}
pub fn bad(msg: &str) -> Error {
    Error(StatusCode::BAD_REQUEST, msg.into())
}
pub fn unauthorized() -> Error {
    Error(StatusCode::UNAUTHORIZED, "登录已失效，请重新登录".into())
}

#[derive(rust_embed::RustEmbed)]
#[folder = "web/dist/"]
struct Assets;
async fn static_file(State(s): State<App>, h: HeaderMap, uri: axum::http::Uri) -> Response {
    let path = uri.path().trim_start_matches('/');
    // Reject aliases before rust-embed's debug filesystem lookup or release lookup.
    // Authorization and the asset key must always refer to the same canonical path.
    if path.contains(['%', '\\']) || path.split('/').any(|part| matches!(part, "." | "..")) {
        return StatusCode::NOT_FOUND.into_response();
    }
    if path.starts_with("api/") {
        return (
            StatusCode::NOT_FOUND,
            axum::Json(json!({"error":"接口不存在"})),
        )
            .into_response();
    }
    let file = if path.is_empty() || !path.rsplit('/').next().unwrap_or("").contains('.') {
        "index.html"
    } else {
        path
    };
    if file.starts_with("admin-assets/")
        && let Err(error) = auth::admin(&s, &h, false).await
    {
        return error.into_response();
    }
    if file.starts_with("support-assets/")
        && let Err(error) = auth::support(&s, &h, false).await
    {
        return error.into_response();
    }
    let Some(asset) = Assets::get(file) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let mime = if file.ends_with(".html") {
        "text/html; charset=utf-8"
    } else if file.ends_with(".js") {
        "text/javascript; charset=utf-8"
    } else if file.ends_with(".css") {
        "text/css; charset=utf-8"
    } else if file.ends_with(".svg") {
        "image/svg+xml"
    } else {
        "application/octet-stream"
    };
    let bytes = if file == "index.html" {
        let brand: serde_json::Value = sqlx::query_scalar("SELECT jsonb_build_object('site_name',site_name,'icon',(SELECT COALESCE(config->>'icon','') FROM operation_settings)) FROM site_settings").fetch_one(&s.db).await.unwrap_or(json!({"site_name":"站点","icon":""}));
        let escaped = crate::mail_design::escape(&brand.to_string());
        let title = crate::mail_design::escape(brand["site_name"].as_str().unwrap_or("站点"));
        String::from_utf8_lossy(&asset.data)
            .replace(
                "<!--ASTRIVA_BRAND-->",
                &format!("<meta name=\"astriva-brand\" content=\"{escaped}\">"),
            )
            .replace(
                "<title>Astriva · 连接，无限可能</title>",
                &format!("<title>{title}</title>"),
            )
            .into_bytes()
    } else {
        asset.data.to_vec()
    };
    let mut res = ([("content-type", mime)], bytes).into_response();
    res.headers_mut().insert(
        "cache-control",
        HeaderValue::from_static(
            if file.starts_with("admin-assets/") || file.starts_with("support-assets/") {
                "no-store"
            } else if file == "index.html" {
                "no-cache"
            } else {
                "public, max-age=3600"
            },
        ),
    );
    res
}
async fn guards(State(s): State<App>, req: Request, next: Next) -> Response {
    let is_api = req.uri().path().starts_with("/api/");
    let sensitive = is_api
        || req
            .uri()
            .path()
            .trim_start_matches('/')
            .starts_with("support-assets/")
        || req
            .uri()
            .path()
            .trim_start_matches('/')
            .starts_with("admin-assets/")
        || req.uri().path().starts_with("/subscribe/")
        || req.uri().path().starts_with("/dns-query/")
        || req.uri().path().starts_with("/payment/");
    let write = !matches!(
        *req.method(),
        axum::http::Method::GET | axum::http::Method::HEAD | axum::http::Method::OPTIONS
    );
    let rejected = is_api
        && write
        && !req.uri().path().starts_with("/api/agent/")
        && !req.uri().path().starts_with("/api/telegram/webhook/")
        && (!domains::allowed(
            &s,
            req.headers().get("origin").and_then(|h| h.to_str().ok()),
        )
        .await
            || req
                .headers()
                .get("x-requested-with")
                .and_then(|h| h.to_str().ok())
                .is_none_or(|v| !["Astriva", "YJunit"].contains(&v)));
    let agent_lane = match req.uri().path() {
        "/api/agent/heartbeat" | "/api/agent/devices" => Some("telemetry"),
        "/api/agent/device-admit" => Some("admission"),
        "/api/agent/config" => Some("control"),
        _ => None,
    };
    let metric = agent_lane.map(|name| s.channels.metrics.begin(name, None, "http"));
    let mut res = if rejected {
        Error(StatusCode::FORBIDDEN, "请求来源校验失败，请刷新页面".into()).into_response()
    } else {
        next.run(req).await
    };
    if let Some(metric) = metric {
        metric.finish(res.status().as_u16());
    }
    for (k, v) in [
        ("x-content-type-options", "nosniff"),
        ("x-frame-options", "DENY"),
        ("referrer-policy", "no-referrer"),
        (
            "permissions-policy",
            "camera=(), microphone=(), geolocation=()",
        ),
        (
            "content-security-policy",
            "default-src 'self'; script-src 'self' https://challenges.cloudflare.com https://www.google.com/recaptcha/ https://www.gstatic.com/recaptcha/; style-src 'self'; img-src 'self' data:; connect-src 'self' https://challenges.cloudflare.com https://www.google.com/recaptcha/; frame-src 'self' https:; font-src 'self'; object-src 'none'; base-uri 'none'; form-action 'self'; frame-ancestors 'none'",
        ),
    ] {
        res.headers_mut().insert(k, HeaderValue::from_static(v));
    }
    if sensitive {
        res.headers_mut()
            .insert("cache-control", HeaderValue::from_static("no-store"));
    }
    res
}
fn main() -> Result<()> {
    // No threads exist before the runtime is constructed.
    astriva_protocol::compat::import_legacy_environment()?;
    run()
}
#[tokio::main]
async fn run() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "astriva=info".into()),
        )
        .init();
    let cli = Cli::parse();
    if let Some(Command::BackupCrypto {
        input,
        output,
        decrypt,
    }) = &cli.command
    {
        return backup_crypto::run(input, output, *decrypt);
    }
    let database_url = cli.database_url.context("DATABASE_URL is required")?;
    let db = PgPoolOptions::new()
        .max_connections(1)
        .after_connect(|connection, _| {
            Box::pin(async move {
                sqlx::query("SET TIME ZONE 'UTC'")
                    .execute(connection)
                    .await?;
                Ok(())
            })
        })
        .acquire_timeout(std::time::Duration::from_secs(5))
        .connect(&database_url)
        .await
        .context("PostgreSQL connection failed")?;
    sqlx::migrate!().run(&db).await?;
    match cli.command.context("Use serve or init-admin")? {
        Command::Migrate => return Ok(()),
        Command::BackupCrypto { .. } => unreachable!(),
        Command::InitAdmin {
            email,
            name,
            credentials,
            password_stdin,
            site_name,
        } => {
            let password = if password_stdin {
                use std::io::Read;
                let mut value = String::new();
                std::io::stdin().take(130).read_to_string(&mut value)?;
                Some(value.trim_end_matches(['\r', '\n']).to_owned())
            } else {
                None
            };
            auth::init_admin(&db, email, name, credentials, password, site_name).await?;
        }
        Command::Serve {
            listen,
            origin,
            trust_proxy,
            allow_http,
        } => {
            let origin = origin.trim_end_matches('/').to_string();
            let secure = origin.starts_with("https://");
            ensure!(
                secure
                    || (allow_http && origin.starts_with("http://"))
                    || (listen.ip().is_loopback()
                        && (origin.starts_with("http://127.0.0.1:")
                            || origin.starts_with("http://localhost:"))),
                "Public access requires HTTPS or explicit ASTRIVA_ALLOW_HTTP=true"
            );
            ensure!(
                !origin.contains(['\n', '\r', ' '])
                    && !origin
                        .trim_start_matches("https://")
                        .trim_start_matches("http://")
                        .contains('/'),
                "Origin must not contain a path"
            );
            ensure!(
                !trust_proxy || listen.ip().is_loopback(),
                "Trusted proxy mode requires a loopback listener"
            );
            let resources = resources::Resources::detect(&db).await?;
            let connection_options = (*db.connect_options()).clone();
            db.close().await;
            let db = PgPoolOptions::new()
                .max_connections(resources.pools[0])
                .acquire_timeout(std::time::Duration::from_secs(5))
                .after_connect(|c, _| {
                    Box::pin(async move {
                        sqlx::query("SET TIME ZONE 'UTC'").execute(c).await?;
                        Ok(())
                    })
                })
                .connect_with(connection_options)
                .await?;
            // Agent reports/configuration cannot exhaust the interactive panel connection pool.
            let agent_db = PgPoolOptions::new()
                .max_connections(resources.pools[1])
                .acquire_timeout(std::time::Duration::from_secs(10))
                .after_connect(|connection, _| {
                    Box::pin(async move {
                        sqlx::query("SET TIME ZONE 'UTC'")
                            .execute(&mut *connection)
                            .await?;
                        sqlx::query("SET statement_timeout = '8s'")
                            .execute(&mut *connection)
                            .await?;
                        sqlx::query("SET lock_timeout = '2s'")
                            .execute(&mut *connection)
                            .await?;
                        Ok(())
                    })
                })
                .connect_with((*db.connect_options()).clone())
                .await?;
            // Fast admission must not queue behind configuration or metering batches.
            let admission_db = PgPoolOptions::new()
                .max_connections(resources.pools[2])
                .acquire_timeout(std::time::Duration::from_millis(500))
                .after_connect(|connection, _| {
                    Box::pin(async move {
                        sqlx::query("SET TIME ZONE 'UTC'")
                            .execute(&mut *connection)
                            .await?;
                        sqlx::query("SET statement_timeout = '2s'")
                            .execute(&mut *connection)
                            .await?;
                        sqlx::query("SET lock_timeout = '1s'")
                            .execute(&mut *connection)
                            .await?;
                        Ok(())
                    })
                })
                .connect_with((*db.connect_options()).clone())
                .await?;
            let control_db = PgPoolOptions::new()
                .max_connections(resources.pools[3])
                .acquire_timeout(std::time::Duration::from_secs(3))
                .after_connect(|c, _| {
                    Box::pin(async move {
                        sqlx::query("SET TIME ZONE 'UTC'").execute(&mut *c).await?;
                        sqlx::query("SET statement_timeout = '8s'")
                            .execute(&mut *c)
                            .await?;
                        Ok(())
                    })
                })
                .connect_with((*db.connect_options()).clone())
                .await?;
            let s = App {
                subscription_access: Arc::new(subscription_access::Cache::new()),
                subscription_monitor: Arc::new(subscription_monitor::Runtime::new(
                    resources.pools[0],
                )),
                doh: Arc::new(doh_resolver::Runtime::new(resources.pools[0])),
                control_db,
                configs: Arc::new(config_cache::Cache::new(
                    resources.cache_bytes,
                    resources.config_builds,
                )),
                channels: Arc::new(agent_channel::Hub::new(
                    resources.pools[1],
                    resources.pools[2],
                    resources.telemetry_bytes,
                )),
                admission_db,
                agent_db,
                db: db.clone(),
                data_key: hex::decode(
                    std::env::var("ASTRIVA_DATA_KEY")
                        .context("ASTRIVA_DATA_KEY is required (32-byte hex)")?,
                )?
                .try_into()
                .map_err(|_| anyhow::anyhow!("Invalid ASTRIVA_DATA_KEY length"))?,
                origin,
                secure,
                trust_proxy,
                dummy_hash: auth::make_hash(auth::random_token()).await?,
                started: Instant::now(),
            };
            agent_channel::start_listener(s.clone());
            let (doh_enabled, doh_version): (bool, i64) =
                sqlx::query_as("SELECT enabled,version FROM builtin_doh_settings")
                    .fetch_one(&s.db)
                    .await?;
            s.doh.monitor.configure(doh_enabled, doh_version);
            doh_resolver::start(s.clone());
            doh_remote::start(s.clone());
            doh_monitor::start(s.clone());
            subscription_monitor::start(s.clone());
            let jobs = s.clone();
            tokio::spawn(async move {
                let mut tick = tokio::time::interval(std::time::Duration::from_secs(30));
                loop {
                    tick.tick().await;
                    for result in [
                        billing::expire(&jobs).await,
                        metered::settle_idle(&jobs).await,
                        metered::refresh(&jobs).await,
                        auto_renewal::run(&jobs).await,
                        operations::reset_due(&jobs).await,
                        operations::close_unanswered(&jobs).await,
                    ] {
                        if let Err(e) = result {
                            tracing::error!(error=?e,"scheduled job failed")
                        }
                    }
                }
            });
            let recovery_app = s.clone();
            tokio::spawn(async move {
                let mut tick = tokio::time::interval(std::time::Duration::from_secs(5));
                loop {
                    tick.tick().await;
                    if let Err(e) = recovery::tick(&recovery_app).await {
                        tracing::warn!(error=?e,"password recovery worker failed");
                    }
                }
            });
            let login_mail = s.clone();
            tokio::spawn(async move {
                let mut tick = tokio::time::interval(std::time::Duration::from_secs(5));
                loop {
                    tick.tick().await;
                    if let Err(e) = email_login::tick(&login_mail).await {
                        tracing::warn!(error=?e,"email login delivery worker failed");
                    }
                }
            });
            let registration_mail = s.clone();
            tokio::spawn(async move {
                let mut tick = tokio::time::interval(std::time::Duration::from_secs(5));
                loop {
                    tick.tick().await;
                    if let Err(e) = security::registration_tick(&registration_mail).await {
                        tracing::warn!(error=?e,"registration delivery worker failed");
                    }
                }
            });
            let tg = s.clone();
            tokio::spawn(async move {
                let mut t = tokio::time::interval(std::time::Duration::from_secs(5));
                loop {
                    t.tick().await;
                    if let Err(e) = telegram::tick(&tg).await {
                        tracing::warn!(error=?e,"Telegram worker failed");
                    }
                }
            });
            let tg_mail = s.clone();
            tokio::spawn(async move {
                let mut t = tokio::time::interval(std::time::Duration::from_secs(5));
                loop {
                    t.tick().await;
                    if let Err(e) = telegram::code_tick(&tg_mail).await {
                        tracing::warn!(error=?e,"Telegram unlink email worker failed");
                    }
                }
            });
            let mailer = s.clone();
            tokio::spawn(async move {
                let mut tick = tokio::time::interval(std::time::Duration::from_secs(30));
                loop {
                    tick.tick().await;
                    if let Err(e) = mail::tick(&mailer).await {
                        tracing::warn!(error=?e,"mail worker failed")
                    }
                }
            });
            let app = Router::new()
                .route("/dns-query/probe", get(domains::proof))
                .route(
                    "/dns-query/{token}",
                    get(doh_resolver::get)
                        .post(doh_resolver::post)
                        .layer(DefaultBodyLimit::max(4096))
                        .layer(middleware::from_fn_with_state(
                            s.clone(),
                            doh_probe::protect,
                        )),
                )
                .route(
                    "/api/admin/doh/service",
                    get(doh_admin::settings).put(doh_admin::save),
                )
                .route(
                    "/api/admin/doh/firewall",
                    get(doh_firewall::settings).put(doh_firewall::save),
                )
                .route(
                    "/api/admin/subscription-monitor/alerts/{id}/evidence",
                    get(subscription_monitor::evidence),
                )
                .route(
                    "/api/admin/subscription-monitor/logs",
                    get(subscription_monitor::logs),
                )
                .route(
                    "/api/admin/subscription-monitor/rules",
                    get(subscription_monitor::rules).post(subscription_monitor::add_rule),
                )
                .route(
                    "/api/admin/subscription-monitor/rules/{id}",
                    axum::routing::put(subscription_monitor::update_rule)
                        .delete(subscription_monitor::delete_rule),
                )
                .route(
                    "/api/admin/subscription-monitor/alerts",
                    get(subscription_monitor::alerts),
                )
                .route(
                    "/api/admin/subscription-monitor/alerts/check",
                    post(subscription_monitor::check),
                )
                .route(
                    "/api/admin/subscription-monitor/alerts/{id}/handle",
                    post(subscription_monitor::handle),
                )
                .route(
                    "/api/admin/doh/alerts/{id}/evidence",
                    get(doh_monitor::evidence),
                )
                .route("/api/admin/doh/logs", get(doh_monitor::logs))
                .route("/api/admin/doh/overview", get(doh_monitor::overview))
                .route(
                    "/api/admin/doh/rules",
                    get(doh_monitor::rules).post(doh_monitor::add_rule),
                )
                .route(
                    "/api/admin/doh/rules/{id}",
                    axum::routing::put(doh_monitor::update_rule).delete(doh_monitor::delete_rule),
                )
                .route("/api/admin/doh/alerts", get(doh_monitor::alerts))
                .route("/api/admin/doh/alerts/check", post(doh_monitor::check))
                .route(
                    "/api/admin/doh/alerts/{id}/handle",
                    post(doh_monitor::handle),
                )
                .route("/api/admin/doh/activate", post(doh_admin::activate))
                .route("/api/admin/doh/dns", post(doh_admin::dns))
                .route(
                    "/api/admin/doh/zones",
                    get(doh_admin::zones).post(doh_admin::add_zone),
                )
                .route(
                    "/api/admin/doh/zones/{id}",
                    axum::routing::put(doh_admin::update_zone).delete(doh_admin::remove_zone),
                )
                .route(
                    "/api/admin/doh/records",
                    get(doh_admin::records).post(doh_admin::add_record),
                )
                .route(
                    "/api/admin/doh/records/{id}",
                    axum::routing::put(doh_admin::update_record).delete(doh_admin::remove_record),
                )
                .route(
                    "/api/admin/doh",
                    get(builtin_doh::settings).put(builtin_doh::enable),
                )
                .route(
                    "/api/admin/doh/cloudflare/zones",
                    post(builtin_doh::zones).layer(axum::extract::DefaultBodyLimit::max(16384)),
                )
                .route(
                    "/api/admin/doh/cloudflare",
                    axum::routing::put(builtin_doh::save)
                        .layer(axum::extract::DefaultBodyLimit::max(16384)),
                )
                .route(
                    "/api/operation-settings",
                    get(operations::settings).put(operations::save),
                )
                .route("/api/admin/overview", get(operations::overview))
                .route("/api/traffic", get(operations::traffic))
                .route("/api/documents", get(operations::documents))
                .route("/api/documents/{id}", get(operations::document))
                .route(
                    "/api/admin/documents/{id}",
                    axum::routing::put(operations::save_document),
                )
                .route("/api/tickets", get(operations::tickets))
                .route(
                    "/api/tickets/{id}",
                    get(operations::ticket).merge(post(operations::reply).layer(DefaultBodyLimit::max(ticket_images::BODY_LIMIT))),
                )
                .route("/api/tickets/{id}/images/{message}", get(ticket_images::get))
                .route("/api/admin/access-rules", get(operations::rules))
                .route(
                    "/api/admin/access-rules/{id}",
                    axum::routing::put(operations::save_rule).delete(operations::delete_rule),
                )
                .route("/api/admin/mail-templates", get(mail::templates))
                .route(
                    "/api/admin/mail-templates/{kind}/preview",
                    post(mail::preview),
                )
                .route(
                    "/api/admin/mail-templates/{kind}",
                    axum::routing::put(mail::save_template),
                )
                .route("/api/admin/mail-notice", post(mail::notice))
                .route("/api/admin/mail-notice/preview", post(mail::notice_preview))
                .route("/api/admin/mail-jobs/{id}/retry", post(mail::retry))
                .route(
                    "/api/admin/orders/{id}/refund-confirm",
                    post(wallet::resolve_payment),
                )
                .route("/api/email/change-code", post(mail::change_code))
                .route("/api/email/change", post(mail::change_email))
                .route("/api/orders/quote", post(billing::preview))
                .route("/api/orders/{id}/checkout", post(billing::checkout))
                .route("/api/payment-methods", get(billing::methods))
                .route("/api/wallet/topup", post(wallet::topup))
                .route("/api/wallet/withdraw", post(wallet::withdraw))
                .route(
                    "/api/admin/withdrawals/{id}",
                    post(wallet::settle_withdrawal),
                )
                .route("/api/admin/orders/{id}/settle", post(wallet::settle_order))
                .route(
                    "/api/admin/payment-methods/{id}",
                    axum::routing::put(billing::save_method),
                )
                .route("/api/admin/coupons", get(billing::coupons))
                .route(
                    "/api/admin/coupons/{id}",
                    axum::routing::put(billing::save_coupon),
                )
                .route("/payment/notify", get(billing::notify))
                .route("/api/health", get(api::health))
                .route("/api/public", get(api::public))
                .route("/api/public/plans", get(network::public_plans))
                .route("/api/member-site", get(api::member_site))
                .route("/api/terms", get(terms::get))
                .route("/api/register", post(auth::register))
                .route("/api/captcha/image", get(captcha::issue))
                .route("/api/login", post(auth::login))
                .route("/api/login/two-factor", post(two_factor::login))
                .route("/api/two-factor", get(two_factor::status))
                .route("/api/two-factor/setup", post(two_factor::setup))
                .route("/api/two-factor/enable", post(two_factor::enable))
                .route("/api/two-factor/disable", post(two_factor::disable))
                .route("/api/two-factor/backups", post(two_factor::backups))
                .route(
                    "/api/admin/users/{id}/two-factor/disable",
                    post(two_factor::admin_disable),
                )
                .route("/api/login/email/request", post(email_login::request))
                .route("/api/login/email/confirm", post(email_login::confirm))
                .route("/api/password-reset/request", post(recovery::request))
                .route("/api/password-reset/confirm", post(recovery::reset))
                .route("/api/me", get(auth::me))
                .route("/api/logout", post(auth::logout))
                .route("/api/profile", patch(auth::profile))
                .route("/api/password", post(auth::change_password))
                .route("/api/sessions", get(auth::sessions))
                .route("/api/sessions/{id}", axum::routing::delete(auth::revoke))
                .route("/api/sessions/revoke-all", post(auth::revoke_all))
                .route(
                    "/api/admin/subscription-access",
                    get(subscription_access::settings).put(subscription_access::save),
                )
                .route(
                    "/api/admin/subscription-access/preview",
                    post(subscription_access::preview),
                )
                .route(
                    "/api/admin/subscription-access/geoip/settings",
                    get(geo_database::settings).put(geo_database::save),
                )
                .route(
                    "/api/admin/subscription-access/geoip/download",
                    post(geo_database::download),
                )
                .route(
                    "/api/admin/subscription-access/geoip/upload",
                    post(subscription_access::upload)
                        .layer(DefaultBodyLimit::max(subscription_access::MAX_DB)),
                )
                .route("/api/admin/stats", get(api::stats))
                .route("/api/support/overview", get(support::overview))
                .route("/api/support/users", get(support::users))
                .route(
                    "/api/support/users/search",
                    post(support::search_users).layer(DefaultBodyLimit::max(16 * 1024)),
                )
                .route("/api/support/users/{id}", get(support::user))
                .route("/api/support/tickets", get(support::tickets))
                .route(
                    "/api/support/tickets/{id}",
                    get(support::ticket).merge(post(support::reply).layer(DefaultBodyLimit::max(ticket_images::BODY_LIMIT))),
                )
                .route("/api/admin/communications", get(communications::overview))
                .route("/api/admin/users", get(api::users).post(api::create_user))
                .route(
                    "/api/admin/users/search",
                    post(api::search_users).layer(DefaultBodyLimit::max(16 * 1024)),
                )
                .route("/api/admin/users/{id}/status", post(api::set_status))
                .route("/api/admin/audit", get(api::audit))
                .route(
                    "/api/admin/settings",
                    get(api::settings).put(api::save_settings),
                )
                .route(
                    "/api/admin/servers",
                    get(servers::list).post(servers::create),
                )
                .route(
                    "/api/admin/servers/{id}",
                    axum::routing::put(servers::edit).delete(servers::remove),
                )
                .route(
                    "/api/admin/servers/{id}/install-command",
                    post(servers::command),
                )
                .route("/install/{ticket}/{file}", get(provision::download_install))
                .route("/api/admin/servers/{id}/failover", post(servers::failover))
                .route(
                    "/api/admin/servers/{id}/restart-engine",
                    post(servers::restart_engine),
                )
                .route("/api/admin/server-retirements", get(servers::retirements))
                .route("/api/agent/retirement", get(servers::retirement))
                .route(
                    "/api/agent/retirement/{id}",
                    post(servers::retirement_report),
                )
                .route(
                    "/api/admin/nodes",
                    get(network::nodes).post(network::create_node),
                )
                .route(
                    "/api/admin/nodes/{id}",
                    axum::routing::put(network::update_node).delete(network::delete_node),
                )
                .route(
                    "/api/admin/plans",
                    get(network::plans).post(network::create_plan),
                )
                .route(
                    "/api/admin/plans/{id}",
                    axum::routing::put(network::update_plan).delete(network::delete_plan),
                )
                .route(
                    "/api/admin/grants",
                    get(network::grants).post(network::assign),
                )
                .route(
                    "/api/admin/grants/{id}",
                    axum::routing::delete(network::revoke_grant),
                )
                .route(
                    "/api/admin/users/{id}",
                    get(commerce::user_detail)
                        .put(commerce::edit_user)
                        .delete(user_actions::delete),
                )
                .route(
                    "/api/admin/security-settings",
                    get(security::settings).put(security::save),
                )
                .route("/api/admin/smtp-test", post(security::smtp_test))
                .route("/api/register/email-code", post(security::send_code))
                .route("/api/admin/orders", get(commerce::admin_orders))
                .route("/api/admin/users/{id}/orders", post(billing::admin_create))
                .route(
                    "/api/admin/users/{id}/orders/quote",
                    post(billing::admin_preview),
                )
                .route(
                    "/api/admin/users/{id}/subscription",
                    get(user_actions::subscription),
                )
                .route("/api/admin/users/{id}/doh", get(user_actions::doh))
                .route("/api/admin/users/{id}/rotate", post(user_actions::rotate))
                .route(
                    "/api/admin/users/{id}/reset-traffic",
                    post(user_actions::reset_traffic),
                )
                .route(
                    "/api/admin/users/{id}/invitations",
                    get(user_actions::invitations),
                )
                .route("/api/admin/users/{id}/traffic", get(user_actions::traffic))
                .route(
                    "/api/orders",
                    get(commerce::my_orders).post(billing::create),
                )
                .route("/api/orders/{id}/pay", post(billing::pay))
                .route("/api/orders/{id}/cancel", post(billing::cancel))
                .route(
                    "/api/admin/telegram",
                    get(telegram::settings).put(telegram::save),
                )
                .route("/api/domain-probe", get(domains::proof))
                .route("/api/admin/domains", get(domains::list).post(domains::add))
                .route(
                    "/api/admin/domains/{id}",
                    axum::routing::put(domains::toggle).delete(domains::remove),
                )
                .route("/api/admin/domains/{id}/check", post(domains::check))
                .route("/api/admin/domains/{id}/links", axum::routing::put(domains::select_links))
                .route("/api/telegram/me", get(telegram::me))
                .route("/api/telegram/bind-key", post(telegram::bind_key))
                .route(
                    "/api/telegram/unlink/request",
                    post(telegram::unlink_request),
                )
                .route("/api/telegram/unlink", post(telegram::unlink))
                .route("/api/telegram/webhook/{path}", post(telegram::webhook))
                .route("/api/wallet", get(commerce::wallet))
                .route(
                    "/api/auto-renewal",
                    get(auto_renewal::get).put(auto_renewal::save),
                )
                .route(
                    "/api/invitations",
                    get(commerce::invitations).post(commerce::generate),
                )
                .route("/api/admin/nodes/order", post(network::reorder_nodes))
                .route("/api/agent/channel/{lane}", get(agent_channel::upgrade))
                .route("/api/agent/devices", post(devices::sync))
                .route("/api/agent/device-admit", post(devices::admission))
                .route("/api/subscription/metered", post(metered::select))
                .route(
                    "/api/subscription/metered/limits",
                    post(metered::save_limits),
                )
                .route("/api/subscription", get(network::my_subscription))
                .route(
                    "/api/subscription/rotate",
                    post(network::rotate_subscription),
                )
                .route(
                    "/subscribe/{token}",
                    axum::routing::any(network::subscription),
                )
                .route("/api/agent/config", get(network::desired))
                .route("/api/agent/heartbeat", post(network::heartbeat))
                .route("/api/admin/maintenance", get(maintenance::status))
                .route("/api/admin/maintenance/check", post(maintenance::check))
                .route("/api/admin/maintenance/jobs", post(maintenance::start))
                .route("/api/maintenance/progress/{id}", get(maintenance::progress))
                .route("/api/admin/maintenance/uploads", post(maintenance::upload))
                .route(
                    "/api/admin/maintenance/uploads/{id}/{offset}",
                    axum::routing::put(maintenance::chunk),
                )
                .route(
                    "/api/admin/maintenance/uploads/{id}",
                    axum::routing::delete(maintenance::delete_upload),
                )
                .route(
                    "/api/admin/maintenance/backups/{id}",
                    get(maintenance::download).delete(maintenance::delete_backup),
                )
                .route(
                    "/api/admin/servers/{id}/update-check",
                    post(server_updates::check),
                )
                .route(
                    "/api/admin/servers/{id}/update",
                    get(maintenance::server_jobs).post(server_updates::update),
                )
                .route(
                    "/api/admin/server-updates/batch",
                    get(server_updates::batch).post(server_updates::bulk),
                )
                .route("/api/agent/update", get(maintenance::agent_poll))
                .route(
                    "/api/agent/doh/sync",
                    post(doh_remote::sync).layer(axum::extract::DefaultBodyLimit::max(8192)),
                )
                .route(
                    "/api/agent/doh/geography/{kind}/{hash}",
                    get(doh_remote::geography),
                )
                .route(
                    "/api/agent/doh/logs",
                    post(doh_remote::logs)
                        .layer(axum::extract::DefaultBodyLimit::max(16 * 1024 * 1024)),
                )
                .route(
                    "/api/admin/doh/deployment",
                    get(doh_remote::settings)
                        .put(doh_remote::prepare)
                        .layer(axum::extract::DefaultBodyLimit::max(128 * 1024)),
                )
                .route("/api/admin/doh/deployment/switch", post(doh_remote::switch))
                .route("/api/agent/release", post(maintenance::agent_release))
                .route("/api/agent/update/{id}", post(maintenance::agent_report))
                .fallback(get(static_file))
                .layer(DefaultBodyLimit::max(524288))
                .layer(middleware::from_fn_with_state(s.clone(), guards))
                .with_state(s.clone());
            tokio::spawn(async move {
                let mut tick = tokio::time::interval(std::time::Duration::from_secs(300));
                loop {
                    tick.tick().await;
                    for q in [
                        "DELETE FROM sessions WHERE expires_at<now()",
                        "DELETE FROM image_captchas WHERE expires_at<now()",
                        "DELETE FROM login_challenges WHERE expires_at<now()",
                        "DELETE FROM rate_limits WHERE expires_at<now()",
                        "DELETE FROM audit_events WHERE created_at<now()-interval '90 days'",
                    ] {
                        if let Err(e) = sqlx::query(q).execute(&db).await {
                            tracing::error!(error=%e,"cleanup failed")
                        }
                    }
                }
            });
            let listener = tokio::net::TcpListener::bind(listen).await?;
            tracing::info!(%listen,"Astriva ready");
            axum::serve(
                listener,
                app.into_make_service_with_connect_info::<SocketAddr>(),
            )
            .with_graceful_shutdown(async {
                let mut term =
                    tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
                        .expect("signal");
                tokio::select! {_=tokio::signal::ctrl_c()=>{},_=term.recv()=>{}}
            })
            .await?;
            tokio::join!(doh_monitor::drain(&s), subscription_monitor::drain(&s));
        }
    }
    Ok(())
}

pub fn client_ip(s: &App, h: &axum::http::HeaderMap, peer: SocketAddr) -> String {
    if s.trust_proxy
        && peer.ip().is_loopback()
        && let Some(ip) = h
            .get("x-real-ip")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.parse::<IpAddr>().ok())
    {
        return ip.to_string();
    }
    peer.ip().to_string()
}
