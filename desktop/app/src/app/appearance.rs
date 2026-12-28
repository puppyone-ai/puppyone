//! The window's side of the preferences: the shared store, and what the
//! window projects of it itself — the process-wide appearance (theme, Sub
//! Theme, type scale, fonts, cursors, language), the Agent
//! and editor switches, and the pane layout. Every other owner takes its
//! own part (`observe_slice`).
use super::{command::app_menus, panes::StoredPanes};
use crate::features::settings::{
    Preferences, PreferencesStore, Slice, SubThemeIds, ThemeMode, WorkspaceView,
};
use crate::localization::Locale;
use gpui::*;

/// What the process-wide appearance is projected from: a change to any of
/// these renders the whole window again; nothing else does.
#[derive(Clone, PartialEq)]
struct AppearanceInputs {
    theme_mode: ThemeMode,
    sub_theme_ids: SubThemeIds,
    text_scale: crate::typography::Scale,
    fonts: crate::typography::fonts::Selection,
    pointer_cursors: bool,
    locale: String,
    workspace_view: WorkspaceView,
    /// A worn style may bring its own colours.
    style: (Option<String>, Option<String>),
}
impl AppearanceInputs {
    fn of(p: &Preferences) -> Self {
        Self {
            theme_mode: p.theme_mode,
            sub_theme_ids: p.sub_theme_ids.clone(),
            text_scale: p.text_scale,
            fonts: p.fonts.clone(),
            pointer_cursors: p.pointer_cursors,
            locale: p.locale.clone(),
            workspace_view: p.workspace_view,
            style: (
                p.experimental.workbench_template.clone(),
                p.experimental
                    .left_sidebar_template
                    .as_ref()
                    .map(|(p, _)| p.clone()),
            ),
        }
    }
}

pub(super) struct WindowPreferences {
    /// One preference owner for every window.
    pub store: Entity<PreferencesStore>,
    appearance: Slice<AppearanceInputs>,
    panes: Slice<StoredPanes>,
    /// The window shows its dark appearance.
    pub dark: bool,
    /// The catalog the window's text is in.
    pub locale: Locale,
}

impl WindowPreferences {
    pub fn new(store: Entity<PreferencesStore>) -> Self {
        Self {
            store,
            appearance: Slice::default(),
            panes: Slice::default(),
            dark: std::env::var("PUPPYONE_THEME").as_deref() != Ok("light"),
            locale: Locale::default(),
        }
    }
    /// The preferences changed. `true` when the appearance changed (it is
    /// projected, and the whole window renders again); the pane layout
    /// when it changed (this window's own commits arrive back as no
    /// change). Every other reader takes its own part.
    pub fn changed(&mut self, window: &mut Window, cx: &mut App) -> (bool, Option<StoredPanes>) {
        let p = self.store.read(cx).state.clone();
        // The built-in Agent offers PuppyOne compute only while Payments is on.
        crate::features::model_connections::set_payments(p.experimental.payments, cx);
        crate::file_bench::viewers::markdown::set_block_drag_enabled(
            p.experimental.markdown_block_drag,
        );
        let appearance = self.appearance.changed(AppearanceInputs::of(&p)).is_some();
        if appearance {
            self.apply(window, cx);
        }
        (appearance, self.pane_changes(&p))
    }

