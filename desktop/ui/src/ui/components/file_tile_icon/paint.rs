//! Layered GPU painter for interactive 48px v1.2.3 tactile file tiles.
//!
//! Splits each icon into 2–3 cached layers so hover/press/open/spin motion runs
//! purely on GPUI's GPU sprite transforms and `PathBuilder` with zero per-frame
//! SVG re-rasterization:
//! 1. Contact shadow (`paint_svg` ellipse mask with dynamic scale + opacity).
//! 2. Body layer (`paint_image` for non-rotating multi-color bodies; monochrome
//!    `paint_svg` stack for straightening `image` and `presentation` cards).
//! 3. Per-kind moving part (folder papers & front flap, 15-paper shared corner
//!    curl, archive hinged lid, database lifting cap, spinning audio/video reels,
//!    tilting app puppy).
use super::{
    motion::TilePose,
    spec::{EMPTY_FOLDER_KIND, curl_spec, shadow_spec, tile_body_asset_path},
};
use gpui::{prelude::*, *};
use std::{f32::consts::TAU, sync::Arc};

/// Shared unit-height shadow ellipse (`rx=18, ry=1.8`) centered at `(24, 24)`.
/// Scaled per kind via `(rx / 18.0 * sh_sx, sh_sy)` around `(cx, cy)`.
const SHADOW_ELLIPSE_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="48" height="48" viewBox="0 0 48 48" fill="none"><ellipse cx="24" cy="24" rx="18" ry="1.8" fill="#ffffff"/></svg>"##;

// --- Folder moving parts ---
const FOLDER_PAPERS_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="48" height="48" viewBox="0 0 48 48" fill="none"><rect x="9.5" y="15.4" width="29" height="7" rx="0.6" fill="#ffffff"/></svg>"##;
const FOLDER_FLAP_BODY_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="48" height="48" viewBox="0 0 48 48" fill="none"><rect x="5" y="19" width="38" height="25" rx="2" fill="#ffffff"/></svg>"##;
const FOLDER_FLAP_RIM_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="48" height="48" viewBox="0 0 48 48" fill="none"><path d="M6.6 19.8h34.8" stroke="#ffffff" stroke-width="1"/></svg>"##;

// --- Database moving cap ---
const DATABASE_CAP_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="48" height="48" viewBox="0 0 48 48" fill="none"><ellipse cx="24" cy="10.5" rx="12" ry="4" fill="#ffffff"/></svg>"##;

// --- Archive hinged lid ---
const ARCHIVE_LID_BODY_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="48" height="48" viewBox="0 0 48 48" fill="none"><path d="M6 19.5l4.2-7.5h27.6l4.2 7.5z" fill="#ffffff"/></svg>"##;
const ARCHIVE_LID_SEAM_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="48" height="48" viewBox="0 0 48 48" fill="none"><path d="M24 12v7.5" stroke="#ffffff" stroke-width="0.8"/></svg>"##;
const ARCHIVE_LID_TAPE_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="48" height="48" viewBox="0 0 48 48" fill="none"><path d="M21.6 12h4.8l.7 7.5h-6.2z" fill="#ffffff"/></svg>"##;

// --- Audio spinning cassette reels (left @ 18,24; right @ 30,24) ---
const AUDIO_REEL_L_DISC_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="48" height="48" viewBox="0 0 48 48" fill="none"><circle cx="18" cy="24" r="2.6" fill="#ffffff"/></svg>"##;
const AUDIO_REEL_L_HUB_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="48" height="48" viewBox="0 0 48 48" fill="none"><circle cx="18" cy="24" r="1.15" fill="#ffffff"/><rect x="17.6" y="21.4" width="0.8" height="1.3" fill="#ffffff"/><rect x="17.6" y="21.4" width="0.8" height="1.3" fill="#ffffff" transform="rotate(120 18 24)"/><rect x="17.6" y="21.4" width="0.8" height="1.3" fill="#ffffff" transform="rotate(240 18 24)"/></svg>"##;
const AUDIO_REEL_R_DISC_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="48" height="48" viewBox="0 0 48 48" fill="none"><circle cx="30" cy="24" r="2.6" fill="#ffffff"/></svg>"##;
const AUDIO_REEL_R_HUB_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="48" height="48" viewBox="0 0 48 48" fill="none"><circle cx="30" cy="24" r="1.15" fill="#ffffff"/><rect x="29.6" y="21.4" width="0.8" height="1.3" fill="#ffffff"/><rect x="29.6" y="21.4" width="0.8" height="1.3" fill="#ffffff" transform="rotate(120 30 24)"/><rect x="29.6" y="21.4" width="0.8" height="1.3" fill="#ffffff" transform="rotate(240 30 24)"/></svg>"##;

