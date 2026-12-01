//! Three bounded, authenticated channels. Frames reuse HTTP authorization and accounting.
use crate::diagnostics::{Operation, Phase};
use crate::{Api, App, bad, devices, network};
use axum::{
    Json,
    extract::{
        Path, State,
        ws::{Message, WebSocket, WebSocketUpgrade},
    },
    http::HeaderMap,
    response::{IntoResponse, Response},
};
use futures_util::{SinkExt, StreamExt};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::sync::{OwnedSemaphorePermit, Semaphore, broadcast, mpsc, oneshot};

type Sessions = HashMap<(i64, String), (uuid::Uuid, oneshot::Sender<()>)>;

pub struct Hub {
    pub metrics: Arc<crate::communications::Metrics>,
    changed: broadcast::Sender<Arc<HashSet<i64>>>,
    sessions: Mutex<Sessions>,
    admission: Arc<Semaphore>,
    telemetry: Arc<Semaphore>,
    telemetry_bytes: Arc<Semaphore>,
    response_bytes: Arc<Semaphore>,
}
impl Hub {
    pub fn new(
        report_connections: u32,
        admission_connections: u32,
        telemetry_bytes: usize,
    ) -> Self {
        Self {
            metrics: crate::communications::Metrics::new(),
            changed: broadcast::channel(64).0,
            sessions: Mutex::new(HashMap::new()),
            admission: Arc::new(Semaphore::new(
                (admission_connections as usize * 32).clamp(64, 8192),
            )),
            telemetry: Arc::new(Semaphore::new(
                (report_connections as usize * 32).clamp(128, 8192),
            )),
            telemetry_bytes: Arc::new(Semaphore::new(telemetry_bytes)),
            response_bytes: Arc::new(Semaphore::new(telemetry_bytes.max(8 * 1024 * 1024 + 4096))),
        }
    }
    pub fn connection_counts(&self) -> [usize; 3] {
        let mut counts = [0; 3];
        for (_, name) in self.sessions.lock().unwrap().keys() {
            counts[crate::communications::lane(name)] += 1;
        }
        counts
    }
}
// Drop removes a session only if it still owns the slot, including on task cancellation.
struct Registration {
    hub: Arc<Hub>,
    key: (i64, String),
    id: uuid::Uuid,
}
impl Drop for Registration {
    fn drop(&mut self) {
        let mut sessions = self.hub.sessions.lock().unwrap();
        if sessions.get(&self.key).is_some_and(|v| v.0 == self.id) {
            sessions.remove(&self.key);
        }
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Frame {
    id: u64,
    op: String,
    body: Value,
}
pub async fn upgrade(
    State(mut s): State<App>,
    Path(lane): Path<String>,
    h: HeaderMap,
    ws: WebSocketUpgrade,
) -> Api<Response> {
    if !["telemetry", "admission", "control"].contains(&lane.as_str()) {
        return Err(bad("未知被控通道"));
    }
    s.db = if lane == "admission" {
        s.admission_db.clone()
    } else {
        s.control_db.clone()
    };
    let server = match network::agent_identity(&s, &h).await {
        Ok(server) => server,
        Err(error) => {
            s.channels
                .metrics
                .begin(&lane, None, "wss")
                .finish(error.0.as_u16());
            return Err(error);
        }
    };
    // Only one authenticated connection per server/lane; replacement fences the old session.
    if let Err(error) =
        crate::auth::rate(&s, "agent-channel", &format!("{server}-{lane}"), 60, 30).await
    {
        s.channels
            .metrics
            .begin(&lane, Some(server), "wss")
            .finish(error.0.as_u16());
        return Err(error);
    }
    Ok(ws
        .read_buffer_size(8192)
        .write_buffer_size(8192)
        .max_message_size(if lane == "telemetry" { 524288 } else { 4096 })
        .max_frame_size(524288)
        .on_upgrade(move |socket| session(socket, s, h, server, lane)))
}
async fn reply(result: Api<Response>, id: u64) -> Value {
    let response = match result {
        Ok(r) => r,
        Err(e) => e.into_response(),
    };
    let status = response.status().as_u16();
    let body = axum::body::to_bytes(response.into_body(), 8 * 1024 * 1024).await;
    match body {
        Ok(_) if status == 304 => json!({"id":id,"status":304,"body":null}),
        Ok(b) => match serde_json::from_slice::<Value>(&b) {
            Ok(body) => json!({"id":id,"status":status,"body":body}),
            Err(_) => json!({"id":id,"status":503,"body":{"error":"invalid response"}}),
        },
        Err(_) => json!({"id":id,"status":503,"body":{"error":"response too large"}}),
    }
}
async fn dispatch(s: App, h: HeaderMap, lane: &str, server: i64, f: Frame) -> Value {
    let metric = s.channels.metrics.begin(lane, Some(server), "wss");
    let result = async {
        match (lane, f.op.as_str()) {
            ("telemetry", "heartbeat") => network::channel_heartbeat(
                s,
                h,
                serde_json::from_value(f.body).map_err(|_| bad("上报格式无效"))?,
            )
            .await
            .map(IntoResponse::into_response),
            ("telemetry", "devices") => devices::sync(
                State(s),
                h,
                Json(serde_json::from_value(f.body).map_err(|_| bad("设备格式无效"))?),
            )
            .await
            .map(IntoResponse::into_response),
            ("admission", "admit") => devices::admission(
                State(s),
                h,
                Json(serde_json::from_value(f.body).map_err(|_| bad("验证格式无效"))?),
            )
            .await
            .map(IntoResponse::into_response),
            _ => Err(bad("此通道不支持该操作")),
        }
    }
    .await;
    let value = reply(result, f.id).await;
    metric.finish(value["status"].as_u64().unwrap_or(503) as u16);
    value
}
struct Outgoing {
    message: Message,
    id: Option<u64>,
    queued: std::time::Instant,
    _bytes: OwnedSemaphorePermit,
}
fn outgoing_packet(hub: &Hub, message: Message, id: Option<u64>) -> Option<Outgoing> {
    let size = match &message {
        Message::Text(t) => t.len(),
        Message::Binary(b) | Message::Ping(b) | Message::Pong(b) => b.len(),
        Message::Close(_) => 128,
    }
    .max(1);
    let bytes = hub
        .response_bytes
        .clone()
        .try_acquire_many_owned(u32::try_from(size).ok()?)
        .ok()?;
    Some(Outgoing {
        message,
        id,
        queued: std::time::Instant::now(),
        _bytes: bytes,
    })
}
async fn write_responses<S>(
    mut sink: S,
    mut responses: mpsc::Receiver<Outgoing>,
    sent: mpsc::Sender<u64>,
    diagnostics: Arc<crate::diagnostics::Diagnostics>,
    operation: Operation,
    server: i64,
    timeout: Duration,
) -> &'static str
where
    S: futures_util::Sink<Message> + Unpin,
{
    while let Some(packet) = responses.recv().await {
        let trace = diagnostics
            .start(operation, Some(server))
            .since(packet.queued);
        trace.elapsed(Phase::Queue, packet.queued);
        let result = {
            let _phase = trace.phase(Phase::Send);
            tokio::time::timeout(timeout, sink.send(packet.message)).await
        };
        match result {
            Ok(Ok(())) => {
                trace.finish(200);
                if let Some(id) = packet.id
                    && sent.send(id).await.is_err()
                {
                    return "session_closed";
                }
            }
            Ok(Err(_)) => {
                trace.finish(502);
                return "socket_send_error";
            }
            Err(_) => {
                trace.finish(504);
                return "socket_send_timeout";
            }
        }
    }
    "writer_finished"
}
async fn session(socket: WebSocket, s: App, h: HeaderMap, server: i64, lane: String) {
    let (cancel, mut cancelled) = oneshot::channel();
    let id = uuid::Uuid::new_v4();
    let key = (server, lane.clone());
    if let Some((_, old)) = s
        .channels
        .sessions
        .lock()
        .unwrap()
        .insert(key.clone(), (id, cancel))
    {
        let _ = old.send(());
    }
    let _registration = Registration {
        hub: s.channels.clone(),
        key,
        id,
    };
    tracing::info!(server_id=server, channel=%lane, "agent channel connected");
    let (sink, mut source) = socket.split();
    // A slow receiver must not stop task reaping or processing inbound pings.
    // Both message count and aggregate response bytes are bounded.
    let response_limit = if lane == "admission" {
        64
    } else if lane == "telemetry" {
        8
    } else {
        // One configuration plus overlapping client/server heartbeats can be
        // ready before the writer is polled. Keep room for that normal burst.
        4
    };
    let (send, responses) = mpsc::channel::<Outgoing>(response_limit);
    let (sent, mut sent_ids) = mpsc::channel::<u64>(response_limit);
    let mut writer = tokio::task::JoinSet::new();
    let diagnostics = s.channels.metrics.diagnostics.clone();
    let operation = match lane.as_str() {
        "admission" => Operation::AdmissionWrite,
        "control" => Operation::ControlWrite,
        _ => Operation::TelemetryWrite,
    };
    writer.spawn(write_responses(
        sink,
        responses,
        sent,
        diagnostics,
        operation,
        server,
        Duration::from_secs(3),
    ));
    let mut changes = s.channels.changed.subscribe();
    let mut tick = tokio::time::interval_at(
        tokio::time::Instant::now() + Duration::from_secs(15),
        Duration::from_secs(15),
    );
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut seen = tokio::time::Instant::now();
    let mut refresh = tokio::time::Instant::now();
    let mut revision = String::new();
    let mut epoch = String::new();
    let mut tasks = tokio::task::JoinSet::<(u64, Value)>::new();
    let mut ids = HashSet::new();
    let mut report_times = VecDeque::new();
    let max_pending = if lane == "admission" { 32 } else { 2 };
    let mut flush_revocation = false;
    loop {
        let mut revoked = false;
        let mut response_id = None;
        let outgoing = tokio::select! {
            // Reap completed work before accepting more frames, so completed tasks
            // do not falsely consume the per-connection execution limit.
            biased;
            _=&mut cancelled=>break,
            result=writer.join_next()=>{
                let reason=match result {Some(Ok(reason))=>reason,_=>"writer_task_failed"};
                s.channels.metrics.transport_error_reason(&lane,server,reason);break;
            },
            Some(id)=sent_ids.recv()=>{ids.remove(&id);None},
            result=tasks.join_next(),if !tasks.is_empty()=>{
                match result {Some(Ok((id,value)))=>{response_id=Some(id); revoked=value["status"]==401; Some(Message::Text(value.to_string().into()))},_=>{s.channels.metrics.transport_error_reason(&lane,server,"request_task_failed");break}}
            },
            _=tokio::time::sleep_until(refresh),if lane=="control"=>{
                let metric=s.channels.metrics.begin("control",Some(server),"wss");
                let mut app=s.clone(); app.db=s.control_db.clone();
                let mut headers=h.clone();
                if let Ok(v)=revision.parse() {headers.insert("if-none-match",v);}
                let result=match network::agent_identity(&app,&headers).await {
                    Ok(id) => {
                        let current = crate::config_cache::epoch(&app.db, id).await;
                        match current {
                            Ok(current) if !revision.is_empty() && current==epoch=>Ok(axum::http::StatusCode::NOT_MODIFIED.into_response()),
                            Ok(current)=>{
                                let result=network::desired_inner(app,headers,id).await;
                                if result.as_ref().is_ok_and(|r|r.status().is_success() || r.status()==axum::http::StatusCode::NOT_MODIFIED) {epoch=current;}
                                result
                            },
                            Err(e)=>Err(e.into()),
                        }
                    },
                    Err(e)=>Err(e),
                };
                let mut value=reply(result,0).await;
                metric.finish(value["status"].as_u64().unwrap_or(503) as u16);
                value["event"]=json!("config");
                if value["status"]==401 || value["status"]==403 {revision.clear();revoked=true;}
                if value["status"]==200 {revision=value["body"]["revision"].as_str().unwrap_or("").to_string();}
                value["revision"]=json!(revision);
                // Device limits may change without changing the proxy config's
                // content hash. Fence agent-local admission leases separately.
                value["authorization_epoch"]=json!(epoch);
                // Lease is renewed only by a fresh database-backed configuration check.
                refresh=tokio::time::Instant::now()+Duration::from_secs(25)+Duration::from_millis(server.unsigned_abs()%5000);
                Some(Message::Text(value.to_string().into()))
            },
            change=changes.recv(),if lane=="control"=>{
                if change.as_ref().is_err() || change.is_ok_and(|ids|ids.is_empty()||ids.contains(&server)) {
                    let due=tokio::time::Instant::now()+Duration::from_millis(100+server.unsigned_abs()%650);
                    refresh=refresh.min(due);
                }
                None
            },
            _=tick.tick()=>{
                if seen.elapsed()>Duration::from_secs(45) {s.channels.metrics.transport_error_reason(&lane,server,"heartbeat_timeout");break;}
                Some(Message::Ping(Vec::new().into()))
            },
            message=source.next()=>{
                match message {
                    Some(Ok(Message::Pong(_)))=>{seen=tokio::time::Instant::now();None},
                    Some(Ok(Message::Ping(v)))=>{seen=tokio::time::Instant::now();Some(Message::Pong(v))},
                    Some(Ok(Message::Text(raw)))=>{
                        seen=tokio::time::Instant::now();
                        let byte_permit=if lane=="telemetry" {s.channels.telemetry_bytes.clone().try_acquire_many_owned(raw.len().max(1) as u32).ok()} else {None};
                        let Ok(f)=serde_json::from_str::<Frame>(&raw) else {s.channels.metrics.begin(&lane,Some(server),"wss").finish(400);break};
                        if f.id==0 || lane=="control" || ids.contains(&f.id) {s.channels.metrics.begin(&lane,Some(server),"wss").finish(400);break;}
                        let permit=if lane=="admission" {s.channels.admission.clone().try_acquire_owned().ok()} else {s.channels.telemetry.clone().try_acquire_owned().ok()};
                        let now=tokio::time::Instant::now();
                        while report_times.front().is_some_and(|t|now.duration_since(*t)>=Duration::from_secs(60)) {report_times.pop_front();}
                        let is_report=lane=="telemetry" && f.op=="heartbeat";
                        if is_report && report_times.len()>=30 {
                            s.channels.metrics.begin(&lane,Some(server),"wss").finish_reason(429,Some("report_rate"));
                            Some(Message::Text(json!({"id":f.id,"status":429,"body":{"error":"report rate exceeded"}}).to_string().into()))
                        } else if tasks.len()>=max_pending || permit.is_none() || (lane=="telemetry" && byte_permit.is_none()) {
                            let reason=if tasks.len()>=max_pending {"pending_limit"} else if permit.is_none(){"active_limit"}else{"request_byte_budget"};
                            s.channels.metrics.begin(&lane,Some(server),"wss").finish_reason(503,Some(reason));
                            Some(Message::Text(json!({"id":f.id,"status":503,"body":{"error":"channel busy"}}).to_string().into()))
                        } else {
                            if is_report {report_times.push_back(now);}
                            ids.insert(f.id);
                            let app=s.clone(); let headers=h.clone(); let kind=lane.clone();
                            tasks.spawn(async move {let _permit=permit;let _bytes=byte_permit;let id=f.id; (id,dispatch(app,headers,&kind,server,f).await)});
                            None
                        }
                    },
                    Some(Err(_))=>{s.channels.metrics.transport_error_reason(&lane,server,"socket_receive_error");break;},
                    _=>break,
                }
            }
        };
        if let Some(message) = outgoing {
            let Some(packet) = outgoing_packet(&s.channels, message, response_id) else {
                s.channels
                    .metrics
                    .transport_error_reason(&lane, server, "response_byte_budget");
                break;
            };
            if send.try_send(packet).is_err() {
                s.channels
                    .metrics
                    .transport_error_reason(&lane, server, "response_queue_full");
                break;
            }
        }
        if revoked {
            flush_revocation = true;
            break;
        }
    }
    tasks.abort_all();
    drop(send);
    if flush_revocation {
        // Deliver revocation when possible, but never leave its old session alive.
        let _ = tokio::time::timeout(Duration::from_secs(3), writer.join_next()).await;
    }
    writer.abort_all();
    tracing::info!(server_id=server, channel=%lane, "agent channel disconnected");
}

pub fn start_listener(s: App) {
    tokio::spawn(async move {
        loop {
            if let Err(e) = listen(&s).await {
                tracing::warn!(error=%e,"agent configuration notifications reconnecting");
            }
            let _ = s.channels.changed.send(Arc::new(HashSet::new()));
            tokio::time::sleep(Duration::from_secs(3)).await;
        }
    });
}
async fn listen(s: &App) -> Result<(), sqlx::Error> {
    let mut listener = sqlx::postgres::PgListener::connect_with(&s.control_db).await?;
    listener.listen("yjunit_agent_change").await?;
    let _ = s.channels.changed.send(Arc::new(HashSet::new()));
    loop {
        let first = listener.recv().await?;
        let mut values = HashSet::from([first.payload().to_owned()]);
        let until = tokio::time::Instant::now() + Duration::from_millis(150);
        while let Ok(v) = tokio::time::timeout_at(until, listener.recv()).await {
            values.insert(v?.payload().to_owned());
        }
        let mut ids = HashSet::new();
        if !values.contains("all") {
            let parse = |prefix: &str| {
                values
                    .iter()
                    .filter_map(|v| v.strip_prefix(prefix)?.parse::<i64>().ok())
                    .collect::<Vec<_>>()
            };
            ids.extend(parse("server:"));
            let plans = parse("plan:");
            let users = parse("user:");
            if !plans.is_empty() || !users.is_empty() {
                let affected:Vec<i64>=sqlx::query_scalar("SELECT DISTINCT n.server_id FROM nodes n JOIN node_plans np ON np.node_id=n.id WHERE np.plan_id=ANY($1) OR np.plan_id IN(SELECT plan_id FROM grants WHERE user_id=ANY($2))")
                    .bind(&plans).bind(&users).fetch_all(&s.control_db).await?;
                ids.extend(affected);
            }
            if ids.is_empty() {
                continue;
            }
        }
        let _ = s.channels.changed.send(Arc::new(ids));
    }
}

#[cfg(test)]
mod scheduling_tests {
    use super::*;
    #[tokio::test]
    async fn slow_writer_is_bounded_times_out_and_releases_bytes() {
        let hub = Hub::new(2, 2, 1024);
        let initial = hub.response_bytes.available_permits();
        let (send, receive) = mpsc::channel(2);
        let (sent, _ids) = mpsc::channel(2);
        let (started, ready) = oneshot::channel();
        let sink = Box::pin(futures_util::sink::unfold(
            Some(started),
            |signal: Option<oneshot::Sender<()>>, _message: Message| async move {
                if let Some(signal) = signal {
                    let _ = signal.send(());
                }
                std::future::pending::<Result<Option<oneshot::Sender<()>>, std::io::Error>>().await
            },
        ));
        assert!(
            send.try_send(outgoing_packet(&hub, Message::Text("one".into()), None).unwrap())
                .is_ok()
        );
        let task = tokio::spawn(write_responses(
            sink,
            receive,
            sent,
            hub.metrics.diagnostics.clone(),
            Operation::AdmissionWrite,
            1,
            Duration::from_millis(100),
        ));
        ready.await.unwrap();
        for _ in 0..2 {
            assert!(
                send.try_send(outgoing_packet(&hub, Message::Text("queued".into()), None).unwrap())
                    .is_ok()
            );
        }
        assert!(
            send.try_send(outgoing_packet(&hub, Message::Text("full".into()), None).unwrap())
                .is_err()
        );
        // The sender remains runnable while the socket is deliberately stalled.
        assert!(hub.response_bytes.available_permits() < initial);
        assert_eq!(task.await.unwrap(), "socket_send_timeout");
        assert_eq!(hub.response_bytes.available_permits(), initial);
        assert_eq!(
            hub.metrics.diagnostics.snapshot()["operations"][3]["failed"],
            1
        );
    }
    #[tokio::test]
    async fn completed_tasks_are_reaped_before_ready_inbound_frames() {
        let mut tasks = tokio::task::JoinSet::new();
        tasks.spawn(async { 7 });
        tokio::time::sleep(Duration::from_millis(10)).await;
        assert_eq!(tasks.len(), 1);
        let reaped = tokio::select! {biased; result=tasks.join_next()=>result.unwrap().unwrap(), _=std::future::ready(())=>0};
        assert_eq!(reaped, 7);
        assert!(tasks.is_empty());
    }
}
