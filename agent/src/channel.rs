//! Reconnecting WSS lanes with bounded pending requests; HTTP remains an upgrade fallback.
use crate::admission::{Cache, Key, Lookup, REQUEST_BUDGET};
use anyhow::{Result, bail, ensure};
use astriva_protocol::AgentConfig;
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::{mpsc, oneshot, watch};
use tokio_tungstenite::{
    connect_async_with_config,
    tungstenite::{
        client::IntoClientRequest,
        protocol::{Message, WebSocketConfig},
    },
};

pub type Reply = (u16, Value);
#[derive(Clone)]
pub struct Configuration {
    pub received: Instant,
    pub status: u16,
    pub body: Value,
}
struct Request {
    op: String,
    body: Value,
    until: tokio::time::Instant,
    reply: oneshot::Sender<Reply>,
}
#[derive(Clone)]
struct Lane {
    queue: mpsc::Sender<Request>,
    live: watch::Receiver<bool>,
}
impl Lane {
    async fn call(&self, op: &str, body: Value, timeout: Duration) -> Result<Reply> {
        ensure!(*self.live.borrow(), "channel disconnected");
        let until = tokio::time::Instant::now() + timeout;
        let (reply, receive) = oneshot::channel();
        self.queue
            .try_send(Request {
                op: op.into(),
                body,
                until,
                reply,
            })
            .map_err(|_| anyhow::anyhow!("channel busy"))?;
        Ok(tokio::time::timeout_at(until, receive).await??)
    }
}
#[derive(Clone)]
pub struct Transport {
    report: Lane,
    admission: Lane,
    control: Lane,
    pub configuration: watch::Receiver<Option<Configuration>>,
    http: reqwest::Client,
    config: Arc<AgentConfig>,
    admissions: Arc<Cache>,
    auth_retry: Arc<crate::auth_retry::AuthRetry>,
}
impl Transport {
    pub fn new(c: &AgentConfig, http: reqwest::Client, admission_capacity: usize) -> Self {
        let (tx, configuration) = watch::channel(None);
        let admissions = Arc::new(Cache::new(admission_capacity));
        let auth_retry = Arc::new(crate::auth_retry::AuthRetry::default());
        Self {
            report: spawn(
                c,
                "telemetry",
                tx.clone(),
                admissions.clone(),
                auth_retry.clone(),
            ),
            admission: spawn(
                c,
                "admission",
                tx.clone(),
                admissions.clone(),
                auth_retry.clone(),
            ),
            control: spawn(c, "control", tx, admissions.clone(), auth_retry.clone()),
            configuration,
            http,
            config: Arc::new(c.clone()),
            admissions,
            auth_retry,
        }
    }
    pub fn auth_retry_after(&self) -> Duration {
        self.auth_retry.remaining()
    }
    pub fn reject_authentication(&self) {
        self.auth_retry.reject();
        self.admissions.invalidate();
    }
    pub fn authenticated_configuration(&self) {
        self.auth_retry.authenticated_configuration();
    }
    pub fn control_connected(&self) -> bool {
        *self.control.live.borrow()
    }
    pub async fn request(&self, op: &str, body: Value) -> Result<Reply> {
        ensure!(
            self.auth_retry_after().is_zero(),
            "authentication retry deferred"
        );
        if op == "admit"
            && let Some(key) = Key::parse(&body)
        {
            return self.admit(key, body).await;
        }
        self.remote(op, body).await
    }
    async fn admit(&self, key: Key, body: Value) -> Result<Reply> {
        // Bounded fan-in, including followers of the same key. A cancelled caller
        // does not cancel the shared remote request or strand its other waiters.
        let _permit = self
            .admissions
            .waiters
            .clone()
            .try_acquire_owned()
            .map_err(|_| anyhow::anyhow!("admission waiters full"))?;
        let flight = match self.admissions.begin(&key, Instant::now()) {
            Lookup::Hit => return Ok((200, json!({"allowed":true}))),
            Lookup::Busy => bail!("admission requests full"),
            Lookup::Wait(f) => f,
            Lookup::Start(f) => {
                let permit = match self.admissions.workers.clone().try_acquire_owned() {
                    Ok(permit) => permit,
                    Err(_) => {
                        self.admissions
                            .finish(&key, &f, Err("admission workers full".into()));
                        bail!("admission workers full");
                    }
                };
                let t = self.clone();
                let flight = f.clone();
                tokio::spawn(async move {
                    let _permit = permit;
                    let reply = tokio::time::timeout(REQUEST_BUDGET, t.remote("admit", body))
                        .await
                        .map_err(|_| anyhow::anyhow!("admission timed out"))
                        .and_then(|v| v)
                        .map_err(|e| e.to_string());
                    t.admissions.finish(&key, &flight, reply);
                });
                f
            }
        };
        let mut receive = flight.sender.subscribe();
        let result = tokio::time::timeout_at((flight.started + REQUEST_BUDGET).into(), async {
            loop {
                if let Some(answer) = receive.borrow().clone() {
                    return answer;
                }
                if receive.changed().await.is_err() {
                    return Err("admission request cancelled".into());
                }
            }
        })
        .await?;
        ensure!(
            self.admissions.still_current(&flight),
            "admission state changed; retry"
        );
        result.map_err(anyhow::Error::msg)
    }
    async fn remote(&self, op: &str, body: Value) -> Result<Reply> {
        let reply = self.request_uncached(op, body).await;
        if reply.as_ref().is_ok_and(|(status, _)| *status == 401) {
            self.reject_authentication();
        }
        // Explicit device revocation must fence cached AND in-flight allows.
        // A failed monitor/report never creates or extends local permission.
        if reply.as_ref().map_or(true, |(status, v)| {
            !(200..300).contains(status)
                || (op == "devices" && v["denied"].as_array().is_some_and(|v| !v.is_empty()))
        }) {
            self.admissions.invalidate();
        }
        reply
    }
    async fn request_uncached(&self, op: &str, body: Value) -> Result<Reply> {
        let (lane, path, budget) = match op {
            "heartbeat" => (&self.report, "heartbeat", Duration::from_secs(8)),
            "devices" => (&self.report, "devices", Duration::from_secs(8)),
            "admit" => (&self.admission, "device-admit", REQUEST_BUDGET),
            _ => bail!("unsupported agent operation"),
        };
        let until = tokio::time::Instant::now() + budget;
        // HTTP is an availability fallback, never a way around a live channel's backpressure.
        let connected = *lane.live.borrow();
        if connected {
            match lane.call(op, body.clone(), budget).await {
                Ok(response) => return Ok(response),
                Err(error) if *lane.live.borrow() => return Err(error),
                Err(_) => {}
            }
        }
        let response = tokio::time::timeout_at(
            until,
            self.http
                .post(format!(
                    "{}/api/agent/{path}",
                    self.config.controller.trim_end_matches('/')
                ))
                .bearer_auth(&self.config.token)
                .json(&body)
                .send(),
        )
        .await??;
        let status = response.status().as_u16();
        let value = tokio::time::timeout_at(until, response.json::<Value>()).await??;
        Ok((status, value))
    }
}
fn spawn(
    c: &AgentConfig,
    name: &'static str,
    config: watch::Sender<Option<Configuration>>,
    admissions: Arc<Cache>,
    auth_retry: Arc<crate::auth_retry::AuthRetry>,
) -> Lane {
    let (queue, mut receive) = mpsc::channel::<Request>(64);
    let (state, live) = watch::channel(false);
    let c = c.clone();
    tokio::spawn(async move {
        let mut delay = 1u64;
        loop {
            tokio::time::sleep(auth_retry.remaining()).await;
            let started = Instant::now();
            let result = connection(
                &c,
                name,
                &state,
                &config,
                &mut receive,
                &admissions,
                &auth_retry,
            )
            .await;
            if let Err(ref error) = result {
                if error.downcast_ref::<tokio_tungstenite::tungstenite::Error>().is_some_and(|e| matches!(e, tokio_tungstenite::tungstenite::Error::Http(r) if matches!(r.status().as_u16(),401|403))) {
                    auth_retry.reject(); admissions.invalidate();
                    config.send_replace(Some(Configuration { received:Instant::now(), status:401, body:Value::Null }));
                }
                eprintln!("WSS {name} 异常：{}；将退避重连", failure_kind(error));
            }
            admissions.connected(name, false);
            if state.send_replace(false) {
                eprintln!("WSS {name} 连接中断，正在重连；HTTPS 回退仍需主控确认");
            }
            // Never carry queued requests across connections after their caller has abandoned them.
            while receive.try_recv().is_ok() {}
            if receive.is_closed() {
                break;
            }
            if started.elapsed() > Duration::from_secs(30) {
                delay = 1;
            }
            let jitter = uuid::Uuid::new_v4().as_u128() as u64 % 1000;
            tokio::time::sleep(Duration::from_millis(delay * 1000 + jitter)).await;
            delay = (delay * 2).min(30);
        }
    });
    Lane { queue, live }
}
async fn connection(
    c: &AgentConfig,
    lane: &str,
    state: &watch::Sender<bool>,
    configuration: &watch::Sender<Option<Configuration>>,
    receive: &mut mpsc::Receiver<Request>,
    admissions: &Cache,
    auth_retry: &crate::auth_retry::AuthRetry,
) -> Result<()> {
    let endpoint = format!(
        "wss://{}/api/agent/channel/{lane}",
        c.controller
            .trim_start_matches("https://")
            .trim_end_matches('/')
    );
    let mut request = endpoint.into_client_request()?;
    request
        .headers_mut()
        .insert("Authorization", format!("Bearer {}", c.token).parse()?);
    let settings = WebSocketConfig::default()
        .max_message_size(Some(8 * 1024 * 1024))
        .max_frame_size(Some(8 * 1024 * 1024));
    let (socket, _) = tokio::time::timeout(
        Duration::from_secs(8),
        connect_async_with_config(request, Some(settings), true),
    )
    .await??;
    state.send_replace(true);
    admissions.connected(lane, true);
    eprintln!("WSS {lane} 已连接");
    let (mut sink, mut source) = socket.split();
    let mut pending: HashMap<u64, Request> = HashMap::new();
    let mut control_body: Option<Value> = None;
    let mut sequence = 0u64;
    let mut tick = tokio::time::interval(Duration::from_secs(10));
    let mut seen = Instant::now();
    loop {
        let outgoing = tokio::select! {
            _=tick.tick()=>{
                ensure!(seen.elapsed()<Duration::from_secs(45),"channel heartbeat expired");
                pending.retain(|_,r|!r.reply.is_closed() && r.until>tokio::time::Instant::now());
                Some(Message::Ping(Vec::new().into()))
            },
            r=receive.recv()=>{
                let r=r.ok_or_else(||anyhow::anyhow!("channel closed"))?;
                if r.reply.is_closed() || r.until<=tokio::time::Instant::now() {continue;}
                if pending.len()>=32 {let _=r.reply.send((503,json!({"error":"channel busy"})));continue;}
                sequence=sequence.checked_add(1).ok_or_else(||anyhow::anyhow!("request sequence exhausted"))?;
                let value=json!({"id":sequence,"op":r.op,"body":r.body});
                pending.insert(sequence,r);
                Some(Message::Text(value.to_string().into()))
            },
            message=source.next()=>{
                match message {
                    Some(Ok(Message::Text(raw)))=>{
                        seen=Instant::now();
                        let v:Value=serde_json::from_str(&raw)?;
                        let status=v["status"].as_u64().filter(|n|(100..=599).contains(n)).ok_or_else(||anyhow::anyhow!("invalid channel status"))? as u16;
                        if lane=="control" && v["event"]=="config" {
                            if matches!(status,200|304) && !auth_retry.remaining().is_zero() { continue; }
                            if matches!(status,401|403) { auth_retry.reject(); admissions.invalidate(); }
                            let update=control_update(&v,status,&mut control_body)?;
                            admissions.configuration(update.status,&update.body,v["authorization_epoch"].as_str(),update.received);
                            configuration.send_replace(Some(update));
                        } else if let Some(id)=v["id"].as_u64() && let Some(r)=pending.remove(&id) {let _=r.reply.send((status,v["body"].clone()));}
                        None
                    },
                    Some(Ok(Message::Ping(v)))=>{seen=Instant::now();Some(Message::Pong(v))},
                    Some(Ok(Message::Pong(_)))=>{seen=Instant::now();None},
                    Some(Err(e))=>return Err(e.into()),
                    Some(Ok(Message::Close(_)))=>bail!("peer closed"),
                    _=>bail!("channel disconnected"),
                }
            }
        };
        if let Some(message) = outgoing {
            tokio::time::timeout(Duration::from_secs(2), sink.send(message)).await??;
        }
    }
}

