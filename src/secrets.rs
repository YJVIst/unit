use crate::{Api, App, Error};
use aes_gcm::{Aes256Gcm, KeyInit, Nonce, aead::Aead};
use axum::http::StatusCode;
use rand::{RngCore, rngs::OsRng};
use sha2::{Digest, Sha256};
pub fn digest(value: &str) -> Vec<u8> {
    Sha256::digest(value.as_bytes()).to_vec()
}
pub fn seal(s: &App, value: &str) -> Api<String> {
    let mut nonce = [0u8; 12];
    OsRng.fill_bytes(&mut nonce);
    let cipher = Aes256Gcm::new_from_slice(&s.data_key).expect("key length");
    let result = cipher
        .encrypt(Nonce::from_slice(&nonce), value.as_bytes())
        .map_err(|_| failure())?;
    Ok(format!("v1:{}:{}", hex::encode(nonce), hex::encode(result)))
}
pub fn open(s: &App, value: &str) -> Api<String> {
    let parts: Vec<_> = value.split(':').collect();
    if parts.len() != 3 || parts[0] != "v1" {
        return Err(failure());
    }
    let nonce = hex::decode(parts[1]).map_err(|_| failure())?;
    if nonce.len() != 12 {
        return Err(failure());
    }
    let bytes = hex::decode(parts[2]).map_err(|_| failure())?;
    let cipher = Aes256Gcm::new_from_slice(&s.data_key).expect("key length");
    let result = cipher
        .decrypt(Nonce::from_slice(&nonce), bytes.as_ref())
        .map_err(|_| failure())?;
    String::from_utf8(result).map_err(|_| failure())
}
fn failure() -> Error {
    Error(
        StatusCode::INTERNAL_SERVER_ERROR,
        "密钥读取失败，请检查主控加密密钥".into(),
    )
}
