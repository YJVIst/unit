use crate::{Api, App, Error, auth, bad};
use axum::{
    Json,
    extract::{FromRequest, Path, Request, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use image::{
    DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits, Rgb, RgbImage,
    codecs::jpeg::JpegEncoder,
};
use serde::de::DeserializeOwned;
use sqlx::{Postgres, Transaction};
use std::io::Cursor;
use tokio::sync::Semaphore;

const MAX_BYTES: usize = 2 * 1024 * 1024;
const MAX_DIMENSION: u32 = 6000;
const MAX_PIXELS: u64 = 12_000_000;
const MAX_ENCODED: usize = MAX_BYTES.div_ceil(3) * 4;
pub const BODY_LIMIT: usize = MAX_ENCODED + 64 * 1024;
static DECODERS: Semaphore = Semaphore::const_new(2);

// Read the potentially large JSON payload only after the caller has authenticated.
pub async fn input<T: DeserializeOwned>(request: Request, s: &App) -> Api<T> {
    Json::<T>::from_request(request, s)
        .await
        .map(|Json(value)| value)
        .map_err(|err| Error(err.status(), "工单数据格式错误或超过大小限制".into()))
}

pub async fn check_rate(s: &App, user_id: i64, role: &str) -> Api<()> {
    let limit = if role == "user" { 24 } else { 120 };
    auth::rate(s, "ticket-image", &user_id.to_string(), 86400, limit).await
}

// For extended WebP, validate the individual still frame as well as the canvas
// before invoking the decoder. Metadata lengths must also fit the actual input.
fn check_webp(bytes: &[u8]) -> Api<()> {
    let invalid = || bad("请上传有效的静态 WebP 图片");
    if bytes.len() < 12
        || u32::from_le_bytes(bytes[4..8].try_into().unwrap()) as usize != bytes.len() - 8
    {
        return Err(invalid());
    }
    let mut chunks = &bytes[12..];
    let mut frames = 0;
    while !chunks.is_empty() {
        let header = chunks.get(..8).ok_or_else(invalid)?;
        let len = u32::from_le_bytes(header[4..8].try_into().unwrap()) as usize;
        let data = chunks[8..].get(..len).ok_or_else(invalid)?;
        match &header[..4] {
            b"ANIM" | b"ANMF" => return Err(invalid()),
            b"VP8 " => {
                let size = data.get(6..10).ok_or_else(invalid)?;
                let width = u32::from(u16::from_le_bytes([size[0], size[1]]) & 0x3fff);
                let height = u32::from(u16::from_le_bytes([size[2], size[3]]) & 0x3fff);
                check_dimensions(width, height)?;
                frames += 1;
            }
            b"VP8L" => {
                let bits =
                    u32::from_le_bytes(data.get(1..5).ok_or_else(invalid)?.try_into().unwrap());
                check_dimensions((bits & 0x3fff) + 1, ((bits >> 14) & 0x3fff) + 1)?;
                frames += 1;
            }
            _ => {}
        }
        chunks = chunks[8..].get(len + len % 2..).ok_or_else(invalid)?;
    }
    if frames != 1 {
        return Err(invalid());
    }
    Ok(())
}

fn check_dimensions(width: u32, height: u32) -> Api<()> {
    if width == 0
        || height == 0
        || width.max(height) > MAX_DIMENSION
        || u64::from(width) * u64::from(height) > MAX_PIXELS
    {
        return Err(bad("工单图片最长边为 6000 像素，最多 1200 万像素"));
    }
    Ok(())
}

fn normalize(encoded: String) -> Api<Vec<u8>> {
    if encoded.len() > MAX_ENCODED {
        return Err(bad("每张工单图片最大为 2 MiB"));
    }
    let bytes = STANDARD.decode(encoded).map_err(|_| bad("图片数据无效"))?;
    if bytes.len() > MAX_BYTES {
        return Err(bad("每张工单图片最大为 2 MiB"));
    }
    let format = image::guess_format(&bytes).ok();
    let Some(format @ (ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::WebP)) = format else {
        return Err(bad("工单图片仅支持 PNG、JPEG 和 WebP"));
    };
    if format == ImageFormat::WebP {
        check_webp(&bytes)?;
    }
    let invalid = |_| bad("工单图片损坏或超出尺寸限制");
    let mut reader = ImageReader::with_format(Cursor::new(bytes), format);
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_DIMENSION);
    limits.max_image_height = Some(MAX_DIMENSION);
    limits.max_alloc = Some(128 * 1024 * 1024);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().map_err(invalid)?;
    let (w, h) = decoder.dimensions();
    check_dimensions(w, h)?;
    let orientation = decoder.orientation().map_err(invalid)?;
    let mut pixels = DynamicImage::from_decoder(decoder).map_err(invalid)?;
    pixels.apply_orientation(orientation);
    if pixels.width().max(pixels.height()) > 2400 {
        pixels = pixels.thumbnail(2400, 2400);
    }
    let rgb = if pixels.color().has_alpha() {
        let rgba = pixels.into_rgba8();
        RgbImage::from_fn(rgba.width(), rgba.height(), |x, y| {
            let [r, g, b, a] = rgba.get_pixel(x, y).0;
            let over_white =
                |v: u8| 255 - (((255 - u16::from(v)) * u16::from(a) + 127) / 255) as u8;
            Rgb([over_white(r), over_white(g), over_white(b)])
        })
    } else {
        pixels.into_rgb8()
    };
    let mut jpeg = Vec::new();
    JpegEncoder::new_with_quality(&mut jpeg, 85)
        .encode_image(&rgb)
        .map_err(invalid)?;
    if jpeg.len() > MAX_BYTES {
        let smaller = DynamicImage::ImageRgb8(rgb).thumbnail(1440, 1440);
        jpeg.clear();
        JpegEncoder::new_with_quality(&mut jpeg, 76)
            .encode_image(&smaller)
            .map_err(invalid)?;
        if jpeg.len() > MAX_BYTES {
            return Err(bad("转换后图片超过 2 MiB，请缩小图片后重试"));
        }
    }
    Ok(jpeg)
}

// Both reply handlers hold the ticket row lock. Checking the count under this
// lock also bounds parallel uploads to a single conversation.
pub async fn store(
    tx: &mut Transaction<'_, Postgres>,
    ticket_id: i64,
    message_id: i64,
    image: Option<String>,
) -> Api<()> {
    let Some(encoded) = image else { return Ok(()) };
    let count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM ticket_images i JOIN ticket_messages m ON m.id=i.message_id WHERE m.ticket_id=$1",
    )
    .bind(ticket_id)
    .fetch_one(&mut **tx)
    .await?;
    if count >= 20 {
        return Err(bad("每个工单最多保存 20 张图片"));
    }
    let slot = DECODERS.try_acquire().map_err(|_| {
        Error(
            StatusCode::TOO_MANY_REQUESTS,
            "图片处理繁忙，请稍后重试".into(),
        )
    })?;
    let content = tokio::task::spawn_blocking(move || {
        let _slot = slot;
        normalize(encoded)
    })
    .await
    .map_err(|_| Error(StatusCode::INTERNAL_SERVER_ERROR, "图片处理失败".into()))??;
    sqlx::query("INSERT INTO ticket_images(message_id,content) VALUES($1,$2)")
        .bind(message_id)
        .bind(content)
        .execute(&mut **tx)
        .await?;
    Ok(())
}

