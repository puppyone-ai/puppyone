//! Appearance styles, palette and layout. One package supplies one look.
use super::super::{
    preference_types::{LeftSidebarLayout, Preferences, WorkspaceView},
    settings_workspace_surface::SettingsWorkspaceSurface,
};
use super::AppearancePicker;
use super::choice_card::{Caption, choice_card, picture_frame};
use super::workspace_view_settings_view::view_picture;
use crate::{
    features::{
        sub_theme_catalog,
        ui_templates::{self, Style},
    },
    localization::{t as tr, tf},
    theme::{self, Theme},
    ui::appearance::ActiveAppearance as _,
    ui::components::{Button, ButtonVariant, Icon, SettingRow},
};
use gpui::{prelude::*, *};
use gpui_kit::base::{h_flex, v_flex};

const CARD_GAP: f32 = 12.;
/// Sidebar cards for custom packages; Official uses an equal-width grid.
const SIDEBAR_CARD: f32 = 118.;
const SIDEBAR_PICTURE: f32 = 56.;
/// Default curated presets shown alongside Official in the collapsed first row.
const FEATURED_STYLES: [&str; 4] = ["board", "paper", "soda", "celadon"];

/// The official sidebars; their cards keep the old segment selectors.
const LAYOUTS: [(LeftSidebarLayout, &str, &str); 6] = [
    (
        LeftSidebarLayout::ComputerGrid,
        "computerGrid",
        "computer-grid",
    ),
    (LeftSidebarLayout::Arc, "arc", "arc"),
    (LeftSidebarLayout::Tree, "tree", "tree"),
    (
        LeftSidebarLayout::ComputerRail,
        "computerRail",
        "computer-rail",
    ),
    (
        LeftSidebarLayout::MachineSections,
        "machineSections",
        "machine-sections",
    ),
    (LeftSidebarLayout::TwoLine, "twoLine", "two-line"),
];