    /// The Agent grid has its own starting width. Respect an explicit
    /// resize across style changes and never infer geometry from sorting.
    pub fn initial_width(p: &Preferences) -> f32 {
        use crate::theme::pane::{DEFAULT_AGENT_WIDTH, DEFAULT_EXPLORER_WIDTH};
        if p.workspace_view != WorkspaceView::Agent {
            return DEFAULT_EXPLORER_WIDTH;
        }
        crate::theme::visuals::components()
            .sidebar
            .width
            .unwrap_or_else(|| {
                use crate::features::settings::LeftSidebarLayout;
                if matches!(
                    p.experimental.left_sidebar_layout,
                    LeftSidebarLayout::ComputerGrid | LeftSidebarLayout::Arc
                ) {
                    DEFAULT_AGENT_WIDTH
                } else {
                    DEFAULT_EXPLORER_WIDTH
                }
            })
    }
    pub fn pane_changes(&mut self, p: &Preferences) -> Option<StoredPanes> {
        let stored = StoredPanes {
            explorer_collapsed: p.sidebar_collapsed,
            explorer_width: p.explorer_width.unwrap_or_else(|| Self::initial_width(p)),
            right_width: if p.workspace_view == WorkspaceView::Agent {
                p.ade_drawer_width
                    .unwrap_or(crate::theme::pane::DEFAULT_ADE_DRAWER_WIDTH)
            } else {
                p.right_sidebar_width
            },
        };
        self.panes.changed(stored).copied()
    }
    /// Project persisted appearance/locale preferences onto the process-wide
    /// theme, type scale and catalog. `System` follows the window
    /// appearance.
    pub fn apply(&mut self, window: &mut Window, cx: &mut App) {
        let p = self.store.read(cx).state.clone();
        let mut native = match p.theme_mode {
            ThemeMode::Light => Some(WindowAppearance::Light),
            ThemeMode::Dark => Some(WindowAppearance::Dark),
            ThemeMode::System => None,
        };
        // Captures pin the appearance (`PUPPYONE_THEME=light|dark`).
        if let Ok(theme) = std::env::var("PUPPYONE_THEME")
            && std::env::var_os("PUPPYONE_SCREENSHOT").is_some()
        {
            native = Some(if theme == "light" {
                WindowAppearance::Light
            } else {
                WindowAppearance::Dark
            });
        }
        // AppKit uses the native appearance for inactive traffic lights.
        // When clearing an override the window's cached value is one frame behind.
        cx.set_window_appearance(native);
        let appearance = match native {
            Some(mode) => mode,
            None if crate::platform::conventions::USE_APP_WINDOW_APPEARANCE => cx.window_appearance(),
            None => window.appearance(),
        };
        self.dark = matches!(
            appearance,
            WindowAppearance::Dark | WindowAppearance::VibrantDark
        );
        let mut scale = p.text_scale;
        // Captures pin the text size (`PUPPYONE_TEXT_SCALE=small|medium|large`).
        if std::env::var_os("PUPPYONE_SCREENSHOT").is_some() {
            match std::env::var("PUPPYONE_TEXT_SCALE").as_deref() {
                Ok("small") => scale = crate::typography::Scale::Small,
                Ok("large") => scale = crate::typography::Scale::Large,
                Ok("medium") => scale = crate::typography::Scale::Medium,
                _ => {}
            }
        }
        let sub_theme = crate::features::sub_theme_catalog::worn(&p, self.dark, cx);
        crate::ui::appearance::Appearance::new(self.dark, &sub_theme, scale, p.pointer_cursors)
            .with_visuals(crate::features::ui_templates::selected_visuals(&p, self.dark, cx))
            .with_fonts(p.fonts.normalized())
            .with_agent_stage(p.workspace_view == WorkspaceView::Agent)
            .apply(Some(window), cx);
        crate::features::ui_templates::sync_appearance(cx);
        let code = crate::localization::resolve_preference(
            &p.locale,
            crate::platform::environment::system_languages(),
        );
        crate::localization::set_current(code);
        let theme_menu = crate::features::sub_theme_catalog::sync_menu(&p, self.dark, cx);
        if self.locale.set(code) | theme_menu {
            cx.set_menus(app_menus());
        }
        // Appearance, type scale and locale are process-wide: the cached
        // panes (Explorer, workbench, Changes) read them while rendering, so
        // the whole window renders again.
        window.refresh();
    }
    /// A new window's appearance: the loaded preferences (returning the stored
    /// pane layout to restore before first paint), or until they load the
    /// default Sub Theme in the start-up mode. (The default would repaint
    /// every window, as the appearance is shared.)
    pub fn apply_initial(&mut self, window: &mut Window, cx: &mut App) -> Option<StoredPanes> {
        if self.store.read(cx).loaded {
            self.changed(window, cx).1
        } else {
            self.apply_default(window, cx);
            None
        }
    }
    /// Until preferences load: the default Sub Theme in the start-up mode.
    pub fn apply_default(&self, window: &mut Window, cx: &mut App) {
        crate::ui::appearance::Appearance::default()
            .with_dark(self.dark)
            .apply(Some(window), cx);
        crate::features::ui_templates::sync_appearance(cx);
    }
}
