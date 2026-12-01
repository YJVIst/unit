use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashMap},
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering},
    },
};
fn digest(v: &str) -> Vec<u8> {
    Sha256::digest(v.as_bytes()).to_vec()
}
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Attempt {
    pub user_id: i64,
    pub user_name: String,
    pub email: String,
    pub generation: String,
    pub ip: String,
    pub ua: String,
    pub qname: String,
    pub qtype: String,
    pub blocked_by: String,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Log {
    pub bucket: i64,
    pub key: String,
    pub user_id: i64,
    pub user_name: String,
    pub email: String,
    pub generation: String,
    pub client_ip: String,
    pub client_net: String,
    pub user_agent: String,
    pub qname: String,
    pub qtype: String,
    pub outcome: String,
    pub blocked_by: String,
    pub hits: i64,
    pub last_seen: i64,
}
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Metric {
    pub bucket: i64,
    pub queries: i64,
    pub successes: i64,
    pub dropped: i64,
}
#[derive(Default)]
struct Buffer {
    logs: HashMap<String, Log>,
    metrics: BTreeMap<i64, Metric>,
}
pub struct Runtime {
    pub enabled: AtomicBool,
    config_version: Mutex<i64>,
    buffer: Mutex<Buffer>,
    cap: usize,
    clock_offset: AtomicI64,
    pub dropped: AtomicU64,
    pub last_flush: AtomicI64,
    pub last_evaluation: AtomicI64,
    pub pending: AtomicU64,
    pub stopping: AtomicBool,
    pub drained: tokio::sync::Notify,
}
#[derive(Serialize, Deserialize)]
pub struct Batch {
    pub id: uuid::Uuid,
    pub logs: Vec<Log>,
    pub metrics: Vec<Metric>,
}
impl Runtime {
    pub fn new(pool: u32) -> Self {
        Self {
            enabled: AtomicBool::new(false),
            config_version: Mutex::new(-1),
            buffer: Mutex::new(Buffer::default()),
            clock_offset: AtomicI64::new(0),
            cap: (pool as usize * 256).clamp(2048, 16384),
            dropped: AtomicU64::new(0),
            last_flush: AtomicI64::new(0),
            last_evaluation: AtomicI64::new(0),
            pending: AtomicU64::new(0),
            stopping: AtomicBool::new(false),
            drained: tokio::sync::Notify::new(),
        }
    }
    pub fn configure(&self, enabled: bool, version: i64) {
        if let Ok(mut old) = self.config_version.lock() {
            if version >= *old {
                self.enabled.store(enabled, Ordering::Relaxed);
                *old = version;
            }
        }
    }
    pub fn align_clock(&self, server_time: i64) {
        self.clock_offset.store(
            server_time.saturating_sub(Utc::now().timestamp()),
            Ordering::Relaxed,
        );
    }
    pub fn timestamp(&self) -> i64 {
        Utc::now()
            .timestamp()
            .saturating_add(self.clock_offset.load(Ordering::Relaxed))
    }
    pub fn record(&self, mut a: Attempt, outcome: &str) {
        if !self.enabled.load(Ordering::Relaxed) {
            return;
        }
        let now = self.timestamp();
        let bucket = now.div_euclid(60) * 60;
        a.ua = a.ua.chars().filter(|c| !c.is_control()).take(256).collect();
        a.qname = a
            .qname
            .chars()
            .filter(|c| !c.is_control())
            .take(253)
            .collect();
        let key = hex::encode(digest(
            &json!([
                bucket,
                a.user_id,
                a.user_name,
                a.email,
                a.generation,
                a.ip,
                a.ua,
                a.qname,
                a.qtype,
                a.blocked_by,
                outcome
            ])
            .to_string(),
        ));
        let Ok(mut b) = self.buffer.lock() else {
            self.dropped.fetch_add(1, Ordering::Relaxed);
            return;
        };
        b.metrics.retain(|k, _| *k >= bucket - 7 * 86400);
        let metric = b.metrics.entry(bucket).or_insert_with(|| Metric {
            bucket,
            ..Default::default()
        });
        metric.queries = metric.queries.saturating_add(1);
        if outcome == "success" {
            metric.successes = metric.successes.saturating_add(1);
        }
        if let Some(row) = b.logs.get_mut(&key) {
            row.hits = row.hits.saturating_add(1);
            row.last_seen = now;
            return;
        }
        if b.logs.len() >= self.cap {
            b.metrics.get_mut(&bucket).unwrap().dropped += 1;
            self.dropped.fetch_add(1, Ordering::Relaxed);
            return;
        }
        let net =
            a.ip.parse::<std::net::IpAddr>()
                .ok()
                .and_then(|ip| ipnet::IpNet::new(ip, if ip.is_ipv4() { 24 } else { 64 }).ok())
                .map(|n| n.trunc().to_string())
                .unwrap_or_default();
        b.logs.insert(
            key.clone(),
            Log {
                bucket,
                key,
                user_id: a.user_id,
                user_name: a.user_name,
                email: a.email,
                generation: a.generation,
                client_ip: a.ip,
                client_net: net,
                user_agent: a.ua,
                qname: a.qname,
                qtype: a.qtype,
                outcome: outcome.into(),
                blocked_by: a.blocked_by,
                hits: 1,
                last_seen: now,
            },
        );
    }
    pub fn take(&self) -> Option<Batch> {
        let mut b = self.buffer.lock().ok()?;
        if b.metrics.is_empty() {
            return None;
        }
        let b = std::mem::take(&mut *b);
        Some(Batch {
            id: uuid::Uuid::new_v4(),
            logs: b.logs.into_values().collect(),
            metrics: b.metrics.into_values().collect(),
        })
    }
    pub fn queued(&self) -> usize {
        self.buffer.lock().map(|b| b.logs.len()).unwrap_or(0)
            + self.pending.load(Ordering::Relaxed) as usize
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn aggregation_is_bounded_and_counts_overflow() {
        let r = Runtime::new(1);
        r.enabled.store(true, Ordering::Relaxed);
        for i in 0..5000 {
            r.record(
                Attempt {
                    user_id: 1,
                    ip: "192.0.2.1".into(),
                    ua: format!("client-{i}"),
                    qname: "node.test".into(),
                    ..Default::default()
                },
                "success",
            );
        }
        let b = r.take().unwrap();
        assert_eq!(b.logs.len(), 2048);
        assert_eq!(b.metrics.iter().map(|m| m.queries).sum::<i64>(), 5000);
        assert_eq!(b.metrics.iter().map(|m| m.successes).sum::<i64>(), 5000);
        assert_eq!(b.metrics.iter().map(|m| m.dropped).sum::<i64>(), 2952);
    }
    #[test]
    fn same_identity_collapses_and_disabled_does_not_collect() {
        let r = Runtime::new(1);
        r.record(Attempt::default(), "invalid");
        assert!(r.take().is_none());
        r.enabled.store(true, Ordering::Relaxed);
        for _ in 0..50 {
            r.record(
                Attempt {
                    user_id: 12,
                    ip: "2001:db8::1".into(),
                    ua: "a\n\rb".into(),
                    qname: "node.test".into(),
                    ..Default::default()
                },
                "success",
            );
        }
        let b = r.take().unwrap();
        assert!(b.logs.len() <= 2);
        assert_eq!(b.logs.iter().map(|l| l.hits).sum::<i64>(), 50);
        assert!(
            b.logs
                .iter()
                .all(|l| l.user_agent == "ab" && l.client_net == "2001:db8::/64")
        );
    }
}
