//! Global shell keybindings and application-scoped menu actions.
use crate::app::command::{
    CloseWindow, Escape, Minimize, NewThread, NewWindow, NextEditor, OpenSettings,
    PasteTemplateLink, PreviousEditor, Quit, RestoreOfficialTemplate, Save, SearchSessions,
    ToggleExplorer, ToggleFiles, ToggleFullScreen, ToggleMarkdownSource, ToggleRightSidebar,
    ToggleWorkspaceView,
};
use gpui::*;

// App-level visibility commands need no window.
actions!(shell, [HideApp, HideOtherApps, ShowAllApps]);

/// Registers all cross-platform global keybindings using GPUI's `secondary-`
/// modifier (`Cmd` on macOS, `Ctrl` on Windows/Linux).
pub fn bind_keys(cx: &mut App) {
    bind_keys_for_conventions(crate::platform::conventions::Conventions::current(), cx);
}

/// Registers global keybindings for `conventions`.
pub fn bind_keys_for_conventions(
    conventions: crate::platform::conventions::Conventions,
    cx: &mut App,
) {
    crate::app::home::import_sources::bind_keys(cx);
    let shortcut = if conventions.has_macos_app_visibility_shortcuts {
        "ctrl-secondary-e"
    } else {
        "ctrl-alt-e"
    };
    cx.bind_keys([KeyBinding::new(
        shortcut,
        crate::features::sub_theme_catalog::OpenCreative,
        None,
    )]);
    cx.bind_keys([
        KeyBinding::new("secondary-,", OpenSettings, None),
        KeyBinding::new("secondary-alt-shift-0", RestoreOfficialTemplate, None),
        KeyBinding::new("secondary-s", Save, None),
        KeyBinding::new("secondary-w", CloseWindow, None),
        KeyBinding::new("secondary-q", Quit, None),
        KeyBinding::new("secondary-n", NewWindow, None),
        KeyBinding::new("secondary-t", NewThread, None),
        KeyBinding::new("secondary-k", SearchSessions, None),
        KeyBinding::new("secondary-\\", ToggleExplorer, None),
        KeyBinding::new("secondary-j", ToggleRightSidebar, None),
        KeyBinding::new("secondary-shift-e", ToggleFiles, None),
        KeyBinding::new("secondary-shift-a", ToggleWorkspaceView, None),
        KeyBinding::new("secondary-/", ToggleMarkdownSource, None),
        KeyBinding::new("secondary-shift-m", ToggleMarkdownSource, None),
        KeyBinding::new("secondary-v", PasteTemplateLink, Some("Homepage")),
    ]);
    cx.bind_keys([
        KeyBinding::new("ctrl-tab", NextEditor, None),
        KeyBinding::new("ctrl-shift-tab", PreviousEditor, None),
    ]);
    if conventions.has_macos_app_visibility_shortcuts {
        cx.bind_keys([
            KeyBinding::new("ctrl-secondary-f", ToggleFullScreen, None),
            KeyBinding::new("secondary-h", HideApp, None),
            KeyBinding::new("alt-secondary-h", HideOtherApps, None),
            KeyBinding::new("secondary-m", Minimize, None),
        ]);
    } else {
        cx.bind_keys([KeyBinding::new("f11", ToggleFullScreen, None)]);
    }
    // A global binding registered after Kit otherwise wins even when a
    // popover owns focus. Let the surface dismiss and restore focus first.
    cx.bind_keys([
        KeyBinding::new("escape", Escape, None),
        KeyBinding::new(
            "escape",
            gpui_kit::base::actions::Cancel,
            Some("PopoverContent"),
        ),
    ]);
    crate::app::explorer::bind_keys(cx);
    crate::app::file_mode::bind_keys(cx);
}

/// Application-scoped menu actions (hide/show and sub-theme switching).
pub fn on_app_actions(cx: &mut App) {
    cx.on_action(|_: &HideApp, cx| cx.hide());
    cx.on_action(|_: &HideOtherApps, cx| cx.hide_other_apps());
    cx.on_action(|_: &ShowAllApps, cx| cx.unhide_other_apps());
    use crate::features::sub_theme_catalog::{self, OpenThemesFolder, SelectSubTheme};
    use crate::features::{
        sub_theme_catalog::{NewCreative, OpenCreative, WearStyle},
        ui_templates::wear_style,
    };
    use crate::ui::appearance::ActiveAppearance as _;
    cx.on_action(|_: &OpenCreative, cx| open_creative(false, cx));
    cx.on_action(|_: &NewCreative, cx| open_creative(true, cx));
    cx.on_action(|a: &WearStyle, cx| {
        if let Some(prefs) = crate::app::windows::preferences(cx) {
            wear_style(&a.id, &prefs, cx);
        }
    });
    cx.on_action(|_: &OpenThemesFolder, cx| sub_theme_catalog::open_directory(cx));
    cx.on_action(|action: &SelectSubTheme, cx| {
        let Some(store) = crate::app::windows::preferences(cx) else {
            return;
        };
        let (dark, id) = (cx.is_dark(), action.id.clone());
        store.update(cx, |p, cx| p.change(|p| p.sub_theme_ids.set(dark, id), cx));
    });
}

fn open_creative(fresh: bool, cx: &mut App) {
    cx.defer(move |cx| {
        if let Some(prefs) = crate::app::windows::preferences(cx) {
            let height = cx
                .primary_display()
                .map(|d| d.bounds().size.height - px(95.))
                .unwrap_or(px(780.))
                .clamp(px(505.), px(780.));
            let bounds = crate::features::ui_templates::creative_bounds(cx)
                .map(|(_, editor)| editor)
                .unwrap_or_else(|| Bounds::centered(None, size(px(460.), height), cx));
            let mut options = crate::app::windows::window_options(bounds, true);
            options.kind = WindowKind::Floating;
            options.window_min_size = Some(size(px(380.), px(505.)));
            if let Some(bar) = &mut options.titlebar {
                bar.title = Some(crate::localization::t("creative.title").into());
            }
            crate::features::ui_templates::open_creative(prefs, fresh, options, cx);
        }
    });
}
