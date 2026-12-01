pub mod compat;
use serde::{Deserialize, Serialize};
pub mod nodes;
pub mod rates;
pub mod xray;
#[derive(Clone, Serialize, Deserialize)]
pub struct AgentConfig {
    #[serde(default)]
    pub enable_bbr: bool,
    pub controller: String,
    pub token: String,
    pub core_path: String,
    #[serde(default = "default_xray_path")]
    pub xray_path: String,
    pub data_dir: String,
    pub stats_port: u16,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Desired {
    #[serde(default)]
    pub doh_server: bool,
    pub lease_seconds: u64,
    pub nodes: Vec<Node>,
    pub revision: String,
}
pub fn default_xray_path() -> String {
    "/usr/local/lib/astriva-agent/xray".into()
}
pub fn default_multiplier() -> i32 {
    10000
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Node {
    #[serde(default)]
    pub rate_schedule: rates::Schedule,
    #[serde(default = "empty_options")]
    pub protocol_options: serde_json::Value,
    #[serde(default = "default_protocol")]
    pub protocol: String,
    #[serde(default)]
    pub ss_method: String,
    #[serde(default)]
    pub ss_server_key: String,
    #[serde(default = "default_obfs")]
    pub ss_obfs: String,
    #[serde(default)]
    pub ss_host: String,
    #[serde(default = "default_multiplier")]
    pub multiplier_bps: i32,
    #[serde(default)]
    pub rules: Vec<serde_json::Value>,
    pub id: i64,
    pub name: String,
    pub port: u16,
    pub server_name: String,
    pub cert_mode: String,
    pub cert_domain: String,
    pub acme_email: String,
    pub certificate: String,
    pub private_key: String,
    pub padding: Vec<String>,
    pub users: Vec<ProxyUser>,
}
pub fn empty_options() -> serde_json::Value {
    serde_json::json!({})
}
#[derive(Clone, Serialize, Deserialize)]
pub struct ProxyUser {
    pub grant_id: i64,
    pub user_id: i64,
    pub password: String,
    pub expires_at: i64,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Usage {
    #[serde(default)]
    pub node_id: i64,
    #[serde(default = "default_multiplier")]
    pub multiplier_bps: i32,
    pub run_id: String,
    pub grant_id: i64,
    pub upload: i64,
    pub download: i64,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Heartbeat {
    #[serde(default)]
    pub doh_capable: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inventory: Option<NetworkInventory>,
    #[serde(default)]
    pub report_queue: Option<ReportQueue>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub network_tuning: Option<NetworkTuning>,
    pub version: String,
    pub core_version: String,
    #[serde(default)]
    pub xray_version: String,
    pub revision: String,
    pub running: bool,
    pub error: String,
    pub usage: Vec<Usage>,
    #[serde(default)]
    pub timestamp: i64,
}

pub fn default_protocol() -> String {
    "anytls".into()
}
pub fn default_obfs() -> String {
    "none".into()
}

#[derive(Clone, Serialize, Deserialize)]
pub struct NetworkTuning {
    pub status: String,
    pub message: String,
    #[serde(default)]
    pub warnings: Vec<String>,
    #[serde(default)]
    pub parameters: std::collections::BTreeMap<String, String>,
    #[serde(default)]
    pub interfaces: Vec<String>,
    #[serde(default)]
    pub cpus: Option<u32>,
    #[serde(default)]
    pub memory_bytes: Option<u64>,
    #[serde(default)]
    pub checked_at: Option<i64>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReportQueue {
    pub pending_entries: u32,
    pub durable_entries: u32,
    pub sending_entries: u32,
    pub oldest_unacked_seconds: u32,
    pub write_in_progress: bool,
    pub persistence_healthy: bool,
    pub confirmed_batches: u32,
    pub failed_batches: u32,
    pub uptime_seconds: u32,
}

#[derive(Clone, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct NetworkInventory {
    pub interfaces: Vec<InterfaceAddress>,
    pub public_ip: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub country_code: String,
    pub provider: String,
    pub asn: Option<u32>,
    pub checked_at: i64,
    pub public_detected: bool,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InterfaceAddress {
    pub name: String,
    pub addresses: Vec<String>,
}
