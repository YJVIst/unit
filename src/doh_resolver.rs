//! Panel-owned authenticated DNS-over-HTTPS. No public recursive resolver or external account API.
use crate::{Api, App, Error, auth, bad, secrets};
use axum::{
    Extension,
    body::Bytes,
    extract::{ConnectInfo, Path, Query, State},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use hickory_proto::{
    op::{Edns, Message, MessageType, OpCode, ResponseCode},
    rr::{
        DNSClass, Name, RData, Record, RecordType,
        rdata::{A, AAAA, SOA},
    },
};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::Row;
use std::{
    collections::HashMap,
    net::SocketAddr,
    sync::Mutex,
    time::{Duration, Instant},
};
use tokio::sync::Semaphore;

pub struct Runtime {
    pub remote: crate::doh_remote::Cache,
    pub slots: Semaphore,
    pub monitor: crate::doh_monitor::Runtime,
    pub firewall: crate::doh_firewall::Cache,
    pub probe: crate::doh_probe::Runtime,
    upstream_slots: Semaphore,
    counters: Mutex<HashMap<String, (Instant, u32)>>,
    pub client: reqwest::Client,
}
impl Runtime {
    pub fn new(pool_connections: u32) -> Self {
        Self {
            remote: Default::default(),
            monitor: crate::doh_monitor::Runtime::new(pool_connections),
            firewall: Default::default(),
            probe: crate::doh_probe::Runtime::new(pool_connections),
            slots: Semaphore::new((pool_connections as usize / 2).clamp(1, 64)),
            upstream_slots: Semaphore::new((pool_connections as usize).clamp(2, 32)),
            counters: Mutex::new(HashMap::new()),
            client: reqwest::Client::builder()
                .no_proxy()
                .redirect(reqwest::redirect::Policy::none())
                .connect_timeout(Duration::from_secs(2))
                .timeout(Duration::from_secs(3))
                .pool_max_idle_per_host(8)
                .build()
                .expect("DoH HTTPS client"),
        }
    }
    fn allow(&self, key: String, limit: u32) -> bool {
        let Ok(mut map) = self.counters.lock() else {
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
        v.1 <= limit
    }
}
fn denied() -> Error {
    Error(StatusCode::FORBIDDEN, "DoH 授权无效".into())
}
fn unavailable() -> Error {
    Error(StatusCode::SERVICE_UNAVAILABLE, "DoH 服务暂不可用".into())
}
#[derive(Clone)]
pub struct Profile {
    pub url: String,
}
// Issuance and rotation serialize with subscription password changes on the same row.
async fn ensure(s: &App, uid: i64) -> Api<Option<String>> {
    let mut tx = s.db.begin().await?;
    let c = sqlx::query("SELECT token_hash FROM proxy_credentials WHERE user_id=$1 FOR UPDATE")
        .bind(uid)
        .fetch_optional(&mut *tx)
        .await?;
    let Some(c) = c else { return Ok(None) };
    let hash: Vec<u8> = c.get("token_hash");
    if let Some(r) =
        sqlx::query("SELECT token FROM builtin_doh_users WHERE user_id=$1 AND credential_hash=$2")
            .bind(uid)
            .bind(&hash)
            .fetch_optional(&mut *tx)
            .await?
    {
        return Ok(Some(secrets::open(s, r.get("token"))?));
    }
    let token = auth::random_token();
    sqlx::query("INSERT INTO builtin_doh_users(user_id,token_hash,token,credential_hash) VALUES($1,$2,$3,$4) ON CONFLICT(user_id) DO UPDATE SET token_hash=EXCLUDED.token_hash,token=EXCLUDED.token,credential_hash=EXCLUDED.credential_hash,updated_at=now()")
 .bind(uid).bind(secrets::digest(&token)).bind(secrets::seal(s,&token)?).bind(hash).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(Some(token))
}
pub async fn profile(s: &App, uid: i64, hash: &[u8]) -> Api<Option<Profile>> {
    let r=sqlx::query("SELECT b.enabled,b.resolver_ready,b.zone_name,b.hostname,(b.all_plans OR g.plan_id=ANY(b.plan_ids)) AS applies,(u.enabled AND NOT u.subscription_frozen AND u.deleted_at IS NULL AND g.enabled AND (g.one_time OR g.expires_at>now()) AND p.enabled AND NOT p.deleted AND g.upload::numeric+g.download<g.quota_bytes AND c.token_hash=$2) AS active FROM builtin_doh_settings b CROSS JOIN users u JOIN proxy_credentials c ON c.user_id=u.id JOIN grants g ON g.user_id=u.id AND g.enabled JOIN plans p ON p.id=g.plan_id WHERE u.id=$1")
 .bind(uid).bind(hash).fetch_optional(&s.db).await?;
    let Some(r) = r else { return Ok(None) };
    if !r.get::<bool, _>("enabled") || !r.get::<bool, _>("applies") {
        return Ok(None);
    }
    if !r.get::<bool, _>("active") {
        return Err(denied());
    }
    if !r.get::<bool, _>("resolver_ready") {
        return Err(unavailable());
    }
    let token = ensure(s, uid).await?.ok_or_else(denied)?;
    let zone: String = r.get("zone_name");
    let hostname: String = r.get("hostname");
    let host = crate::builtin_doh::fqdn(&hostname, &zone)?;
    Ok(Some(Profile {
        url: format!("https://{host}/dns-query/{token}"),
    }))
}
pub async fn user_status(s: &App, uid: i64) -> Api<Value> {
    let hash: Option<Vec<u8>> =
        sqlx::query_scalar("SELECT token_hash FROM proxy_credentials WHERE user_id=$1")
            .bind(uid)
            .fetch_optional(&s.db)
            .await?;
    let Some(hash) = hash else {
        return Ok(json!({"enabled":false}));
    };
    match profile(s, uid, &hash).await {
        Ok(Some(p)) => Ok(json!({"enabled":true,"status":"ready","url":p.url})),
        Ok(None) => Ok(json!({"enabled":false})),
        Err(Error(StatusCode::FORBIDDEN, _)) => Ok(json!({"enabled":true,"status":"inactive"})),
        Err(Error(StatusCode::SERVICE_UNAVAILABLE, _)) => {
            Ok(json!({"enabled":true,"status":"pending"}))
        }
        Err(e) => Err(e),
    }
}
pub fn start(s: App) {
    tokio::spawn(async move {
        let mut timer = tokio::time::interval(Duration::from_secs(5));
        timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            timer.tick().await;
            let result:Api<()>=async {
   let users:Vec<i64>=sqlx::query_scalar("SELECT u.id FROM users u JOIN proxy_credentials c ON c.user_id=u.id JOIN grants g ON g.user_id=u.id AND g.enabled JOIN plans p ON p.id=g.plan_id CROSS JOIN builtin_doh_settings b LEFT JOIN builtin_doh_users d ON d.user_id=u.id WHERE b.enabled AND b.resolver_ready AND (b.all_plans OR g.plan_id=ANY(b.plan_ids)) AND u.enabled AND NOT u.subscription_frozen AND u.deleted_at IS NULL AND (g.one_time OR g.expires_at>now()) AND g.upload::numeric+g.download<g.quota_bytes AND p.enabled AND NOT p.deleted AND (d.user_id IS NULL OR d.credential_hash<>c.token_hash) ORDER BY u.id LIMIT 200").fetch_all(&s.db).await?;
   for uid in users {ensure(&s,uid).await?;} Ok(())
  }.await;
            if result.is_err() {
                tracing::warn!("DoH credential provisioning will retry");
            }
        }
    });
}
fn rejected(s: &App, h: &HeaderMap, peer: SocketAddr, protected: bool) {
    if protected {
        return;
    }
    s.doh.monitor.record(
        crate::doh_monitor::Attempt {
            ip: crate::client_ip(s, h, peer),
            ua: h
                .get(header::USER_AGENT)
                .and_then(|v| v.to_str().ok())
                .unwrap_or("")
                .to_owned(),
            ..Default::default()
        },
        "invalid",
    );
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DnsQuery {
    dns: String,
}
pub async fn get(
    State(s): State<App>,
    Path(token): Path<String>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    h: HeaderMap,
    probe: Option<Extension<crate::doh_probe::Enabled>>,
    Query(q): Query<DnsQuery>,
) -> Api<Response> {
    if q.dns.len() > 5462 {
        rejected(&s, &h, peer, probe.is_some());
        return Err(bad("DNS 请求过大"));
    }
    let bytes = URL_SAFE_NO_PAD.decode(q.dns).map_err(|_| {
        rejected(&s, &h, peer, probe.is_some());
        bad("DNS 请求编码无效")
    })?;
    resolve(&s, &token, peer, &h, &bytes, probe.is_some()).await
}
pub async fn post(
    State(s): State<App>,
    Path(token): Path<String>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    h: HeaderMap,
    probe: Option<Extension<crate::doh_probe::Enabled>>,
    bytes: Bytes,
) -> Api<Response> {
    if !h
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| {
            v.split(';')
                .next()
                .unwrap_or("")
                .trim()
                .eq_ignore_ascii_case("application/dns-message")
        })
    {
        rejected(&s, &h, peer, probe.is_some());
        return Err(Error(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "需要 application/dns-message".into(),
        ));
    }
    resolve(&s, &token, peer, &h, &bytes, probe.is_some()).await
}
fn parse(bytes: &[u8]) -> Api<Message> {
    if !(12..=4096).contains(&bytes.len()) {
        return Err(bad("DNS 请求长度无效"));
    }
    let q = Message::from_vec(bytes).map_err(|_| bad("DNS 请求无效"))?;
    if q.metadata.message_type != MessageType::Query
        || q.queries.len() != 1
        || !q.answers.is_empty()
        || !q.authorities.is_empty()
        || !q.additionals.is_empty()
    {
        return Err(bad("仅支持单个 DNS 查询"));
    }
    Ok(q)
}
async fn resolve(
    s: &App,
    token: &str,
    peer: SocketAddr,
    h: &HeaderMap,
    wire: &[u8],
    protected: bool,
) -> Api<Response> {
    let mut event = crate::doh_monitor::Attempt {
        ip: crate::client_ip(s, h, peer),
        ua: h
            .get(header::USER_AGENT)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_owned(),
        ..Default::default()
    };
    let result = resolve_inner(s, token, peer, h, wire, &mut event).await;
    let outcome = if !event.blocked_by.is_empty() {
        "blocked"
    } else {
        match &result {
            Ok(bytes) => match Message::from_vec(bytes).map(|m| m.metadata.response_code) {
                Ok(ResponseCode::NoError) => "success",
                Ok(ResponseCode::NXDomain) => "nxdomain",
                Ok(ResponseCode::Refused) => "refused",
                Ok(ResponseCode::ServFail) => "servfail",
                _ => "error",
            },
            Err(Error(code, _)) => match *code {
                StatusCode::FORBIDDEN => "denied",
                StatusCode::TOO_MANY_REQUESTS => "rate_limited",
                StatusCode::BAD_REQUEST | StatusCode::UNSUPPORTED_MEDIA_TYPE => "invalid",
                StatusCode::SERVICE_UNAVAILABLE => "unavailable",
                _ => "error",
            },
        }
    };
    if protected {
        let mut response = match result {
            Ok(bytes) => (
                [
                    (header::CONTENT_TYPE, "application/dns-message"),
                    (header::CACHE_CONTROL, "no-store"),
                ],
                bytes,
            )
                .into_response(),
            Err(e) => e.into_response(),
        };
        response
            .extensions_mut()
            .insert(crate::doh_probe::Observation { event, outcome });
        return Ok(response);
    }
    s.doh.monitor.record(event, outcome);
    Ok((
        [
            (header::CONTENT_TYPE, "application/dns-message"),
            (header::CACHE_CONTROL, "no-store"),
        ],
        result?,
    )
        .into_response())
}
async fn resolve_inner(
    s: &App,
    token: &str,
    peer: SocketAddr,
    h: &HeaderMap,
    wire: &[u8],
    event: &mut crate::doh_monitor::Attempt,
) -> Api<Vec<u8>> {
    if !s
        .doh
        .allow(format!("ip:{}", crate::client_ip(s, h, peer)), 300)
    {
        return Err(Error(
            StatusCode::TOO_MANY_REQUESTS,
            "DoH 请求过于频繁".into(),
        ));
    }
    if token.len() != 64 || !token.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(denied());
    }
    let _permit = tokio::time::timeout(Duration::from_millis(200), s.doh.slots.acquire())
        .await
        .map_err(|_| unavailable())?
        .map_err(|_| unavailable())?;
    let query = parse(wire)?;
    event.qname = query.queries[0]
        .name()
        .to_ascii()
        .trim_end_matches('.')
        .to_ascii_lowercase();
    event.qtype = query.queries[0].query_type().to_string();
    let body = tokio::time::timeout(
        Duration::from_secs(5),
        answer(s, token, &query, _permit, event),
    )
    .await
    .map_err(|_| unavailable())??;
    Ok(body)
}