// --- Video spinning film reel (@ 21,23) ---
const VIDEO_REEL_WHEEL_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="48" height="48" viewBox="0 0 48 48" fill="none"><path d="M5.000 23.000A16.000 16.000 0 1 1 37.000 23.000A16.000 16.000 0 1 1 5.000 23.000ZM17.200 14.000A3.800 3.800 0 1 0 24.800 14.000A3.800 3.800 0 1 0 17.200 14.000ZM25.760 20.220A3.800 3.800 0 1 0 33.360 20.220A3.800 3.800 0 1 0 25.760 20.220ZM22.490 30.280A3.800 3.800 0 1 0 30.090 30.280A3.800 3.800 0 1 0 22.490 30.280ZM11.910 30.280A3.800 3.800 0 1 0 19.510 30.280A3.800 3.800 0 1 0 11.910 30.280ZM8.640 20.220A3.800 3.800 0 1 0 16.240 20.220A3.800 3.800 0 1 0 8.640 20.220ZM20.000 23.000A1.000 1.000 0 1 0 22.000 23.000A1.000 1.000 0 1 0 20.000 23.000Z" fill="#ffffff" fill-rule="evenodd"/></svg>"##;
const VIDEO_REEL_RIM_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="48" height="48" viewBox="0 0 48 48" fill="none"><circle cx="21" cy="23" r="15.4" fill="none" stroke="#ffffff" stroke-width="1.2"/><path d="M18.400 23.000A2.600 2.600 0 1 1 23.600 23.000A2.600 2.600 0 1 1 18.400 23.000ZM20.000 23.000A1.000 1.000 0 1 0 22.000 23.000A1.000 1.000 0 1 0 20.000 23.000Z" fill="#ffffff" fill-rule="evenodd"/></svg>"##;

// --- App puppy head (pivots around 24,30) ---
const APP_PUP_EARS_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="48" height="48" viewBox="0 0 48 48" fill="none"><g transform="translate(24 24) scale(1.5) translate(-24 -23.3)"><path d="M18.4 18.6c-2.8-.2-3.9 3-3 6.8.3 1.2 1.7 1.4 2.5.5l1.5-5.6zM29.6 18.6c2.8-.2 3.9 3 3 6.8-.3 1.2-1.7 1.4-2.5.5l-1.5-5.6z" fill="#ffffff"/></g></svg>"##;
const APP_PUP_HEAD_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="48" height="48" viewBox="0 0 48 48" fill="none"><g transform="translate(24 24) scale(1.5) translate(-24 -23.3)"><path d="M18 23.2c0-3.6 2.7-5.7 6-5.7s6 2.1 6 5.7-2.6 5.8-6 5.8-6-2.2-6-5.8z" fill="#ffffff"/></g></svg>"##;
const APP_PUP_MUZZLE_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="48" height="48" viewBox="0 0 48 48" fill="none"><g transform="translate(24 24) scale(1.5) translate(-24 -23.3)"><ellipse cx="24" cy="26" rx="2.9" ry="2.1" fill="#ffffff"/></g></svg>"##;
const APP_PUP_FACE_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="48" height="48" viewBox="0 0 48 48" fill="none"><g transform="translate(24 24) scale(1.5) translate(-24 -23.3)"><circle cx="21.6" cy="22.4" r="0.85" fill="#ffffff"/><circle cx="26.4" cy="22.4" r="0.85" fill="#ffffff"/><path d="M22.8 24.5h2.4c.3 0 .4.3.2.5l-1.4 1.1-1.4-1.1c-.2-.2-.1-.5.2-.5z" fill="#ffffff"/></g></svg>"##;

