//! Bounded, version-validated configuration payloads. Never caches admission decisions.
use axum::{
    body::Bytes,
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use std::sync::Arc;
use std::{
    collections::HashMap,
    sync::Mutex,
    time::{Duration, Instant},
};
use tokio::sync::{Mutex as AsyncMutex, Semaphore};

#[derive(Clone)]
pub struct Payload {
    pub revision: String,
    pub bytes: Bytes,
    pub expires_at: i64,
}
impl Payload {
    pub fn response(&self, headers: &HeaderMap) -> Response {
        if headers.get("if-none-match").and_then(|v| v.to_str().ok()) == Some(&self.revision) {
            StatusCode::NOT_MODIFIED.into_response()
        } else {
            (
                [
                    ("content-type", "application/json"),
                    ("cache-control", "no-store"),
                ],
                self.bytes.clone(),
            )
                .into_response()
        }
    }
}
struct Entry {
    epoch: String,
    payload: Payload,
    inserted: Instant,
    used: u64,
    size: usize,
}
#[derive(Default)]
struct Entries {
    values: HashMap<i64, Entry>,
    bytes: usize,
    clock: u64,
}
pub struct Cache {
    entries: Mutex<Entries>,
    budget: usize,
    // Fixed-size lock stripes bound bookkeeping even during reconnect storms.
    pub locks: Vec<AsyncMutex<()>>,
    pub builds: Arc<Semaphore>,
}
impl Cache {
    pub fn new(budget: usize, parallel: usize) -> Self {
        Self {
            entries: Mutex::new(Entries::default()),
            budget,
            locks: (0..256).map(|_| AsyncMutex::new(())).collect(),
            builds: Arc::new(Semaphore::new(parallel)),
        }
    }
    pub fn get(&self, server: i64, epoch: &str, now: i64) -> Option<Payload> {
        let mut state = self.entries.lock().unwrap();
        let valid = state.values.get(&server).is_some_and(|e| {
            e.epoch == epoch
                && e.payload.expires_at > now
                && e.inserted.elapsed() < Duration::from_secs(60)
        });
        if !valid {
            if let Some(e) = state.values.remove(&server) {
                state.bytes -= e.size;
            }
            return None;
        }
        state.clock = state.clock.wrapping_add(1);
        let used = state.clock;
        let entry = state.values.get_mut(&server).unwrap();
        entry.used = used;
        Some(entry.payload.clone())
    }
    pub fn insert(&self, server: i64, epoch: String, payload: Payload) {
        let mut state = self.entries.lock().unwrap();
        if let Some(e) = state.values.remove(&server) {
            state.bytes -= e.size;
        }
        // Include metadata and cap entry count, not just response bytes.
        let size = payload
            .bytes
            .len()
            .saturating_add(epoch.len())
            .saturating_add(payload.revision.len())
            .saturating_add(256);
        if size > self.budget || payload.expires_at <= chrono::Utc::now().timestamp() {
            return;
        }
        while state.bytes + size > self.budget || state.values.len() >= 4096 {
            let oldest = state
                .values
                .iter()
                .min_by_key(|(_, e)| e.used)
                .map(|(id, _)| *id);
            if let Some(id) = oldest {
                let e = state.values.remove(&id).unwrap();
                state.bytes -= e.size;
            } else {
                break;
            }
        }
        state.clock = state.clock.wrapping_add(1);
        let used = state.clock;
        state.bytes += size;
        state.values.insert(
            server,
            Entry {
                epoch,
                payload,
                size,
                inserted: Instant::now(),
                used,
            },
        );
    }
}
pub async fn epoch(db: &sqlx::PgPool, id: i64) -> Result<String, sqlx::Error> {
    sqlx::query_scalar("SELECT COALESCE(string_agg(scope||':'||id||':'||revision,',' ORDER BY scope,id),'empty') FROM agent_config_versions WHERE scope='all' OR (scope='server' AND id=$1) OR (scope='plan' AND id IN(SELECT np.plan_id FROM node_plans np JOIN nodes n ON n.id=np.node_id WHERE n.server_id=$1))")
        .bind(id).fetch_one(db).await
}
#[cfg(test)]
mod tests {
    use super::*;
    fn payload() -> Payload {
        Payload {
            revision: "rev".into(),
            bytes: Bytes::from_static(b"test"),
            expires_at: i64::MAX,
        }
    }
    #[test]
    fn limits_memory_and_rejects_changed_or_expired_entries() {
        let cache = Cache::new(600, 1);
        cache.insert(1, "a".into(), payload());
        cache.insert(2, "a".into(), payload());
        assert!(cache.get(1, "a", 0).is_some());
        cache.insert(3, "a".into(), payload());
        assert!(cache.get(2, "a", 0).is_none());
        assert!(cache.get(1, "b", 0).is_none());
        assert!(cache.get(3, "a", i64::MAX).is_none());
        assert_eq!(cache.entries.lock().unwrap().bytes, 0);
        let disabled = Cache::new(0, 1);
        disabled.insert(1, "a".into(), payload());
        assert!(disabled.get(1, "a", 0).is_none());
        cache.insert(1, "a".into(), payload());
        cache
            .entries
            .lock()
            .unwrap()
            .values
            .get_mut(&1)
            .unwrap()
            .inserted = Instant::now() - Duration::from_secs(61);
        assert!(cache.get(1, "a", 0).is_none());
    }
}