async fn answer(
    s: &App,
    token: &str,
    q: &Message,
    permit: tokio::sync::SemaphorePermit<'_>,
    event: &mut crate::doh_monitor::Attempt,
) -> Api<Vec<u8>> {
    // No positive authorization cache: expiry, quota exhaustion and token rotation take effect on the next query.
    let allowed=sqlx::query("SELECT (SELECT NOT managed OR active_local FROM doh_deployment) AS local_ready,g.plan_id,u.id,u.name,u.email,(c.token_hash=d.credential_hash AND b.enabled AND b.resolver_ready AND (b.all_plans OR g.plan_id=ANY(b.plan_ids)) AND u.enabled AND NOT u.subscription_frozen AND u.deleted_at IS NULL AND (g.one_time OR g.expires_at>now()) AND p.enabled AND NOT p.deleted AND g.upload::numeric+g.download<g.quota_bytes) AS allowed FROM builtin_doh_users d JOIN users u ON u.id=d.user_id LEFT JOIN proxy_credentials c ON c.user_id=d.user_id LEFT JOIN grants g ON g.user_id=u.id AND g.enabled LEFT JOIN plans p ON p.id=g.plan_id CROSS JOIN builtin_doh_settings b WHERE d.token_hash=$1").bind(secrets::digest(token)).fetch_optional(&s.db).await?.ok_or_else(denied)?;
    if !allowed.get::<bool, _>("local_ready") {
        return Err(unavailable());
    }
    event.user_id = allowed.get("id");
    event.user_name = allowed.get("name");
    event.email = allowed.get("email");
    event.generation = hex::encode(secrets::digest(token));
    if !allowed.get::<Option<bool>, _>("allowed").unwrap_or(false) {
        return Err(denied());
    }

    if !s
        .doh
        .allow(format!("user:{}", allowed.get::<i64, _>("id")), 100)
    {
        return Err(Error(
            StatusCode::TOO_MANY_REQUESTS,
            "DoH 请求过于频繁".into(),
        ));
    }
    if let Some(reason) = crate::doh_firewall::check(s, &event.ip, &event.ua).await? {
        event.blocked_by = reason.into();
        return Err(Error(StatusCode::FORBIDDEN, "DoH 请求被防火墙拒绝".into()));
    }
    let question = &q.queries[0];
    let name = question
        .name()
        .to_ascii()
        .trim_end_matches('.')
        .to_ascii_lowercase();
    let mut reply = Message::response(q.metadata.id, q.metadata.op_code);
    reply.metadata.recursion_desired = q.metadata.recursion_desired;
    reply.metadata.recursion_available = true;
    reply.queries = q.queries.clone();
    if let Some(edns) = &q.edns {
        let mut e = Edns::new();
        e.set_version(0).set_max_payload(1232);
        reply.edns = Some(e);
        if edns.version() != 0 {
            reply.metadata.response_code = ResponseCode::BADVERS;
            return encode(&reply);
        }
    }
    if q.metadata.op_code != OpCode::Query {
        reply.metadata.response_code = ResponseCode::NotImp;
        return encode(&reply);
    }
    if question.query_class() != DNSClass::IN
        || matches!(
            question.query_type(),
            RecordType::AXFR | RecordType::IXFR | RecordType::ANY
        )
    {
        reply.metadata.response_code = ResponseCode::Refused;
        return encode(&reply);
    }
    let candidates: Vec<String> = name
        .split('.')
        .enumerate()
        .map(|(i, _)| name.split('.').skip(i).collect::<Vec<_>>().join("."))
        .collect();
    let zone=sqlx::query("SELECT id,name,enabled FROM builtin_doh_zones WHERE name=ANY($1) ORDER BY length(name) DESC LIMIT 1").bind(candidates).fetch_optional(&s.db).await?;
    let node=sqlx::query("SELECT EXISTS(SELECT 1 FROM nodes WHERE lower(rtrim(address,'.'))=$1) AS known,EXISTS(SELECT 1 FROM nodes n JOIN node_plans np ON np.node_id=n.id JOIN servers s ON s.id=n.server_id WHERE lower(rtrim(n.address,'.'))=$1 AND np.plan_id=$2 AND n.enabled AND NOT n.deleted AND s.enabled AND NOT s.deleted) AS allowed")
 .bind(&name).bind(allowed.get::<i64,_>("plan_id")).fetch_one(&s.db).await?;
    if let Some(zone) = zone {
        reply.metadata.authoritative = true;
        // Private zones never leave this process, including disabled zones and unknown/private names.
        let can = zone.get::<bool, _>("enabled") && node.get::<bool, _>("allowed");
        let records = if can {
            sqlx::query("SELECT record_type,value,ttl FROM builtin_doh_records WHERE zone_id=$1 AND name=$2 AND enabled ORDER BY id LIMIT 65").bind(zone.get::<i64,_>("id")).bind(&name).fetch_all(&s.db).await?
        } else {
            vec![]
        };
        if records.len() > 64 {
            return Err(unavailable());
        }
        if records.is_empty() {
            reply.metadata.response_code = ResponseCode::NXDomain
        }
        let ttl = records
            .iter()
            .filter(|r| r.get::<String, _>("record_type") == question.query_type().to_string())
            .map(|r| r.get::<i32, _>("ttl"))
            .min()
            .unwrap_or(60) as u32;
        for r in records {
            let t: String = r.get("record_type");
            let v: String = r.get("value");
            let data = match (question.query_type(), t.as_str()) {
                (RecordType::A, "A") => v.parse().ok().map(|v| RData::A(A(v))),
                (RecordType::AAAA, "AAAA") => v.parse().ok().map(|v| RData::AAAA(AAAA(v))),
                _ => None,
            };
            if let Some(data) = data {
                reply
                    .answers
                    .push(Record::from_rdata(question.name().clone(), ttl, data));
            }
        }
        if reply.answers.is_empty() {
            let z: String = zone.get("name");
            let origin = Name::from_utf8(&z).map_err(|_| unavailable())?;
            let soa = SOA::new(
                origin.clone(),
                Name::from_utf8(format!("hostmaster.{z}")).map_err(|_| unavailable())?,
                1,
                60,
                30,
                3600,
                15,
            );
            reply
                .authorities
                .push(Record::from_rdata(origin, 15, RData::SOA(soa)));
        }
        return encode(&reply);
    }
    if node.get::<bool, _>("known") {
        reply.metadata.response_code = ResponseCode::NXDomain;
        return encode(&reply);
    }
    // Public compatibility recursion: fixed trusted HTTPS upstream, sanitized query (no ECS/cookies).
    let mut upstream = Message::query();
    upstream.metadata.id = q.metadata.id;
    upstream.metadata.recursion_desired = true;
    upstream.queries = q.queries.clone();
    // Slow public DNS must not consume the admission/private-answer lane.
    drop(permit);
    let result = if let Ok(_upstream) = s.doh.upstream_slots.try_acquire() {
        public(s, &upstream).await
    } else {
        Err(unavailable())
    };
    match result {
        Ok(v) => Ok(v),
        Err(_) => {
            reply.metadata.response_code = ResponseCode::ServFail;
            encode(&reply)
        }
    }
}
fn encode(m: &Message) -> Api<Vec<u8>> {
    m.to_vec().map_err(|_| bad("DNS 编码失败"))
}
async fn public(s: &App, q: &Message) -> Api<Vec<u8>> {
    let mut endpoint = "https://1.1.1.1/dns-query".to_owned();
    if !s.secure && s.origin.starts_with("http://127.0.0.1:") {
        if let Ok(v) = std::env::var("ASTRIVA_DOH_UPSTREAM_TEST_URL") {
            if reqwest::Url::parse(&v).is_ok_and(|u| {
                u.scheme() == "http"
                    && u.host_str() == Some("127.0.0.1")
                    && u.username().is_empty()
                    && u.password().is_none()
            }) {
                endpoint = v
            }
        }
    }
    let mut r = s
        .doh
        .client
        .post(endpoint)
        .header("content-type", "application/dns-message")
        .header("accept", "application/dns-message")
        .body(encode(q)?)
        .send()
        .await
        .map_err(|_| unavailable())?;
    if !r.status().is_success()
        || !r
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v.split(';').next() == Some("application/dns-message"))
    {
        return Err(unavailable());
    }
    let mut bytes = vec![];
    while let Some(chunk) = r.chunk().await.map_err(|_| unavailable())? {
        if bytes.len() + chunk.len() > 65535 {
            return Err(unavailable());
        }
        bytes.extend_from_slice(&chunk)
    }
    let response = Message::from_vec(&bytes).map_err(|_| unavailable())?;
    if response.metadata.message_type != MessageType::Response
        || response.metadata.id != q.metadata.id
        || response.queries != q.queries
        || response.metadata.op_code != OpCode::Query
    {
        return Err(unavailable());
    }
    Ok(bytes)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bounded_queries() {
        assert!(parse(&[0; 11]).is_err());
        assert!(parse(&[0; 4097]).is_err());
        assert!(parse(&[0; 12]).is_err());
    }
}
