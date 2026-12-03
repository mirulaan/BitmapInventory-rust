use std::path::Path;

use base64::Engine;
use image::ImageFormat;
use uuid::Uuid;

#[derive(Debug, thiserror::Error)]
pub enum MediaError {
    #[error("The file uploaded must be a valid image (JPEG, PNG, WEBP, or SVG).")]
    InvalidImage,
    #[error("Storage I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("Image processing error: {0}")]
    Image(#[from] image::ImageError),
    #[error("Blocking task error: {0}")]
    Join(#[from] tokio::task::JoinError),
}

fn public_root(base_path: &Path) -> std::path::PathBuf {
    base_path.join("storage/app/public")
}

/// Decode and store a client-side `data:image/...;base64,...` image URL.
pub async fn store_base64_image(
    base_path: &Path,
    data_url: &str,
) -> Result<Option<String>, MediaError> {
    let Some((header, b64)) = data_url.split_once(',') else {
        return Ok(None);
    };
    let lower_header = header.to_ascii_lowercase();
    let ext = if lower_header.starts_with("data:image/jpeg;base64")
        || lower_header.starts_with("data:image/jpg;base64")
    {
        "jpg"
    } else if lower_header.starts_with("data:image/png;base64") {
        "png"
    } else if lower_header.starts_with("data:image/webp;base64") {
        "webp"
    } else if lower_header.starts_with("data:image/svg+xml;base64")
        || lower_header.starts_with("data:image/svg;base64")
    {
        "svg"
    } else {
        return Ok(None);
    };

    let Ok(decoded) = base64::engine::general_purpose::STANDARD.decode(b64.trim()) else {
        return Ok(None);
    };

    let rel_path = format!("products/prod_{}.{ext}", Uuid::new_v4().simple());
    let full_path = public_root(base_path).join(&rel_path);
    if let Some(parent) = full_path.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }
    tokio::fs::write(&full_path, decoded).await?;
    Ok(Some(rel_path))
}

/// Validate, resize (max 1200px, JPEG q=82 on blocking pool), and store multipart image bytes.
pub async fn store_optimized_image(
    base_path: &Path,
    raw_bytes: Vec<u8>,
) -> Result<String, MediaError> {
    // Check for SVG XML payload
    let trimmed = std::str::from_utf8(&raw_bytes).ok().map(str::trim_start);
    if let Some(text) = trimmed
        && (text.starts_with("<svg") || (text.starts_with("<?xml") && text.contains("<svg")))
    {
        let rel_path = format!("products/prod_{}.svg", Uuid::new_v4().simple());
        let full_path = public_root(base_path).join(&rel_path);
        if let Some(parent) = full_path.parent() {
            tokio::fs::create_dir_all(parent).await?;
        }
        tokio::fs::write(&full_path, raw_bytes).await?;
        return Ok(rel_path);
    }

    // Validate raster format by magic bytes
    let format = image::guess_format(&raw_bytes).map_err(|_| MediaError::InvalidImage)?;
    if !matches!(
        format,
        ImageFormat::Jpeg | ImageFormat::Png | ImageFormat::WebP
    ) {
        return Err(MediaError::InvalidImage);
    }

    // CPU-bound resize + JPEG encode on Tokio blocking pool
    let jpeg_bytes = tokio::task::spawn_blocking(move || -> Result<Vec<u8>, image::ImageError> {
        let img = image::load_from_memory(&raw_bytes)?;
        let resized = if img.width() > 1200 || img.height() > 1200 {
            img.resize(1200, 1200, image::imageops::FilterType::Lanczos3)
        } else {
            img
        };

        // Composite alpha onto white background before JPEG encoding
        let rgba = resized.to_rgba8();
        let (w, h) = rgba.dimensions();
        let mut rgb = image::RgbImage::from_pixel(w, h, image::Rgb([255, 255, 255]));
        for (x, y, px) in rgba.enumerate_pixels() {
            let alpha = f32::from(px[3]) / 255.0;
            let inv = 1.0 - alpha;
            let r = (f32::from(px[0]) * alpha + 255.0 * inv).round() as u8;
            let g = (f32::from(px[1]) * alpha + 255.0 * inv).round() as u8;
            let b = (f32::from(px[2]) * alpha + 255.0 * inv).round() as u8;
            rgb.put_pixel(x, y, image::Rgb([r, g, b]));
        }

        let mut out = Vec::new();
        let mut encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 82);
        encoder.encode_image(&rgb)?;
        Ok(out)
    })
    .await??;

    let rel_path = format!("products/prod_{}.jpg", Uuid::new_v4().simple());
    let full_path = public_root(base_path).join(&rel_path);
    if let Some(parent) = full_path.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }
    tokio::fs::write(&full_path, jpeg_bytes).await?;
    Ok(rel_path)
}

/// Delete a file from `storage/app/public` if it exists.
pub async fn delete_public_file(base_path: &Path, rel_path: &str) {
    let clean = rel_path.replace('\\', "/");
    let clean = clean.trim_start_matches('/');
    if clean.is_empty() {
        return;
    }
    let full_path = public_root(base_path).join(clean);
    let _ = tokio::fs::remove_file(full_path).await;
}

/// Asynchronously resolve `/storage/<path>` URL if the file exists on disk.
pub async fn resolve_image_url(base_path: &Path, image_path: Option<&str>) -> Option<String> {
    let path = image_path?;
    let clean = path.replace('\\', "/");
    let clean = clean.trim_start_matches('/');
    if clean.is_empty() {
        return None;
    }
    let full_path = public_root(base_path).join(clean);
    if tokio::fs::try_exists(full_path).await.unwrap_or(false) {
        Some(format!("/storage/{clean}"))
    } else {
        None
    }
}
