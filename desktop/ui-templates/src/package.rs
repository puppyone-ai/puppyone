//! Portable package format. Never deserialize untrusted GPUI internals.
use crate::sidebar::View;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

pub const MAX_BYTES: usize = 16 * 1024;
pub const MAX_VIEWS: usize = 16;
pub const WALLPAPER: &str = "wallpaper.jpg";
pub const MAX_WALLPAPER_BYTES: usize = 1024 * 1024;

/// Only a single JPEG frame. Check the bounds before allocating a pixel buffer.
pub fn decode_wallpaper(bytes: &[u8]) -> Result<image::RgbaImage, String> {
    use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits};
    if bytes.len() > MAX_WALLPAPER_BYTES || !bytes.ends_with(&[0xff, 0xd9]) {
        return Err("expected a complete JPEG of at most 1 MiB".into());
    }
    let mut reader = ImageReader::with_format(std::io::Cursor::new(bytes), ImageFormat::Jpeg);
    let mut limits = Limits::default();
    limits.max_image_width = Some(2048);
    limits.max_image_height = Some(2048);
    limits.max_alloc = Some(16 * 1024 * 1024);
    reader.limits(limits);
    let decoder = reader.into_decoder().map_err(|e| e.to_string())?;
    let (width, height) = decoder.dimensions();
    if width == 0 || height == 0 || width.saturating_mul(height) > 1024 * 1024 {
        return Err("wallpaper exceeds 1 megapixel".into());
    }
    DynamicImage::from_decoder(decoder)
        .map(|i| i.into_rgba8())
        .map_err(|e| e.to_string())
}

pub fn decode_portrait(bytes: &[u8]) -> Result<image::RgbaImage, String> {
    if bytes.len() > crate::bundle::IMAGE_LIMIT {
        return Err("portrait exceeds 2 MiB".into());
    }
    let mut reader =
        image::ImageReader::with_format(std::io::Cursor::new(bytes), image::ImageFormat::Png);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(2048);
    limits.max_image_height = Some(2048);
    limits.max_alloc = Some(32 * 1024 * 1024);
    reader.limits(limits);
    reader
        .decode()
        .map(|img| img.into_rgba8())
        .map_err(|e| e.to_string())
}

pub fn valid_id(id: &str) -> bool {
    (1..=48).contains(&id.len())
        && id.as_bytes()[0].is_ascii_lowercase()
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
}

#[derive(Serialize, Deserialize, Debug, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub schema_version: u8,
    pub id: String,
    pub target: String,
    pub views: Vec<String>,
}
impl Manifest {
    pub fn parse(bytes: &[u8], package: &str) -> Result<Self, String> {
        if bytes.len() > MAX_BYTES {
            return Err("manifest too large".into());
        }
        let m: Self = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
        if m.schema_version != 1
            || m.target != "agent_sidebar"
            || m.id != package
            || !valid_id(&m.id)
        {
            return Err("invalid package id, version or target".into());
        }
        let mut seen = BTreeSet::new();
        if !(1..=MAX_VIEWS).contains(&m.views.len())
            || m.views.iter().any(|id| !valid_id(id) || !seen.insert(id))
        {
            return Err("invalid, duplicate or too many view ids".into());
        }
        Ok(m)
    }
}

/// A partial override inherits only from the same official view. Replace layout
/// trees and button orders as units, never append to a previous user snapshot.
pub fn decode(bytes: &[u8], base: Option<&View>) -> Result<View, String> {
    if bytes.len() > MAX_BYTES {
        return Err("view too large".into());
    }
    let mut data: serde_json::Value = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
    let object = data.as_object_mut().ok_or("expected a sidebar object")?;
    if let Some(h) = object.get("machine_header").and_then(|v| v.as_object())
        && h.contains_key("after_title") != h.contains_key("trailing")
    {
        return Err("replace both button groups together".into());
    }
    if let Some(base) = base {
        let defaults = serde_json::to_value(base).map_err(|e| e.to_string())?;
        if let Some(map) = defaults.as_object() {
            for (key, val) in map {
                if key == "machine_header"
                    && let Some(current) = object.get_mut(key).and_then(|v| v.as_object_mut())
                    && let Some(h) = val.as_object()
                {
                    for (k, v) in h {
                        current.entry(k).or_insert_with(|| v.clone());
                    }
                } else {
                    object.entry(key).or_insert_with(|| val.clone());
                }
            }
        }
    }
    let view: View = serde_json::from_value(data).map_err(|e| e.to_string())?;
    view.validate()?;
    Ok(view)
}