// --- Polaroid image (upright; rotated -5deg..0deg around 24,24) ---
const IMAGE_CARD_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="48" height="48" viewBox="0 0 48 48" fill="none"><rect x="9.5" y="5" width="29" height="36" rx="0.8" fill="#ffffff"/></svg>"##;
const IMAGE_BORDER_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="48" height="48" viewBox="0 0 48 48" fill="none"><rect x="9.5" y="5" width="29" height="36" rx="0.8" stroke="#ffffff" stroke-width="0.8"/></svg>"##;
const IMAGE_SKY_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="48" height="48" viewBox="0 0 48 48" fill="none"><rect x="12" y="7.5" width="24" height="23" fill="#ffffff"/></svg>"##;
const IMAGE_SUN_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="48" height="48" viewBox="0 0 48 48" fill="none"><circle cx="30.5" cy="13" r="2.8" fill="#ffffff"/></svg>"##;
const IMAGE_MTN_BACK_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="48" height="48" viewBox="0 0 48 48" fill="none"><path d="M12 30.5v-6l7-8 5.2 5.4 3.6-3.6 8.2 8v4.2z" fill="#ffffff"/></svg>"##;
const IMAGE_MTN_FRONT_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="48" height="48" viewBox="0 0 48 48" fill="none"><path d="M12 30.5v-2.6l8-4.4 7 2.6 9-2.4v6.8z" fill="#ffffff"/></svg>"##;
const IMAGE_SIGN_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="48" height="48" viewBox="0 0 48 48" fill="none"><path d="M14 36.4c1-1.3 1.8-1.3 2.4 0s1.4 1 2.2-.2 1.6-1 2.3.1" stroke="#ffffff" stroke-width="0.9" stroke-linecap="round"/></svg>"##;

// --- Presentation slide (upright; rotated -4deg..0deg around 24,26) ---
const SLIDE_CARD_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="48" height="48" viewBox="0 0 48 48" fill="none"><rect x="5" y="12" width="38" height="26" rx="1.5" fill="#ffffff"/></svg>"##;
const SLIDE_BORDER_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="48" height="48" viewBox="0 0 48 48" fill="none"><rect x="5" y="12" width="38" height="26" rx="1.5" stroke="#ffffff" stroke-width="0.8"/></svg>"##;
const SLIDE_ACCENT_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="48" height="48" viewBox="0 0 48 48" fill="none"><rect x="9" y="16" width="13" height="2.4" rx="0.6" fill="#ffffff"/><rect x="37.9" y="20.5" width="3" height="12.5" fill="#ffffff"/></svg>"##;
const SLIDE_LINES_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="48" height="48" viewBox="0 0 48 48" fill="none"><path d="M9 22.5h10M9 26h10M9 29.5h7" stroke="#ffffff" stroke-width="1.3" stroke-linecap="round"/></svg>"##;
const SLIDE_BARS_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="48" height="48" viewBox="0 0 48 48" fill="none"><rect x="25" y="27" width="3" height="6" fill="#ffffff"/><rect x="29.3" y="24" width="3" height="9" fill="#ffffff"/><rect x="33.6" y="25.5" width="3" height="7.5" fill="#ffffff"/></svg>"##;

fn hsla_hex(hex: u32) -> Hsla {
    rgb(hex).into()
}

fn hsla_hex_alpha(hex: u32, alpha: f32) -> Hsla {
    let mut c: Hsla = rgb(hex).into();
    c.a = alpha.clamp(0.0, 1.0);
    c
}

