//! Chat and document preview share the same bundled, network-free KaTeX
//! service. Only text and spans belong in the Markdown cache: the drawing
//! can arrive after the last stream update, and its ink depends on the skin.
use super::{Context, cache::PreparedInline};
use crate::file_bench::viewers::markdown::{math_source_diagnostic, math_text};
use crate::render_service::{self, Kind, Request, State};
use crate::ui::rich_text::InlineReplacement;
use gpui::{prelude::*, *};

pub(super) fn request(source: &str, display: bool, size: f32, ink: Rgba, canvas: Rgba) -> Request {
    Request {
        kind: Kind::Math {
            display,
            color: render_service::hex(crate::file_bench::tokens::over(ink, canvas)),
            // KaTeX uses a 1.21em face. Keep the larger display face but
            // match inline digits to the height of the surrounding prose.
            font_size: if display { size } else { size * 0.9 },
        },
        source: source.trim().into(),
        background: render_service::hex(canvas),
        scale: 1.,
    }
}

pub(super) fn resolve(
    prepared: &PreparedInline,
    size: f32,
    line_height: &mut f32,
    ink: Rgba,
    cx: &mut Context<'_>,
    path: &str,
) -> Vec<InlineReplacement> {
    if prepared.math.is_empty() {
        return Vec::new();
    }
    let canvas = super::super::theme::AgentTheme::new(&cx.t).canvas;
    let mut replacements = Vec::with_capacity(prepared.math.len());
    let mut run_end = 0;
    let mut runs = prepared.runs.iter();
    for (index, (range, display)) in prepared.math.iter().enumerate() {
        let raw = &prepared.text[range.clone()];
        let source = super::ast::math_body(raw, *display);
        if math_source_diagnostic(source).is_some() {
            continue;
        }
        let req = request(source, *display, size, ink, canvas);
        let mut span = InlineReplacement {
            range: range.clone(),
            text: String::new(),
            element: None,
            center_offset: px(0.),
        };
        match render_service::get(&req, cx.window, cx.app) {
            State::Ready(drawing) => {
                // Measure using the actual surrounding face, including custom
                // chat templates. A thin space allows a break before the atom;
                // the non-breaking spaces then wrap the whole image together.
                let Some(run) = runs.find(|run| {
                    run_end += run.len;
                    run_end > range.start
                }) else {
                    continue;
                };
                let system = cx.window.text_system();
                let font = system.resolve_font(&run.font);
                let advance = f32::from(system.layout_width(font, px(size), '\u{a0}')).max(1.);
                let limit = (cx.width - advance - size * 0.5).max(1.);
                let fit = (limit / drawing.width.max(1.)).min(1.);
                let width = f32::from(cx.window.pixel_snap(px(drawing.width * fit)));
                let height = f32::from(
                    cx.window
                        .pixel_snap(px(drawing.height * width / drawing.width)),
                );
                if !display {
                    span.text.push('\u{2009}');
                }
                span.text.extend(std::iter::repeat_n(
                    '\u{a0}',
                    (width / advance).ceil() as usize,
                ));
                if !display {
                    let center = system.baseline_offset(font, px(size), px(size)) - px(size / 2.);
                    span.center_offset = center + px(height / 2. - drawing.baseline * fit);
                }
                *line_height = line_height.max(height + 2. * f32::from(span.center_offset).abs());
                let selector = format!("agent-math-image:{path}:{index}");
                span.element = Some(
                    div()
                        .debug_selector(move || selector)
                        .w(px(width))
                        .h(px(height))
                        .child(
                            img(ImageSource::Render(drawing.image))
                                .object_fit(ObjectFit::Contain)
                                .size_full(),
                        )
                        .into_any_element(),
                );
            }
            State::Pending | State::Unavailable => {
                // A formula stays readable even before the snapshot arrives or
                // on a platform without a render host. Never erase unknown TeX.
                span.text = math_text(source);
                if span.text.is_empty() || span.text.contains('\\') {
                    continue;
                }
            }
            State::Failed(_) => continue, // keep the original, selectable source
        }
        replacements.push(span);
    }
    replacements
}