fn failure_kind(error: &anyhow::Error) -> String {
    use tokio_tungstenite::tungstenite::Error as Ws;
    if let Some(e) = error.downcast_ref::<Ws>() {
        return match e {
            Ws::Http(r) => format!("http_status_{}", r.status().as_u16()),
            Ws::Io(e) => format!("io_{:?}", e.kind()),
            Ws::Tls(_) => "tls_error".into(),
            Ws::Protocol(_) => "websocket_protocol_error".into(),
            Ws::ConnectionClosed | Ws::AlreadyClosed => "socket_closed".into(),
            _ => "websocket_error".into(),
        };
    }
    if error.is::<tokio::time::error::Elapsed>() {
        return "timeout".into();
    }
    match error.to_string().as_str() {
        "channel heartbeat expired" => "heartbeat_timeout",
        "peer closed" => "peer_closed",
        "channel disconnected" => "stream_closed",
        _ => "session_error",
    }
    .into()
}

// Watch receivers may coalesce events. A lease refresh must retain the matching full
// configuration so a rapid 200 -> 304 sequence cannot hide an authorization change.
fn control_update(v: &Value, status: u16, cached: &mut Option<Value>) -> Result<Configuration> {
    let (status, body) = match status {
        200 => {
            ensure!(
                v["body"]["revision"]
                    .as_str()
                    .is_some_and(|s| !s.is_empty() && s.len() <= 64),
                "invalid configuration revision"
            );
            *cached = Some(v["body"].clone());
            (200, v["body"].clone())
        }
        304 => {
            let body = cached
                .as_ref()
                .ok_or_else(|| anyhow::anyhow!("configuration lease has no payload"))?;
            ensure!(
                v["revision"].as_str() == body["revision"].as_str(),
                "configuration lease revision mismatch"
            );
            (200, body.clone())
        }
        401 | 403 => {
            *cached = None;
            (status, v["body"].clone())
        }
        _ => (status, v["body"].clone()),
    };
    Ok(Configuration {
        received: Instant::now(),
        status,
        body,
    })
}
// Agent-private Unix socket: no additional public listener or unencrypted network admission endpoint.
pub async fn relay(c: &AgentConfig, transport: Transport) -> Result<()> {
    use axum::{
        Json, Router,
        extract::{DefaultBodyLimit, State},
        http::{HeaderMap, StatusCode},
        routing::post,
    };
    use std::os::unix::fs::{FileTypeExt, PermissionsExt};
    let path = std::path::Path::new(&c.data_dir).join("admission.sock");
    if let Ok(metadata) = std::fs::symlink_metadata(&path) {
        ensure!(
            metadata.file_type().is_socket(),
            "admission socket path already exists and is not a socket"
        );
        // Do not steal the live endpoint of an existing agent process.
        ensure!(
            tokio::net::UnixStream::connect(&path).await.is_err(),
            "another agent owns admission socket"
        );
        std::fs::remove_file(&path)?;
    }
    let listener = tokio::net::UnixListener::bind(&path)?;
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
    async fn admit(
        State(t): State<Transport>,
        h: HeaderMap,
        Json(body): Json<Value>,
    ) -> (StatusCode, Json<Value>) {
        if h.get("authorization").and_then(|v| v.to_str().ok())
            != Some(format!("Bearer {}", t.config.token).as_str())
        {
            return (
                StatusCode::UNAUTHORIZED,
                Json(json!({"error":"unauthorized"})),
            );
        }
        match t.request("admit", body).await {
            Ok((status, value)) => (
                StatusCode::from_u16(status).unwrap_or(StatusCode::SERVICE_UNAVAILABLE),
                Json(value),
            ),
            Err(_) => (
                StatusCode::SERVICE_UNAVAILABLE,
                Json(json!({"error":"admission unavailable"})),
            ),
        }
    }
    let app = Router::new()
        .route("/admit", post(admit))
        .layer(DefaultBodyLimit::max(4096))
        .with_state(transport);
    tokio::spawn(async move {
        if let Err(e) = axum::serve(listener, app).await {
            eprintln!("admission relay stopped: {e}");
        }
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn coalesced_configuration_preserves_payload_and_rejects_unmatched_leases() {
        let mut cache = None;
        assert!(control_update(&json!({"revision":"one"}), 304, &mut cache).is_err());
        control_update(
            &json!({"body":{"revision":"one","nodes":[{"id":1}]}}),
            200,
            &mut cache,
        )
        .unwrap();
        let refreshed = control_update(&json!({"revision":"one"}), 304, &mut cache).unwrap();
        assert_eq!(refreshed.status, 200);
        assert_eq!(refreshed.body["nodes"][0]["id"], 1);
        assert!(control_update(&json!({"revision":"two"}), 304, &mut cache).is_err());
        control_update(&json!({"body":{}}), 401, &mut cache).unwrap();
        assert!(cache.is_none());
        assert!(control_update(&json!({"revision":"one"}), 304, &mut cache).is_err());
    }
}
