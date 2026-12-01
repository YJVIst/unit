use crate::{Api, App, auth, bad, client_ip, secrets, security};
use axum::{
    Json,
    extract::{ConnectInfo, Query, State},
    http::HeaderMap,
};
use base64::Engine;
use rand::{Rng, rngs::OsRng};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::Row;
use std::net::SocketAddr;

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Proof {
    pub id: String,
    pub answer: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Challenge {
    action: String,
    previous: Option<uuid::Uuid>,
}
const INVALID: &str = "图形验证码错误或已过期，请刷新后重试";
const WIDTH: usize = 224;
const HEIGHT: usize = 72;
// Original 5x7 digit bitmaps. The response contains only raster pixels, never text metadata.
const DIGITS: [[u8; 7]; 10] = [
    [14, 17, 19, 21, 25, 17, 14],
    [4, 12, 4, 4, 4, 4, 14],
    [14, 17, 1, 2, 4, 8, 31],
    [30, 1, 1, 14, 1, 1, 30],
    [2, 6, 10, 18, 31, 2, 2],
    [31, 16, 16, 30, 1, 1, 30],
    [14, 16, 16, 30, 17, 17, 14],
    [31, 1, 2, 4, 8, 8, 8],
    [14, 17, 17, 14, 17, 17, 14],
    [14, 17, 17, 15, 1, 1, 14],
];
fn draw() -> anyhow::Result<(String, Vec<u8>)> {
    let mut rng = OsRng;
    let answer: String = (0..6)
        .map(|_| char::from(b'0' + rng.gen_range(0..10)))
        .collect();
    let mut pixels = vec![248u8; WIDTH * HEIGHT * 3];
    let mut pixel = |x: i32, y: i32, color: [u8; 3]| {
        if (0..WIDTH as i32).contains(&x) && (0..HEIGHT as i32).contains(&y) {
            let i = (y as usize * WIDTH + x as usize) * 3;
            pixels[i..i + 3].copy_from_slice(&color);
        }
    };
    for _ in 0..5 {
        let y = rng.gen_range(6.0f32..66.0);
        let phase = rng.gen_range(0.0f32..6.0);
        for x in 0..WIDTH as i32 {
            pixel(
                x,
                (y + (x as f32 / 19.0 + phase).sin() * 6.0) as i32,
                [181, 195, 213],
            );
        }
    }
    for (i, digit) in answer.bytes().enumerate() {
        let left = 12 + i as i32 * 34 + rng.gen_range(-2..3);
        let top = rng.gen_range(17..26);
        let slope = rng.gen_range(-0.12f32..0.13);
        let color = [
            rng.gen_range(20..65),
            rng.gen_range(40..85),
            rng.gen_range(85..135),
        ];
        for (row, bits) in DIGITS[(digit - b'0') as usize].iter().enumerate() {
            for col in 0..5 {
                if bits & (1 << (4 - col)) == 0 {
                    continue;
                }
                for dy in 0..4 {
                    for dx in 0..4 {
                        let y = row as i32 * 4 + dy;
                        pixel(
                            left + col * 4 + dx + (y as f32 * slope) as i32,
                            top + y,
                            color,
                        );
                    }
                }
            }
        }
    }
    for _ in 0..110 {
        pixel(
            rng.gen_range(0..WIDTH as i32),
            rng.gen_range(0..HEIGHT as i32),
            [140, 160, 184],
        );
    }
    let mut output = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut output, WIDTH as u32, HEIGHT as u32);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.write_header()?.write_image_data(&pixels)?;
    }
    Ok((answer, output))
}
pub async fn issue(
    State(s): State<App>,
    h: HeaderMap,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    Query(q): Query<Challenge>,
) -> Api<Json<Value>> {
    if !["login", "register", "password_reset"].contains(&q.action.as_str()) {
        return Err(bad("验证码用途无效"));
    }
    let ip = client_ip(&s, &h, peer);
    auth::rate(&s, "image-captcha-ip", &ip, 60, 30).await?;
    auth::rate(&s, "image-captcha-global", "all", 60, 600).await?;
    let row = sqlx::query("SELECT config,version FROM security_settings")
        .fetch_one(&s.db)
        .await?;
    let c: security::Config =
        serde_json::from_value(row.get("config")).map_err(|_| bad("安全配置无法读取"))?;
    if !c.image_captcha_enabled {
        return Err(bad("图形验证码未启用"));
    }
    let (answer, png) = tokio::task::spawn_blocking(draw)
        .await
        .map_err(|_| bad("验证码生成失败"))?
        .map_err(|_| bad("验证码生成失败"))?;
    let id = uuid::Uuid::new_v4();
    let hash = security::code_hash(&s, &format!("image:{id}"), &answer);
    let mut tx = s.db.begin().await?;
    if let Some(previous) = q.previous {
        sqlx::query("DELETE FROM image_captchas WHERE id=$1 AND ip_hash=$2 AND action=$3")
            .bind(previous)
            .bind(secrets::digest(&ip))
            .bind(&q.action)
            .execute(&mut *tx)
            .await?;
    }
    sqlx::query("INSERT INTO image_captchas(id,answer_hash,ip_hash,action,config_version) VALUES($1,$2,$3,$4,$5)")
        .bind(id).bind(hash).bind(secrets::digest(&ip)).bind(q.action).bind(row.get::<i64,_>("version")).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(Json(
        json!({"id":id,"image":format!("data:image/png;base64,{}",base64::engine::general_purpose::STANDARD.encode(png)),"expires_in":120}),
    ))
}
pub async fn verify(
    s: &App,
    c: &security::Config,
    proof: &Proof,
    ip: &str,
    action: &str,
) -> Api<()> {
    if !c.image_captcha_enabled {
        return Ok(());
    }
    let id = uuid::Uuid::parse_str(&proof.id).map_err(|_| bad("请填写图形验证码"))?;
    // Consume atomically even when the answer is wrong; two parallel submissions cannot both pass.
    let stored: Option<Vec<u8>> = sqlx::query_scalar("DELETE FROM image_captchas WHERE id=$1 AND ip_hash=$2 AND action=$3 AND expires_at>now() AND config_version=(SELECT version FROM security_settings) RETURNING answer_hash")
        .bind(id).bind(secrets::digest(ip)).bind(action).fetch_optional(&s.db).await?;
    let Some(stored) = stored else {
        return Err(bad(INVALID));
    };
    let answer = proof.answer.trim();
    if answer.len() != 6 || !answer.bytes().all(|v| v.is_ascii_digit()) {
        return Err(bad(INVALID));
    }
    let hash = security::code_hash(s, &format!("image:{id}"), answer);
    if stored
        .iter()
        .zip(hash.iter())
        .fold(0u8, |v, (a, b)| v | (a ^ b))
        != 0
    {
        return Err(bad(INVALID));
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    #[test]
    fn raster_has_no_answer_metadata() {
        let (answer, image) = super::draw().unwrap();
        assert_eq!(answer.len(), 6);
        assert!(answer.bytes().all(|v| v.is_ascii_digit()));
        assert_eq!(&image[..8], b"\x89PNG\r\n\x1a\n");
        let decoder = png::Decoder::new(std::io::Cursor::new(image));
        let reader = decoder.read_info().unwrap();
        assert_eq!((reader.info().width, reader.info().height), (224, 72));
        assert!(reader.info().uncompressed_latin1_text.is_empty());
        assert!(reader.info().compressed_latin1_text.is_empty());
        assert!(reader.info().utf8_text.is_empty());
    }
}
