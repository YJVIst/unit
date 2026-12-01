use crate::{
    Api, App, bad,
    network::{NodeInput, NodeRow, ss_user_key},
    secrets,
};
use serde_json::{Value, json};
use astriva_protocol::nodes as schema;

pub fn decrypt(s: &App, protocol: &str, options: &Value) -> Api<Value> {
    let mut v = options.clone();
    for f in schema::fields(protocol).filter(|f| f["secret"] == true) {
        let key = f["key"].as_str().unwrap();
        if let Some(raw) = v[key].as_str().filter(|s| !s.is_empty()) {
            v[key] = json!(secrets::open(s, raw)?);
        }
    }
    Ok(v)
}
pub fn redact(protocol: &str, options: &mut Value) {
    for f in schema::fields(protocol).filter(|f| f["secret"] == true) {
        let key = f["key"].as_str().unwrap();
        if options.get(key).is_some() {
            options[key] = json!("");
        }
    }
}
pub async fn prepare(s: &App, b: &mut NodeInput, old: Option<&NodeRow>) -> Api<()> {
    if !schema::supported(&b.protocol) {
        return Err(bad("节点协议无效"));
    }
    if b.protocol == "naive" && b.insecure {
        return Err(bad("Naive 客户端要求验证证书，请关闭允许不安全连接"));
    }
    if !b.protocol_options.is_object() {
        return Err(bad("协议配置必须为对象"));
    }
    let previous = old
        .map(|n| decrypt(s, &n.protocol, &n.protocol_options))
        .transpose()?;
    for f in schema::fields(&b.protocol).filter(|f| f["secret"] == true) {
        let key = f["key"].as_str().unwrap();
        if b.protocol_options[key].as_str().unwrap_or("").is_empty()
            && let Some(raw) = previous.as_ref().and_then(|o| o.get(key))
        {
            b.protocol_options[key] = raw.clone();
        }
    }
    if b.protocol == "snell" && schema::string(&b.protocol_options, "psk").is_empty() {
        b.protocol_options["psk"] = json!(crate::auth::random_token());
    }
    if b.protocol == "shadowtls" {
        let changed = old.is_none_or(|n| {
            schema::string(&n.protocol_options, "inner_method")
                != schema::string(&b.protocol_options, "inner_method")
        });
        if changed || schema::string(&b.protocol_options, "inner_key").is_empty() {
            b.protocol_options["inner_key"] = json!(ss_user_key(
                &crate::auth::random_token(),
                &schema::string(&b.protocol_options, "inner_method")
            ));
        }
    }
    if b.protocol == "vless" && schema::string(&b.protocol_options, "vless_auth") != "none" {
        let kind = schema::string(&b.protocol_options, "vless_auth");
        if !["x25519", "mlkem768"].contains(&kind.as_str()) {
            return Err(bad("VLESS Encryption 密钥类型无效"));
        }
        let changed = previous
            .as_ref()
            .is_some_and(|v| schema::string(v, "vless_auth") != kind);
        let private = if changed {
            String::new()
        } else {
            schema::string(&b.protocol_options, "vless_private")
        };
        let pair = tokio::task::spawn_blocking(move || encryption_keypair(&kind, &private))
            .await
            .map_err(|_| bad("密钥处理失败"))??;
        b.protocol_options["vless_private"] = json!(pair.0);
        b.protocol_options["vless_public"] = json!(pair.1);
    }
    if b.cert_mode == "reality" {
        let private = schema::string(&b.protocol_options, "reality_private_key");
        let (private, public) =
            tokio::task::spawn_blocking(move || crate::certificates::reality_keypair(&private))
                .await
                .map_err(|_| bad("REALITY 密钥处理失败"))?
                .map_err(|_| bad("REALITY 私钥无效"))?;
        b.protocol_options["reality_private_key"] = json!(private);
        b.protocol_options["reality_public_key"] = json!(public);
        if schema::string(&b.protocol_options, "reality_short_id").is_empty() {
            b.protocol_options["reality_short_id"] = json!(hex::encode(rand::random::<[u8; 8]>()));
        }
        if !crate::certificates::host(&b.sni) {
            return Err(bad("请填写 REALITY SNI"));
        }
        b.insecure = false;
    }
    schema::validate(&b.protocol, &b.protocol_options, &b.cert_mode).map_err(|e| bad(&e))?;
    if !b.ss_method.is_empty()
        || b.ss_obfs != "none"
        || !b.ss_host.is_empty()
        || !b.padding.is_empty()
    {
        return Err(bad("新协议不能包含其他协议的专用配置"));
    }
    if ["self_signed", "uploaded", "acme"].contains(&b.cert_mode.as_str()) {
        if !crate::certificates::host(&b.cert_domain) || !crate::certificates::host(&b.sni) {
            return Err(bad("请填写有效 SNI 与证书域名"));
        }
        if !b.insecure && b.cert_mode != "uploaded" && b.sni != b.cert_domain {
            return Err(bad("SNI 必须与证书域名一致"));
        }
        if !b.acme_email.is_empty() {
            crate::auth::email(&b.acme_email)?;
        }
        if b.cert_mode == "acme"
            && (b.cert_domain.parse::<std::net::IpAddr>().is_ok() || b.port == 80)
        {
            return Err(bad("ACME 需要域名且验证端口 80 不能作为节点端口"));
        }
    } else {
        if b.cert_mode == "none" {
            b.sni.clear();
            b.insecure = false;
        }
        b.cert_domain.clear();
        b.acme_email.clear();
        b.certificate.clear();
        b.private_key.clear();
    }
    for f in schema::fields(&b.protocol).filter(|f| f["secret"] == true) {
        let key = f["key"].as_str().unwrap();
        if let Some(raw) = b.protocol_options[key].as_str().filter(|s| !s.is_empty()) {
            b.protocol_options[key] = json!(secrets::seal(s, raw)?);
        }
    }
    Ok(())
}

