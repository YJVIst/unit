//! Fixed-cardinality, bounded recent diagnostics. No payloads, identities or IPs.
use serde_json::{Value, json};
use std::{
    collections::VecDeque,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::Instant,
};
#[derive(Clone, Copy)]
pub enum Operation {
    Admit,
    Devices,
    Heartbeat,
    AdmissionWrite,
    TelemetryWrite,
    ControlWrite,
}
const NAMES: [&str; 6] = [
    "admit",
    "devices",
    "heartbeat",
    "admission_write",
    "telemetry_write",
    "control_write",
];
#[derive(Clone, Copy)]
pub enum Phase {
    Pool,
    Sql,
    Commit,
    Queue,
    Send,
}
const PHASES: [&str; 6] = [
    "total",
    "pool",
    "sql",
    "commit",
    "response_queue",
    "socket_send",
];
const BOUNDS: [u64; 19] = [
    100,
    250,
    500,
    1000,
    2000,
    4000,
    8000,
    16000,
    32000,
    64000,
    128000,
    256000,
    512000,
    1000000,
    2000000,
    4000000,
    8000000,
    16000000,
    u64::MAX,
];
#[derive(Clone, Default)]
struct Histogram {
    bins: [u64; 19],
    count: u64,
    sum: u64,
    max: u64,
}
impl Histogram {
    fn add(&mut self, n: u64) {
        let i = BOUNDS.iter().position(|b| n <= *b).unwrap();
        self.bins[i] += 1;
        self.count += 1;
        self.sum = self.sum.saturating_add(n);
        self.max = self.max.max(n);
    }
    fn merge(&mut self, b: &Self) {
        for (a, b) in self.bins.iter_mut().zip(b.bins) {
            *a += b;
        }
        self.count += b.count;
        self.sum = self.sum.saturating_add(b.sum);
        self.max = self.max.max(b.max);
    }
    fn value(&self) -> Value {
        let p = |percent: u64| {
            let target = (self.count * percent).div_ceil(100);
            let mut count = 0;
            for (i, n) in self.bins.iter().enumerate() {
                count += n;
                if self.count > 0 && count >= target {
                    return BOUNDS[i].min(self.max);
                }
            }
            0
        };
        json!({"count":self.count,"sum_us":self.sum,"max_us":self.max,"p50_upper_us":p(50),"p95_upper_us":p(95),"p99_upper_us":p(99)})
    }
}
#[derive(Clone, Default)]
struct Summary {
    calls: [u64; 5],
    phases: [Histogram; 6],
    failed: u64,
    items: u64,
    denied: u64,
    deferred: u64,
}
#[derive(Default)]
struct State {
    minutes: VecDeque<(u64, [Summary; 6])>,
    slow: VecDeque<Value>,
    peaks: [Option<Value>; 6],
}
pub struct Diagnostics {
    since: Instant,
    state: Mutex<State>,
}
impl Default for Diagnostics {
    fn default() -> Self {
        Self {
            since: Instant::now(),
            state: Mutex::new(State::default()),
        }
    }
}
impl Diagnostics {
    pub fn start(self: &Arc<Self>, op: Operation, server: Option<i64>) -> Trace {
        Trace {
            metrics: self.clone(),
            op,
            server,
            started: Instant::now(),
            phases: std::array::from_fn(|_| AtomicU64::new(0)),
            calls: std::array::from_fn(|_| AtomicU64::new(0)),
            seen: AtomicU64::new(0),
            items: 0,
            denied: 0,
            deferred: 0,
            status: 499,
        }
    }
    fn record(&self, t: &Trace) {
        let total = micros(t.started);
        let minute = self.since.elapsed().as_secs() / 60;
        let mut state = self.state.lock().unwrap();
        while state
            .minutes
            .front()
            .is_some_and(|(m, _)| *m + 15 <= minute)
        {
            state.minutes.pop_front();
        }
        if state.minutes.back().is_none_or(|(m, _)| *m != minute) {
            state
                .minutes
                .push_back((minute, std::array::from_fn(|_| Summary::default())));
        }
        let s = &mut state.minutes.back_mut().unwrap().1[t.op as usize];
        s.phases[0].add(total);
        s.failed += u64::from(t.status >= 400);
        s.items += t.items;
        s.denied += t.denied;
        s.deferred += t.deferred;
        for (i, v) in t.phases.iter().enumerate() {
            if t.seen.load(Ordering::Relaxed) & (1 << i) != 0 {
                s.phases[i + 1].add(v.load(Ordering::Relaxed));
                s.calls[i] += t.calls[i].load(Ordering::Relaxed);
            }
        }
        let new_peak = state.peaks[t.op as usize]
            .as_ref()
            .is_none_or(|p| p["duration_us"].as_u64().unwrap_or(0) < total);
        if total >= 100000 || t.status >= 400 || new_peak {
            let phases: serde_json::Map<String, Value> = t
                .phases
                .iter()
                .enumerate()
                .filter(|(i, _)| t.seen.load(Ordering::Relaxed) & (1 << i) != 0)
                .map(|(i, v)| (PHASES[i + 1].to_owned(), json!(v.load(Ordering::Relaxed))))
                .collect();
            let event = json!({"at":chrono::Utc::now().timestamp(),"operation":NAMES[t.op as usize],"server_id":t.server,"status":t.status,"duration_us":total,"phases_us":phases,"items":t.items,"denied":t.denied,"deferred":t.deferred});
            if new_peak {
                state.peaks[t.op as usize] = Some(event.clone());
            }
            if total >= 100000 || t.status >= 400 {
                if state.slow.len() == 50 {
                    state.slow.pop_front();
                }
                state.slow.push_back(event);
            }
        }
    }
    pub fn snapshot(&self) -> Value {
        let minute = self.since.elapsed().as_secs() / 60;
        let state = self.state.lock().unwrap();
        let mut summaries: [Summary; 6] = std::array::from_fn(|_| Summary::default());
        for (_, window) in state.minutes.iter().filter(|(m, _)| *m + 15 > minute) {
            for (a, b) in summaries.iter_mut().zip(window) {
                for (a, b) in a.phases.iter_mut().zip(&b.phases) {
                    a.merge(b);
                }
                for (a, b) in a.calls.iter_mut().zip(b.calls) {
                    *a += b;
                }
                a.failed += b.failed;
                a.items += b.items;
                a.denied += b.denied;
                a.deferred += b.deferred;
            }
        }
        json!({"window_minutes":15,"phase_semantics":"cumulative_work_time; parallel phases may exceed total","percentiles":"histogram_upper_bound","operations":summaries.iter().enumerate().map(|(i,s)|json!({"operation":NAMES[i],"phase_calls":s.calls.iter().enumerate().map(|(i,n)|(PHASES[i+1].to_owned(),json!(n))).collect::<serde_json::Map<_,_>>(),"failed":s.failed,"items":s.items,"denied":s.denied,"deferred":s.deferred,"phases":s.phases.iter().enumerate().map(|(i,h)|(PHASES[i].to_owned(),h.value())).collect::<serde_json::Map<_,_>>()})).collect::<Vec<_>>(),"slow":state.slow.iter().rev().collect::<Vec<_>>(),"peaks":state.peaks.iter().flatten().collect::<Vec<_>>()})
    }
}
fn micros(at: Instant) -> u64 {
    at.elapsed().as_micros().min(u64::MAX as u128) as u64
}
pub struct Trace {
    metrics: Arc<Diagnostics>,
    op: Operation,
    pub server: Option<i64>,
    started: Instant,
    phases: [AtomicU64; 5],
    calls: [AtomicU64; 5],
    seen: AtomicU64,
    pub items: u64,
    pub denied: u64,
    pub deferred: u64,
    status: u16,
}
impl Trace {
    pub fn since(mut self, at: Instant) -> Self {
        self.started = at;
        self
    }
    pub fn phase(&self, phase: Phase) -> Timer<'_> {
        Timer {
            trace: self,
            phase,
            at: Instant::now(),
        }
    }
    pub fn elapsed(&self, phase: Phase, at: Instant) {
        let i = phase as usize;
        self.seen.fetch_or(1 << i, Ordering::Relaxed);
        self.calls[i].fetch_add(1, Ordering::Relaxed);
        self.phases[i].fetch_add(micros(at), Ordering::Relaxed);
    }
    pub async fn acquire(
        &self,
        pool: &sqlx::PgPool,
    ) -> Result<sqlx::pool::PoolConnection<sqlx::Postgres>, sqlx::Error> {
        let _timer = self.phase(Phase::Pool);
        pool.acquire().await
    }
    pub fn finish(mut self, status: u16) {
        self.status = status;
    }
}
impl Drop for Trace {
    fn drop(&mut self) {
        self.metrics.record(self);
    }
}
pub struct Timer<'a> {
    trace: &'a Trace,
    phase: Phase,
    at: Instant,
}
impl Drop for Timer<'_> {
    fn drop(&mut self) {
        self.trace.elapsed(self.phase, self.at);
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bounded_and_separated() {
        let m = Arc::new(Diagnostics::default());
        for _ in 0..100 {
            let t = m.start(Operation::Admit, Some(1));
            {
                let _p = t.phase(Phase::Pool);
            }
            t.finish(503);
        }
        let s = m.snapshot();
        assert_eq!(s["slow"].as_array().unwrap().len(), 50);
        assert_eq!(s["operations"][0]["phases"]["pool"]["count"], 100);
        assert_eq!(s["operations"][1]["phases"]["total"]["count"], 0);
        assert_eq!(s["peaks"].as_array().unwrap().len(), 1);
        assert_eq!(s["peaks"][0]["server_id"], 1);
        assert_eq!(s["peaks"][0]["operation"], "admit");
        assert!(s["peaks"][0]["phases_us"]["pool"].is_u64());
    }
    #[test]
    fn histogram_uses_upper_bounds() {
        let mut h = Histogram::default();
        for n in [1, 500, 900, 1001] {
            h.add(n);
        }
        assert_eq!(h.value()["p95_upper_us"], 1001);
        assert_eq!(h.value()["p50_upper_us"], 500);
    }
}
