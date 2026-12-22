//! Shared LoadingMark / placeholder material, not page-owned spinners.
//! Marks redraw through the app's one redraw clock (`motion::redraw`); only
//! views that actually paint a visible loading surface ask for the next one.
//!
//! A mark is announced once, as a status: by the name it is given, else by
//! the words it stands beside (`InlineLoading`, `PageLoading`), else by its
//! localized name. A mark whose host already announces the loading is
//! silent (`ariaHidden`).
pub mod model;
use crate::ui::appearance::ActiveAppearance;
use gpui::{prelude::*, *};
pub use model::LoaderSize;
use model::{Layout, Shape};
use std::time::{Duration, Instant};

/// The marks' pace: 60 pictures a second, through the shared redraw clock
/// (`motion::redraw`), so marks and other motion redraw a view together.
const FRAME: Duration = Duration::from_micros(16_667);
fn frame(window: &mut Window, cx: &mut App) -> (f64, bool) {
    let still = cx.reduce_motion();
    #[cfg(feature = "dev-capture")]
    if let Ok(time) = std::env::var("PUPPYONE_LOADING_AT")
        && let Ok(time) = time.parse::<f64>()
    {
        return (time, still);
    }
    if !still {
        let when = cx.background_executor().now() + FRAME;
        crate::ui::motion::redraw::redraw_at(when, window, cx);
    }
    // CSS animations start when an element mounts; sharing a scheduler must
    // not make a newly mounted relay start in the middle of its cycle.
    let start = window.use_keyed_state("rounded-start", cx, |_, _| Instant::now());
    (start.read(cx).elapsed().as_secs_f64(), still)
}
use crate::ui::motion::looping::visible;
fn paint_shape(
    shape: Shape,
    opacity: f64,
    color: Rgba,
    origin: Point<Pixels>,
    window: &mut Window,
) {
    let bounds = Bounds::new(
        origin + point(px(shape.x as f32), px(shape.y as f32)),
        size(px(shape.width as f32), px(shape.height as f32)),
    );
    window.paint_quad(
        fill(
            bounds,
            Rgba {
                a: color.a * opacity as f32,
                ..color
            },
        )
        .corner_radii(px(shape.radius as f32)),
    );
}

#[derive(Clone, Copy, Default, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Tone {
    #[default]
    Neutral,
    Info,
    Success,
    Warning,
    Danger,
}
impl Tone {
    fn color(self, cx: &App) -> Rgba {
        let t = cx.palette();
        match self {
            Self::Neutral => t.muted,
            Self::Info => t.info,
            Self::Success => t.success,
            Self::Warning => t.warning,
            Self::Danger => t.danger,
        }
    }
}
#[derive(IntoElement)]
pub struct LoadingMark {
    id: ElementId,
    size: LoaderSize,
    layout: Layout,
    color: Option<Rgba>,
    tone: Tone,
    /// `ariaLabel`.
    label: Option<SharedString>,
    /// The words it stands beside.
    words: Option<SharedString>,
    /// `ariaHidden`.
    silent: bool,
}
impl LoadingMark {
    /// Quiet, centered activity for a pane waiting for its first content.
    /// The caller supplies the accessible name, not a second visible label.
    pub fn pane(id: impl Into<ElementId>) -> Self {
        Self::new(id).size(LoaderSize::Xs).bounce()
    }

    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            size: LoaderSize::Sm,
            layout: Layout::Inline,
            color: None,
            tone: Tone::Neutral,
            label: None,
            words: None,
            silent: false,
        }
    }
    /// What it is announced as (`ariaLabel`), whatever words it stands beside.
    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }
    /// The words shown beside it: what it is announced as unless it is given
    /// a name.
    pub fn beside(mut self, words: impl Into<SharedString>) -> Self {
        self.words = Some(words.into());
        self
    }
    /// Its host already announces the loading (`ariaHidden`).
    pub fn silent(mut self) -> Self {
        self.silent = true;
        self
    }
    /// The one announcement, if it makes it.
    fn announced(&self) -> Option<SharedString> {
        (!self.silent).then(|| {
            self.label
                .clone()
                .or_else(|| self.words.clone())
                .unwrap_or_else(|| crate::localization::t("shared-ui.loading").into())
        })
    }
    pub fn size(mut self, size: LoaderSize) -> Self {
        self.size = size;
        self
    }
    pub fn area(mut self) -> Self {
        self.layout = Layout::Area;
        self
    }
    /// Three dots rising and settling in a calm wave (chat thinking/working).
    pub fn bounce(mut self) -> Self {
        self.layout = Layout::Bounce;
        self
    }
    pub fn color(mut self, color: impl Into<Rgba>) -> Self {
        self.color = Some(color.into());
        self
    }
    pub fn tone(mut self, tone: Tone) -> Self {
        self.tone = tone;
        self
    }
}
impl RenderOnce for LoadingMark {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let color = self.color.unwrap_or_else(|| self.tone.color(cx));
        let (w, h) = model::dimensions(self.size, self.layout);
        let announced = self.announced();
        div()
            .id(self.id)
            .when_some(announced, |d, name| d.role(Role::Status).aria_label(name))
            .test_support()
            .flex_shrink_0()
            .w(px(w as f32))
            .h(px(h as f32))
            .child(
                canvas(
                    |_, _, _| {},
                    move |bounds, _, window, cx| {
                        if !visible(bounds, window) {
                            return;
                        }
                        let (time, still) = frame(window, cx);
                        for dot in model::mark_shapes(self.size, self.layout, time, still) {
                            paint_shape(dot.shape, dot.opacity, color, bounds.origin, window);
                        }
                    },
                )
                .size_full(),
            )
    }
}

/// A supplied set of skeleton shapes, rendered in the shared rounded breathing
/// material. Owners supply layout only; this shared layer owns breathing ink.
pub fn placeholder(
    id: impl Into<ElementId>,
    width: f32,
    height: f32,
    shapes: Vec<Shape>,
) -> impl IntoElement {
    div().id(id).relative().w(px(width)).h(px(height)).child(
        canvas(
            |_, _, _| {},
            move |bounds, _, window, cx| {
                if !visible(bounds, window) {
                    return;
                }
                let (time, still) = frame(window, cx);
                let color = cx.palette().skeleton;
                let phase = time.rem_euclid(2.8) / 2.8;
                let amount = model::ease(
                    if phase < 0.5 {
                        phase * 2.
                    } else {
                        (1. - phase) * 2.
                    },
                    0.42,
                    0.58,
                );
                let opacity = if still { 1. } else { 1. - 0.45 * amount };
                for shape in &shapes {
                    paint_shape(*shape, opacity, color, bounds.origin, window);
                }
            },
        )
        .size_full(),
    )
}

#[cfg(test)]
#[path = "../../../../../tests/regression/ui/component/po_ui/loading/mod.rs"]
mod component_tests;
