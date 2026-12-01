use std::{
    collections::HashMap,
    net::IpAddr,
    sync::Mutex,
    time::{Duration, Instant},
};
const WINDOW: Duration = Duration::from_secs(60);
const COOLDOWN: Duration = Duration::from_secs(60);
const NEGATIVE_TTL: Duration = Duration::from_secs(5);
const PAIR_LIMIT: u32 = 30;
const SOURCE_LIMIT: u32 = 120;
const MALFORMED_LIMIT: u32 = 30;
pub type Token = [u8; 32];
pub type Key = (IpAddr, Token);

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    Unknown,
    KnownDenied,
    Malformed,
}
#[derive(Clone, Copy, Debug)]
pub struct Limit {
    pub seconds: u64,
    pub reason: &'static str,
}
struct Counter {
    start: Instant,
    hits: u32,
    until: Option<Instant>,
}
impl Counter {
    fn new(now: Instant) -> Self {
        Self {
            start: now,
            hits: 0,
            until: None,
        }
    }
    fn failure(&mut self, now: Instant, threshold: u32) -> Option<u64> {
        if let Some(until) = self.until {
            if now < until {
                return Some((until - now).as_secs().saturating_add(1).min(60));
            }
            *self = Self::new(now);
        } else if now.duration_since(self.start) >= WINDOW {
            *self = Self::new(now);
        }
        self.hits = self.hits.saturating_add(1);
        if self.hits > threshold {
            self.until = Some(now + COOLDOWN);
            Some(COOLDOWN.as_secs())
        } else {
            None
        }
    }
    fn live(&self, now: Instant) -> bool {
        self.until.is_some_and(|until| now < until) || now.duration_since(self.start) < WINDOW
    }
}
struct Counters {
    version: i64,
    enabled: bool,
    pairs: HashMap<Key, Counter>,
    sources: HashMap<(IpAddr, bool), Counter>,
    unknown: HashMap<Token, Instant>,
    pruned: Instant,
}
pub struct Runtime {
    inner: Mutex<Counters>,
    pair_cap: usize,
    source_cap: usize,
}
impl Runtime {
    pub fn new(pool: u32) -> Self {
        Self {
            inner: Mutex::new(Counters {
                version: -1,
                enabled: false,
                pairs: HashMap::new(),
                sources: HashMap::new(),
                unknown: HashMap::new(),
                pruned: Instant::now(),
            }),
            pair_cap: (pool as usize * 128).clamp(1024, 8192),
            source_cap: (pool as usize * 64).clamp(256, 2048),
        }
    }
    pub fn configure(&self, version: i64, enabled: bool) -> bool {
        let Ok(mut s) = self.inner.lock() else {
            return false;
        };
        if version > s.version {
            s.pairs.clear();
            s.sources.clear();
            s.unknown.clear();
            s.version = version;
            s.enabled = enabled;
        }
        s.version == version && s.enabled
    }
    fn prune(s: &mut Counters, now: Instant) {
        if now.duration_since(s.pruned) >= NEGATIVE_TTL {
            s.pairs.retain(|_, v| v.live(now));
            s.sources.retain(|_, v| v.live(now));
            s.unknown.retain(|_, until| now < *until);
            s.pruned = now;
        }
    }
    pub fn missing(&self, version: i64, token: Token, now: Instant) -> bool {
        let Ok(mut s) = self.inner.lock() else {
            return false;
        };
        if !s.enabled || s.version != version {
            return false;
        }
        Self::prune(&mut s, now);
        s.unknown.get(&token).is_some_and(|until| now < *until)
    }
    pub fn success(&self, version: i64, key: Key) {
        if let Ok(mut s) = self.inner.lock() {
            if s.version == version {
                s.pairs.remove(&key);
                s.unknown.remove(&key.1);
            }
        }
    }
    pub fn failure(
        &self,
        version: i64,
        key: Key,
        kind: Failure,
        confirmed_missing: bool,
        now: Instant,
    ) -> Option<Limit> {
        let Ok(mut s) = self.inner.lock() else {
            return None;
        };
        if !s.enabled || s.version != version {
            return None;
        }
        Self::prune(&mut s, now);
        if kind == Failure::Unknown
            && confirmed_missing
            && (s.unknown.contains_key(&key.1) || s.unknown.len() < self.pair_cap)
        {
            s.unknown.insert(key.1, now + NEGATIVE_TTL);
        }
        let pair = if kind != Failure::Malformed
            && (s.pairs.contains_key(&key) || s.pairs.len() < self.pair_cap)
        {
            s.pairs
                .entry(key)
                .or_insert_with(|| Counter::new(now))
                .failure(now, PAIR_LIMIT)
        } else {
            None
        };
        // Source-level counts only affect invalid requests. Even during a source
        // cooldown a different valid token must still pass the full live authorization check.
        let source_key = (key.0, kind == Failure::Malformed);
        let source = if kind != Failure::KnownDenied
            && (s.sources.contains_key(&source_key) || s.sources.len() < self.source_cap)
        {
            s.sources
                .entry(source_key)
                .or_insert_with(|| Counter::new(now))
                .failure(
                    now,
                    if kind == Failure::Malformed {
                        MALFORMED_LIMIT
                    } else {
                        SOURCE_LIMIT
                    },
                )
        } else {
            None
        };
        if let Some(seconds) = source {
            Some(Limit {
                seconds,
                reason: if kind == Failure::Malformed {
                    "probe_malformed"
                } else {
                    "probe_source"
                },
            })
        } else {
            pair.map(|seconds| Limit {
                seconds,
                reason: "probe_credential",
            })
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn key(n: u8) -> Key {
        ("192.0.2.1".parse().unwrap(), [n; 32])
    }
    #[test]
    fn negative_ttl_is_not_sliding_and_never_caches_known_denials() {
        let r = Runtime::new(1);
        assert!(r.configure(1, true));
        let now = Instant::now();
        assert!(!r.missing(1, key(1).1, now));
        r.failure(1, key(1), Failure::Unknown, true, now);
        assert!(r.missing(1, key(1).1, now + Duration::from_secs(4)));
        r.failure(
            1,
            key(1),
            Failure::Unknown,
            false,
            now + Duration::from_secs(4),
        );
        assert!(!r.missing(1, key(1).1, now + NEGATIVE_TTL));
        for _ in 0..50 {
            r.failure(1, key(2), Failure::KnownDenied, false, now + NEGATIVE_TTL);
        }
        assert!(!r.missing(1, key(2).1, now + NEGATIVE_TTL));
        r.success(1, key(2));
        assert!(!r.inner.lock().unwrap().pairs.contains_key(&key(2)));
    }
    #[test]
    fn fixed_cooldown_expires_despite_retries() {
        let r = Runtime::new(1);
        r.configure(1, true);
        let now = Instant::now();
        for _ in 0..PAIR_LIMIT {
            assert!(
                r.failure(1, key(1), Failure::KnownDenied, false, now)
                    .is_none()
            );
        }
        assert_eq!(
            r.failure(1, key(1), Failure::KnownDenied, false, now)
                .unwrap()
                .seconds,
            60
        );
        assert_eq!(
            r.failure(
                1,
                key(1),
                Failure::KnownDenied,
                false,
                now + Duration::from_secs(59)
            )
            .unwrap()
            .seconds,
            2
        );
        assert!(
            r.failure(1, key(1), Failure::KnownDenied, false, now + COOLDOWN)
                .is_none()
        );
    }
    #[test]
    fn source_rotation_detection_keeps_valid_other_tokens_independent() {
        let r = Runtime::new(1);
        r.configure(1, true);
        let now = Instant::now();
        for n in 0..SOURCE_LIMIT {
            assert!(
                r.failure(1, key(n as u8), Failure::Unknown, true, now)
                    .is_none()
            );
        }
        assert_eq!(
            r.failure(1, key(200), Failure::Unknown, true, now)
                .unwrap()
                .reason,
            "probe_source"
        );
        assert!(!r.missing(1, key(201).1, now));
        r.success(1, key(201));
        for _ in 0..MALFORMED_LIMIT {
            assert!(
                r.failure(1, key(201), Failure::Malformed, false, now)
                    .is_none()
            );
        }
        assert_eq!(
            r.failure(1, key(201), Failure::Malformed, false, now)
                .unwrap()
                .reason,
            "probe_malformed"
        );
    }
    #[test]
    fn parallel_failure_accounting_and_stale_configuration() {
        let r = std::sync::Arc::new(Runtime::new(1));
        r.configure(1, true);
        let now = Instant::now();
        let threads: Vec<_> = (0..8)
            .map(|_| {
                let r = r.clone();
                std::thread::spawn(move || {
                    (0..16)
                        .filter(|_| {
                            r.failure(1, key(1), Failure::KnownDenied, false, now)
                                .is_none()
                        })
                        .count()
                })
            })
            .collect();
        assert_eq!(
            threads
                .into_iter()
                .map(|t| t.join().unwrap())
                .sum::<usize>(),
            PAIR_LIMIT as usize
        );
        assert!(!r.configure(2, false));
        assert!(!r.configure(1, true));
        assert!(r.failure(1, key(1), Failure::Unknown, true, now).is_none());
        let state = r.inner.lock().unwrap();
        assert!(state.pairs.is_empty() && state.unknown.is_empty());
        drop(state);
        assert!(r.configure(3, true));
        assert!(!r.missing(3, key(1).1, now));
    }
    #[test]
    fn hostile_cardinality_is_bounded_and_expired_entries_are_reclaimed() {
        let mut r = Runtime::new(1);
        r.pair_cap = 32;
        r.source_cap = 16;
        r.configure(1, true);
        let now = Instant::now();
        for n in 0u32..10000 {
            let mut digest = [0; 32];
            digest[..4].copy_from_slice(&n.to_be_bytes());
            r.failure(
                1,
                (std::net::Ipv4Addr::from(n).into(), digest),
                Failure::Unknown,
                true,
                now,
            );
        }
        let state = r.inner.lock().unwrap();
        assert_eq!(state.pairs.len(), 32);
        assert_eq!(state.unknown.len(), 32);
        assert_eq!(state.sources.len(), 16);
        drop(state);
        assert!(!r.missing(1, key(250).1, now + Duration::from_secs(121)));
        let state = r.inner.lock().unwrap();
        assert!(state.pairs.is_empty() && state.sources.is_empty() && state.unknown.is_empty());
    }
}
