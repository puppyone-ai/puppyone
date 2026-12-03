//! Finder-style folder, document-sheet, and image-card artwork for the ADE View
//! right-sidebar `Files` browser (`ade-computer-identity` v2.1).
//!
//! Pure GPUI geometry — zero external bitmap dependencies, crisp at every DPI,
//! and tuned for both light and dark themes.
use gpui::{prelude::*, *};

/// Extension visual classification for document sheets and image cards.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum FileBadge {
    Image,
    Sheet { label: &'static str, rgb: u32 },
}

pub(super) fn classify_file(name: &str) -> FileBadge {
    let ext = name
        .rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "png" | "jpg" | "jpeg" | "webp" | "gif" | "svg" | "bmp" | "ico" | "avif" => {
            FileBadge::Image
        }
        "md" | "markdown" | "mdx" | "copilotmd" | "jmd" => FileBadge::Sheet {
            label: "MD",
            rgb: 0x6E7F96,
        },
        "rs" => FileBadge::Sheet {
            label: "RS",
            rgb: 0xC7663A,
        },
        "js" | "mjs" | "cjs" => FileBadge::Sheet {
            label: "JS",
            rgb: 0xB08A1E,
        },
        "ts" | "tsx" | "jsx" => FileBadge::Sheet {
            label: "TS",
            rgb: 0x3D7FF5,
        },
        "json" | "jsonc" => FileBadge::Sheet {
            label: "JSON",
            rgb: 0xB08A1E,
        },
        "toml" => FileBadge::Sheet {
            label: "TOML",
            rgb: 0x8A6A45,
        },
        "yaml" | "yml" => FileBadge::Sheet {
            label: "YML",
            rgb: 0x8A6A45,
        },
        "sh" | "bash" | "zsh" => FileBadge::Sheet {
            label: "SH",
            rgb: 0x4F8A5B,
        },
        "py" => FileBadge::Sheet {
            label: "PY",
            rgb: 0x4F7DB0,
        },
        "csv" | "tsv" => FileBadge::Sheet {
            label: "CSV",
            rgb: 0x4E9A5A,
        },
        "xlsx" | "xls" => FileBadge::Sheet {
            label: "XLS",
            rgb: 0x4E9A5A,
        },
        "html" | "htm" => FileBadge::Sheet {
            label: "HTML",
            rgb: 0xD06A3C,
        },
        "css" | "scss" => FileBadge::Sheet {
            label: "CSS",
            rgb: 0x4F7DB0,
        },
        "mp4" | "mov" | "webm" | "mkv" => FileBadge::Sheet {
            label: "MP4",
            rgb: 0x7A5CC2,
        },
        "mp3" | "wav" | "m4a" | "ogg" => FileBadge::Sheet {
            label: "AUD",
            rgb: 0x7A5CC2,
        },
        "pdf" => FileBadge::Sheet {
            label: "PDF",
            rgb: 0xC84B31,
        },
        "docx" | "doc" => FileBadge::Sheet {
            label: "DOC",
            rgb: 0x3D7FF5,
        },
        "pptx" | "ppt" => FileBadge::Sheet {
            label: "PPT",
            rgb: 0xD06A3C,
        },
        "blend" | "obj" | "glb" | "gltf" => FileBadge::Sheet {
            label: "3D",
            rgb: 0xE07B39,
        },
        "sql" | "db" | "sqlite" => FileBadge::Sheet {
            label: "SQL",
            rgb: 0x5F6670,
        },
        "go" => FileBadge::Sheet {
            label: "GO",
            rgb: 0x2E9C8A,
        },
        "excalidraw" => FileBadge::Sheet {
            label: "DRAW",
            rgb: 0x7A5CC2,
        },
        _ => FileBadge::Sheet {
            label: "TXT",
            rgb: 0x9A978F,
        },
    }
}

fn rgb_hex(hex: u32, alpha: f32) -> Rgba {
    Rgba {
        r: ((hex >> 16) & 0xff) as f32 / 255.,
        g: ((hex >> 8) & 0xff) as f32 / 255.,
        b: (hex & 0xff) as f32 / 255.,
        a: alpha,
    }
}

