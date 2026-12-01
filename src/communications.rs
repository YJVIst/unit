//! Bounded in-process diagnostics; no per-request database writes or payload logging.
use crate::{Api, App, auth};
use axum::{Json, extract::State, http::HeaderMap};
use serde::Serialize;
use serde_json::{Value, json};
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
    time::Instant,
};

pub fn lane(name: &str) -> usize {
    match name {
        "admission" => 1,
        "control" => 2,
        _ => 0,
    }
}
const NAMES: [&str; 3] = ["telemetry", "admission", "control"];
#[derive(Default, Clone, Serialize)]
struct Counts {
    completed: u64,
    success: u64,
    failed: u64,
    rejected: u64,
    transport_errors: u64,
    duration_us: u64,
    max_duration_us: u64,
}
#[derive(Clone, Serialize)]
struct Minute {
    minute: i64,
    #[serde(flatten)]
    counts: Counts,
}
#[derive(Default)]
struct StateData {
    totals: [Counts; 3],
    active: [u64; 3],
    minutes: VecDeque<Minute>,
    errors: VecDeque<Value>,
    classified_errors: [VecDeque<Value>; 3],
    peaks: [Option<Value>; 3],
}
pub struct Metrics {
    pub diagnostics: Arc<crate::diagnostics::Diagnostics>,
    started: Instant,
    since: i64,
    state: Mutex<StateData>,
}
impl Metrics {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            diagnostics: Arc::new(crate::diagnostics::Diagnostics::default()),
            started: Instant::now(),
            since: chrono::Utc::now().timestamp(),
            state: Mutex::new(StateData::default()),
        })
    }
    pub fn begin(
        self: &Arc<Self>,
        name: &str,
        server: Option<i64>,
        transport: &'static str,
    ) -> Guard {
        let index = lane(name);
        self.state.lock().unwrap().active[index] += 1;
        Guard {
            metrics: self.clone(),
            index,
            server,
            transport,
            started: Instant::now(),
            done: false,
        }
    }
    pub fn transport_error_reason(&self, name: &str, server: i64, reason: &str) {
        tracing::warn!(
            server_id = server,
            channel = name,
            reason,
            "agent transport failure"
        );
        self.record(lane(name), Some(server), "wss", 502, 0, true, Some(reason));
    }
    #[allow(clippy::too_many_arguments)]
    fn record(
        &self,
        index: usize,
        server: Option<i64>,
        transport: &str,
        status: u16,
        elapsed: u64,
        connection_error: bool,
        reason: Option<&str>,
    ) {
        let now = chrono::Utc::now().timestamp();
        let minute = now.div_euclid(60) * 60;
        let mut state = self.state.lock().unwrap();
        let update = |c: &mut Counts| {
            if connection_error {
                c.transport_errors = c.transport_errors.saturating_add(1);
                return;
            }
            c.completed = c.completed.saturating_add(1);
            if status < 400 {
                c.success = c.success.saturating_add(1);
            } else if status < 500 {
                c.rejected = c.rejected.saturating_add(1);
            } else {
                c.failed = c.failed.saturating_add(1);
            }
            c.duration_us = c.duration_us.saturating_add(elapsed);
            c.max_duration_us = c.max_duration_us.max(elapsed);
        };
        update(&mut state.totals[index]);
        if !connection_error
            && state.peaks[index]
                .as_ref()
                .is_none_or(|p| p["duration_us"].as_u64().unwrap_or(0) < elapsed)
        {
            state.peaks[index] = Some(
                json!({"at":now,"server_id":server,"transport":transport,"status":status,"duration_us":elapsed}),
            );
        }
        // Fixed storage even if the system clock changes or no one opens the dashboard.
        if state.minutes.back().is_none_or(|m| m.minute != minute) {
            if state.minutes.len() == 60 {
                state.minutes.pop_front();
            }
            state.minutes.push_back(Minute {
                minute,
                counts: Counts::default(),
            });
        }
        update(&mut state.minutes.back_mut().unwrap().counts);
        if status >= 400 {
            if state.errors.len() == 50 {
                state.errors.pop_front();
            }
            let event = json!({"at":now,"lane":NAMES[index],"server_id":server,"transport":transport,"status":if connection_error { Value::Null } else { json!(status) },"reason":reason,"kind":if connection_error {"transport"} else if status==499 {"cancelled"} else if status<500 {"rejected"} else {"failed"}});
            state.errors.push_back(event.clone());
            let category = if connection_error {
                2
            } else if status < 500 {
                1
            } else {
                0
            };
            let history = &mut state.classified_errors[category];
            if history.len() == 50 {
                history.pop_front();
            }
            history.push_back(event);
            if status >= 500 && !connection_error {
                tracing::warn!(
                    server_id = server,
                    channel = NAMES[index],
                    transport,
                    status,
                    reason,
                    duration_us = elapsed,
                    "agent request failed"
                );
            }
        }
    }
    pub fn snapshot(&self) -> Value {
        let state = self.state.lock().unwrap();
        let now = chrono::Utc::now().timestamp().div_euclid(60) * 60;
        let minutes: Vec<_> = (0..60)
            .rev()
            .map(|i| {
                let minute = now - i * 60;
                state
                    .minutes
                    .iter()
                    .rev()
                    .find(|m| m.minute == minute)
                    .cloned()
                    .unwrap_or(Minute {
                        minute,
                        counts: Counts::default(),
                    })
            })
            .collect();
        json!({"since":self.since,"uptime_seconds":self.started.elapsed().as_secs(),"lanes":(0..3).map(|i|json!({"name":NAMES[i],"active":state.active[i],"totals":state.totals[i],"peak":state.peaks[i]})).collect::<Vec<_>>(),"diagnostics":self.diagnostics.snapshot(),"minutes":minutes,"errors":state.errors.iter().rev().collect::<Vec<_>>(),"errors_by_kind":{"failed":state.classified_errors[0].iter().rev().collect::<Vec<_>>(),"rejected":state.classified_errors[1].iter().rev().collect::<Vec<_>>(),"transport":state.classified_errors[2].iter().rev().collect::<Vec<_>>()}})
    }
}
pub struct Guard {
    metrics: Arc<Metrics>,
    index: usize,
    server: Option<i64>,
    transport: &'static str,
    started: Instant,
    done: bool,
}
impl Guard {
    pub fn finish(self, status: u16) {
        self.finish_reason(status, None);
    }
    pub fn finish_reason(mut self, status: u16, reason: Option<&str>) {
        self.done = true;
        self.metrics.record(
            self.index,
            self.server,
            self.transport,
            status,
            self.started.elapsed().as_micros().min(u64::MAX as u128) as u64,
            false,
            reason,
        );
    }
}
impl Drop for Guard {
    fn drop(&mut self) {
        if !self.done {
            self.metrics.record(
                self.index,
                self.server,
                self.transport,
                499,
                self.started.elapsed().as_micros().min(u64::MAX as u128) as u64,
                false,
                Some("cancelled"),
            );
        }
        let mut s = self.metrics.state.lock().unwrap();
        s.active[self.index] = s.active[self.index].saturating_sub(1);
    }
}
pub async fn overview(State(s): State<App>, h: HeaderMap) -> Api<Json<Value>> {
    auth::admin(&s, &h, false).await?;
    let summary: Value=sqlx::query_scalar("SELECT jsonb_build_object('servers',count(*),'stale',count(*) FILTER(WHERE last_seen IS NULL OR last_seen<now()-interval '90 seconds'),'unsupported',count(*) FILTER(WHERE report_queue IS NULL),'pending',COALESCE(sum((report_queue->>'pending_entries')::bigint) FILTER(WHERE last_seen>=now()-interval '90 seconds'),0),'durable',COALESCE(sum((report_queue->>'durable_entries')::bigint) FILTER(WHERE last_seen>=now()-interval '90 seconds'),0),'sending',COALESCE(sum((report_queue->>'sending_entries')::bigint) FILTER(WHERE last_seen>=now()-interval '90 seconds'),0),'oldest_seconds',COALESCE(max((report_queue->>'oldest_unacked_seconds')::bigint) FILTER(WHERE last_seen>=now()-interval '90 seconds'),0),'unhealthy',count(*) FILTER(WHERE last_seen>=now()-interval '90 seconds' AND ((report_queue->>'persistence_healthy')::boolean=false OR last_error<>''))) FROM servers WHERE enabled AND NOT deleted").fetch_one(&s.db).await?;
    let servers:Vec<Value>=sqlx::query_scalar("SELECT jsonb_build_object('id',id,'name',name,'last_seen',last_seen,'fresh',COALESCE(last_seen>=now()-interval '90 seconds',false),'queue',report_queue,'error',left(last_error,500)) FROM servers WHERE enabled AND NOT deleted ORDER BY (last_error<>'') DESC,COALESCE((report_queue->>'pending_entries')::bigint,0) DESC,last_seen ASC NULLS FIRST,id LIMIT 20").fetch_all(&s.db).await?;
    Ok(Json(
        json!({"controller":s.channels.metrics.snapshot(),"connections":s.channels.connection_counts(),"agents":summary,"servers":servers}),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejection_flood_cannot_erase_failures_or_peak_identity() {
        let m = Metrics::new();
        m.record(
            0,
            Some(8),
            "wss",
            503,
            3_333_303,
            false,
            Some("pending_limit"),
        );
        m.transport_error_reason("control", 7, "socket_receive_error");
        for _ in 0..100 {
            m.record(0, None, "http", 401, 12, false, None);
        }
        let s = m.snapshot();
        assert_eq!(s["errors_by_kind"]["failed"].as_array().unwrap().len(), 1);
        assert_eq!(
            s["errors_by_kind"]["transport"].as_array().unwrap().len(),
            1
        );
        assert_eq!(
            s["errors_by_kind"]["rejected"].as_array().unwrap().len(),
            50
        );
        assert_eq!(s["lanes"][0]["peak"]["server_id"], 8);
        assert_eq!(s["lanes"][0]["peak"]["duration_us"], 3_333_303);
        assert!(s["lanes"][0]["peak"]["at"].as_i64().unwrap() > 0);
    }
    #[test]
    fn completed_cancelled_and_rejected_are_bounded_and_release_gauges() {
        let m = Metrics::new();
        let running = m.begin("telemetry", Some(1), "wss");
        assert_eq!(m.snapshot()["lanes"][0]["active"], 1);
        running.finish(200);
        m.begin("admission", Some(1), "wss").finish(429);
        drop(m.begin("control", None, "http"));
        for _ in 0..100 {
            m.transport_error_reason("telemetry", 1, "test");
        }
        let s = m.snapshot();
        assert_eq!(s["lanes"][0]["active"], 0);
        assert_eq!(s["lanes"][0]["totals"]["success"], 1);
        assert_eq!(s["lanes"][1]["totals"]["rejected"], 1);
        assert_eq!(s["lanes"][2]["totals"]["rejected"], 1);
        assert_eq!(s["errors"].as_array().unwrap().len(), 50);
        assert_eq!(s["minutes"].as_array().unwrap().len(), 60);
        assert_eq!(s["lanes"][0]["totals"]["transport_errors"], 100);
    }
}
