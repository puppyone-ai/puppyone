//! The Agents' own marks as menu pictures: a one-colour mark takes the
//! menu's ink like the symbols beside it, a coloured one keeps its colour.
use crate::{
    assets::Assets,
    platform::{
        media::{DecodedFrame, ImageInput, decode, decode_svg_for_viewer},
        tray::Glyph,
    },
};
use gpui::AssetSource;
use image::imageops::FilterType;
use std::{collections::HashMap, path::Path, sync::Arc};

/// Twice the most pixels a menu shows a picture at.
const EDGE: u32 = 64;
const MAX_BYTES: u64 = 4 * 1024 * 1024;

/// Read and drawn once per Agent.
#[derive(Default)]
pub(super) struct Glyphs(HashMap<String, Option<Glyph>>);

impl Glyphs {
    pub fn get(&mut self, agent: &str) -> Option<Glyph> {
        self.0
            .entry(agent.to_owned())
            .or_insert_with(|| draw(agent))
            .clone()
    }
}

fn draw(agent: &str) -> Option<Glyph> {
    let brand = po_provider_catalog::lookup_mark(agent)?.brand;
    let file = brand
        .navigation_svg(false)
        .unwrap_or_else(|| brand.artwork(false));
    let bytes = read(file)?;
    let image = if file.ends_with(".svg") {
        decode_svg_for_viewer(&bytes, EDGE)
    } else {
        let input = ImageInput::Bytes {
            mime: None,
            bytes: &bytes,
        };
        decode(input, MAX_BYTES, EDGE)
    };
    picture(image.ok()?.frames.first()?)
}

fn read(file: &str) -> Option<Vec<u8>> {
    // A product defined by data names an icon file on this computer.
    if Path::new(file).is_absolute() {
        return std::fs::read(file).ok();
    }
    let path = file.strip_prefix("agents/").unwrap_or(file);
    let bytes = Assets.load(&format!("agents/{path}")).ok()??;
    Some(bytes.into_owned())
}

fn picture(frame: &DecodedFrame) -> Option<Glyph> {
    let mut rgba = frame.bgra.to_vec();
    rgba.chunks_exact_mut(4).for_each(|p| p.swap(0, 2));
    let drawn = image::RgbaImage::from_raw(frame.width, frame.height, rgba)?;
    // Menus show pictures in a square.
    let edge = frame.width.max(frame.height);
    let mut image = image::RgbaImage::new(edge, edge);
    let (x, y) = ((edge - frame.width) / 2, (edge - frame.height) / 2);
    image::imageops::replace(&mut image, &drawn, x.into(), y.into());
    // Artwork with a large canvas is drawn no smaller than a tenth of it.
    if edge > EDGE {
        image = image::imageops::resize(&image, EDGE, EDGE, FilterType::Triangle);
    }
    let mut painted = 0;
    let mut coloured = false;
    for p in image.pixels().filter(|p| p[3] > 127) {
        painted += 1;
        let [r, g, b, _] = p.0;
        coloured |= r.max(g).max(b) - r.min(g).min(b) > 24;
    }
    // A mark on a tile of its own would become a blank square in one ink.
    let tile = painted * 5 > image.width() * image.height() * 4;
    let mut png = std::io::Cursor::new(Vec::new());
    image.write_to(&mut png, image::ImageFormat::Png).ok()?;
    Some(Glyph::Picture {
        png: Arc::from(png.into_inner()),
        ink: !coloured && !tile,
    })
}

#[cfg(test)]
#[path = "../../../../../tests/regression/workbench/unit/po_app/app/background/glyphs.rs"]
mod unit_tests;