/// Converts a canonical `0..48` SVG coordinate into window `ScaledPixels`.
fn svg_to_scaled(bounds: Bounds<Pixels>, scale_factor: f32, vx: f32, vy: f32) -> Point<ScaledPixels> {
    let u = bounds.size.width / 48.0;
    point(bounds.origin.x + u * vx, bounds.origin.y + u * vy).scale(scale_factor)
}

/// Converts a canonical `0..48` SVG delta into window `ScaledPixels`.
fn svg_delta_scaled(
    bounds: Bounds<Pixels>,
    scale_factor: f32,
    dx: f32,
    dy: f32,
) -> Point<ScaledPixels> {
    let u = bounds.size.width / 48.0;
    point(u * dx, u * dy).scale(scale_factor)
}

fn matrix_around(
    pivot: Point<ScaledPixels>,
    delta: Point<ScaledPixels>,
    angle: Radians,
    scale: Size<f32>,
) -> TransformationMatrix {
    TransformationMatrix::unit()
        .translate(pivot + delta)
        .rotate(angle)
        .scale(scale)
        .translate(point(ScaledPixels(-pivot.x.0), ScaledPixels(-pivot.y.0)))
}

fn paint_part(
    window: &mut Window,
    cx: &App,
    bounds: Bounds<Pixels>,
    key: &'static str,
    svg: &'static [u8],
    matrix: TransformationMatrix,
    color: Hsla,
) {
    let _ = window.paint_svg(bounds, SharedString::from(key), Some(svg), matrix, color, cx);
}

fn paint_paper_curl(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    kind: &'static str,
    pose: TilePose,
    canvas_bg: Hsla,
) {
    let Some(spec) = curl_spec(kind) else {
        return;
    };
    if pose.curl_scale <= 0.001 {
        return;
    }

    let u = bounds.size.width / 48.0;
    let s = 7.0 * pose.curl_scale;
    let rot = spec.rot_deg.to_radians();
    let (sin_r, cos_r) = rot.sin_cos();

    let to_px = |lx: f32, ly: f32| -> Point<Pixels> {
        let (rx, ry) = if spec.rot_deg != 0.0 {
            let dx = lx - spec.ox;
            let dy = ly - spec.oy;
            (spec.ox + dx * cos_r - dy * sin_r, spec.oy + dx * sin_r + dy * cos_r)
        } else {
            (lx, ly)
        };
        let gx = 24.0 + (rx - 24.0) * pose.obj_scale;
        let gy = 44.0 + (ry - 44.0) * pose.obj_scale + pose.obj_dy;
        point(bounds.origin.x + u * gx, bounds.origin.y + u * gy)
    };

    let a = to_px(spec.x, spec.y - s);
    let b = to_px(spec.x - s, spec.y);
    let d = to_px(spec.x - s * 0.82, spec.y - s * 0.82);

    // Extend the outer corner by +0.5 SVG units so the 0.8px paper stroke does
    // not leave a hairline outside the peeled corner.
    let a_out = to_px(spec.x + 0.5, spec.y - s);
    let b_out = to_px(spec.x - s, spec.y + 0.5);
    let c_out = to_px(spec.x + 0.5, spec.y + 0.5);

    let hide_color = spec.hide_hex.map(hsla_hex).unwrap_or(canvas_bg);
    let mut hide_path = PathBuilder::fill();
    hide_path.move_to(a_out);
    hide_path.line_to(b_out);
    hide_path.line_to(c_out);
    hide_path.close();
    if let Ok(path) = hide_path.build() {
        window.paint_path(path, hide_color);
    }

    let mut flap_path = PathBuilder::fill();
    flap_path.move_to(a);
    flap_path.line_to(b);
    flap_path.line_to(d);
    flap_path.close();
    if let Ok(path) = flap_path.build() {
        window.paint_path(path, hsla_hex(spec.flap_hex));
    }

    let mut crease = PathBuilder::stroke(u * 0.6);
    crease.move_to(a);
    crease.line_to(b);
    if let Ok(path) = crease.build() {
        window.paint_path(path, hsla_hex_alpha(0x000000, 0.14));
    }
}

