use crate::diagnostics::{Operation, Phase, Trace};
use crate::{Api, App, bad, network};
use axum::{Json, extract::State, http::HeaderMap};
use futures_util::{StreamExt, TryStreamExt, stream};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashSet};
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Device {
    #[serde(default)]
    node_id: i64,
    grant_id: i64,
    ip: String,
}
fn canonical_ip(value: &str) -> Api<String> {
    let ip = value
        .parse::<std::net::IpAddr>()
        .map_err(|_| bad("设备地址无效"))?;
    Ok(match ip {
        std::net::IpAddr::V6(v) => v.to_ipv4_mapped().map(std::net::IpAddr::V4).unwrap_or(ip),
        _ => ip,
    }
    .to_string())
}
pub async fn admission(
    State(mut s): State<App>,
    h: HeaderMap,
    Json(d): Json<Device>,
) -> Api<Json<Value>> {
    s.db = s.admission_db.clone();
    let mut trace = s.channels.metrics.diagnostics.start(Operation::Admit, None);
    let result=async {
        let hash=network::agent_token_hash(&h)?;
        let ip=canonical_ip(&d.ip)?;
        let mut conn=trace.acquire(&s.db).await?;
        let row:Option<(i64,bool,i64)>={let _sql=trace.phase(Phase::Sql);
            sqlx::query_as("SELECT id,agent_device_admit_v2(id,$2,$3,$4::inet,$1),COALESCE((SELECT LEAST(1000,GREATEST(0,FLOOR(EXTRACT(EPOCH FROM (expires_at-clock_timestamp()))*1000)))::bigint FROM grants WHERE id=$3),0) FROM servers WHERE token_hash=$1 AND NOT deleted AND enabled")
              .bind(hash).bind(d.node_id).bind(d.grant_id).bind(ip).fetch_optional(&mut *conn).await?};
        let (server,allowed,ttl)=row.ok_or_else(crate::unauthorized)?;
        trace.server=Some(server);trace.denied=u64::from(!allowed);
        // The agent anchors this to the request START, never response receipt or
        // cache hits. It cannot outlive the grant or the 15-second device record.
        Ok(Json(json!({"allowed":allowed,"cache_ttl_ms":if allowed {ttl} else {0}})))
    }.await;
    trace.finish(
        result
            .as_ref()
            .map_or_else(|e: &crate::Error| e.0.as_u16(), |_| 200),
    );
    result
}
#[derive(Deserialize)]
pub struct Snapshot {
    devices: Vec<Device>,
}
#[derive(Deserialize)]
struct Deferred {
    i: usize,
    user_id: i64,
}
#[derive(Deserialize)]
struct Refresh {
    approved: Vec<usize>,
    deferred: Vec<Deferred>,
}
async fn refresh(
    s: &App,
    server: i64,
    input: Value,
    wait: bool,
    token: &[u8],
    trace: &Trace,
) -> Api<Refresh> {
    let mut conn = trace.acquire(&s.db).await?;
    let raw: Value = {
        let _sql = trace.phase(Phase::Sql);
        sqlx::query_scalar("SELECT agent_refresh_devices_v3($1,$2,$3,$4)")
            .bind(server)
            .bind(input)
            .bind(wait)
            .bind(token)
            .fetch_one(&mut *conn)
            .await?
    };
    serde_json::from_value(raw).map_err(|_| {
        crate::Error(
            axum::http::StatusCode::INTERNAL_SERVER_ERROR,
            "设备批处理结果无效".into(),
        )
    })
}
pub async fn sync(
    State(mut s): State<App>,
    h: HeaderMap,
    Json(mut b): Json<Snapshot>,
) -> Api<Json<Value>> {
    s.db = s.agent_db.clone();
    let mut trace = s
        .channels
        .metrics
        .diagnostics
        .start(Operation::Devices, None);
    trace.items = b.devices.len() as u64;
    let result=async {
        if b.devices.len()>5000{return Err(bad("设备上报超出限制"));}
        let original_ips:Vec<_>=b.devices.iter().map(|d|d.ip.clone()).collect();
        for d in &mut b.devices {d.ip=canonical_ip(&d.ip)?;}
        let hash=network::agent_token_hash(&h)?;
        let server:i64;
        {let mut conn=trace.acquire(&s.db).await?;let _sql=trace.phase(Phase::Sql);
            server=sqlx::query_scalar("SELECT id FROM servers WHERE token_hash=$1 AND NOT deleted AND enabled") .bind(&hash).fetch_optional(&mut *conn).await?.ok_or_else(crate::unauthorized)?;
            // Cleanup remains outside user-lock transactions, avoiding lock cycles.
            sqlx::query("DELETE FROM online_devices WHERE server_id=$1 AND last_seen<now()-interval '15 seconds'").bind(server).execute(&mut *conn).await?;
        }
        trace.server=Some(server);
        let input:Vec<Value>=b.devices.iter().enumerate().map(|(i,d)|json!({"i":i,"grant_id":d.grant_id,"node_id":d.node_id,"ip":d.ip})).collect();
        let mut approved=HashSet::new();let mut deferred:BTreeMap<i64,Vec<Value>>=BTreeMap::new();
        // Short transactions: nonblocking lock acquisition means a busy user does
        // not hold unrelated users hostage. Only that user's retry may wait.
        for chunk in input.chunks(128) {
            let result=refresh(&s,server,json!(chunk),false,&hash,&trace).await?;
            approved.extend(result.approved);
            for item in result.deferred {trace.deferred+=1;deferred.entry(item.user_id).or_default().push(input[item.i].clone());}
        }
        let parallel=(s.db.options().get_max_connections()/2).clamp(1,4) as usize;
        let results:Vec<Refresh>=stream::iter(deferred.into_values().map(|items|refresh(&s,server,json!(items),true,&hash,&trace))).buffer_unordered(parallel).try_collect().await?;
        for result in results {approved.extend(result.approved);}
        let denied:Vec<_>=b.devices.iter().enumerate().filter(|(i,_)|!approved.contains(i)).map(|(i,d)|json!({"grant_id":d.grant_id,"ip":original_ips[i]})).collect();
        trace.denied=denied.len() as u64;
        Ok(Json(json!({"denied":denied})))
    }.await;
    trace.finish(
        result
            .as_ref()
            .map_or_else(|e: &crate::Error| e.0.as_u16(), |_| 200),
    );
    result
}
