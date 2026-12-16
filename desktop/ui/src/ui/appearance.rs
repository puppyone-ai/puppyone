//! The active appearance — colour mode, Sub Theme palette, text-size preset,
//! font selection and pointer style — as a GPUI global.
//!
//! Components read it through [`ActiveAppearance`] (`cx.palette()`,
//! `cx.is_dark()`) instead of receiving a palette from their caller. There is
//! one writer, [`Appearance::apply`], which also projects the palette onto
//! GPUI Kit's theme and the process-wide type tables (`theme::ty()`), so the
//! three can never disagree.
use crate::{
    theme::{self, Theme},
    typography::Scale,
};
use gpui::{App, Global, SharedString, Window};

#[derive(Clone)]
pub struct Appearance {
    pub dark: bool,
    /// Sub Theme pack id (`default.neutral`, …).
    pub pack: SharedString,
    pub scale: Scale,
    pub pointer_cursors: bool,
    /// Code, terminal and editor-content fonts (`ui::fonts` resolves them).
    pub fonts: crate::typography::fonts::Selection,
    /// Whether the active outer shell places the Agent stage on the main canvas.
    pub agent_stage: bool,
    /// The pack's palette in this colour mode.
    pub palette: Theme,
    pub visuals: std::sync::Arc<po_theme::visuals::Visuals>,
}
impl Global for Appearance {}
impl Default for Appearance {
    fn default() -> Self {
        Self::new(true, theme::DEFAULT_PACK, Scale::Medium, false)
    }
}
impl Appearance {
    pub fn new(dark: bool, pack: &str, scale: Scale, pointer_cursors: bool) -> Self {
        Self {
            dark,
            pack: SharedString::from(pack.to_owned()),
            scale,
            pointer_cursors,
            fonts: Default::default(),
            agent_stage: false,
            palette: theme::pack_theme(pack, dark),
            visuals: theme::visuals::default_values(dark),
        }
    }
    pub fn with_visuals(mut self, visuals: std::sync::Arc<po_theme::visuals::Visuals>) -> Self {
        self.visuals = visuals;
        self
    }
    pub fn with_fonts(mut self, fonts: crate::typography::fonts::Selection) -> Self {
        self.fonts = fonts;
        self
    }
    /// Adapts the palette for the Agent-first outer shell (`WorkspaceView::Agent`).
    pub fn with_agent_stage(mut self, enabled: bool) -> Self {
        self.agent_stage = enabled;
        self.palette = theme::pack_theme(&self.pack, self.dark).with_agent_stage(enabled);
        self
    }
    pub fn with_path_groups(mut self, enabled: bool) -> Self {
        self.palette.group_by_path = self.agent_stage && enabled;
        self
    }
    /// The same appearance in another colour mode.
    pub fn with_dark(&self, dark: bool) -> Self {
        Self::new(dark, &self.pack, self.scale, self.pointer_cursors)
            .with_fonts(self.fonts.clone())
            .with_agent_stage(self.agent_stage)
            .with_path_groups(self.palette.group_by_path)
    }
    /// Install as the active appearance. Returns whether anything changed;
    /// windows refresh on their next frame.
    pub fn apply(self, window: Option<&mut Window>, cx: &mut App) -> bool {
        let changed = cx.try_global::<Self>().is_none_or(|current| {
            current.visuals != self.visuals
                || (
                    current.dark,
                    &current.pack,
                    current.scale,
                    current.pointer_cursors,
                    &current.fonts,
                    current.agent_stage,
                    current.palette.group_by_path,
                ) != (
                    self.dark,
                    &self.pack,
                    self.scale,
                    self.pointer_cursors,
                    &self.fonts,
                    self.agent_stage,
                    self.palette.group_by_path,
                )
        });
        theme::visuals::activate(self.dark, self.visuals.clone());
        theme::set_scale(self.scale);
        // Every Agent layout, the Default one included, keeps the ADE View's
        // compact type table (0.6.0).
        theme::set_compact_agent_type(self.agent_stage);
        theme::set_pack(&self.pack);
        theme::set_pointer_cursors(self.pointer_cursors);
        theme::sync_kit(self.dark, window, cx);
        cx.set_global(self);
        super::fonts::install(cx);
        changed
    }
}

/// Read access to the active [`Appearance`] from any context.
pub trait ActiveAppearance {
    /// The active palette (`Theme` is `Copy`; read it once per render).
    fn palette(&self) -> Theme;
    fn is_dark(&self) -> bool;
}
impl ActiveAppearance for App {
    fn palette(&self) -> Theme {
        if NEUTRAL.get() {
            return theme::pack_theme(theme::DEFAULT_PACK, false).with_agent_stage(true);
        }
        self.try_global::<Appearance>()
            .map(|a| a.palette)
            .unwrap_or_else(|| theme::pack_theme(theme::DEFAULT_PACK, true))
    }
    fn is_dark(&self) -> bool {
        !NEUTRAL.get() && self.try_global::<Appearance>().is_none_or(|a| a.dark)
    }
}

#[cfg(test)]
#[path = "../../../../tests/regression/ui/component/po_ui/appearance.rs"]
mod component_tests;

thread_local! { static NEUTRAL: std::cell::Cell<bool> = const { std::cell::Cell::new(false) }; }

/// Resolve palette reads inside this subtree using Default Light. This never
/// changes the shared theme or publishes a change to other windows.
pub fn neutral(child: impl gpui::IntoElement) -> impl gpui::IntoElement {
    Neutral(child.into_any_element())
}

struct Neutral(gpui::AnyElement);
impl Neutral {
    fn scoped<R>(f: impl FnOnce() -> R) -> R {
        struct Reset(bool);
        impl Drop for Reset {
            fn drop(&mut self) {
                NEUTRAL.set(self.0);
            }
        }
        let _reset = Reset(NEUTRAL.replace(true));
        f()
    }
}
impl gpui::IntoElement for Neutral {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}
impl gpui::Element for Neutral {
    type RequestLayoutState = ();
    type PrepaintState = ();
    fn id(&self) -> Option<gpui::ElementId> {
        None
    }
    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }
    fn request_layout(
        &mut self,
        _: Option<&gpui::GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        w: &mut Window,
        cx: &mut App,
    ) -> (gpui::LayoutId, ()) {
        (Self::scoped(|| self.0.request_layout(w, cx)), ())
    }
    fn prepaint(
        &mut self,
        _: Option<&gpui::GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        _: gpui::Bounds<gpui::Pixels>,
        _: &mut (),
        w: &mut Window,
        cx: &mut App,
    ) {
        Self::scoped(|| self.0.prepaint(w, cx));
    }
    fn paint(
        &mut self,
        _: Option<&gpui::GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        _: gpui::Bounds<gpui::Pixels>,
        _: &mut (),
        _: &mut (),
        w: &mut Window,
        cx: &mut App,
    ) {
        Self::scoped(|| self.0.paint(w, cx));
    }
}