/// Renders one interactive 48px (or arbitrary `size_px`) v1.2.3 file tile with
/// live layered GPU transforms for shadow, body, and per-kind moving parts.
pub(super) fn render_layered_tile(
    kind: &'static str,
    size_px: f32,
    dark: bool,
    canvas_bg: Hsla,
    pose: TilePose,
    window: &Window,
) -> AnyElement {
    let uses_body_image = !matches!(kind, "image" | "presentation");
    let scale_factor = window.scale_factor();
    let physical = (size_px * scale_factor).ceil().clamp(1., 4096.) as u32;
    let body_resource = uses_body_image.then(|| {
        Resource::Embedded(SharedString::from(tile_body_asset_path(
            kind, dark, physical,
        )))
    });

    canvas(
        move |_bounds, window, cx| -> Option<Arc<RenderImage>> {
            let res = body_resource.as_ref()?;
            window
                .use_asset::<ImgResourceLoader>(res, cx)
                .and_then(|result| result.ok())
        },
        move |bounds, body_image, window, cx| {
            let sf = window.scale_factor();
            let u = bounds.size.width / 48.0;

            // 1. Contact shadow (scales & softens independently as the object lifts).
            let (sh_cx, sh_cy, sh_rx) = shadow_spec(kind);
            let sh_center = svg_to_scaled(bounds, sf, 24.0, 24.0);
            let sh_target = svg_to_scaled(bounds, sf, sh_cx, sh_cy);
            let sh_matrix = matrix_around(
                sh_center,
                sh_target - sh_center,
                radians(0.0),
                size((sh_rx / 18.0) * pose.sh_sx, pose.sh_sy),
            );
            let sh_color = if dark {
                hsla_hex_alpha(0x000000, 0.65 * pose.sh_opacity)
            } else {
                hsla_hex_alpha(0x463214, 0.17 * pose.sh_opacity)
            };
            paint_part(
                window,
                cx,
                bounds,
                "file-tiles/part/shadow",
                SHADOW_ELLIPSE_SVG,
                sh_matrix,
                sh_color,
            );

            // 2. Whole-object transform (origin 24, 44; lift + scale).
            let obj_pivot = svg_to_scaled(bounds, sf, 24.0, 44.0);
            let obj_delta = svg_delta_scaled(bounds, sf, 0.0, pose.obj_dy);
            let obj_matrix = matrix_around(
                obj_pivot,
                obj_delta,
                radians(0.0),
                size(pose.obj_scale, pose.obj_scale),
            );
            let obj_bounds = Bounds {
                origin: point(
                    bounds.origin.x + u * (24.0 * (1.0 - pose.obj_scale)),
                    bounds.origin.y + u * (44.0 * (1.0 - pose.obj_scale) + pose.obj_dy),
                ),
                size: size(
                    bounds.size.width * pose.obj_scale,
                    bounds.size.height * pose.obj_scale,
                ),
            };

            // 3. Body + per-kind moving part.
            match kind {
                "image" => {
                    let angle = (-5.0 * (1.0 - pose.straight_t)).to_radians();
                    let rot = matrix_around(
                        svg_to_scaled(bounds, sf, 24.0, 24.0),
                        Point::default(),
                        radians(angle),
                        size(1.0, 1.0),
                    );
                    let m = obj_matrix.compose(rot);
                    for (key, svg, hex) in [
                        ("file-tiles/part/img-card", IMAGE_CARD_SVG, 0xFFFFFF),
                        ("file-tiles/part/img-border", IMAGE_BORDER_SVG, 0xD8D1C3),
                        ("file-tiles/part/img-sky", IMAGE_SKY_SVG, 0xDCCDEE),
                        ("file-tiles/part/img-sun", IMAGE_SUN_SVG, 0xFFF6E2),
                        ("file-tiles/part/img-mtn-back", IMAGE_MTN_BACK_SVG, 0x8465A5),
                        ("file-tiles/part/img-mtn-front", IMAGE_MTN_FRONT_SVG, 0x644A85),
                        ("file-tiles/part/img-sign", IMAGE_SIGN_SVG, 0x8B8679),
                    ] {
                        paint_part(window, cx, bounds, key, svg, m, hsla_hex(hex));
                    }
                }
                "presentation" => {
                    let angle = (-4.0 * (1.0 - pose.straight_t)).to_radians();
                    let rot = matrix_around(
                        svg_to_scaled(bounds, sf, 24.0, 26.0),
                        Point::default(),
                        radians(angle),
                        size(1.0, 1.0),
                    );
                    let m = obj_matrix.compose(rot);
                    for (key, svg, hex) in [
                        ("file-tiles/part/slide-card", SLIDE_CARD_SVG, 0xFFFFFF),
                        ("file-tiles/part/slide-border", SLIDE_BORDER_SVG, 0xD8D1C3),
                        ("file-tiles/part/slide-accent", SLIDE_ACCENT_SVG, 0xBD5D34),
                        ("file-tiles/part/slide-lines", SLIDE_LINES_SVG, 0xCDC6B8),
                        ("file-tiles/part/slide-bars", SLIDE_BARS_SVG, 0xE2A27F),
                    ] {
                        paint_part(window, cx, bounds, key, svg, m, hsla_hex(hex));
                    }
                }
                _ => {
                    if let Some(img_data) = body_image {
                        let _ = window.paint_image(
                            obj_bounds,
                            obj_bounds,
                            Corners::default(),
                            img_data,
                            0,
                            false,
                        );
                    }

                    match kind {
                        "folder" | EMPTY_FOLDER_KIND => {
                            if kind == "folder" {
                                let papers_m = obj_matrix.compose(TransformationMatrix::unit().translate(
                                    svg_delta_scaled(bounds, sf, 0.0, pose.papers_dy),
                                ));
                                paint_part(
                                    window,
                                    cx,
                                    bounds,
                                    "file-tiles/part/folder-papers",
                                    FOLDER_PAPERS_SVG,
                                    papers_m,
                                    hsla_hex(0xFFFDF7),
                                );
                            }
                            let flap_m = obj_matrix.compose(matrix_around(
                                svg_to_scaled(bounds, sf, 24.0, 44.0),
                                Point::default(),
                                radians(0.0),
                                size(1.0, pose.flap_sy),
                            ));
                            paint_part(
                                window,
                                cx,
                                bounds,
                                "file-tiles/part/folder-flap-body",
                                FOLDER_FLAP_BODY_SVG,
                                flap_m,
                                hsla_hex(0xE9C77C),
                            );
                            paint_part(
                                window,
                                cx,
                                bounds,
                                "file-tiles/part/folder-flap-rim",
                                FOLDER_FLAP_RIM_SVG,
                                flap_m,
                                hsla_hex(0xF5DC9E),
                            );
                        }
                        "database" => {
                            let cap_m = obj_matrix.compose(TransformationMatrix::unit().translate(
                                svg_delta_scaled(bounds, sf, 0.0, pose.cap_dy),
                            ));
                            paint_part(
                                window,
                                cx,
                                bounds,
                                "file-tiles/part/db-cap",
                                DATABASE_CAP_SVG,
                                cap_m,
                                hsla_hex(0x7FB4C3),
                            );
                        }
                        "archive" => {
                            let lid_m = obj_matrix.compose(matrix_around(
                                svg_to_scaled(bounds, sf, 6.0, 19.5),
                                svg_delta_scaled(bounds, sf, 0.0, pose.lid_dy),
                                radians(pose.lid_deg.to_radians()),
                                size(1.0, 1.0),
                            ));
                            paint_part(
                                window,
                                cx,
                                bounds,
                                "file-tiles/part/archive-lid-body",
                                ARCHIVE_LID_BODY_SVG,
                                lid_m,
                                hsla_hex(0xDDB37C),
                            );
                            paint_part(
                                window,
                                cx,
                                bounds,
                                "file-tiles/part/archive-lid-seam",
                                ARCHIVE_LID_SEAM_SVG,
                                lid_m,
                                hsla_hex(0xB98A55),
                            );
                            paint_part(
                                window,
                                cx,
                                bounds,
                                "file-tiles/part/archive-lid-tape",
                                ARCHIVE_LID_TAPE_SVG,
                                lid_m,
                                hsla_hex(0xEFDCB4),
                            );
                        }
                        "audio" => {
                            let spin = radians(pose.spin_turns * TAU);
                            let left_m = obj_matrix.compose(matrix_around(
                                svg_to_scaled(bounds, sf, 18.0, 24.0),
                                Point::default(),
                                spin,
                                size(1.0, 1.0),
                            ));
                            paint_part(
                                window,
                                cx,
                                bounds,
                                "file-tiles/part/audio-reel-l-disc",
                                AUDIO_REEL_L_DISC_SVG,
                                left_m,
                                hsla_hex(0xF3EEE2),
                            );
                            paint_part(
                                window,
                                cx,
                                bounds,
                                "file-tiles/part/audio-reel-l-hub",
                                AUDIO_REEL_L_HUB_SVG,
                                left_m,
                                hsla_hex(0x2F2D2A),
                            );
                            let right_m = obj_matrix.compose(matrix_around(
                                svg_to_scaled(bounds, sf, 30.0, 24.0),
                                Point::default(),
                                spin,
                                size(1.0, 1.0),
                            ));
                            paint_part(
                                window,
                                cx,
                                bounds,
                                "file-tiles/part/audio-reel-r-disc",
                                AUDIO_REEL_R_DISC_SVG,
                                right_m,
                                hsla_hex(0xF3EEE2),
                            );
                            paint_part(
                                window,
                                cx,
                                bounds,
                                "file-tiles/part/audio-reel-r-hub",
                                AUDIO_REEL_R_HUB_SVG,
                                right_m,
                                hsla_hex(0x2F2D2A),
                            );
                        }
                        "video" => {
                            let spin = radians(pose.spin_turns * TAU);
                            let reel_m = obj_matrix.compose(matrix_around(
                                svg_to_scaled(bounds, sf, 21.0, 23.0),
                                Point::default(),
                                spin,
                                size(1.0, 1.0),
                            ));
                            paint_part(
                                window,
                                cx,
                                bounds,
                                "file-tiles/part/video-reel-wheel",
                                VIDEO_REEL_WHEEL_SVG,
                                reel_m,
                                hsla_hex(0x397C8F),
                            );
                            paint_part(
                                window,
                                cx,
                                bounds,
                                "file-tiles/part/video-reel-rim",
                                VIDEO_REEL_RIM_SVG,
                                reel_m,
                                hsla_hex(0x2C6170),
                            );
                        }
                        "app" => {
                            let pup_m = obj_matrix.compose(matrix_around(
                                svg_to_scaled(bounds, sf, 24.0, 30.0),
                                Point::default(),
                                radians(pose.pup_deg.to_radians()),
                                size(pose.pup_scale, pose.pup_scale),
                            ));
                            for (key, svg, hex) in [
                                ("file-tiles/part/app-pup-ears", APP_PUP_EARS_SVG, 0x6E341C),
                                ("file-tiles/part/app-pup-head", APP_PUP_HEAD_SVG, 0xF6EBDD),
                                ("file-tiles/part/app-pup-muzzle", APP_PUP_MUZZLE_SVG, 0xFFFFFF),
                                ("file-tiles/part/app-pup-face", APP_PUP_FACE_SVG, 0x2B2925),
                            ] {
                                paint_part(window, cx, bounds, key, svg, pup_m, hsla_hex(hex));
                            }
                        }
                        _ => {
                            paint_paper_curl(window, bounds, kind, pose, canvas_bg);
                        }
                    }
                }
            }
        },
    )
    .size(px(size_px))
    .flex_shrink_0()
    .into_any_element()
}

