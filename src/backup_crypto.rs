//! Chunked authenticated backups: Argon2id-derived key, AES-256-GCM per chunk,
//! authenticated sequence numbers and a mandatory final empty record.
use aes_gcm::{
    Aes256Gcm, KeyInit, Nonce,
    aead::{Aead, Payload},
};
use anyhow::{Context, Result, ensure};
use argon2::Argon2;
use rand::RngCore;
use std::{
    fs::{File, OpenOptions},
    io::{Read, Write},
    os::unix::fs::OpenOptionsExt,
    path::Path,
};
const MAGIC: &[u8; 8] = b"YJBACK01";
const CHUNK: usize = 1024 * 1024;
pub fn run(input: &Path, output: &Path, decrypt: bool) -> Result<()> {
    let mut pass = String::new();
    std::io::stdin().take(1024).read_to_string(&mut pass)?;
    let pass = pass.trim_end_matches(['\r', '\n']);
    ensure!((12..=128).contains(&pass.len()), "备份密码须为 12–128 字节");
    let mut src = File::open(input)?;
    let mut dst = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(output)?;
    let result = (|| -> Result<()> {
        let mut header = [0u8; 32];
        if decrypt {
            src.read_exact(&mut header)?;
            ensure!(&header[..8] == MAGIC, "不是 Astriva 加密备份");
        } else {
            header[..8].copy_from_slice(MAGIC);
            rand::rngs::OsRng.fill_bytes(&mut header[8..]);
            dst.write_all(&header)?;
        }
        let mut key = [0u8; 32];
        Argon2::default()
            .hash_password_into(pass.as_bytes(), &header[8..24], &mut key)
            .map_err(|_| anyhow::anyhow!("备份密钥派生失败"))?;
        let cipher = Aes256Gcm::new_from_slice(&key).unwrap();
        for index in 0..u32::MAX {
            let mut nonce = [0u8; 12];
            nonce[..8].copy_from_slice(&header[24..]);
            nonce[8..].copy_from_slice(&index.to_be_bytes());
            let mut aad = header.to_vec();
            aad.extend(index.to_be_bytes());
            if decrypt {
                let mut size = [0u8; 4];
                src.read_exact(&mut size).context("备份被截断")?;
                let size = u32::from_be_bytes(size) as usize;
                ensure!((16..=CHUNK + 16).contains(&size), "备份分块长度无效");
                let mut bytes = vec![0; size];
                src.read_exact(&mut bytes)?;
                let plain = cipher
                    .decrypt(
                        Nonce::from_slice(&nonce),
                        Payload {
                            msg: &bytes,
                            aad: &aad,
                        },
                    )
                    .map_err(|_| anyhow::anyhow!("备份密码错误或文件已损坏"))?;
                if plain.is_empty() {
                    let mut extra = [0];
                    ensure!(src.read(&mut extra)? == 0, "备份包含多余内容");
                    dst.sync_all()?;
                    return Ok(());
                }
                dst.write_all(&plain)?;
            } else {
                let mut bytes = vec![0; CHUNK];
                let mut n = 0;
                while n < CHUNK {
                    let got = src.read(&mut bytes[n..])?;
                    if got == 0 {
                        break;
                    }
                    n += got;
                }
                let encrypted = cipher
                    .encrypt(
                        Nonce::from_slice(&nonce),
                        Payload {
                            msg: &bytes[..n],
                            aad: &aad,
                        },
                    )
                    .map_err(|_| anyhow::anyhow!("备份加密失败"))?;
                dst.write_all(&(encrypted.len() as u32).to_be_bytes())?;
                dst.write_all(&encrypted)?;
                if n == 0 {
                    dst.sync_all()?;
                    return Ok(());
                }
            }
        }
        anyhow::bail!("备份超过最大大小")
    })();
    if result.is_err() {
        drop(dst);
        let _ = std::fs::remove_file(output);
    }
    result
}