fn encryption_keypair(kind: &str, private: &str) -> Api<(String, String)> {
    if kind == "x25519" {
        return crate::certificates::reality_keypair(private)
            .map_err(|_| bad("VLESS Encryption 私钥无效"));
    }
    if kind != "mlkem768" {
        return Err(bad("VLESS Encryption 密钥类型无效"));
    }
    use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
    use ml_kem::{DecapsulationKey, KeyExport, MlKem768, Seed};
    use rand::RngCore;
    let raw = zeroize::Zeroizing::new(if private.is_empty() {
        let mut v = vec![0u8; 64];
        rand::rngs::OsRng.fill_bytes(&mut v);
        v
    } else {
        URL_SAFE_NO_PAD
            .decode(private)
            .map_err(|_| bad("VLESS Encryption 私钥无效"))?
    });
    let seed =
        Seed::try_from(raw.as_slice()).map_err(|_| bad("VLESS Encryption 私钥需要 64 字节"))?;
    let key = DecapsulationKey::<MlKem768>::from_seed(seed);
    Ok((
        URL_SAFE_NO_PAD.encode(raw.as_slice()),
        URL_SAFE_NO_PAD.encode(key.encapsulation_key().to_bytes()),
    ))
}

#[cfg(test)]
mod encryption_tests {
    use super::*;
    use sha2::{Digest, Sha256};
    #[test]
    fn agrees_with_xray_key_vectors() {
        let pair =
            encryption_keypair("x25519", "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8").unwrap();
        assert_eq!(pair.0, "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8");
        assert_eq!(
            hex::encode(Sha256::digest(pair.1.as_bytes())),
            "fd30c34c42e26b3c85a6054c5f9915e29bc0023d006b2fa9c32ba694d5121435"
        );
        let pair=encryption_keypair("mlkem768","AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8gISIjJCUmJygpKissLS4vMDEyMzQ1Njc4OTo7PD0-Pw").unwrap();
        assert_eq!(
            pair.0,
            "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8gISIjJCUmJygpKissLS4vMDEyMzQ1Njc4OTo7PD0-Pw"
        );
        assert_eq!(
            hex::encode(Sha256::digest(pair.1.as_bytes())),
            "4a129442ff00a7dfbcd1eefc4675e6d1b3921f25d971ef2f8499f6f6883d7175"
        );
    }
    #[test]
    fn fresh_keys_roundtrip_and_reject_invalid_seeds() {
        for kind in ["x25519", "mlkem768"] {
            let first = encryption_keypair(kind, "").unwrap();
            let second = encryption_keypair(kind, "").unwrap();
            assert_ne!(first, second);
            assert_eq!(encryption_keypair(kind, &first.0).unwrap(), first);
            assert!(encryption_keypair(kind, "invalid!").is_err());
            assert!(encryption_keypair(kind, "AAAA").is_err());
        }
    }
}