pub async fn get(
    State(s): State<App>,
    h: HeaderMap,
    Path((ticket_id, message_id)): Path<(i64, i64)>,
) -> Api<Response> {
    let a = auth::require(&s, &h, false).await?;
    let content: Vec<u8> = sqlx::query_scalar(&format!(
        "SELECT i.content FROM ticket_images i JOIN ticket_messages m ON m.id=i.message_id
         JOIN tickets t ON t.id=m.ticket_id JOIN users u ON u.id=t.user_id
         JOIN users viewer ON viewer.id=$3 AND viewer.enabled AND viewer.deleted_at IS NULL
         WHERE t.id=$1 AND m.id=$2 AND (t.user_id=viewer.id OR viewer.role='admin' OR (viewer.role='support' AND {}))",
        crate::support::CUSTOMER_TICKET
    ))
    .bind(ticket_id)
    .bind(message_id)
    .bind(a.user.id)
    .fetch_optional(&s.db)
    .await?
    .ok_or_else(|| Error(StatusCode::NOT_FOUND, "图片不存在".into()))?;
    Ok((
        [
            ("content-type", "image/jpeg"),
            (
                "content-disposition",
                "inline; filename=\"ticket-image.jpg\"",
            ),
            ("cross-origin-resource-policy", "same-origin"),
        ],
        content,
    )
        .into_response())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn supported_images_are_serialized_as_new_jpegs() {
        let source = DynamicImage::ImageRgb8(RgbImage::from_pixel(8, 6, Rgb([73, 112, 153])));
        for format in [ImageFormat::Png, ImageFormat::Jpeg, ImageFormat::WebP] {
            let mut stream = Cursor::new(Vec::new());
            source.write_to(&mut stream, format).unwrap();
            let mut bytes = stream.into_inner();
            if format == ImageFormat::Png {
                bytes.extend_from_slice(b"attachment-test-private-metadata");
            }
            let clean = normalize(STANDARD.encode(bytes)).unwrap();
            assert_eq!(image::guess_format(&clean).unwrap(), ImageFormat::Jpeg);
            assert!(!clean.windows(16).any(|v| v == b"attachment-test-"));
            let decoded = image::load_from_memory(&clean).unwrap();
            assert_eq!((decoded.width(), decoded.height()), (8, 6));
        }
    }

    #[test]
    fn photo_dimensions_and_input_limits_are_enforced() {
        assert!(check_dimensions(3000, 4000).is_ok());
        assert!(check_dimensions(3500, 4000).is_err());
        assert!(check_dimensions(6001, 1).is_err());
        assert!(normalize("a".repeat(MAX_ENCODED + 1)).is_err());
        assert!(normalize(STANDARD.encode(b"not an image")).is_err());
    }
}
