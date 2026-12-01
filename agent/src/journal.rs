//! One outstanding writer and one coalesced working snapshot. Only fsynced
//! counters are eligible for delivery; ACK cleanup may safely lag on disk.
use crate::{Usage, atomic};
use anyhow::Result;
use std::{
    collections::{HashMap, HashSet, VecDeque},
    path::PathBuf,
    time::{Duration, Instant},
};
use tokio::task::JoinSet;

type Saved = (u64, Vec<Usage>, Result<()>, Duration);
pub struct Journal {
    pub writes: JoinSet<Saved>,
    ready: Vec<Usage>,
    progress: HashMap<(String, i64, i64), (Instant, i64, i64)>,
    generation: u64,
    persisted: u64,
    sampled: u64,
    unsaved_since: Option<Instant>,
    samples: VecDeque<(u64, Instant)>,
    last_write: Instant,
    interval: Duration,
    failed: bool,
    cursor: Option<(String, i64, i64)>,
    path: PathBuf,
}
fn key(u: &Usage) -> (String, i64, i64) {
    (u.run_id.clone(), u.grant_id, u.node_id)
}
impl Journal {
    pub fn new(path: PathBuf, pending: &[Usage]) -> Self {
        let mut ready = pending.to_vec();
        ready.sort_by_cached_key(key);
        Self {
            writes: JoinSet::new(),
            ready,
            progress: HashMap::new(),
            generation: 0,
            persisted: 0,
            sampled: 0,
            unsaved_since: None,
            samples: VecDeque::new(),
            last_write: Instant::now() - Duration::from_secs(30),
            interval: Duration::from_millis(100),
            failed: false,
            cursor: None,
            path,
        }
    }
    pub fn dirty(&mut self, sample: bool) {
        self.generation += 1;
        if sample {
            self.sampled = self.generation;
            let at = Instant::now();
            self.unsaved_since.get_or_insert(at);
            self.samples.push_back((self.generation, at));
        }
    }
    pub fn track(&mut self, pending: &[Usage]) {
        let keys: HashSet<_> = pending
            .iter()
            .map(|u| (u.run_id.as_str(), u.grant_id, u.node_id))
            .collect();
        self.progress
            .retain(|(run, grant, node), _| keys.contains(&(run.as_str(), *grant, *node)));
        for u in pending {
            self.progress
                .entry(key(u))
                .or_insert_with(|| (Instant::now(), 0, 0));
        }
    }
    pub fn delivery_healthy(&self) -> bool {
        self.progress
            .values()
            .all(|(at, _, _)| at.elapsed() <= Duration::from_secs(60))
    }
    pub fn acknowledge(&mut self, batch: &[Usage]) {
        for u in batch {
            if let Some((at, upload, download)) = self.progress.get_mut(&key(u))
                && (u.upload > *upload || u.download > *download)
            {
                *at = Instant::now();
                *upload = (*upload).max(u.upload);
                *download = (*download).max(u.download);
            }
        }

        let keys: HashSet<_> = batch
            .iter()
            .map(|u| {
                (
                    u.run_id.as_str(),
                    u.grant_id,
                    u.node_id,
                    u.upload,
                    u.download,
                )
            })
            .collect();
        self.ready.retain(|u| {
            !keys.contains(&(
                u.run_id.as_str(),
                u.grant_id,
                u.node_id,
                u.upload,
                u.download,
            ))
        });
        if !batch.is_empty() {
            self.dirty(false);
        }
    }
    pub fn healthy(&self) -> bool {
        !self.failed
            && self
                .unsaved_since
                .is_none_or(|t| t.elapsed() < Duration::from_secs(10))
    }
    pub fn ready_count(&self) -> usize {
        self.ready.len()
    }
    pub fn oldest_seconds(&self) -> u64 {
        self.progress
            .values()
            .map(|(at, _, _)| at.elapsed().as_secs())
            .max()
            .unwrap_or(0)
    }
    pub fn has_ready(&self) -> bool {
        !self.ready.is_empty()
    }
    pub fn batch(&mut self, limit: usize) -> Vec<Usage> {
        let start = self
            .cursor
            .as_ref()
            .map_or(0, |last| self.ready.partition_point(|u| key(u) <= *last));
        let batch: Vec<_> = self.ready[start..]
            .iter()
            .chain(self.ready[..start].iter())
            .take(limit)
            .cloned()
            .collect();
        if let Some(last) = batch.last() {
            self.cursor = Some(key(last));
        }
        batch
    }
    pub fn schedule(&mut self, pending: &[Usage]) {
        let wait = if self.sampled > self.persisted || self.failed {
            self.interval
        } else {
            Duration::from_secs(30)
        };
        if self.writes.is_empty()
            && self.generation > self.persisted
            && self.last_write.elapsed() >= wait
        {
            let path = self.path.clone();
            self.start(pending, move |snapshot| {
                atomic(&path, &serde_json::to_vec(snapshot)?)
            });
        }
    }
    fn start(
        &mut self,
        pending: &[Usage],
        write: impl FnOnce(&[Usage]) -> Result<()> + Send + 'static,
    ) {
        assert!(self.writes.is_empty());
        let snapshot = pending.to_vec();
        let generation = self.generation;
        self.last_write = Instant::now();
        self.writes.spawn_blocking(move || {
            let start = Instant::now();
            let result = write(&snapshot);
            (generation, snapshot, result, start.elapsed())
        });
    }
    pub fn completed(
        &mut self,
        saved: std::result::Result<Saved, tokio::task::JoinError>,
        pending: &[Usage],
    ) {
        match saved {
            Ok((generation, mut snapshot, Ok(()), elapsed)) => {
                self.persisted = generation;
                self.failed = false;
                self.interval =
                    (elapsed * 4).clamp(Duration::from_millis(100), Duration::from_secs(3));
                while self.samples.front().is_some_and(|(g, _)| *g <= generation) {
                    self.samples.pop_front();
                }
                self.unsaved_since = self.samples.front().map(|(_, at)| *at);
                // ACKs can arrive while fsync runs. Do not resurrect retired keys.
                let keys: HashSet<_> = pending
                    .iter()
                    .map(|u| (u.run_id.as_str(), u.grant_id, u.node_id))
                    .collect();
                snapshot.retain(|u| keys.contains(&(u.run_id.as_str(), u.grant_id, u.node_id)));
                snapshot.sort_by_cached_key(key);
                self.ready = snapshot;
            }
            _ => {
                self.failed = true;
                self.interval = Duration::from_secs(3);
                eprintln!("流量日志落盘失败，保留未确认计量并停止代理，等待存储恢复");
            }
        }
    }
    pub async fn shutdown(&mut self, pending: Vec<Usage>) -> Result<()> {
        // Blocking writes cannot be cancelled. Join before replacing the final file.
        while let Some(done) = self.writes.join_next().await {
            self.completed(done, &pending);
        }
        let path = self.path.clone();
        tokio::task::spawn_blocking(move || atomic(&path, &serde_json::to_vec(&pending)?)).await?
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn usage(id: i64, bytes: i64) -> Usage {
        Usage {
            run_id: "old".into(),
            grant_id: id,
            node_id: 1,
            multiplier_bps: 12500,
            upload: bytes,
            download: 0,
        }
    }
    #[tokio::test]
    async fn fsync_barrier_coalescing_and_ack_race() {
        let mut j = Journal::new(PathBuf::new(), &[]);
        let mut pending = vec![usage(1, 10)];
        j.dirty(true);
        let (tx, rx) = std::sync::mpsc::channel();
        j.start(&pending, move |_| {
            rx.recv()?;
            Ok(())
        });
        assert!(j.batch(2000).is_empty()); // Unsaved samples must not leave the agent.
        pending[0].upload = 20;
        j.dirty(true);
        tx.send(()).unwrap();
        let done = j.writes.join_next().await.unwrap();
        j.completed(done, &pending);
        assert_eq!(j.batch(2000)[0].upload, 10);
        j.start(&pending, |_| Ok(()));
        // Old durable ACK cannot erase a newer sample in flight.
        j.acknowledge(&[usage(1, 10)]);
        let done = j.writes.join_next().await.unwrap();
        j.completed(done, &pending);
        assert_eq!(j.batch(2000)[0].upload, 20);
        j.start(&pending, |_| Ok(()));
        pending.clear();
        j.acknowledge(&[usage(1, 20)]);
        let done = j.writes.join_next().await.unwrap();
        j.completed(done, &pending);
        assert!(!j.has_ready());
    }
    #[tokio::test]
    async fn slow_and_failed_disk_stops_until_recovery() {
        let pending = vec![usage(1, 100)];
        let mut j = Journal::new(PathBuf::new(), &[]);
        j.dirty(true);
        j.unsaved_since = Some(Instant::now() - Duration::from_secs(11));
        assert!(!j.healthy());
        j.start(&pending, |_| anyhow::bail!("disk full"));
        let done = j.writes.join_next().await.unwrap();
        j.completed(done, &pending);
        assert!(!j.healthy());
        assert!(j.batch(2000).is_empty());
        j.start(&pending, |_| Ok(()));
        let done = j.writes.join_next().await.unwrap();
        j.completed(done, &pending);
        assert!(j.healthy());
        assert_eq!(j.batch(2000)[0].upload, 100);
    }
    #[tokio::test]
    async fn failed_atomic_replace_retains_replayable_file() {
        let dir = std::env::temp_dir().join(format!("astriva-journal-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&dir).unwrap();
        let path = dir.join("usage.json");
        let old = vec![usage(1, 10)];
        atomic(&path, &serde_json::to_vec(&old).unwrap()).unwrap();
        let mut j = Journal::new(path.clone(), &old);
        let pending = vec![usage(1, 20)];
        std::fs::create_dir(path.with_extension("next")).unwrap();
        j.dirty(true);
        j.schedule(&pending);
        let done = j.writes.join_next().await.unwrap();
        j.completed(done, &pending);
        assert!(!j.healthy());
        let saved: Vec<Usage> = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(saved[0].upload, 10);
        std::fs::remove_dir(path.with_extension("next")).unwrap();
        let next = path.clone();
        j.start(&pending, move |v| atomic(&next, &serde_json::to_vec(v)?));
        let done = j.writes.join_next().await.unwrap();
        j.completed(done, &pending);
        assert!(j.healthy());
        assert_eq!(j.batch(1)[0].upload, 20);
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn other_users_acks_cannot_hide_overdue_metering() {
        let pending = vec![usage(1, 100), usage(2, 100)];
        let mut j = Journal::new(PathBuf::new(), &pending);
        j.track(&pending);
        j.progress.get_mut(&key(&pending[0])).unwrap().0 = Instant::now() - Duration::from_secs(61);
        j.acknowledge(&[pending[1].clone()]);
        assert!(!j.delivery_healthy());
        j.acknowledge(&[usage(1, 10)]);
        assert!(j.delivery_healthy());
        j.progress.get_mut(&key(&pending[0])).unwrap().0 = Instant::now() - Duration::from_secs(61);
        j.acknowledge(&[usage(1, 10)]); // Repeated or older counters are not progress.
        assert!(!j.delivery_healthy());
        j.track(&[pending[1].clone()]);
        assert!(j.delivery_healthy());
    }
    #[test]
    fn hot_keys_do_not_starve_backlog() {
        let pending: Vec<_> = (1..=6000).map(|i| usage(i, 10)).collect();
        let mut j = Journal::new(PathBuf::new(), &pending);
        let mut seen = HashSet::new();
        for _ in 0..6 {
            for u in j.batch(1000) {
                seen.insert(u.grant_id);
            }
        }
        assert_eq!(seen.len(), 6000);
    }
}
