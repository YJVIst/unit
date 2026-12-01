//! Display-only network discovery; fixed HTTPS endpoints, no node credentials.
use serde_json::Value;
use std::{net::IpAddr, time::Duration};
use tokio::io::AsyncReadExt;
use astriva_protocol::{InterfaceAddress, NetworkInventory};
fn usable(ip: &str) -> bool {
    ip.parse::<IpAddr>()
        .is_ok_and(|ip| !ip.is_loopback() && !ip.is_unspecified() && !ip.is_multicast())
}
fn interfaces(value: Value) -> Vec<InterfaceAddress> {
    value
        .as_array()
        .into_iter()
        .flatten()
        .take(64)
        .filter_map(|v| {
            if v["ifname"] == "lo" {
                return None;
            }
            let addresses: Vec<String> = v["addr_info"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|a| a["scope"] == "global")
                .filter_map(|a| a["local"].as_str())
                .filter(|s| usable(s))
                .take(16)
                .map(str::to_owned)
                .collect();
            if addresses.is_empty() {
                None
            } else {
                Some(InterfaceAddress {
                    name: v["ifname"]
                        .as_str()
                        .unwrap_or("")
                        .chars()
                        .take(64)
                        .collect(),
                    addresses,
                })
            }
        })
        .collect()
}
async fn json(client: &reqwest::Client, url: &str) -> Option<Value> {
    let mut response = client.get(url).send().await.ok()?.error_for_status().ok()?;
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.ok()? {
        if bytes.len() + chunk.len() > 32768 {
            return None;
        }
        bytes.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&bytes).ok()
}
pub async fn collect(previous: Option<NetworkInventory>) -> NetworkInventory {
    static PROVIDER_CHECK: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);
    let mut result = previous.unwrap_or_default();
    result.public_detected = false;
    let local = async {
        let mut child = tokio::process::Command::new("ip")
            .args(["-j", "address", "show"])
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .ok()?;
        let mut bytes = Vec::new();
        child
            .stdout
            .take()?
            .take(65537)
            .read_to_end(&mut bytes)
            .await
            .ok()?;
        if bytes.len() > 65536 {
            return None;
        }
        if !child.wait().await.ok()?.success() {
            return None;
        }
        serde_json::from_slice(&bytes).ok()
    };
    if let Ok(Some(value)) = tokio::time::timeout(Duration::from_secs(2), local).await {
        result.interfaces = interfaces(value);
    }
    let Ok(client) = reqwest::Client::builder()
        .timeout(Duration::from_secs(4))
        .connect_timeout(Duration::from_secs(2))
        .redirect(reqwest::redirect::Policy::none())
        .user_agent("Astriva-Agent-Network/1")
        .build()
    else {
        return result;
    };
    // Prefer IPv4 for existing IPv4 connection addresses; IPv6-only hosts
    // still report an egress address through the dual-stack endpoint.
    let public = match json(&client, "https://api.ipify.org?format=json").await {
        Some(value) if value["ip"].as_str().is_some_and(usable) => Some(value),
        _ => json(&client, "https://api64.ipify.org?format=json").await,
    };
    if let Some(ip) = public
        .as_ref()
        .and_then(|v| v["ip"].as_str())
        .filter(|v| usable(v))
    {
        let changed = result.public_ip != ip;
        result.public_ip = ip.to_owned();
        result.public_detected = true;
        result.checked_at = crate::now();
        if changed
            || crate::now() - PROVIDER_CHECK.load(std::sync::atomic::Ordering::Relaxed) >= 3600
        {
            PROVIDER_CHECK.store(crate::now(), std::sync::atomic::Ordering::Relaxed);
            result.provider.clear();
            result.asn = None;
            if let Some(v) = json(&client, &format!("https://ipwho.is/{ip}"))
                .await
                .filter(|v| v["success"] == true && v["ip"] == ip)
            {
                result.provider = v["connection"]["isp"]
                    .as_str()
                    .unwrap_or("")
                    .chars()
                    .filter(|c| !c.is_control())
                    .take(160)
                    .collect();
                result.asn = v["connection"]["asn"]
                    .as_u64()
                    .and_then(|n| n.try_into().ok());
            }
        }
    }
    result
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_interface_addresses() {
        let v = serde_json::json!([{"ifname":"lo","addr_info":[{"local":"127.0.0.1","scope":"host"}]},{"ifname":"eth0","addr_info":[{"local":"192.0.2.1","scope":"global"},{"local":"fe80::1","scope":"link"},{"local":"2001:db8::1","scope":"global"}]}]);
        let r = interfaces(v);
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].addresses.len(), 2);
    }
}