/// Finder-style blue rounded folder (`56×44` at `scale = 1.0`, `18×14` at mini scale).
pub(super) fn folder_art(scale: f32, dark: bool) -> AnyElement {
    let w = 56. * scale;
    let h = 44. * scale;
    let back = rgb_hex(if dark { 0x5882B8 } else { 0x7FA9DE }, 1.0);
    let front = rgb_hex(if dark { 0x6F9DD4 } else { 0x9CC0EC }, 1.0);
    let rim = rgb_hex(if dark { 0x98BDE8 } else { 0xB4D0F2 }, 0.72);
    let body_r = (4. * scale).max(1.5);
    let tab_r = (3. * scale).max(1.);
    div()
        .relative()
        .flex_none()
        .w(px(w))
        .h(px(h))
        // Back folder tab (left shoulder)
        .child(
            div()
                .absolute()
                .left(px(3. * scale))
                .top(px(5. * scale))
                .w(px(21. * scale))
                .h(px(10. * scale))
                .rounded_t(px(tab_r))
                .bg(back),
        )
        // Back body strip behind front flap
        .child(
            div()
                .absolute()
                .left(px(3. * scale))
                .top(px(9. * scale))
                .w(px(50. * scale))
                .h(px(9. * scale))
                .rounded_tr(px(body_r))
                .bg(back),
        )
        // Front folder face
        .child(
            div()
                .absolute()
                .left(px(3. * scale))
                .top(px(12. * scale))
                .w(px(50. * scale))
                .h(px(30. * scale))
                .rounded(px(body_r))
                .overflow_hidden()
                .bg(front)
                // Top lip highlight
                .child(div().w_full().h(px((3. * scale).max(1.))).bg(rim)),
        )
        .into_any_element()
}

/// Finder-style document sheet (`40×50` at `scale = 1.0`) or image card (`46×40`).
pub(super) fn file_art(name: &str, scale: f32, dark: bool) -> AnyElement {
    match classify_file(name) {
        FileBadge::Image => image_card_art(scale, dark),
        FileBadge::Sheet { label, rgb } => page_sheet_art(label, rgb, scale, dark),
    }
}

fn image_card_art(scale: f32, dark: bool) -> AnyElement {
    let w = 46. * scale;
    let h = 44. * scale;
    let frame_bg = rgb_hex(if dark { 0x2B2C2F } else { 0xFFFFFF }, 1.0);
    let frame_border = rgb_hex(if dark { 0x45474C } else { 0xD9D7D3 }, 1.0);
    let sky = rgb_hex(if dark { 0x3D5578 } else { 0xBFD3EE }, 1.0);
    let sun = rgb_hex(0xFFFFFF, if dark { 0.72 } else { 0.88 });
    let hill_near = rgb_hex(0xFFFFFF, if dark { 0.34 } else { 0.56 });
    let hill_far = rgb_hex(0xFFFFFF, if dark { 0.22 } else { 0.38 });
    let pad = (3. * scale).max(1.);
    div()
        .relative()
        .flex_none()
        .w(px(w))
        .h(px(h))
        .flex()
        .items_center()
        .justify_center()
        .child(
            div()
                .relative()
                .w(px(44. * scale))
                .h(px(36. * scale))
                .p(px(pad))
                .rounded(px((3. * scale).max(1.5)))
                .bg(frame_bg)
                .border_1()
                .border_color(frame_border)
                .child(
                    div()
                        .relative()
                        .size_full()
                        .rounded(px((1.5 * scale).max(0.75)))
                        .overflow_hidden()
                        .bg(sky)
                        // Sun
                        .child(
                            div()
                                .absolute()
                                .left(px(6.5 * scale))
                                .top(px(5. * scale))
                                .size(px((6.5 * scale).max(2.)))
                                .rounded_full()
                                .bg(sun),
                        )
                        // Far hill
                        .child(
                            div()
                                .absolute()
                                .right(px(2. * scale))
                                .bottom(px(-4. * scale))
                                .w(px(20. * scale))
                                .h(px(14. * scale))
                                .rounded_t(px(6. * scale))
                                .bg(hill_far),
                        )
                        // Near hill
                        .child(
                            div()
                                .absolute()
                                .left(px(-2. * scale))
                                .bottom(px(-5. * scale))
                                .w(px(24. * scale))
                                .h(px(16. * scale))
                                .rounded_t(px(7. * scale))
                                .bg(hill_near),
                        ),
                ),
        )
        .into_any_element()
}