/// Returns every inline monochrome part SVG so integration tests can verify
/// that `resvg` parses and rasterizes every single animated layer cleanly.
#[cfg(test)]
pub(super) const ALL_PART_SVGS: &[(&str, &[u8])] = &[
    ("shadow", SHADOW_ELLIPSE_SVG),
    ("folder-papers", FOLDER_PAPERS_SVG),
    ("folder-flap-body", FOLDER_FLAP_BODY_SVG),
    ("folder-flap-rim", FOLDER_FLAP_RIM_SVG),
    ("db-cap", DATABASE_CAP_SVG),
    ("archive-lid-body", ARCHIVE_LID_BODY_SVG),
    ("archive-lid-seam", ARCHIVE_LID_SEAM_SVG),
    ("archive-lid-tape", ARCHIVE_LID_TAPE_SVG),
    ("audio-reel-l-disc", AUDIO_REEL_L_DISC_SVG),
    ("audio-reel-l-hub", AUDIO_REEL_L_HUB_SVG),
    ("audio-reel-r-disc", AUDIO_REEL_R_DISC_SVG),
    ("audio-reel-r-hub", AUDIO_REEL_R_HUB_SVG),
    ("video-reel-wheel", VIDEO_REEL_WHEEL_SVG),
    ("video-reel-rim", VIDEO_REEL_RIM_SVG),
    ("app-pup-ears", APP_PUP_EARS_SVG),
    ("app-pup-head", APP_PUP_HEAD_SVG),
    ("app-pup-muzzle", APP_PUP_MUZZLE_SVG),
    ("app-pup-face", APP_PUP_FACE_SVG),
    ("img-card", IMAGE_CARD_SVG),
    ("img-border", IMAGE_BORDER_SVG),
    ("img-sky", IMAGE_SKY_SVG),
    ("img-sun", IMAGE_SUN_SVG),
    ("img-mtn-back", IMAGE_MTN_BACK_SVG),
    ("img-mtn-front", IMAGE_MTN_FRONT_SVG),
    ("img-sign", IMAGE_SIGN_SVG),
    ("slide-card", SLIDE_CARD_SVG),
    ("slide-border", SLIDE_BORDER_SVG),
    ("slide-accent", SLIDE_ACCENT_SVG),
    ("slide-lines", SLIDE_LINES_SVG),
    ("slide-bars", SLIDE_BARS_SVG),
];

