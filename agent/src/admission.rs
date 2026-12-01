//! Bounded one-second, controller-issued admission leases. No device slots are
//! allocated locally; no completed denial/error is cached. In-flight requests
//! share one remote decision, and a generation fences every invalidation race.
use serde::Deserialize;
use serde_json::Value;
use std::{
    collections::HashMap,
    net::IpAddr,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::sync::{Semaphore, watch};

pub type Answer = Result<(u16, Value), String>;
pub const REQUEST_BUDGET: Duration = Duration::from_millis(1900);
const MAX_LEASE: Duration = Duration::from_secs(1);
#[derive(Clone, Debug, Hash, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Key {
    pub node_id: i64,
    pub grant_id: i64,
    pub ip: IpAddr,
}
impl Key {
    pub fn parse(body: &Value) -> Option<Self> {
        let mut key: Self = serde_json::from_value(body.clone()).ok()?;
        if key.node_id <= 0 || key.grant_id <= 0 {
            return None;
        }
        if let IpAddr::V6(ip) = key.ip
            && let Some(ip) = ip.to_ipv4_mapped()
        {
            key.ip = IpAddr::V4(ip);
        }
        Some(key)
    }
}
pub struct Flight {
    pub generation: u64,
    pub started: Instant,
    pub sender: watch::Sender<Option<Answer>>,
}
struct Cached {
    generation: u64,
    until: Instant,
}
struct State {
    generation: u64,
    connected: [bool; 2],
    revision: String,
    epoch: String,
    lease: Option<Instant>,
    next_prune: Instant,
    entries: HashMap<Key, Cached>,
    flights: HashMap<Key, Arc<Flight>>,
}
pub struct Cache {
    state: Mutex<State>,
    capacity: usize,
    pub waiters: Arc<Semaphore>,
    pub workers: Arc<Semaphore>,
}
pub enum Lookup {
    Hit,
    Wait(Arc<Flight>),
    Start(Arc<Flight>),
    Busy,
}
impl State {
    fn invalidate(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.entries.clear();
        for (_, flight) in self.flights.drain() {
            flight
                .sender
                .send_replace(Some(Err("admission state changed; retry".into())));
        }
    }
    fn can_cache(&self, now: Instant) -> bool {
        self.connected == [true, true]
            && !self.epoch.is_empty()
            && self.lease.is_some_and(|v| v > now)
    }
}
impl Cache {
    pub fn new(capacity: usize) -> Self {
        let capacity = capacity.clamp(256, 32768);
        Self {
            state: Mutex::new(State {
                generation: 0,
                connected: [false, false],
                revision: String::new(),
                epoch: String::new(),
                lease: None,
                next_prune: Instant::now(),
                entries: HashMap::new(),
                flights: HashMap::new(),
            }),
            capacity,
            waiters: Arc::new(Semaphore::new(capacity.clamp(256, 4096))),
            workers: Arc::new(Semaphore::new(64)),
        }
    }
    pub fn connected(&self, lane: &str, live: bool) {
        let index = match lane {
            "admission" => 0,
            "control" => 1,
            _ => return,
        };
        let mut s = self.state.lock().unwrap();
        if s.connected[index] != live {
            s.invalidate();
            s.connected[index] = live;
            if index == 1 {
                s.lease = None;
                s.epoch.clear();
                s.revision.clear();
            }
        }
    }
    pub fn invalidate(&self) {
        self.state.lock().unwrap().invalidate();
    }
    pub fn configuration(&self, status: u16, body: &Value, epoch: Option<&str>, received: Instant) {
        let mut s = self.state.lock().unwrap();
        let revision = body["revision"]
            .as_str()
            .filter(|v| !v.is_empty() && v.len() <= 64);
        let seconds = body["lease_seconds"]
            .as_u64()
            .filter(|v| *v > 0 && *v <= 60);
        let epoch = epoch.filter(|v| !v.is_empty() && v.len() <= 65536);
        if status != 200
            || revision.is_none()
            || seconds.is_none()
            || epoch.is_none()
            || !body["nodes"].is_array()
        {
            s.invalidate();
            s.lease = None;
            s.epoch.clear();
            return;
        }
        let (revision, epoch) = (revision.unwrap(), epoch.unwrap());
        if s.revision != revision || s.epoch != epoch || s.lease.is_none_or(|v| v <= received) {
            s.invalidate();
            s.revision = revision.into();
            s.epoch = epoch.into();
        }
        s.lease = received.checked_add(Duration::from_secs(seconds.unwrap()));
    }
    pub fn begin(&self, key: &Key, now: Instant) -> Lookup {
        let mut s = self.state.lock().unwrap();
        if s.can_cache(now)
            && s.entries
                .get(key)
                .is_some_and(|e| e.generation == s.generation && e.until > now)
        {
            return Lookup::Hit;
        }
        s.entries.remove(key);
        if let Some(f) = s.flights.get(key) {
            if now.duration_since(f.started) < REQUEST_BUDGET {
                return Lookup::Wait(f.clone());
            }
            f.sender
                .send_replace(Some(Err("admission timed out".into())));
            s.flights.remove(key);
        }
        // Bound remote work independently from the number of waiting connections.
        if s.flights.len() >= 64 {
            return Lookup::Busy;
        }
        let (sender, _) = watch::channel(None);
        let f = Arc::new(Flight {
            generation: s.generation,
            started: now,
            sender,
        });
        s.flights.insert(key.clone(), f.clone());
        Lookup::Start(f)
    }
    pub fn finish(&self, key: &Key, flight: &Arc<Flight>, answer: Answer) {
        let now = Instant::now();
        let mut s = self.state.lock().unwrap();
        if !s.flights.get(key).is_some_and(|f| Arc::ptr_eq(f, flight)) {
            return;
        }
        s.flights.remove(key);
        let answer = if flight.generation != s.generation {
            Err("admission state changed; retry".into())
        } else if now.duration_since(flight.started) >= REQUEST_BUDGET {
            Err("admission timed out".into())
        } else {
            answer
        };
        if let Ok((200, body)) = &answer
            && body["allowed"].as_bool() == Some(true)
            && s.can_cache(now)
            && let Some(ms) = body["cache_ttl_ms"]
                .as_u64()
                .filter(|v| *v > 0 && *v <= 1000)
        {
            let until =
                (flight.started + Duration::from_millis(ms).min(MAX_LEASE)).min(s.lease.unwrap());
            if until > now {
                if s.entries.len() >= self.capacity && now >= s.next_prune {
                    s.entries.retain(|_, e| e.until > now);
                    s.next_prune = now + Duration::from_millis(250);
                }
                // Capacity exhaustion loses cache efficiency, never changes authorization.
                if s.entries.len() < self.capacity {
                    let generation = s.generation;
                    s.entries.insert(key.clone(), Cached { generation, until });
                }
            }
        }
        flight.sender.send_replace(Some(answer));
    }
    pub fn still_current(&self, flight: &Flight) -> bool {
        self.state.lock().unwrap().generation == flight.generation
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn key(ip: &str) -> Key {
        Key::parse(&json!({"node_id":1,"grant_id":2,"ip":ip})).unwrap()
    }
    fn ready() -> Cache {
        let c = Cache::new(256);
        c.connected("admission", true);
        c.connected("control", true);
        c.configuration(
            200,
            &json!({"revision":"r","lease_seconds":60,"nodes":[]}),
            Some("a:1"),
            Instant::now(),
        );
        c
    }
    fn start(c: &Cache, k: &Key, at: Instant) -> Arc<Flight> {
        match c.begin(k, at) {
            Lookup::Start(f) => f,
            _ => panic!("expected new request"),
        }
    }
    fn allow() -> Answer {
        Ok((200, json!({"allowed":true,"cache_ttl_ms":1000})))
    }
    #[test]
    fn bounded_lease_and_normalized_identity() {
        let c = ready();
        let k = key("192.0.2.1");
        let f = start(&c, &k, Instant::now());
        assert!(matches!(c.begin(&k, Instant::now()), Lookup::Wait(_)));
        c.finish(&k, &f, allow());
        assert!(matches!(
            c.begin(&key("::ffff:192.0.2.1"), Instant::now()),
            Lookup::Hit
        ));
        assert!(matches!(
            c.begin(&k, f.started + Duration::from_millis(1001)),
            Lookup::Start(_)
        ));
        assert!(Key::parse(&json!({"node_id":1,"grant_id":2,"ip":"bad"})).is_none());
        assert!(
            Key::parse(&json!({"node_id":1,"grant_id":2,"ip":"192.0.2.1","extra":1})).is_none()
        );
    }
    #[test]
    fn no_error_denial_legacy_or_invalid_ttl_cache() {
        for answer in [
            Err("timeout".into()),
            Ok((503, json!({}))),
            Ok((200, json!({"allowed":false,"cache_ttl_ms":1000}))),
            Ok((200, json!({"allowed":true}))),
            Ok((200, json!({"allowed":true,"cache_ttl_ms":1001}))),
            Ok((200, json!({"allowed":true,"cache_ttl_ms":-1}))),
        ] {
            let c = ready();
            let k = key("192.0.2.1");
            let f = start(&c, &k, Instant::now());
            c.finish(&k, &f, answer);
            assert!(matches!(c.begin(&k, Instant::now()), Lookup::Start(_)));
        }
    }
    #[test]
    fn revocation_fences_inflight_and_same_hash_device_limit_changes() {
        let c = ready();
        let k = key("192.0.2.1");
        let f = start(&c, &k, Instant::now());
        c.configuration(
            200,
            &json!({"revision":"r","lease_seconds":60,"nodes":[]}),
            Some("a:2"),
            Instant::now(),
        );
        assert!(f.sender.borrow().as_ref().unwrap().is_err());
        c.finish(&k, &f, allow());
        assert!(!c.still_current(&f));
        assert!(matches!(c.begin(&k, Instant::now()), Lookup::Start(_)));
    }
    #[test]
    fn refresh_never_extends_cached_admission_and_disconnect_invalidates() {
        for lane in ["admission", "control"] {
            let c = ready();
            let k = key("192.0.2.1");
            let f = start(&c, &k, Instant::now());
            c.finish(&k, &f, allow());
            c.configuration(
                200,
                &json!({"revision":"r","lease_seconds":60,"nodes":[]}),
                Some("a:1"),
                Instant::now(),
            );
            assert!(matches!(c.begin(&k, Instant::now()), Lookup::Hit));
            c.connected(lane, false);
            assert!(matches!(c.begin(&k, Instant::now()), Lookup::Start(_)));
        }
    }
    #[test]
    fn cache_keys_and_capacity_are_isolated() {
        let c = ready();
        for i in 1..=300 {
            let k = key(&format!("2001:db8::{i:x}"));
            let f = start(&c, &k, Instant::now());
            c.finish(&k, &f, allow());
        }
        assert!(c.state.lock().unwrap().entries.len() <= 256);
        let k = key("2001:db8::1");
        assert!(matches!(
            c.begin(
                &Key {
                    node_id: 3,
                    ..k.clone()
                },
                Instant::now()
            ),
            Lookup::Start(_)
        ));
        assert!(matches!(
            c.begin(&Key { grant_id: 3, ..k }, Instant::now()),
            Lookup::Start(_)
        ));
    }
    #[test]
    fn control_lease_and_response_delay_bound_cache() {
        let c = ready();
        let k = key("192.0.2.1");
        let f = start(&c, &k, Instant::now() - Duration::from_millis(1100));
        c.finish(&k, &f, allow());
        assert!(matches!(c.begin(&k, Instant::now()), Lookup::Start(_)));
        let c = ready();
        c.state.lock().unwrap().lease = Some(Instant::now() + Duration::from_millis(20));
        let f = start(&c, &k, Instant::now());
        c.finish(&k, &f, allow());
        assert!(matches!(
            c.begin(&k, Instant::now() + Duration::from_millis(21)),
            Lookup::Start(_)
        ));
    }
}