/// A package id as people read it: `night-express` → "Night Express".
fn display_name(id: &str) -> String {
    id.split(['-', '_', '.', ' '])
        .filter(|w| !w.is_empty())
        .map(|w| {
            let mut chars = w.chars();
            chars
                .next()
                .map(|first| first.to_uppercase().chain(chars).collect::<String>())
                .unwrap_or_default()
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// The style the window wears: the chosen whole look, else the package
/// whose sidebar is chosen, else Official (`None`). A chosen package that
/// is no longer installed comes back as the second value; Official stands in.
fn current(prefs: &Preferences, styles: &[Style]) -> (Option<String>, Option<String>) {
    let exp = &prefs.experimental;
    let wanted = exp
        .workbench_template
        .clone()
        .or_else(|| exp.left_sidebar_template.as_ref().map(|(p, _)| p.clone()));
    match wanted {
        Some(id) if id == "default" || id == "official" => (None, None),
        Some(id) if styles.iter().any(|s| s.id == id) => (Some(id), None),
        Some(id) => (None, Some(id)),
        None => (None, None),
    }
}

/// An official sidebar drawn small in the colours: computer tiles over
/// rows, an indented tree, a rail beside rows, section heads, or rows of
/// two lines.
fn layout_picture(layout: LeftSidebarLayout, pack: &str, dark: bool, t: Theme) -> Div {
    let p = theme::pack_theme(pack, dark).with_agent_stage(true);
    let line = theme::alpha(p.muted, 0.32);
    let ink = theme::alpha(p.text, 0.55);
    let bar =
        move |width: f32, color: Rgba| div().w(relative(width)).h(px(3.)).rounded_full().bg(color);
    let row = move |width: f32| {
        h_flex()
            .w_full()
            .gap(px(3.))
            .items_center()
            .child(
                div()
                    .size(px(4.))
                    .flex_shrink_0()
                    .rounded(px(1.))
                    .bg(theme::alpha(p.muted, 0.55)),
            )
            .child(bar(width, line))
    };
    let tile = move |size: f32| {
        div()
            .size(px(size))
            .flex_shrink_0()
            .rounded(px(2.))
            .bg(theme::alpha(p.muted, 0.26))
    };
    let head = move |width: f32| bar(width, theme::alpha(p.muted, 0.5)).h(px(2.));
    let body = || {
        v_flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .gap(px(4.))
            .px(px(6.))
            .py(px(6.))
    };
    let content = match layout {
        LeftSidebarLayout::ComputerGrid => body()
            .child(
                h_flex()
                    .gap(px(3.))
                    .mb(px(2.))
                    .child(tile(10.))
                    .child(tile(10.))
                    .child(tile(10.)),
            )
            .child(row(0.75))
            .child(row(0.55))
            .child(row(0.65)),
        LeftSidebarLayout::Arc => body()
            .child(row(0.75))
            .child(row(0.55))
            .child(row(0.65))
            .child(
                h_flex()
                    .w_full()
                    .mt_auto()
                    .justify_center()
                    .gap(px(4.))
                    .child(tile(7.))
                    .child(tile(7.).bg(ink))
                    .child(tile(7.)),
            ),
        LeftSidebarLayout::Tree => body()
            .child(bar(0.55, ink))
            .child(div().w_full().pl(px(6.)).child(row(0.7)))
            .child(div().w_full().pl(px(6.)).child(row(0.5)))
            .child(bar(0.45, ink))
            .child(div().w_full().pl(px(6.)).child(row(0.6))),
        LeftSidebarLayout::ComputerRail => h_flex()
            .flex_1()
            .h_full()
            .items_stretch()
            .child(
                v_flex()
                    .w(px(16.))
                    .flex_shrink_0()
                    .gap(px(4.))
                    .py(px(6.))
                    .items_center()
                    .bg(theme::alpha(p.text, 0.04))
                    .border_r_1()
                    .border_color(p.divider)
                    .child(tile(8.))
                    .child(tile(8.))
                    .child(tile(8.)),
            )
            .child(
                body()
                    .child(row(0.75))
                    .child(row(0.5))
                    .child(row(0.65))
                    .child(row(0.55)),
            ),
        LeftSidebarLayout::MachineSections => body()
            .child(head(0.4))
            .child(row(0.75))
            .child(row(0.55))
            .child(head(0.35).mt(px(2.)))
            .child(row(0.65)),
        LeftSidebarLayout::TwoLine => body().gap(px(6.)).children([0.75, 0.6, 0.7].map(|w| {
            v_flex()
                .w_full()
                .gap(px(2.))
                .child(bar(w, ink))
                .child(bar(w - 0.2, line))
        })),
    };
    picture_frame(SIDEBAR_PICTURE, t).child(h_flex().size_full().bg(p.sidebar).child(content))
}

/// Keep cards in place on selection. A non-featured active package takes
/// the final slot, so returning from the gallery never hides the choice.
fn visible_styles<'a>(
    styles: &'a [Style],
    selected: Option<&str>,
    expanded: bool,
) -> Vec<&'a Style> {
    if expanded {
        return styles.iter().collect();
    }
    let mut shown: Vec<_> = FEATURED_STYLES
        .iter()
        .filter_map(|id| styles.iter().find(|style| &style.id == id))
        .collect();
    for style in styles {
        if shown.len() == FEATURED_STYLES.len() {
            break;
        }
        if !shown.iter().any(|s| s.id == style.id) {
            shown.push(style);
        }
    }
    if let Some(active) = styles.iter().find(|s| Some(s.id.as_str()) == selected)
        && !shown.iter().any(|s| s.id == active.id)
    {
        shown.pop();
        shown.push(active);
    }
    shown
}

/// Inset the real workspace image so its edges remain visible even if
/// the style and the settings sheet have the same background.
fn preview_picture(
    image: std::sync::Arc<RenderImage>,
    height: f32,
    tint: Option<Rgba>,
    t: Theme,
) -> Div {
    let mat = theme::mix(tint.unwrap_or(t.sidebar), t.muted, 0.53);
    picture_frame(height, t)
        .rounded(px(7.))
        .bg(mat)
        .p(px(if height > 100. { 10. } else { 6. }))
        .child(
            img(image)
                .size_full()
                .rounded(px(4.))
                .object_fit(ObjectFit::Cover),
        )
}

/// Fallback for custom packages that supply a raw wallpaper texture without a
/// rendered preview screenshot: paint the wallpaper with a translucent
/// miniature ADE workspace overlay so the card never looks like an empty tile.
fn wallpaper_picture(image: std::sync::Arc<RenderImage>, height: f32, dark: bool, t: Theme) -> Div {
    let base = theme::pack_theme(theme::DEFAULT_PACK, dark);
    let scrim = if dark {
        theme::alpha(base.canvas, 0.42)
    } else {
        theme::alpha(base.canvas, 0.36)
    };
    let sidebar_bg = theme::alpha(base.sidebar, 0.72);
    let card_bg = theme::alpha(base.panel_raised, 0.68);
    let divider = theme::alpha(base.text, 0.14);
    let line = theme::alpha(base.text, 0.34);
    let ink = theme::alpha(base.text, 0.62);
    let bar =
        move |width: f32, color: Rgba| div().w(relative(width)).h(px(3.)).rounded_full().bg(color);
    picture_frame(height, t)
        .relative()
        .child(
            img(image)
                .absolute()
                .inset_0()
                .size_full()
                .object_fit(ObjectFit::Cover),
        )
        .child(div().absolute().inset_0().bg(scrim))
        .child(
            h_flex()
                .relative()
                .size_full()
                .items_stretch()
                .child(
                    v_flex()
                        .w(relative(0.32))
                        .h_full()
                        .gap(px(4.))
                        .px(px(6.))
                        .py(px(7.))
                        .bg(sidebar_bg)
                        .border_r_1()
                        .border_color(divider)
                        .child(bar(0.72, line))
                        .child(bar(0.55, line))
                        .child(bar(0.66, line)),
                )
                .child(
                    v_flex()
                        .flex_1()
                        .h_full()
                        .gap(px(4.))
                        .px(px(8.))
                        .py(px(7.))
                        .child(h_flex().justify_end().child(bar(0.42, ink)))
                        .child(bar(0.76, line))
                        .child(bar(0.56, line))
                        .child(
                            div()
                                .mt_auto()
                                .h(px(12.))
                                .rounded(px(3.))
                                .border_1()
                                .border_color(divider)
                                .bg(card_bg),
                        ),
                ),
        )
}

/// A sidebar artwork picture that fills its frame cleanly.
fn artwork(image: std::sync::Arc<RenderImage>, height: f32, t: Theme) -> Div {
    picture_frame(height, t).child(img(image).size_full().object_fit(ObjectFit::Cover))
}

/// A package without a picture: a miniature window on its own page colour,
/// its lines in the default light or dark ink by the page's lightness.
fn tinted_picture(paper: Rgba, height: f32, t: Theme) -> Div {
    let light = paper.r * 0.299 + paper.g * 0.587 + paper.b * 0.114 > 0.55;
    let text = theme::pack_theme(theme::DEFAULT_PACK, !light).text;
    let ink = move |a: f32| theme::alpha(text, a);
    let bar =
        move |width: f32, a: f32| div().w(relative(width)).h(px(3.)).rounded_full().bg(ink(a));
    picture_frame(height, t).child(
        h_flex()
            .size_full()
            .items_stretch()
            .bg(paper)
            .child(
                v_flex()
                    .w(relative(0.32))
                    .gap(px(4.))
                    .px(px(5.))
                    .py(px(7.))
                    .bg(ink(0.05))
                    .border_r_1()
                    .border_color(ink(0.1))
                    .child(bar(0.7, 0.3))
                    .child(bar(0.55, 0.3))
                    .child(bar(0.65, 0.3)),
            )
            .child(
                v_flex()
                    .flex_1()
                    .gap(px(4.))
                    .px(px(8.))
                    .py(px(7.))
                    .child(bar(0.45, 0.6))
                    .child(bar(0.8, 0.3))
                    .child(bar(0.6, 0.3))
                    .child(
                        div()
                            .mt_auto()
                            .h(px(12.))
                            .rounded(px(3.))
                            .border_1()
                            .border_color(ink(0.18)),
                    ),
            ),
    )
}

fn colour_pill(id: &str, name: String, active: bool, t: Theme) -> gpui_kit::base::Button {
    let selector = format!("style-colors-{id}");
    let day = theme::pack_theme(id, false);
    let night = theme::pack_theme(id, true);
    let swatch = div()
        .relative()
        .size(px(22.))
        .rounded_full()
        .bg(linear_gradient(
            132.,
            linear_color_stop(theme::mix(night.sidebar, day.sidebar, 0.42), 0.49),
            linear_color_stop(day.sidebar, 0.51),
        ))
        .child(
            div()
                .absolute()
                .inset_0()
                .rounded_full()
                .border_1()
                .border_color(theme::alpha(day.text, 0.16)),
        )
        .child(
            div()
                .absolute()
                .right(px(1.))
                .bottom(px(1.))
                .size(px(9.))
                .rounded_full()
                .border_1()
                .border_color(day.canvas)
                .bg(day.accent),
        );
    gpui_kit::base::Button::new(SharedString::from(selector.clone()))
        .debug_selector(move || selector.clone())
        .accessibility_label(name.clone())
        .selected(active)
        .tooltip(crate::ui::components::tooltip(name))
        .flex()
        .items_center()
        .justify_center()
        .size(px(29.))
        .rounded_full()
        .border_1()
        .border_color(if active {
            t.text
        } else {
            theme::alpha(t.text, 0.)
        })
        .cursor(theme::clickable_cursor())
        .hover(move |s| s.border_color(t.muted))
        .child(swatch)
}

/// A quiet note under the cards, red for problems.
fn note(text: impl Into<SharedString>, color: Rgba) -> Div {
    div()
        .w_full()
        .px(px(2.))
        .text_size(px(theme::ty().ui.meta))
        .line_height(relative(1.45))
        .text_color(color)
        .child(text.into())
}

/// One catalog backs the compact row, the chooser and the preview. The
/// built-in style keeps its slot even when it has no bundled thumbnail.
struct Catalog {
    default: Option<Style>,
    styles: Vec<Style>,
    selected: Option<String>,
    missing: Option<String>,
}
impl Catalog {
    fn read(state: &Preferences, cx: &mut App) -> Self {
        let mut styles = ui_templates::global(cx).read(cx).styles();
        let default = styles
            .iter()
            .position(|s| s.id == "default")
            .map(|i| styles.remove(i));
        let (selected, missing) = current(state, &styles);
        Self {
            default,
            styles,
            selected,
            missing,
        }
    }
    fn active(&self) -> Option<&Style> {
        self.styles
            .iter()
            .find(|s| Some(s.id.as_str()) == self.selected.as_deref())
    }
}

fn preview(style: Option<&Style>, pack: &str, height: f32, dark: bool, t: Theme) -> Div {
    if let Some(image) = style.and_then(|s| s.preview.clone()) {
        return preview_picture(image, height, style.and_then(|s| s.tint), t);
    }
    if let Some(s) = style.filter(|s| s.id != "default") {
        if let Some(image) = s.picture.clone() {
            return wallpaper_picture(image, height, dark, t);
        }
        if s.colors {
            return view_picture(
                WorkspaceView::Agent,
                &sub_theme_catalog::style_id(&s.id),
                dark,
                height,
                t,
            );
        }
        if let Some(tint) = s.tint {
            return tinted_picture(tint, height, t);
        }
    } else if let Some(image) = ui_templates::official_preview(dark) {
        return preview_picture(image, height, None, t);
    }
    view_picture(WorkspaceView::Agent, pack, dark, height, t)
}

impl SettingsWorkspaceSurface {
    pub(super) fn style_preview(
        &self,
        state: &Preferences,
        height: f32,
        t: Theme,
        cx: &mut App,
    ) -> Div {
        let dark = cx.is_dark();
        let pack = sub_theme_catalog::worn(state, dark, cx);
        if state.workspace_view == WorkspaceView::Files {
            return view_picture(WorkspaceView::Files, &pack, dark, height, t);
        }
        let catalog = Catalog::read(state, cx);
        preview(
            catalog.active().or(catalog.default.as_ref()),
            &pack,
            height,
            dark,
            t,
        )
    }

    pub(super) fn style_gallery(
        &self,
        state: &Preferences,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        let catalog = Catalog::read(state, cx);
        self.style_grid(&catalog, state, true, t, cx)
    }

    fn style_grid(
        &self,
        catalog: &Catalog,
        state: &Preferences,
        expanded: bool,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        let dark = cx.is_dark();
        let templates = ui_templates::global(cx);
        let store = templates.read(cx);
        let pack = sub_theme_catalog::effective(state.sub_theme_ids.get(dark));
        let visible = visible_styles(&catalog.styles, catalog.selected.as_deref(), expanded);
        let items = std::iter::once(catalog.default.as_ref()).chain(visible.into_iter().map(Some));
        let height = if expanded { 98. } else { 82. };
        let choices = items.map(|style| {
            let id = style.map_or("default", |s| s.id.as_str());
            let official = id == "default";
            let label = if official {
                tr("settings.appearance.style.official").to_owned()
            } else {
                store
                    .creative_name(id)
                    .map(str::to_owned)
                    .unwrap_or_else(|| display_name(id))
            };
            let tag = if store.switching_style() == Some(id) {
                Some(tr("creative.opening").into())
            } else if store.creative_native(id) {
                Some("GPUI".into())
            } else {
                (!official && style.is_some_and(|s| !s.themed && !s.colors))
                    .then(|| tr("settings.appearance.style.sidebarOnly").into())
            };
            let prefix = if expanded { "gallery" } else { "style" };
            let selector = format!("{prefix}-{}", if official { "official" } else { id });
            let active = catalog.selected.as_deref().unwrap_or("default") == id;
            let chosen = id.to_owned();
            choice_card(
                selector,
                Caption::new(label).tag(tag),
                active,
                None,
                preview(style, &pack, height, dark, t),
                t,
            )
            .on_click(cx.listener(move |s, _, _, cx| {
                if expanded {
                    s.dismiss_appearance_picker(cx);
                }
                ui_templates::wear_style(&chosen, &s.preferences, cx)
            }))
        });
        div()
            .w_full()
            .grid()
            .grid_cols(if expanded { 4 } else { 5 })
            .gap(px(CARD_GAP))
            .children(choices)
    }

    pub(super) fn style_section(
        &self,
        state: &Preferences,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        let catalog = Catalog::read(state, cx);
        let dark = cx.is_dark();
        let pack = sub_theme_catalog::effective(state.sub_theme_ids.get(dark));
        let templates = ui_templates::global(cx);
        let header = h_flex()
            .w_full()
            .justify_between()
            .text_size(px(theme::ty().ui.meta))
            .font_weight(FontWeight::MEDIUM)
            .text_color(t.muted)
            .child(tr("settings.appearance.style.title"))
            .when(catalog.styles.len() > FEATURED_STYLES.len(), |h| {
                h.child(
                    Button::new("style-toggle-all")
                        .variant(ButtonVariant::Ghost)
                        .label(tf(
                            "settings.appearance.style.showAll",
                            &[("count", (catalog.styles.len() + 1).to_string().into())],
                        ))
                        .trailing(Icon::new("chevron-right"))
                        .on_click(cx.listener(|s, _, _, cx| {
                            s.show_appearance_picker(AppearancePicker::Styles, cx)
                        })),
                )
            });
        let mut section = v_flex().w_full().gap(px(6.)).child(
            v_flex()
                .w_full()
                .px(px(10.))
                .gap(px(8.))
                .child(header)
                .child(self.style_grid(&catalog, state, false, t, cx)),
        );
        let store = templates.read(cx);
        let sidebar = match catalog.active() {
            None => {
                section = section.child(self.colors_picker(state, &pack, dark, t));
                let layout = store.settings_layout(state);
                let (_, key, _) = LAYOUTS
                    .iter()
                    .find(|(l, _, _)| *l == layout)
                    .expect("all sidebar layouts");
                let name = tr(&format!("settings.experimental.leftSidebarLayout.{key}")).to_owned();
                let icon = match layout {
                    LeftSidebarLayout::ComputerGrid => "layout-grid",
                    LeftSidebarLayout::Tree => "list-tree",
                    LeftSidebarLayout::ComputerRail => "panel-left",
                    LeftSidebarLayout::MachineSections => "rows-3",
                    LeftSidebarLayout::TwoLine => "list",
                    LeftSidebarLayout::Arc => "monitor",
                };
                Some((name, icon))
            }
            Some(style) if style.views.len() > 1 => {
                let view = state
                    .experimental
                    .left_sidebar_template
                    .as_ref()
                    .filter(|(id, view)| id == &style.id && style.views.contains(view))
                    .map_or(&style.views[0], |(_, view)| view);
                Some((display_name(view), "panel-left"))
            }
            Some(_) => None,
        };
        section
            .when_some(sidebar, |s, (label, icon)| {
                s.child(
                    SettingRow::new(tr("settings.experimental.leftSidebarLayout.title")).control(
                        Button::new("appearance-sidebar")
                            .variant(ButtonVariant::Ghost)
                            .icon(icon)
                            .label(label)
                            .trailing(Icon::new("chevron-right"))
                            .on_click(cx.listener(|s, _, _, cx| {
                                s.show_appearance_picker(AppearancePicker::Sidebar, cx)
                            })),
                    ),
                )
            })
            .children(catalog.missing.map(|id| {
                note(
                    tf(
                        "settings.appearance.style.missing",
                        &[("name", display_name(&id).into())],
                    ),
                    t.danger,
                )
            }))
            .children(
                store
                    .diagnostic()
                    .map(|error| note(error.to_owned(), t.danger)),
            )
    }

    pub(super) fn ide_colors(&self, state: &Preferences, t: Theme, cx: &App) -> Div {
        let dark = cx.is_dark();
        self.colors_picker(
            state,
            &sub_theme_catalog::effective(state.sub_theme_ids.get(dark)),
            dark,
            t,
        )
    }

    fn colors_picker(&self, state: &Preferences, pack: &str, dark: bool, t: Theme) -> Div {
        let requested = state.sub_theme_ids.get(dark).to_owned();
        let colours: Vec<_> = theme::pack_choices()
            .map(|(id, name)| (id.to_owned(), name.to_owned()))
            .collect();
        let offered = colours.iter().any(|(id, _)| *id == requested);
        let lit = if offered {
            requested.clone()
        } else {
            pack.to_owned()
        };
        let missing = (!offered).then(|| {
            tf(
                "settings.appearance.themes.missing",
                &[("id", requested.clone().into())],
            )
        });
        let selected_name = colours
            .iter()
            .find(|(id, _)| *id == lit)
            .map(|(_, n)| n.clone());
        let pills = h_flex()
            .min_w_0()
            .justify_end()
            .text_size(px(theme::ty().ui.meta))
            .text_color(t.muted)
            .children(selected_name)
            .flex_wrap()
            .gap(px(6.))
            .children(colours.into_iter().map(|(id, name)| {
                let prefs = self.preferences.clone();
                colour_pill(&id, name, id == lit, t).on_click(move |_, _, cx| {
                    let id = id.clone();
                    prefs.update(cx, |p, cx| p.change(|p| p.sub_theme_ids.set(dark, id), cx))
                })
            }));

        // The content font can stand in for the colours' own.
        let font_prefs = self.preferences.clone();
        let font_override = (state.fonts.content_font
            != crate::typography::fonts::ContentFont::FollowTheme)
            .then(|| {
                h_flex()
                    .gap(px(8.))
                    .items_baseline()
                    .text_size(px(theme::ty().ui.hint))
                    .line_height(relative(1.45))
                    .text_color(t.subtle)
                    .child(tr("settings.appearance.themes.contentFontOverride"))
                    .child(
                        div()
                            .id("use-theme-font")
                            .cursor(theme::clickable_cursor())
                            .text_color(t.accent_text)
                            .whitespace_nowrap()
                            .hover(move |s| s.text_color(t.text).underline())
                            .child(tr("settings.appearance.themes.useThemeFont"))
                            .on_click(move |_, _, cx| {
                                font_prefs.update(cx, |p, cx| {
                                    p.change(
                                        |p| {
                                            p.fonts.content_font =
                                                crate::typography::fonts::ContentFont::FollowTheme
                                        },
                                        cx,
                                    )
                                })
                            }),
                    )
            });

        v_flex()
            .gap(px(6.))
            .child(SettingRow::new(tr("settings.appearance.style.colors")).control(pills))
            .children(missing.map(|m| note(m, t.danger)))
            .children(font_override)
    }

    pub(super) fn sidebar_choices(&self, state: &Preferences, t: Theme, cx: &mut App) -> Div {
        let dark = cx.is_dark();
        let catalog = Catalog::read(state, cx);
        let pack = sub_theme_catalog::worn(state, dark, cx);
        if let Some(style) = catalog.active() {
            return self.package_sidebars(state, style, &pack, dark, t, cx);
        }
        let templates = ui_templates::global(cx);
        let layout = templates.read(cx).settings_layout(state);
        let sidebars = div()
            .w_full()
            .grid()
            .grid_cols(3)
            .gap(px(CARD_GAP))
            .children(LAYOUTS.into_iter().map(|(choice, key, slug)| {
                let prefs = self.preferences.clone();
                choice_card(
                    format!("experimental-left-sidebar-layout-{slug}"),
                    Caption::new(tr(&format!(
                        "settings.experimental.leftSidebarLayout.{key}"
                    ))),
                    layout == choice,
                    None,
                    layout_picture(choice, &pack, dark, t),
                    t,
                )
                .on_click(move |_, _, cx| {
                    prefs.update(cx, |p, cx| {
                        p.change(
                            |p| {
                                p.experimental.left_sidebar_layout = choice;
                                p.experimental.left_sidebar_template = None;
                            },
                            cx,
                        )
                    })
                })
            }));

        v_flex()
            .w_full()
            .gap(px(14.))
            .child(sidebars)
            .child(self.ade_sidebar(state, cx))
    }

    /// A package's own sidebars, when it brings more than one.
    fn package_sidebars(
        &self,
        state: &Preferences,
        style: &Style,
        pack: &str,
        dark: bool,
        t: Theme,
        cx: &mut App,
    ) -> Div {
        let templates = ui_templates::global(cx);
        let chosen = state.experimental.left_sidebar_template.clone();
        let cards = style.views.iter().map(|view| {
            let prefs = self.preferences.clone();
            let choice = (style.id.clone(), view.clone());
            let picture = match templates.read(cx).view_picture(&style.id, view) {
                Some(image) => artwork(image, SIDEBAR_PICTURE, t),
                None => layout_picture(LeftSidebarLayout::Tree, pack, dark, t),
            };
            choice_card(
                format!("style-sidebar-{}-{view}", style.id),
                Caption::new(display_name(view)),
                chosen.as_ref() == Some(&choice),
                Some(SIDEBAR_CARD),
                picture,
                t,
            )
            .on_click(move |_, _, cx| {
                let choice = choice.clone();
                prefs.update(cx, |p, cx| {
                    p.change(|p| p.experimental.left_sidebar_template = Some(choice), cx)
                })
            })
        });
        h_flex()
            .w_full()
            .flex_wrap()
            .gap(px(8.))
            .children(cards.collect::<Vec<_>>())
    }
}

#[cfg(test)]
#[path = "../../../../../../tests/regression/settings/unit/po_app/settings/main/style_settings_view.rs"]
mod unit_tests;