#[cfg(test)]
mod unit_tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn every_inline_part_svg_is_valid_self_contained_48x48_vector() {
        for (name, bytes) in ALL_PART_SVGS {
            let text = std::str::from_utf8(bytes).expect("valid UTF-8");
            assert!(
                text.starts_with("<svg ") && text.contains(r#"viewBox="0 0 48 48""#),
                "part `{name}` must declare canonical 48x48 viewBox"
            );
            assert!(
                !text.contains("<text") && !text.contains("var(") && !text.contains("rgba("),
                "part `{name}` must be self-contained monochrome SVG"
            );
        }
    }

    #[test]
    fn every_inline_part_svg_rasterizes_alpha_mask_cleanly() {
        let renderer = gpui_kit::SvgRenderer::new(Arc::new(crate::assets::Assets));
        let expected = gpui_kit::size(96u32.into(), 96u32.into());
        for (name, bytes) in ALL_PART_SVGS {
            let parsed = renderer
                .parse_svg(bytes)
                .unwrap_or_else(|e| panic!("part `{name}` failed to parse: {e}"));
            let image = renderer
                .render_parsed(&parsed, gpui_kit::SvgSize::ExactSize(expected))
                .unwrap_or_else(|e| panic!("part `{name}` failed to rasterize: {e}"));
            assert_eq!(image.size(0), expected);
            assert!(
                image
                    .as_bytes(0)
                    .unwrap()
                    .chunks_exact(4)
                    .any(|px| px[3] != 0),
                "part `{name}` rasterized completely transparent"
            );
        }
    }
}
