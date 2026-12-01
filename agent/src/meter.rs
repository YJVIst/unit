//! Convert raw cumulative counters into stable per-rate cumulative streams.
//! The existing journal persists these streams before sending; controller cursors
//! dedupe them even when acknowledgements are lost or uploads arrive late.
use super::*;
use astriva_protocol::{Node, rates::Schedule};

#[derive(Default)]
struct Bucket {
    run: String,
    totals: Counters,
    acknowledged: HashMap<(i64, i64), (i64, i64)>,
}
#[derive(Default)]
pub struct Meter {
    schedules: HashMap<i64, Schedule>,
    epoch: String,
    previous: Counters,
    buckets: BTreeMap<i32, Bucket>,
}
impl Meter {
    pub fn configure(&mut self, nodes: &[Node]) -> Result<()> {
        for n in nodes {
            n.rate_schedule.validate().map_err(anyhow::Error::msg)?;
        }
        let schedules = nodes
            .iter()
            .map(|n| (n.id, n.rate_schedule.clone()))
            .collect();
        if self.schedules != schedules {
            // A new schedule generation bounds retained per-rate accounting maps.
            // Old streams remain in the durable journal until acknowledged.
            self.epoch = uuid::Uuid::new_v4().to_string();
            self.buckets.clear();
            self.schedules = schedules;
        }
        Ok(())
    }
    pub fn reset(&mut self) {
        self.previous.clear();
        self.buckets.clear();
    }
    pub fn observe(
        &mut self,
        pending: &mut Vec<Usage>,
        run: &str,
        raw: Counters,
        timestamp: i64,
    ) -> bool {
        // Resolve each node once per sample, regardless of its online user count.
        let rates: HashMap<_, _> = self
            .schedules
            .iter()
            .filter_map(|(&id, s)| {
                let rate = s.rate(-1, timestamp);
                (rate >= 0).then_some((id, rate))
            })
            .collect();
        let mut touched = HashSet::new();
        for ((grant, node, base), (up, down)) in raw {
            let old = self.previous.entry((grant, node, base)).or_default();
            let delta = (
                up.saturating_sub(old.0).max(0),
                down.saturating_sub(old.1).max(0),
            );
            old.0 = old.0.max(up);
            old.1 = old.1.max(down);
            if delta == (0, 0) {
                continue;
            }
            let rate = rates.get(&node).copied().unwrap_or(base);
            let bucket = self.buckets.entry(rate).or_insert_with(|| {
                let digest = Sha256::digest(format!("yjunit-rate-v1:{run}:{}:{rate}", self.epoch));
                let mut bytes = [0u8; 16];
                bytes.copy_from_slice(&digest[..16]);
                bytes[6] = (bytes[6] & 0x0f) | 0x50;
                bytes[8] = (bytes[8] & 0x3f) | 0x80;
                Bucket {
                    run: uuid::Uuid::from_bytes(bytes).to_string(),
                    ..Default::default()
                }
            });
            let total = bucket.totals.entry((grant, node, rate)).or_default();
            total.0 = total.0.saturating_add(delta.0);
            total.1 = total.1.saturating_add(delta.1);
            touched.insert(rate);
        }
        let mut changed = false;
        for rate in touched {
            let b = &self.buckets[&rate];
            changed |= merge_counters(
                pending,
                &b.acknowledged,
                &b.run,
                b.totals.iter().map(|(&k, &v)| (k, v)),
            );
        }
        changed
    }
    pub fn acknowledge(&mut self, pending: &mut Vec<Usage>, batch: &[Usage]) {
        // Also remove restored journal entries belonging to an earlier core run.
        acknowledge(pending, &mut HashMap::new(), "", batch);
        for b in self.buckets.values_mut() {
            for u in batch.iter().filter(|u| u.run_id == b.run) {
                let old = b.acknowledged.entry((u.grant_id, u.node_id)).or_default();
                old.0 = old.0.max(u.upload);
                old.1 = old.1.max(u.download);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn raw(up: i64, down: i64) -> Counters {
        BTreeMap::from([((1, 2, 10000), (up, down))])
    }
    #[test]
    fn rate_switch_backlog_partial_ack_and_restart() {
        let mut m = Meter::default();
        m.schedules.insert(
            2,
            Schedule {
                enabled: true,
                windows: vec![astriva_protocol::rates::Window {
                    start: "08:01".into(),
                    end: "08:02".into(),
                    multiplier_bps: 5000,
                }],
            },
        );
        let mut p = vec![];
        assert!(m.observe(&mut p, "core-a", raw(100, 200), 59));
        let old = p.clone();
        assert!(m.observe(&mut p, "core-a", raw(200, 400), 60));
        assert_eq!(p.len(), 2);
        assert_eq!(
            p.iter().find(|u| u.multiplier_bps == 5000).unwrap().upload,
            100
        );
        // A late ACK cannot remove a newer sample from the same stream.
        assert!(m.observe(&mut p, "core-a", raw(300, 600), 120));
        m.acknowledge(&mut p, &old);
        assert_eq!(p.len(), 2);
        assert_eq!(
            p.iter()
                .map(|u| u.upload * i64::from(u.multiplier_bps) / 10000)
                .sum::<i64>(),
            250
        );
        let acknowledged = p.clone();
        m.acknowledge(&mut p, &acknowledged);
        assert!(p.is_empty());
        assert!(!m.observe(&mut p, "core-a", raw(300, 600), 121));
        // Removal applies to new deltas only. Zero-byte samples never enqueue.
        m.schedules.clear();
        assert!(m.observe(&mut p, "core-a", raw(400, 800), 61));
        let current = p[0].run_id.clone();
        m.reset();
        assert!(m.observe(&mut p, "core-b", raw(20, 40), 61));
        assert!(p.iter().any(|u| u.run_id != current));
        assert!(p.iter().all(|u| uuid::Uuid::parse_str(&u.run_id).is_ok()));
    }
}