fn page_sheet_art(label: &'static str, badge_rgb: u32, scale: f32, dark: bool) -> AnyElement {
    let w = 40. * scale;
    let h = 50. * scale;
    let paper = rgb_hex(if dark { 0x2A2B2E } else { 0xFFFFFF }, 1.0);
    let border = rgb_hex(if dark { 0x45474C } else { 0xD3D1CC }, 1.0);
    let fold = rgb_hex(if dark { 0x35373C } else { 0xF2F1EF }, 1.0);
    let line = rgb_hex(if dark { 0x494B50 } else { 0xE4E2DE }, 1.0);
    let badge = rgb_hex(badge_rgb, 1.0);
    let radius = (2.5 * scale).max(1.2);
    let ear = (10. * scale).max(3.5);
    let show_text = scale >= 0.7;

    let mut sheet = div()
        .relative()
        .flex_none()
        .w(px(w))
        .h(px(h))
        .rounded(px(radius))
        .bg(paper)
        .border_1()
        .border_color(border)
        .overflow_hidden()
        // Folded top-right ear
        .child(
            div()
                .absolute()
                .top_0()
                .right_0()
                .size(px(ear))
                .rounded_bl(px((2. * scale).max(1.)))
                .bg(fold)
                .border_l_1()
                .border_b_1()
                .border_color(border),
        );

    if show_text {
        // 3 quiet ruled content lines
        sheet = sheet
            .child(
                div()
                    .absolute()
                    .left(px(7. * scale))
                    .top(px(18. * scale))
                    .w(px(20. * scale))
                    .h(px(1.6 * scale))
                    .rounded_full()
                    .bg(line),
            )
            .child(
                div()
                    .absolute()
                    .left(px(7. * scale))
                    .top(px(23. * scale))
                    .w(px(22. * scale))
                    .h(px(1.6 * scale))
                    .rounded_full()
                    .bg(line),
            )
            .child(
                div()
                    .absolute()
                    .left(px(7. * scale))
                    .top(px(28. * scale))
                    .w(px(16. * scale))
                    .h(px(1.6 * scale))
                    .rounded_full()
                    .bg(line),
            );
        // Extension badge pill (`MD`, `HTML`, `RS`, ...)
        let pill_w = ((label.len() as f32) * 5.6 + 6.).max(18.).min(29.) * scale;
        sheet = sheet.child(
            div()
                .absolute()
                .left(px(5. * scale))
                .bottom(px(5. * scale))
                .w(px(pill_w))
                .h(px(10. * scale))
                .rounded(px(2.2 * scale))
                .bg(badge)
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(6.5 * scale))
                .line_height(px(7. * scale))
                .font_weight(FontWeight::BOLD)
                .text_color(Rgba {
                    r: 1.,
                    g: 1.,
                    b: 1.,
                    a: 1.,
                })
                .child(label),
        );
    } else {
        // Compact List-row sheet: clean color strip at bottom
        sheet = sheet.child(
            div()
                .absolute()
                .left(px(2.2))
                .right(px(2.2))
                .bottom(px(2.2))
                .h(px(3.2))
                .rounded(px(0.8))
                .bg(badge),
        );
    }

    sheet.into_any_element()
}

/// Fixed `18×18` centered icon slot for List rows.
pub(super) fn list_small_art(name: &str, folder: bool, dark: bool) -> AnyElement {
    div()
        .w(px(18.))
        .h(px(18.))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .child(if folder {
            folder_art(0.32, dark)
        } else {
            file_art(name, 0.34, dark)
        })
        .into_any_element()
}
