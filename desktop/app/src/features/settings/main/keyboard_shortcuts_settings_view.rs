//! Port of `KeyboardShortcutsSettingsView.tsx`: the shortcut reference with
//! its search, grouped by the area each shortcut works in, each line with its
//! alternative chords as keycaps. The chords are this platform's, read from
//! the live keymap (`keyboard_shortcuts::rows`).
use super::super::{
    keyboard_shortcuts as shortcuts, settings_workspace_surface::SettingsWorkspaceSurface,
};
use super::Page;
use crate::{
    localization::{t as tr, tf},
    platform::conventions::Conventions,
    theme::{self, Theme},
    ui::components::{Icon, IconButton, SettingsSection},
};
use gpui::{prelude::*, *};
use gpui_kit::{
    base::{h_flex, v_flex},
    component::Sizable as _,
};

/// `.desktop-shortcuts-settings { max-width: 840px }`.
const MAX_WIDTH: f32 = 840.;

impl SettingsWorkspaceSurface {
    pub(super) fn keyboard_shortcuts(
        &self,
        t: Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let query = self.shortcut_search.read(cx).text().to_owned();
        let conventions = Conventions::current();
        let rows = shortcuts::rows(&cx.key_bindings().borrow(), &conventions);
        let app = crate::app::windows::application_name();
        let label = |key: &str| tf(key, &[("app", app.into())]);
        let shown: Vec<(&shortcuts::Row, String)> = rows
            .iter()
            .filter_map(|row| {
                let text = label(row.entry.label);
                shortcuts::matches(row, &text, tr(row.entry.group.title()), &query)
                    .then_some((row, text))
            })
            .collect();
        let mut groups: Vec<shortcuts::Group> = Vec::new();
        for (row, _) in &shown {
            if !groups.contains(&row.entry.group) {
                groups.push(row.entry.group);
            }
        }
        let caption = theme::ty().ui.caption;
        let results = if groups.is_empty() {
            div()
                .py(px(32.))
                .w_full()
                .text_center()
                .text_color(t.muted)
                .child(tr("settings.shortcuts.noResults"))
                .into_any_element()
        } else {
            v_flex()
                .w_full()
                .gap(px(28.))
                .children(groups.into_iter().map(|group| {
                    let lines = shown
                        .iter()
                        .filter(|(row, _)| row.entry.group == group)
                        .map(|(row, text)| shortcut_line(row, text.clone(), t));
                    v_flex()
                        .w_full()
                        .child(
                            div()
                                .mb(px(5.))
                                .text_size(px(theme::ty().ui.body))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(t.text)
                                .child(tr(group.title())),
                        )
                        .child(
                            div()
                                .mb(px(10.))
                                .text_size(px(caption))
                                .line_height(px(caption * 1.55))
                                .text_color(t.muted)
                                .child(tr(group.scope())),
                        )
                        .child(table_header(t))
                        .children(lines)
                }))
                .into_any_element()
        };
        SettingsSection::new(tr(Page::KeyboardShortcuts.title()))
            .child(
                v_flex()
                    .id("keyboard-shortcuts")
                    .w_full()
                    .max_w(px(MAX_WIDTH))
                    .px(px(10.))
                    .child(
                        div()
                            .mb(px(22.))
                            .line_height(relative(1.55))
                            .text_color(t.muted)
                            .child(tr("settings.shortcuts.detail")),
                    )
                    .child(self.shortcut_search_field(&query, t, window, cx))
                    .child(results),
            )
            .into_any_element()
    }

    /// `.desktop-shortcuts-search`: the search glyph, the field, and a clear
    /// button once something is typed.
    fn shortcut_search_field(
        &self,
        query: &str,
        t: Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let focused = self
            .shortcut_search
            .read(cx)
            .focus_handle(cx)
            .is_focused(window);
        let clear = (!query.is_empty()).then(|| {
            IconButton::new("keyboard-shortcuts-clear", Icon::new("x").small())
                .label(tr("settings.shortcuts.clearSearch"))
                .no_tooltip()
                .color(t.muted)
                .on_click(cx.listener(|s, _, window, cx| {
                    s.shortcut_search.update(cx, |input, cx| input.clear(cx));
                    let focus = s.shortcut_search.read(cx).focus_handle(cx);
                    focus.focus(window, cx);
                    cx.notify();
                }))
        });
        h_flex()
            .id("keyboard-shortcuts-search")
            .debug_selector(|| "keyboard-shortcuts-search".into())
            .cursor(CursorStyle::IBeam)
            .on_click(cx.listener(|s, _, window, cx| {
                let focus = s.shortcut_search.read(cx).focus_handle(cx);
                focus.focus(window, cx);
            }))
            .mb(px(24.))
            .w_full()
            .min_w_0()
            .gap(px(8.))
            .px(px(10.))
            .py(px(4.))
            .min_h(px(theme::control()))
            .items_center()
            .rounded(px(7.))
            .border_1()
            .border_color(if focused { t.focus_ring } else { t.border })
            .bg(t.input)
            .text_color(t.muted)
            .child(Icon::new("search").small().color(t.muted))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_color(t.text)
                    .child(self.shortcut_search.clone()),
            )
            .children(clear)
    }
}

/// The table's column heads (`.desktop-shortcuts-table th`).
fn table_header(t: Theme) -> Div {
    let caption = theme::ty().ui.caption;
    h_flex()
        .w_full()
        .py(px(10.))
        .border_b_1()
        .border_color(t.border)
        .text_size(px(caption))
        .font_weight(FontWeight::MEDIUM)
        .text_color(t.muted)
        .child(
            div()
                .w(relative(0.49))
                .pr(px(16.))
                .child(tr("settings.shortcuts.action")),
        )
        .child(
            div()
                .flex_1()
                .text_right()
                .child(tr("settings.shortcuts.keys")),
        )
}

/// One shortcut: what it does, then its chords, "or" between alternatives.
fn shortcut_line(row: &shortcuts::Row, label: String, t: Theme) -> Div {
    let caption = theme::ty().ui.caption;
    let alternatives = row.chords.iter().enumerate().map(|(index, chord)| {
        h_flex()
            .gap(px(4.))
            .items_center()
            .when(index > 0, |d| {
                d.child(
                    div()
                        .pr(px(5.))
                        .text_size(px(caption))
                        .text_color(t.muted)
                        .child(tr("settings.shortcuts.or")),
                )
            })
            .children(chord.iter().map(|cap| keycap(cap.clone(), t)))
    });
    let id = row.entry.id;
    h_flex()
        .debug_selector(move || format!("shortcut-{id}"))
        .w_full()
        .py(px(10.))
        .items_center()
        .border_b_1()
        .border_color(t.border)
        .text_color(t.text)
        .child(div().w(relative(0.49)).pr(px(16.)).child(label))
        .child(
            h_flex()
                .flex_1()
                .min_w_0()
                .flex_wrap()
                .justify_end()
                .gap_x(px(10.))
                .gap_y(px(6.))
                .children(alternatives),
        )
}

/// `.desktop-shortcut-chord kbd`.
fn keycap(text: String, t: Theme) -> Div {
    let caption = theme::ty().ui.caption;
    div()
        .flex()
        .items_center()
        .justify_center()
        .min_w(px(23.))
        .min_h(px(24.))
        .px(px(5.))
        .py(px(2.))
        .rounded(px(4.))
        .border_1()
        .border_b_2()
        .border_color(t.border)
        .bg(t.panel)
        .text_size(px(caption))
        .line_height(px(caption * 1.2))
        .text_color(t.text)
        .child(text)
}
