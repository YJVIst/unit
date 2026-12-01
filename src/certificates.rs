use anyhow::{Result, ensure};
use sha2::{Digest, Sha256};
use std::{
    io::Write,
    process::{Command, Stdio},
};
pub fn host(v: &str) -> bool {
    if v.parse::<std::net::IpAddr>().is_ok() {
        return true;
    }
    !v.is_empty()
        && v.len() <= 253
        && v.split('.').all(|l| {
            !l.is_empty()
                && l.len() <= 63
                && !l.starts_with('-')
                && !l.ends_with('-')
                && l.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
        })
}
fn run(args: &[&str], input: &[u8]) -> Result<Vec<u8>> {
    let mut p = Command::new("openssl")
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    p.stdin.take().unwrap().write_all(input)?;
    let out = p.wait_with_output()?;
    ensure!(
        out.status.success(),
        "证书无效、过期、私钥不匹配或证书域名不匹配"
    );
    Ok(out.stdout)
}
pub fn reality_keypair(private: &str) -> Result<(String, String)> {
    use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
    // RFC 8410 X25519 PKCS#8 and SubjectPublicKeyInfo headers. Validate complete
    // DER shape rather than slicing arbitrary openssl output.
    const PKCS8: &[u8] = &[
        0x30, 0x2e, 0x02, 0x01, 0x00, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x6e, 0x04, 0x22, 0x04,
        0x20,
    ];
    const SPKI: &[u8] = &[
        0x30, 0x2a, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x6e, 0x03, 0x21, 0x00,
    ];
    let raw = if private.is_empty() {
        rand::random::<[u8; 32]>().to_vec()
    } else {
        URL_SAFE_NO_PAD.decode(private)?
    };
    ensure!(raw.len() == 32, "invalid X25519 private key");
    let der = [PKCS8, raw.as_slice()].concat();
    let public = run(
        &["pkey", "-inform", "DER", "-pubout", "-outform", "DER"],
        &der,
    )?;
    ensure!(
        public.len() == SPKI.len() + 32 && public.starts_with(SPKI),
        "invalid X25519 public key"
    );
    Ok((
        URL_SAFE_NO_PAD.encode(raw),
        URL_SAFE_NO_PAD.encode(&public[SPKI.len()..]),
    ))
}
pub fn validate(cert: &str, key: &str, domain: &str) -> Result<String> {
    ensure!(cert.len() <= 65536 && key.len() <= 32768, "证书文件过大");
    run(&["x509", "-noout", "-checkend", "0"], cert.as_bytes())?;
    let flag = if domain.parse::<std::net::IpAddr>().is_ok() {
        "-checkip"
    } else {
        "-checkhost"
    };
    run(&["x509", "-noout", flag, domain], cert.as_bytes())?;
    let pubkey = run(&["x509", "-pubkey", "-noout"], cert.as_bytes())?;
    let certpub = run(&["pkey", "-pubin", "-outform", "DER"], &pubkey)?;
    let keypub = run(
        &["pkey", "-pubout", "-outform", "DER", "-passin", "pass:"],
        key.as_bytes(),
    )?;
    ensure!(certpub == keypub, "证书与私钥不匹配");
    Ok(hex::encode(Sha256::digest(run(
        &["x509", "-outform", "DER"],
        cert.as_bytes(),
    )?)))
}
pub fn generate(domain: &str) -> Result<(String, String, String)> {
    generate_days(domain, 365)
}
pub fn generate_days(domain: &str, days: u16) -> Result<(String, String, String)> {
    ensure!(host(domain), "证书域名无效");
    let dir = tempfile::tempdir()?;
    let cert = dir.path().join("cert.pem");
    let key = dir.path().join("key.pem");
    let san = format!(
        "subjectAltName={}:{}",
        if domain.parse::<std::net::IpAddr>().is_ok() {
            "IP"
        } else {
            "DNS"
        },
        domain
    );
    let out = Command::new("openssl")
        .args([
            "req",
            "-x509",
            "-newkey",
            "ec",
            "-pkeyopt",
            "ec_paramgen_curve:P-256",
            "-nodes",
            "-days",
            &days.to_string(),
            "-subj",
            &format!("/CN={domain}"),
            "-addext",
            &san,
            "-keyout",
        ])
        .arg(&key)
        .arg("-out")
        .arg(&cert)
        .output()?;
    ensure!(out.status.success(), "自签证书生成失败");
    let cert = std::fs::read_to_string(cert)?;
    let key = std::fs::read_to_string(key)?;
    let fingerprint = validate(&cert, &key, domain)?;
    Ok((cert, key, fingerprint))
}
pub fn padding(lines: &[String]) -> bool {
    if lines.is_empty() {
        return true;
    }
    if lines.len() > 258 || lines.iter().any(|s| s.len() > 1024) {
        return false;
    }
    let Some(stop) = lines
        .first()
        .and_then(|s| s.strip_prefix("stop="))
        .and_then(|s| s.parse::<u32>().ok())
        .filter(|s| *s <= 256)
    else {
        return false;
    };
    let mut seen = std::collections::HashSet::new();
    lines[1..].iter().all(|line| {
        let Some((n, spec)) = line.split_once('=') else {
            return false;
        };
        let Ok(n) = n.parse::<u32>() else {
            return false;
        };
        if n >= stop || !seen.insert(n) {
            return false;
        }
        let values: Vec<_> = spec.split(',').collect();
        values.len() <= 32
            && values.iter().all(|v| {
                if *v == "c" {
                    return true;
                }
                let Some((a, b)) = v.split_once('-') else {
                    return false;
                };
                matches!((a.parse::<u32>(),b.parse::<u32>()),(Ok(a),Ok(b)) if a>0&&a<=b&&b<=65535)
            })
    })
}
