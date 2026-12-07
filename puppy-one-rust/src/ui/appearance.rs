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
        }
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
    /// The same appearance in another colour mode.
    pub fn with_dark(&self, dark: bool) -> Self {
        Self::new(dark, &self.pack, self.scale, self.pointer_cursors)
            .with_fonts(self.fonts.clone())
            .with_agent_stage(self.agent_stage)
    }
    /// Install as the active appearance. Returns whether anything changed;
    /// windows refresh on their next frame.
    pub fn apply(self, window: Option<&mut Window>, cx: &mut App) -> bool {
        let changed = cx.try_global::<Self>().is_none_or(|current| {
            (
                current.dark,
                &current.pack,
                current.scale,
                current.pointer_cursors,
                &current.fonts,
                current.agent_stage,
            ) != (
                self.dark,
                &self.pack,
                self.scale,
                self.pointer_cursors,
                &self.fonts,
                self.agent_stage,
            )
        });
        theme::set_scale(self.scale);
        theme::set_agent_stage(self.agent_stage);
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
        self.try_global::<Appearance>()
            .map(|a| a.palette)
            .unwrap_or_else(|| theme::pack_theme(theme::DEFAULT_PACK, true))
    }
    fn is_dark(&self) -> bool {
        self.try_global::<Appearance>().is_none_or(|a| a.dark)
    }
}

#[cfg(test)]
mod component_tests {
    use super::*;
    use core::prelude::v1::test;
    #[gpui::test]
    fn one_writer_installs_the_palette_and_the_type_scale(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            assert!(cx.is_dark(), "dark until preferences say otherwise");
            let light = Appearance::new(false, theme::DEFAULT_PACK, Scale::Large, false);
            assert!(light.clone().apply(None, cx));
            assert!(!cx.is_dark());
            assert_eq!(
                cx.palette().text,
                theme::pack_theme(theme::DEFAULT_PACK, false).text
            );
            assert_eq!(theme::scale(), Scale::Large);
            assert!(
                !light.apply(None, cx),
                "re-applying the same appearance is a no-op"
            );
            Appearance::default().apply(None, cx);
            assert_eq!(theme::scale(), Scale::Medium);
        });
    }

    /// `desktop tooltip theme`: Kit overlays (tooltips, popovers) take the
    /// active palette's menu and text colors through light, dark and Sub
    /// Theme changes.
    #[gpui::test]
    fn kit_overlays_follow_light_dark_and_sub_theme_changes(cx: &mut gpui::TestAppContext) {
        use gpui_kit::component::Theme as KitTheme;
        cx.update(|cx| {
            gpui_kit::init(cx);
            // A Sub Theme whose menus differ from the default's in both modes.
            let other = theme::pack_choices()
                .map(|(id, _)| id)
                .find(|id| {
                    [false, true].iter().all(|&dark| {
                        theme::pack_theme(id, dark).menu_bg
                            != theme::pack_theme(theme::DEFAULT_PACK, dark).menu_bg
                    })
                })
                .expect("a Sub Theme with its own menus");
            for (dark, pack) in [
                (false, theme::DEFAULT_PACK),
                (true, theme::DEFAULT_PACK),
                (true, other),
                (false, other),
            ] {
                Appearance::new(dark, pack, Scale::Medium, false).apply(None, cx);
                let palette = theme::pack_theme(pack, dark);
                let kit = KitTheme::global(cx);
                assert_eq!(
                    (kit.popover, kit.popover_foreground, kit.background),
                    (
                        palette.menu_bg.into(),
                        palette.text.into(),
                        palette.canvas.into()
                    ),
                    "{pack} dark={dark}"
                );
            }
            // And the selected type scale.
            Appearance::new(true, theme::DEFAULT_PACK, Scale::Large, false).apply(None, cx);
            let large = KitTheme::global(cx).font_size;
            assert_eq!(large, gpui::px(theme::font_size(theme::FONT)));
            Appearance::default().apply(None, cx);
            assert!(KitTheme::global(cx).font_size < large);
        });
    }
}
