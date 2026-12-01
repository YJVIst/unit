use anyhow::{Result, ensure};
use serde_json::{Value, json};
use std::path::Path;
use astriva_protocol::{Node, nodes as schema};

pub fn inbounds(
    n: &Node,
    generation: &Path,
    domains: &mut Vec<String>,
    email: &mut String,
) -> Result<Vec<Value>> {
    schema::validate(&n.protocol, &n.protocol_options, &n.cert_mode).map_err(anyhow::Error::msg)?;
    // Several upstream protocols interpret zero users as no authentication.
    // An unauthorized node has no listener; the core guard is a second boundary.
    if n.users.is_empty() {
        return Ok(vec![]);
    }
    let o = &n.protocol_options;
    if n.protocol == "shadowtls" {
        let method = schema::string(o, "inner_method");
        ensure!(
            !schema::string(o, "inner_key").is_empty(),
            "missing ShadowTLS inner key"
        );
        let users:Vec<_>=n.users.iter().map(|u|json!({"name":schema::identity(u.grant_id,n.id,n.multiplier_bps),"password":u.password})).collect();
        let inner:Vec<_>=n.users.iter().map(|u|json!({"name":schema::identity(u.grant_id,n.id,n.multiplier_bps),"password":schema::ss_key(&u.password,&method)})).collect();
        return Ok(vec![
            json!({"type":"shadowtls","tag":format!("node-{}-shadowtls",n.id),"listen":"::","listen_port":n.port,"version":3,"users":users,"handshake":{"server":schema::string(o,"handshake_server"),"server_port":schema::number(o,"handshake_port")},"strict_mode":schema::boolean(o,"strict_mode"),"detour":format!("node-{}",n.id)}),
            json!({"type":"shadowsocks","tag":format!("node-{}",n.id),"listen":"127.0.0.1","network":"tcp","method":method,"password":schema::string(o,"inner_key"),"users":inner}),
        ]);
    }
    let tls = match n.cert_mode.as_str() {
        "none" => None,
        "reality" => Some(
            json!({"enabled":true,"server_name":n.server_name,"reality":{"enabled":true,"handshake":{"server":schema::string(o,"reality_server"),"server_port":schema::number(o,"reality_port")},"private_key":schema::string(o,"reality_private_key"),"short_id":[schema::string(o,"reality_short_id")],"max_time_difference":format!("{}s",schema::number(o,"reality_max_time_difference"))}}),
        ),
        "acme" => {
            domains.push(n.cert_domain.clone());
            if email.is_empty() {
                *email = n.acme_email.clone();
            }
            Some(
                json!({"enabled":true,"server_name":n.server_name,"certificate_provider":"managed-acme"}),
            )
        }
        _ => {
            let cert = generation.join(format!("{}.crt", n.id));
            let key = generation.join(format!("{}.key", n.id));
            super::atomic(&cert, n.certificate.as_bytes())?;
            super::atomic(&key, n.private_key.as_bytes())?;
            Some(
                json!({"enabled":true,"server_name":n.server_name,"certificate_path":cert,"key_path":key}),
            )
        }
    };
    Ok(vec![schema::inbound(n, tls).map_err(anyhow::Error::msg)?])
}
