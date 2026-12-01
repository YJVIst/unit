//! Database-free remote DoH data plane. Only hashed user tokens and scoped DNS data are synchronized.
pub mod firewall;
pub mod logging;
pub mod probe;
pub mod resolver;
pub mod worker;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Serialize, Deserialize)]
pub struct User {
    pub id: i64,
    pub name: String,
    pub email: String,
    pub plan_id: i64,
    pub expires_at: i64,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Record {
    pub zone: String,
    pub kind: String,
    pub value: String,
    pub ttl: u32,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Snapshot {
    pub epoch: String,
    pub revision: String,
    pub enabled: bool,
    pub domain: String,
    pub proxied: bool,
    pub certificate: String,
    pub private_key: String,
    pub probe_secret: String,
    pub firewall_version: i64,
    pub firewall: firewall::Config,
    pub geo_hash: String,
    pub asn_hash: String,
    /// SHA-256 of the user's opaque token. Never the token itself.
    pub users: BTreeMap<String, User>,
    pub zones: BTreeMap<String, bool>,
    /// Every known node name (including disabled/deleted nodes) prevents upstream leakage.
    pub nodes: BTreeMap<String, Vec<i64>>,
    pub records: BTreeMap<String, Vec<Record>>,
}
#[derive(Serialize, Deserialize)]
pub struct SyncRequest {
    pub revision: String,
    pub applied_revision: String,
    pub error: String,
    pub queued_batches: usize,
}
#[derive(Serialize, Deserialize)]
pub struct SyncReply {
    pub server_time: i64,
    pub lease_seconds: u64,
    pub snapshot: Option<Snapshot>,
    pub revision: String,
    pub assigned: bool,
}
#[derive(Serialize, Deserialize)]
pub struct Report {
    pub epoch: String,
    pub batch: logging::Batch,
}
pub fn now() -> i64 {
    chrono::Utc::now().timestamp()
}
pub fn digest(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    hex::encode(Sha256::digest(bytes))
}
