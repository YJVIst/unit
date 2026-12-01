//! Isolated HTTPS worker with bounded leases, queues and connection concurrency.
use crate::{Report, Snapshot, SyncReply, SyncRequest, logging, probe, resolver};
use anyhow::{Context, Result, bail, ensure};
use axum::{
    Router,
    body::Bytes,
    extract::{ConnectInfo, DefaultBodyLimit, Path, Query, State},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
    routing::get,
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, pem::PemObject};
use serde::Deserialize;
use serde_json::json;
use std::{
    collections::HashMap,
    io::Write,
    net::{IpAddr, SocketAddr},
    os::unix::fs::{OpenOptionsExt, PermissionsExt},
    path::{Path as FsPath, PathBuf},
    sync::{
        Arc, Mutex, RwLock,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use tokio::sync::Semaphore;

struct StateInner {
    live: RwLock<Option<Arc<resolver::Live>>>,
    tls: RwLock<Option<Arc<rustls::ServerConfig>>>,
    log: logging::Runtime,
    log_epoch: RwLock<String>,
    probe: probe::Runtime,
    client: reqwest::Client,
    limits: Mutex<HashMap<String, (Instant, u32)>>,
    slots: Arc<Semaphore>,
    upstream: Semaphore,
    requests: Semaphore,
    blocked: AtomicBool,
    report_failed: AtomicBool,
}
type Shared = Arc<StateInner>;
impl StateInner {
    fn allow(&self, key: String, max: u32) -> bool {
        let Ok(mut map) = self.limits.lock() else {
            return false;
        };
        if map.len() >= 8192 {
            map.retain(|_, v| v.0.elapsed() < Duration::from_secs(1));
        }
        if !map.contains_key(&key) && map.len() >= 8192 {
            return false;
        }
        let v = map.entry(key).or_insert((Instant::now(), 0));
        if v.0.elapsed() >= Duration::from_secs(1) {
            *v = (Instant::now(), 0)
        }
        v.1 = v.1.saturating_add(1);
        v.1 <= max
    }
}
fn error(code: StatusCode) -> Response {
    (code,[(header::CACHE_CONTROL,"no-store")],axum::Json(json!({"error":match code{StatusCode::FORBIDDEN=>"DoH 授权无效",StatusCode::TOO_MANY_REQUESTS=>"DoH 请求过于频繁",_=>"DoH 请求无法处理"}}))).into_response()
}
// Official Cloudflare origin proxy networks; only these peers may supply CF-Connecting-IP.
// https://www.cloudflare.com/ips-v4 and /ips-v6, verified 2026-11-08.
const CF: &str = "173.245.48.0/20 103.21.244.0/22 103.22.200.0/22 103.31.4.0/22 141.101.64.0/18 108.162.192.0/18 190.93.240.0/20 188.114.96.0/20 197.234.240.0/22 198.41.128.0/17 162.158.0.0/15 104.16.0.0/13 104.24.0.0/14 172.64.0.0/13 131.0.72.0/22 2400:cb00::/32 2606:4700::/32 2803:f800::/32 2405:b500::/32 2405:8100::/32 2a06:98c0::/29 2c0f:f248::/32";
fn source(peer: IpAddr, h: &HeaderMap, proxied: bool) -> IpAddr {
    let peer = crate::firewall::normalize(peer);
    if proxied
        && CF
            .split_whitespace()
            .filter_map(|v| v.parse::<ipnet::IpNet>().ok())
            .any(|n| n.contains(&peer))
    {
        if let Some(ip) = h
            .get("cf-connecting-ip")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.parse().ok())
        {
            return crate::firewall::normalize(ip);
        }
    }
    peer
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DnsQuery {
    dns: String,
}
async fn dns_get(
    State(s): State<Shared>,
    Path(token): Path<String>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    h: HeaderMap,
    query: Result<Query<DnsQuery>, axum::extract::rejection::QueryRejection>,
) -> Response {
    let bytes = query
        .ok()
        .filter(|q| q.dns.len() <= 5462)
        .and_then(|q| URL_SAFE_NO_PAD.decode(&q.dns).ok());
    query_response(s, token, peer, h, bytes, StatusCode::BAD_REQUEST).await
}
async fn dns_post(
    State(s): State<Shared>,
    Path(token): Path<String>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    h: HeaderMap,
    bytes: Result<Bytes, axum::extract::rejection::BytesRejection>,
) -> Response {
    let valid = h
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| {
            v.split(';')
                .next()
                .unwrap_or("")
                .trim()
                .eq_ignore_ascii_case("application/dns-message")
        });
    let bytes = if valid {
        bytes.ok().map(|b| b.to_vec())
    } else {
        None
    };
    query_response(
        s,
        token,
        peer,
        h,
        bytes,
        if valid {
            StatusCode::BAD_REQUEST
        } else {
            StatusCode::UNSUPPORTED_MEDIA_TYPE
        },
    )
    .await
}
async fn dns_method(
    State(s): State<Shared>,
    Path(token): Path<String>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    h: HeaderMap,
) -> Response {
    query_response(s, token, peer, h, None, StatusCode::METHOD_NOT_ALLOWED).await
}
async fn query_response(
    s: Shared,
    token: String,
    peer: SocketAddr,
    h: HeaderMap,
    bytes: Option<Vec<u8>>,
    invalid: StatusCode,
) -> Response {
    let Ok(_request) = s.requests.try_acquire() else {
        return error(StatusCode::SERVICE_UNAVAILABLE);
    };
    let live = s.live.read().ok().and_then(|v| v.clone());
    let Some(live) = live else {
        return error(StatusCode::SERVICE_UNAVAILABLE);
    };
    if !live.available() || s.blocked.load(Ordering::Relaxed) {
        return error(StatusCode::SERVICE_UNAVAILABLE);
    }
    let ip = source(peer.ip(), &h, live.snapshot.proxied);
    let mut event = logging::Attempt {
        ip: ip.to_string(),
        ua: h
            .get(header::USER_AGENT)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_owned(),
        ..Default::default()
    };
    let key = (
        ip,
        if token.len() == 64 {
            let v = hex::decode(crate::digest(token.as_bytes())).unwrap();
            v.try_into().unwrap()
        } else {
            [0; 32]
        },
    );
    let protection = live.snapshot.firewall.enabled && live.snapshot.firewall.probe_protection;
    s.probe
        .configure(live.snapshot.firewall_version, protection);
    let mut outcome = "invalid";
    let mut failure = None;
    let result: std::result::Result<Vec<u8>, StatusCode> = async {
        if !s.allow(format!("ip:{ip}"), 300) {
            return Err(StatusCode::TOO_MANY_REQUESTS);
        }
        // Authorization is an in-memory snapshot lookup. Never let a negative
        // probe cache outlive a newly authorized user (e.g. after unfreezing).
        let raw = bytes.ok_or_else(|| {
            failure = Some(probe::Failure::Malformed);
            invalid
        })?;
        let q = resolver::parse(&raw).map_err(|_| {
            failure = Some(probe::Failure::Malformed);
            StatusCode::BAD_REQUEST
        })?;
        event.qname = q.queries[0]
            .name()
            .to_ascii()
            .trim_end_matches('.')
            .to_ascii_lowercase();
        event.qtype = q.queries[0].query_type().to_string();
        let user = live.authorize(&token, &mut event).ok_or_else(|| {
            failure = Some(if event.user_id > 0 {
                probe::Failure::KnownDenied
            } else {
                probe::Failure::Unknown
            });
            StatusCode::FORBIDDEN
        })?;
        if !s.allow(format!("user:{}", user.id), 100) {
            return Err(StatusCode::TOO_MANY_REQUESTS);
        }
        if let Some(reason) = live
            .firewall(ip, &event.ua)
            .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?
        {
            event.blocked_by = reason.into();
            return Err(StatusCode::FORBIDDEN);
        }
        let result = if let Some(bytes) = resolver::private(&live.snapshot, user.plan_id, &q)
            .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?
        {
            bytes
        } else {
            let _slot = s
                .upstream
                .try_acquire()
                .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
            match resolver::public(&s.client, &q).await {
                Ok(bytes) => bytes,
                Err(_) => {
                    let mut reply =
                        hickory_proto::op::Message::response(q.metadata.id, q.metadata.op_code);
                    reply.queries = q.queries.clone();
                    reply.metadata.response_code = hickory_proto::op::ResponseCode::ServFail;
                    reply
                        .to_vec()
                        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?
                }
            }
        };
        // Do not return an answer after its lease expired while a public upstream was slow.
        if !live.available()
            || !s
                .live
                .read()
                .ok()
                .and_then(|v| v.clone())
                .is_some_and(|v| v.available() && v.snapshot.revision == live.snapshot.revision)
        {
            return Err(StatusCode::SERVICE_UNAVAILABLE);
        }
        outcome =
            match hickory_proto::op::Message::from_vec(&result).map(|v| v.metadata.response_code) {
                Ok(hickory_proto::op::ResponseCode::NoError) => "success",
                Ok(hickory_proto::op::ResponseCode::NXDomain) => "nxdomain",
                Ok(hickory_proto::op::ResponseCode::Refused) => "refused",
                Ok(hickory_proto::op::ResponseCode::ServFail) => "servfail",
                _ => "error",
            };
        Ok(result)
    }
    .await;
    let mut result = match result {
        Ok(bytes) => (
            [
                (header::CONTENT_TYPE, "application/dns-message"),
                (header::CACHE_CONTROL, "no-store"),
            ],
            bytes,
        )
            .into_response(),
        Err(code) => {
            outcome = if !event.blocked_by.is_empty() {
                "blocked"
            } else {
                match code {
                    StatusCode::FORBIDDEN => "denied",
                    StatusCode::TOO_MANY_REQUESTS => "rate_limited",
                    StatusCode::SERVICE_UNAVAILABLE => "unavailable",
                    _ => "invalid",
                }
            };
            error(code)
        }
    };
    if protection {
        if let Some(kind) = failure {
            if let Some(limit) = s.probe.failure(
                live.snapshot.firewall_version,
                key,
                kind,
                kind == probe::Failure::Unknown,
                Instant::now(),
            ) {
                outcome = "rate_limited";
                event.blocked_by = limit.reason.into();
                result = error(StatusCode::TOO_MANY_REQUESTS);
                result.headers_mut().insert(
                    header::RETRY_AFTER,
                    limit.seconds.to_string().parse().unwrap(),
                );
            }
        } else if result.status().is_success() || !event.blocked_by.is_empty() {
            s.probe.success(live.snapshot.firewall_version, key)
        }
    }
    s.log.record(event, outcome);
    result
}
#[derive(Deserialize)]
struct ProbeQuery {
    nonce: String,
}
async fn health(State(s): State<Shared>, Query(q): Query<ProbeQuery>) -> Response {
    if q.nonce.len() != 64 || !q.nonce.bytes().all(|b| b.is_ascii_hexdigit()) {
        return error(StatusCode::BAD_REQUEST);
    }
    let live = s.live.read().ok().and_then(|v| v.clone());
    let Some(live) = live else {
        return error(StatusCode::SERVICE_UNAVAILABLE);
    };
    // Candidate can be probed before activation. No private record or token is returned.
    if Instant::now() >= live.deadline || s.blocked.load(Ordering::Relaxed) {
        return error(StatusCode::SERVICE_UNAVAILABLE);
    }
    let proof = crate::digest(
        format!(
            "{}:{}:{}",
            live.snapshot.probe_secret, live.snapshot.epoch, q.nonce
        )
        .as_bytes(),
    );
    ([(header::CACHE_CONTROL,"no-store")],axum::Json(json!({"epoch":live.snapshot.epoch,"revision":live.snapshot.revision,"proof":proof,"dns_ok":self_test(&live.snapshot)}))).into_response()
}
fn self_test(snapshot: &Snapshot) -> bool {
    use hickory_proto::{
        op::{Message, Query},
        rr::{Name, RecordType},
    };
    // Every configured private zone must remain private even for an unauthorized plan.
    let Some(zone) = snapshot.zones.keys().next() else {
        return true;
    };
    let Ok(name) = Name::from_utf8(format!("astriva-readiness-check.{zone}")) else {
        return false;
    };
    let mut q = Message::query();
    q.queries.push(Query::query(name, RecordType::A));
    matches!(resolver::private(snapshot, -1, &q), Ok(Some(_)))
}
fn tls(snapshot: &Snapshot) -> Result<Arc<rustls::ServerConfig>> {
    let certs = CertificateDer::pem_slice_iter(snapshot.certificate.as_bytes())
        .collect::<std::result::Result<Vec<_>, _>>()?;
    let key = PrivateKeyDer::from_pem_slice(snapshot.private_key.as_bytes())?;
    let mut c = rustls::ServerConfig::builder_with_provider(Arc::new(
        rustls::crypto::ring::default_provider(),
    ))
    .with_safe_default_protocol_versions()?
    .with_no_client_auth()
    .with_single_cert(certs, key)?;
    c.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
    Ok(Arc::new(c))
}
async fn serve(listener: tokio::net::TcpListener, s: Shared) {
    let router = Router::new()
        .route("/dns-query/probe", get(health))
        .route(
            "/dns-query/{token}",
            get(dns_get).post(dns_post).fallback(dns_method),
        )
        .layer(DefaultBodyLimit::max(4096))
        .with_state(s.clone());
    loop {
        let Ok((tcp, peer)) = listener.accept().await else {
            break;
        };
        let Ok(permit) = s.slots.clone().try_acquire_owned() else {
            continue;
        };
        let Some(tls) = s.tls.read().ok().and_then(|v| v.clone()) else {
            continue;
        };
        let app = router.clone().layer(axum::Extension(ConnectInfo(peer)));
        tokio::spawn(async move {
            let _permit = permit;
            let Ok(Ok(stream)) = tokio::time::timeout(
                Duration::from_secs(5),
                tokio_rustls::TlsAcceptor::from(tls).accept(tcp),
            )
            .await
            else {
                return;
            };
            let service = hyper_util::service::TowerToHyperService::new(app);
            let mut builder =
                hyper_util::server::conn::auto::Builder::new(hyper_util::rt::TokioExecutor::new());
            builder
                .http1()
                .timer(hyper_util::rt::TokioTimer::new())
                .header_read_timeout(Duration::from_secs(10));
            builder
                .http2()
                .max_concurrent_streams(16)
                .max_header_list_size(16384);
            let _ = tokio::time::timeout(
                Duration::from_secs(120),
                builder.serve_connection(hyper_util::rt::TokioIo::new(stream), service),
            )
            .await;
        });
    }
}
fn atomic(path: &FsPath, bytes: &[u8]) -> Result<()> {
    let next = path.with_extension("next");
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&next)?;
    f.write_all(bytes)?;
    f.sync_all()?;
    std::fs::rename(next, path)?;
    std::fs::File::open(path.parent().unwrap())?.sync_all()?;
    Ok(())
}
async fn bounded(mut r: reqwest::Response, max: usize) -> Result<Vec<u8>> {
    ensure!(
        r.status().is_success(),
        "controller rejected synchronization"
    );
    let mut out = vec![];
    while let Some(c) = r.chunk().await? {
        ensure!(
            out.len() + c.len() <= max,
            "synchronization exceeds size limit"
        );
        out.extend_from_slice(&c)
    }
    Ok(out)
}
async fn geography(
    client: &reqwest::Client,
    origin: &str,
    token: &str,
    kind: &str,
    hash: &str,
    dir: &FsPath,
    old: Option<&Arc<resolver::Live>>,
) -> Result<Option<Arc<maxminddb::Reader<Vec<u8>>>>> {
    if hash.is_empty() {
        return Ok(None);
    }
    if let Some(old) = old {
        if (kind == "geo" && old.snapshot.geo_hash == hash)
            || (kind == "asn" && old.snapshot.asn_hash == hash)
        {
            return Ok(if kind == "geo" {
                old.geo.clone()
            } else {
                old.asn.clone()
            });
        }
    }
    ensure!(
        hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()),
        "地区库摘要无效"
    );
    let path = dir.join(format!("{kind}-{hash}.mmdb"));
    if let Ok(data) = tokio::fs::read(&path).await {
        if data.len() <= 128 * 1024 * 1024 && crate::digest(&data) == hash {
            return Ok(Some(Arc::new(
                maxminddb::Reader::from_source(data).context("读取地区库失败")?,
            )));
        }
    }
    let r = client
        .get(format!("{origin}/api/agent/doh/geography/{kind}/{hash}"))
        .bearer_auth(token)
        .timeout(Duration::from_secs(90))
        .send()
        .await
        .context("连接地区库下载接口失败")?;
    let data = bounded(r, 128 * 1024 * 1024)
        .await
        .context("地区库传输未完成")?;
    ensure!(crate::digest(&data) == hash, "地区库校验失败");
    maxminddb::Reader::from_source(data.as_slice()).context("地区库格式无效")?;
    // Keep immutable public MMDB bytes across retries/restarts. Authorization is never persisted.
    let path_write = path.clone();
    let data = tokio::task::spawn_blocking(move || -> Result<Vec<u8>> {
        atomic(&path_write, &data)?;
        Ok(data)
    })
    .await??;
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with(&format!("{kind}-")) && name.ends_with(".mmdb") && entry.path() != path
        {
            let _ = std::fs::remove_file(entry.path());
        }
    }
    Ok(Some(Arc::new(maxminddb::Reader::from_source(data)?)))
}
/// Agent-owned independent task; enrollment credentials are not exposed by the listener.
pub fn start(
    origin: String,
    token: String,
    data: PathBuf,
    capacity: usize,
    role: tokio::sync::watch::Receiver<bool>,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        if run(origin, token, data, capacity, role).await.is_err() {
            eprintln!("DoH worker stopped; proxy services remain independent")
        }
    })
}
async fn run(
    origin: String,
    token: String,
    data: PathBuf,
    capacity: usize,
    mut role: tokio::sync::watch::Receiver<bool>,
) -> Result<()> {
    let origin = origin.trim_end_matches('/').to_owned();
    let data = data.join("doh");
    std::fs::create_dir_all(&data)?;
    std::fs::set_permissions(&data, std::fs::Permissions::from_mode(0o700))?;
    let s = Arc::new(StateInner {
        live: RwLock::new(None),
        tls: RwLock::new(None),
        log_epoch: RwLock::new(String::new()),
        log: logging::Runtime::new((capacity / 32).clamp(8, 32) as u32),
        probe: probe::Runtime::new(16),
        client: resolver::client()?,
        limits: Mutex::new(HashMap::new()),
        slots: Arc::new(Semaphore::new(capacity.clamp(64, 1024))),
        requests: Semaphore::new((capacity / 2).clamp(32, 256)),
        upstream: Semaphore::new((capacity / 16).clamp(4, 32)),
        blocked: AtomicBool::new(false),
        report_failed: AtomicBool::new(false),
    });
    let client = reqwest::Client::builder()
        .no_proxy()
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(3))
        .timeout(Duration::from_secs(10))
        .user_agent("Astriva-DoH-Agent/1")
        .build()?;
    let queued = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let report = tokio::spawn(report_loop(
        s.clone(),
        client.clone(),
        origin.clone(),
        token.clone(),
        data.clone(),
        queued.clone(),
    ));
    let mut timer = tokio::time::interval(Duration::from_secs(2));
    timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut listener: Option<tokio::task::JoinHandle<()>> = None;
    let mut status = String::new();
    loop {
        if !*role.borrow() {
            *s.live.write().unwrap() = None;
            if let Some(handle) = listener.take() {
                handle.abort();
            }
            if role.changed().await.is_err() {
                break;
            }
            continue;
        }
        tokio::select! { _=timer.tick()=>{}, r=role.changed()=>{if r.is_err(){break}else{continue}} }
        if report.is_finished() {
            s.blocked.store(true, Ordering::Relaxed);
            status = "日志队列不可用，解析已停止".into();
        }
        let start = Instant::now();
        let old = s.live.read().ok().and_then(|v| v.clone());
        let revision = old
            .as_ref()
            .map(|v| v.snapshot.revision.clone())
            .unwrap_or_default();
        let request = SyncRequest {
            revision: revision.clone(),
            applied_revision: if listener.as_ref().is_some_and(|h| !h.is_finished()) {
                revision
            } else {
                String::new()
            },
            error: if status.is_empty() && s.report_failed.load(Ordering::Relaxed) {
                "日志回传失败，待确认批次已保留".into()
            } else {
                status.clone()
            },
            queued_batches: queued.load(Ordering::Relaxed),
        };
        let fetched = async {
            let response = client
                .post(format!("{origin}/api/agent/doh/sync"))
                .bearer_auth(&token)
                .json(&request)
                .send()
                .await?;
            // A revoked server must stop immediately, without waiting for the last lease.
            if matches!(response.status().as_u16(), 401 | 403) {
                *s.live.write().unwrap() = None;
                bail!("revoked")
            }
            let bytes = bounded(response, 32 * 1024 * 1024).await?;
            let reply: SyncReply = serde_json::from_slice(&bytes)?;
            ensure!(reply.lease_seconds <= 30, "invalid lease");
            if !reply.assigned {
                *s.live.write().unwrap() = None;
                *s.tls.write().unwrap() = None;
                if let Some(handle) = listener.take() {
                    handle.abort();
                }
                return Ok::<(), anyhow::Error>(());
            }
            let deadline = start + Duration::from_secs(reply.lease_seconds);
            let live = if let Some(snapshot) = reply.snapshot {
                ensure!(snapshot.revision == reply.revision, "stale snapshot");
                let tls = tls(&snapshot).context("加载 DoH 证书失败")?;
                let geo = geography(
                    &client,
                    &origin,
                    &token,
                    "geo",
                    &snapshot.geo_hash,
                    &data,
                    old.as_ref(),
                )
                .await?;
                let asn = geography(
                    &client,
                    &origin,
                    &token,
                    "asn",
                    &snapshot.asn_hash,
                    &data,
                    old.as_ref(),
                )
                .await?;
                let policy = Arc::new(crate::firewall::compile(
                    snapshot.firewall.clone(),
                    snapshot.firewall_version,
                )?);
                *s.tls.write().unwrap() = Some(tls);
                *s.log_epoch.write().unwrap() = snapshot.epoch.clone();
                resolver::Live {
                    snapshot: Arc::new(snapshot),
                    policy,
                    geo,
                    asn,
                    deadline,
                    received: start,
                    server_time: reply.server_time,
                }
            } else {
                let old = old
                    .as_ref()
                    .ok_or_else(|| anyhow::anyhow!("missing snapshot"))?;
                ensure!(old.snapshot.revision == reply.revision, "stale snapshot");
                resolver::Live {
                    snapshot: old.snapshot.clone(),
                    policy: old.policy.clone(),
                    geo: old.geo.clone(),
                    asn: old.asn.clone(),
                    deadline,
                    received: start,
                    server_time: reply.server_time,
                }
            };
            ensure!(Instant::now() < deadline, "授权快照已过期，将重新同步");
            s.log.align_clock(live.current_time());
            *s.live.write().unwrap() = Some(Arc::new(live));
            s.log.configure(true, 1);
            if listener.as_ref().is_none_or(|h| h.is_finished()) {
                let socket = match tokio::net::TcpListener::bind("[::]:443").await {
                    Ok(v) => v,
                    Err(_) => tokio::net::TcpListener::bind("0.0.0.0:443")
                        .await
                        .context("HTTPS 443 端口监听失败")?,
                };
                listener = Some(tokio::spawn(serve(socket, s.clone())));
            }
            Ok(())
        }
        .await;
        status = match fetched {
            Ok(()) => String::new(),
            Err(e) => {
                let mut detail = format!("{e:#}");
                let mut length = detail.len().min(400);
                while !detail.is_char_boundary(length) {
                    length -= 1;
                }
                detail.truncate(length);
                detail
            }
        };
    }
    *s.live.write().unwrap() = None;
    report.abort();
    let _ = report.await;
    if let Some(batch) = s.log.take() {
        persist_batch(&s, &data, batch)?;
    }
    if let Some(handle) = listener {
        handle.abort();
    }
    Ok(())
}
// Keep every upload below common 512 KiB reverse-proxy limits. A durable file's
// UUID remains stable until acknowledged, including after an agent restart.
fn persist_batch(s: &StateInner, dir: &FsPath, batch: logging::Batch) -> Result<Vec<PathBuf>> {
    let epoch = s.log_epoch.read().map(|v| v.clone()).unwrap_or_default();
    let mut chunks = vec![];
    let mut rows = vec![];
    let mut bytes = 0usize;
    for row in batch.logs {
        let size = serde_json::to_vec(&row)?.len() + 1;
        ensure!(size <= 64 * 1024, "oversized log row");
        if bytes + size > 192 * 1024 || rows.len() >= 512 {
            chunks.push(logging::Batch {
                id: uuid::Uuid::new_v4(),
                logs: std::mem::take(&mut rows),
                metrics: vec![],
            });
            bytes = 0;
        }
        bytes += size;
        rows.push(row);
    }
    if !rows.is_empty() {
        chunks.push(logging::Batch {
            id: uuid::Uuid::new_v4(),
            logs: rows,
            metrics: vec![],
        });
    }
    for metrics in batch.metrics.chunks(512) {
        chunks.push(logging::Batch {
            id: uuid::Uuid::new_v4(),
            logs: vec![],
            metrics: metrics.to_vec(),
        });
    }
    let mut files = vec![];
    for batch in chunks {
        let path = dir.join(format!("{}-{}.json", s.log.timestamp(), batch.id));
        let bytes = serde_json::to_vec(&Report {
            epoch: epoch.clone(),
            batch,
        })?;
        ensure!(bytes.len() < 256 * 1024, "oversized log upload");
        atomic(&path, &bytes)?;
        files.push(path);
    }
    Ok(files)
}
async fn report_loop(
    s: Shared,
    client: reqwest::Client,
    origin: String,
    token: String,
    dir: PathBuf,
    queued: Arc<std::sync::atomic::AtomicUsize>,
) -> Result<()> {
    let mut timer = tokio::time::interval(Duration::from_secs(2));
    timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        timer.tick().await;
        let mut files = vec![];
        let mut size = 0u64;
        for entry in std::fs::read_dir(&dir)? {
            let entry = entry?;
            if entry.file_name().to_string_lossy().ends_with(".json") {
                size += entry.metadata()?.len();
                files.push(entry.path())
            }
        }
        s.blocked.store(size > 32 * 1024 * 1024, Ordering::Relaxed);
        if let Some(batch) = s.log.take() {
            files.extend(persist_batch(&s, &dir, batch)?);
        }
        files.sort();
        queued.store(files.len(), Ordering::Relaxed);
        for file in files.iter().take(16) {
            if file
                .file_name()
                .and_then(|v| v.to_str())
                .and_then(|v| v.split('-').next())
                .and_then(|v| v.parse::<i64>().ok())
                .is_some_and(|v| v < s.log.timestamp() - 8 * 86400)
            {
                std::fs::remove_file(file)?;
                continue;
            }
            let body = std::fs::read(file)?;
            ensure!(body.len() <= 16 * 1024 * 1024, "oversized log journal");
            let response = client
                .post(format!("{origin}/api/agent/doh/logs"))
                .bearer_auth(&token)
                .header("content-type", "application/json")
                .body(body)
                .send()
                .await;
            if let Ok(r) = response {
                if r.status().is_success() {
                    s.report_failed.store(false, Ordering::Relaxed);
                    std::fs::remove_file(file)?;
                    std::fs::File::open(&dir)?.sync_all()?;
                } else {
                    s.report_failed.store(true, Ordering::Relaxed);
                    break;
                }
            } else {
                s.report_failed.store(true, Ordering::Relaxed);
                break;
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ignores_spoofed_forwarding_headers() {
        let mut h = HeaderMap::new();
        h.insert("cf-connecting-ip", "192.0.2.44".parse().unwrap());
        h.insert("x-real-ip", "192.0.2.55".parse().unwrap());
        assert_eq!(
            source("198.51.100.1".parse().unwrap(), &h, true).to_string(),
            "198.51.100.1"
        );
        assert_eq!(
            source("173.245.48.1".parse().unwrap(), &h, true).to_string(),
            "192.0.2.44"
        );
        assert_eq!(
            source("173.245.48.1".parse().unwrap(), &h, false).to_string(),
            "173.245.48.1"
        );
    }
    #[tokio::test]
    async fn wire_requests_authorization_firewall_and_lease() {
        let s = Arc::new(StateInner {
            live: RwLock::new(Some(Arc::new(resolver::tests::live(
                resolver::tests::fixture(),
            )))),
            tls: RwLock::new(None),
            log_epoch: RwLock::new("epoch".into()),
            log: logging::Runtime::new(8),
            probe: probe::Runtime::new(8),
            client: resolver::client().unwrap(),
            limits: Mutex::new(HashMap::new()),
            slots: Arc::new(Semaphore::new(64)),
            requests: Semaphore::new(32),
            upstream: Semaphore::new(4),
            blocked: AtomicBool::new(false),
            report_failed: AtomicBool::new(false),
        });
        s.log.configure(true, 1);
        let mut q = hickory_proto::op::Message::query();
        q.queries.push(hickory_proto::op::Query::query(
            hickory_proto::rr::Name::from_utf8("one.nodes.example.test").unwrap(),
            hickory_proto::rr::RecordType::A,
        ));
        let wire = q.to_vec().unwrap();
        let peer = "192.0.2.1:1234".parse().unwrap();
        let r = query_response(
            s.clone(),
            "a".repeat(64),
            peer,
            HeaderMap::new(),
            Some(wire.clone()),
            StatusCode::BAD_REQUEST,
        )
        .await;
        assert_eq!(r.status(), StatusCode::OK);
        let bytes = axum::body::to_bytes(r.into_body(), 4096).await.unwrap();
        assert_eq!(
            hickory_proto::op::Message::from_vec(&bytes)
                .unwrap()
                .answers
                .len(),
            1
        );
        assert_eq!(
            query_response(
                s.clone(),
                "b".repeat(64),
                peer,
                HeaderMap::new(),
                Some(wire.clone()),
                StatusCode::BAD_REQUEST
            )
            .await
            .status(),
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            query_response(
                s.clone(),
                "a".repeat(64),
                peer,
                HeaderMap::new(),
                Some(vec![0; 6]),
                StatusCode::BAD_REQUEST
            )
            .await
            .status(),
            StatusCode::BAD_REQUEST
        );
        let batch = s.log.take().unwrap();
        assert_eq!(batch.metrics[0].queries, 3);
        assert_eq!(batch.metrics[0].successes, 1);
        for n in 0..2000 {
            s.log.record(
                logging::Attempt {
                    ip: "192.0.2.1".into(),
                    qname: format!("{n}.{}", "x".repeat(200)),
                    ua: "界".repeat(256),
                    ..Default::default()
                },
                "success",
            );
        }
        let dir = std::env::temp_dir().join(format!("astriva-doh-log-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&dir).unwrap();
        let files = persist_batch(&s, &dir, s.log.take().unwrap()).unwrap();
        assert!(files.len() > 2);
        let mut hits = 0;
        let mut queries = 0;
        let mut ids = std::collections::HashSet::new();
        for path in files {
            let bytes = std::fs::read(path).unwrap();
            assert!(bytes.len() < 256 * 1024);
            let r: Report = serde_json::from_slice(&bytes).unwrap();
            assert!(ids.insert(r.batch.id));
            hits += r.batch.logs.iter().map(|v| v.hits).sum::<i64>();
            queries += r.batch.metrics.iter().map(|v| v.queries).sum::<i64>();
        }
        assert_eq!(hits, 2000);
        assert_eq!(queries, 2000);
        std::fs::remove_dir_all(dir).unwrap();
        // A frozen/missing user must recover on the next snapshot even after
        // repeated denied requests have filled the probe cooldown/negative cache.
        let mut frozen = resolver::tests::fixture();
        frozen.firewall.enabled = true;
        frozen.firewall.probe_protection = true;
        frozen.firewall_version = 7;
        frozen.users.clear();
        *s.live.write().unwrap() = Some(Arc::new(resolver::tests::live(frozen)));
        for _ in 0..35 {
            let status = query_response(
                s.clone(),
                "a".repeat(64),
                peer,
                HeaderMap::new(),
                Some(wire.clone()),
                StatusCode::BAD_REQUEST,
            )
            .await
            .status();
            assert!(status == StatusCode::FORBIDDEN || status == StatusCode::TOO_MANY_REQUESTS);
        }
        let mut restored = resolver::tests::fixture();
        restored.firewall.enabled = true;
        restored.firewall.probe_protection = true;
        restored.firewall_version = 7;
        *s.live.write().unwrap() = Some(Arc::new(resolver::tests::live(restored)));
        assert_eq!(
            query_response(
                s.clone(),
                "a".repeat(64),
                peer,
                HeaderMap::new(),
                Some(wire.clone()),
                StatusCode::BAD_REQUEST
            )
            .await
            .status(),
            StatusCode::OK
        );
        let mut expired = resolver::tests::live(resolver::tests::fixture());
        expired.deadline = Instant::now();
        *s.live.write().unwrap() = Some(Arc::new(expired));
        assert_eq!(
            query_response(
                s.clone(),
                "a".repeat(64),
                peer,
                HeaderMap::new(),
                Some(wire),
                StatusCode::BAD_REQUEST
            )
            .await
            .status(),
            StatusCode::SERVICE_UNAVAILABLE
        );
    }
}
