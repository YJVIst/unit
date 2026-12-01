//! Temporary path compatibility while the old updater still runs the verified new agent.
use astriva_protocol::AgentConfig;
use std::path::Path;
fn resolve(c: &mut AgentConfig, exists: impl Fn(&str) -> bool) {
    if c.core_path != "/usr/local/lib/yjunit-agent/sing-box" { return; }
    let canonical = astriva_protocol::default_xray_path();
    let legacy = "/usr/local/lib/yjunit-agent/xray";
    if c.xray_path == canonical && !exists(&canonical) && exists(legacy) {
        c.xray_path = legacy.into();
    }
}
pub fn resolve_legacy_defaults(c: &mut AgentConfig) { resolve(c, |p| Path::new(p).is_file()); }
#[cfg(test)]
mod tests {
    use super::*;
    fn old_config() -> AgentConfig {
        serde_json::from_value(serde_json::json!({"controller":"https://example.test","token":"test","core_path":"/usr/local/lib/yjunit-agent/sing-box","data_dir":"/var/lib/yjunit-agent","stats_port":10085})).unwrap()
    }
    #[test]
    fn omitted_optional_paths_survive_old_updater_health_check() {
        let mut c=old_config();resolve(&mut c,|p|p.starts_with("/usr/local/lib/yjunit-agent/"));
        assert_eq!(c.xray_path,"/usr/local/lib/yjunit-agent/xray");
    }
    #[test]
    fn canonical_and_custom_paths_are_never_overridden() {
        let mut c=old_config();resolve(&mut c,|_|true);assert_eq!(c.xray_path,astriva_protocol::default_xray_path());
        c.xray_path="/opt/custom/xray".into();resolve(&mut c,|p|p.starts_with("/usr/local/lib/yjunit-agent/"));assert_eq!(c.xray_path,"/opt/custom/xray");
        let mut c=old_config();c.core_path="/usr/local/lib/astriva-agent/sing-box".into();resolve(&mut c,|p|p.starts_with("/usr/local/lib/yjunit-agent/"));assert_eq!(c.xray_path,astriva_protocol::default_xray_path());
    }
}
