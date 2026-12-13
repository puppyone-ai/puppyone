//! Appearance's Style (ADE View) and Colors (IDE View): one package is one
//! whole look. Official and installed packages render as full-width preview
//! cards (one curated row of 4 by default, expandable to all installed styles),
//! with "+ New style" in the section header and the chosen style's variants
//! beneath the cards.
use super::super::{
    preference_types::{LeftSidebarLayout, Preferences, WorkspaceView},
    settings_workspace_surface::SettingsWorkspaceSurface,
};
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
    ui::components::{Icon, MenuItem, PopoverMenu, ProductIcon, SettingsSubsection},
};
use gpui::{prelude::*, *};
use gpui_kit::{
    base::{h_flex, v_flex},
    component::Sizable as _,
};

/// Four responsive cards per row inside the full-width Style grid.
const CARD_GAP: f32 = 8.;
const PICTURE: f32 = 90.;
/// Sidebar cards for custom packages; Official's five sidebars fill a 5-col grid.
const SIDEBAR_CARD: f32 = 118.;
const SIDEBAR_PICTURE: f32 = 56.;
/// Default curated presets shown alongside Official in the collapsed first row.
const FEATURED_STYLES: [&str; 3] = ["board", "paper", "soda"];

/// The official sidebars; their cards keep the old segment selectors.
const LAYOUTS: [(LeftSidebarLayout, &str, &str); 5] = [
    (
        LeftSidebarLayout::ComputerGrid,
        "computerGrid",
        "computer-grid",
    ),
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
        Some(id) if styles.iter().any(|s| s.id == id) => (Some(id), None),
        Some(id) => (None, Some(id)),
        None => (None, None),
    }
}

/// Wear `style`: its whole look if it has one, its sidebar if it has any
/// (keeping the one already chosen from it), Official for the rest.
fn wear(prefs: &mut Preferences, style: &Style) {
    let exp = &mut prefs.experimental;
    exp.workbench_template = style.themed.then(|| style.id.clone());
    let kept = exp
        .left_sidebar_template
        .as_ref()
        .is_some_and(|(package, view)| *package == style.id && style.views.contains(view));
    if !kept {
        exp.left_sidebar_template = style
            .views
            .first()
            .map(|view| (style.id.clone(), view.clone()));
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

/// Select which package styles to display after `Official`:
/// - when `expanded`, all styles in catalog order;
/// - when collapsed, up to 3 styles (total 4 cards with Official), always
///   including the currently active package first, then `FEATURED_STYLES`, then
///   remaining packages in catalog order.
fn visible_styles<'a>(
    styles: &'a [Style],
    selected: Option<&str>,
    expanded: bool,
) -> Vec<&'a Style> {
    if expanded || styles.len() <= FEATURED_STYLES.len() {
        return styles.iter().collect();
    }
    let mut picked: Vec<&'a Style> = Vec::with_capacity(FEATURED_STYLES.len());
    let mut push_unique = |style: &'a Style| {
        if picked.len() < FEATURED_STYLES.len() && !picked.iter().any(|s| s.id == style.id) {
            picked.push(style);
        }
    };
    if let Some(active) = selected
        && let Some(style) = styles.iter().find(|s| s.id == active)
    {
        push_unique(style);
    }
    for id in FEATURED_STYLES {
        if let Some(style) = styles.iter().find(|s| s.id == id) {
            push_unique(style);
        }
    }
    for style in styles {
        push_unique(style);
    }
    picked
}

/// A real rendered window preview thumbnail, filling its 16:10 frame cleanly.
fn preview_picture(image: std::sync::Arc<RenderImage>, height: f32, t: Theme) -> Div {
    picture_frame(height, t).child(img(image).size_full().object_fit(ObjectFit::Cover))
}

/// Fallback for custom packages that supply a raw wallpaper texture without a
/// rendered preview screenshot: paint the wallpaper with a translucent
/// miniature ADE workspace overlay so the card never looks like an empty tile.
fn wallpaper_picture(
    image: std::sync::Arc<RenderImage>,
    height: f32,
    dark: bool,
    t: Theme,
) -> Div {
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

/// A theme as a tiny window: sidebar, page, an accent line and a text line.
fn colour_chip(p: &Theme) -> Div {
    div()
        .relative()
        .flex_shrink_0()
        .w(px(22.))
        .h(px(16.))
        .rounded(px(4.))
        .overflow_hidden()
        .bg(p.canvas)
        .border_1()
        .border_color(theme::alpha(p.text, 0.18))
        .child(
            div()
                .absolute()
                .left_0()
                .top_0()
                .bottom_0()
                .w(px(8.))
                .bg(p.sidebar),
        )
        .child(
            div()
                .absolute()
                .left(px(11.))
                .top(px(4.))
                .w(px(7.))
                .h(px(2.))
                .rounded_full()
                .bg(p.accent),
        )
        .child(
            div()
                .absolute()
                .left(px(11.))
                .top(px(8.))
                .w(px(5.))
                .h(px(2.))
                .rounded_full()
                .bg(theme::alpha(p.text, 0.55)),
        )
}

/// A colour choice: its chip and name, lit like a card when chosen.
fn colour_pill(
    id: &str,
    name: String,
    active: bool,
    dark: bool,
    t: Theme,
) -> gpui_kit::base::Button {
    let hover_border = theme::mix(t.accent, t.border, 0.42);
    let hover_bg = theme::mix(t.selected, t.panel, 0.72);
    let selector = format!("style-colors-{id}");
    gpui_kit::base::Button::new(SharedString::from(selector.clone()))
        .debug_selector(move || selector.clone())
        .accessibility_label(name.clone())
        .selected(active)
        .flex()
        .items_center()
        .gap(px(7.))
        .h(px(28.))
        .pl(px(5.))
        .pr(px(10.))
        .border_1()
        .rounded(px(7.))
        .cursor(theme::clickable_cursor())
        .text_size(px(theme::ty().ui.hint))
        .when(active, |b| {
            b.border_color(hover_border)
                .bg(hover_bg)
                .text_color(t.text)
                .font_weight(FontWeight::MEDIUM)
        })
        .when(!active, |b| {
            b.border_color(t.border_subtle)
                .bg(theme::alpha(t.panel_raised, 0.82))
                .text_color(t.muted)
                .hover(move |s| s.border_color(hover_border).bg(hover_bg).text_color(t.text))
        })
        .child(colour_chip(&theme::pack_theme(id, dark)))
        .child(name)
}

/// A labelled line of choices inside the variants panel.
fn variant_row(label: SharedString, body: impl IntoElement, t: Theme) -> Div {
    v_flex()
        .gap(px(7.))
        .child(
            div()
                .text_size(px(theme::ty().ui.meta))
                .text_color(t.subtle)
                .child(label),
        )
        .child(body)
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

impl SettingsWorkspaceSurface {
    /// Full-width Style section for ADE View: a compact header bar with
    /// `Show all` and `+ New style`, one curated row of 4 preview cards
    /// (expandable to all installed styles), and the selected style's variants.
    pub(super) fn style_section(
        &self,
        state: &Preferences,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        let dark = cx.is_dark();
        let templates = ui_templates::global(cx);
        let styles = templates.read(cx).styles();
        let (selected, missing) = current(state, &styles);
        // Official's colours are the chosen Sub Theme; a style may bring its own.
        let pack = sub_theme_catalog::effective(state.sub_theme_ids.get(dark));
        let worn = sub_theme_catalog::worn(state, dark, cx);
        let can_expand = styles.len() > FEATURED_STYLES.len();
        let total_styles = styles.len() + 1;

        let prefs = self.preferences.clone();
        let official_picture = match ui_templates::official_preview(dark) {
            Some(image) => preview_picture(image, PICTURE, t),
            None => view_picture(WorkspaceView::Agent, &pack, dark, PICTURE, t),
        };
        let official = choice_card(
            "style-official",
            Caption::new(tr("settings.appearance.style.official")),
            selected.is_none(),
            None,
            official_picture,
            t,
        )
        .on_click(move |_, _, cx| {
            prefs.update(cx, |p, cx| {
                p.change(
                    |p| {
                        p.experimental.workbench_template = None;
                        p.experimental.left_sidebar_template = None;
                    },
                    cx,
                )
            })
        });
        let shown = visible_styles(&styles, selected.as_deref(), self.styles_expanded);
        let packages = shown.into_iter().map(|style| {
            let prefs = self.preferences.clone();
            let colors = style.colors.then(|| sub_theme_catalog::style_id(&style.id));
            let picture = match (&style.preview, &style.picture, &colors, style.tint) {
                (Some(image), ..) => preview_picture(image.clone(), PICTURE, t),
                (None, Some(image), ..) => wallpaper_picture(image.clone(), PICTURE, dark, t),
                (None, None, Some(colors), _) => {
                    view_picture(WorkspaceView::Agent, colors, dark, PICTURE, t)
                }
                (None, None, None, Some(tint)) => tinted_picture(tint, PICTURE, t),
                (None, None, None, None) => {
                    view_picture(WorkspaceView::Agent, &pack, dark, PICTURE, t)
                }
            };
            let tag = (!style.themed && !style.colors)
                .then(|| tr("settings.appearance.style.sidebarOnly").into());
            let chosen = style.clone();
            choice_card(
                format!("style-{}", style.id),
                Caption::new(display_name(&style.id)).tag(tag),
                selected.as_deref() == Some(style.id.as_str()),
                None,
                picture,
                t,
            )
            .on_click(move |_, _, cx| prefs.update(cx, |p, cx| p.change(|p| wear(p, &chosen), cx)))
        });

        let toggle_all = can_expand.then(|| {
            let expanded = self.styles_expanded;
            let label: SharedString = if expanded {
                tr("settings.appearance.style.showLess").into()
            } else {
                tf(
                    "settings.appearance.style.showAll",
                    &[("count", total_styles.to_string().into())],
                )
                .into()
            };
            let icon = if expanded {
                "chevron-up"
            } else {
                "chevron-down"
            };
            gpui_kit::base::Button::new("style-toggle-all")
                .debug_selector(|| "style-toggle-all".into())
                .accessibility_label(label.clone())
                .flex()
                .items_center()
                .gap(px(4.))
                .h(px(26.))
                .px(px(8.))
                .rounded(px(6.))
                .cursor(theme::clickable_cursor())
                .text_size(px(theme::ty().ui.meta))
                .text_color(t.muted)
                .hover(move |s| s.bg(t.hover).text_color(t.text))
                .child(label)
                .child(Icon::new(icon).with_size(px(12.)).color(t.subtle))
                .on_click(cx.listener(|s, _, _, cx| {
                    s.styles_expanded = !s.styles_expanded;
                    cx.notify();
                }))
        });

        let header = h_flex()
            .w_full()
            .min_h(px(26.))
            .items_center()
            .justify_between()
            .gap(px(10.))
            .child(
                div()
                    .text_size(px(theme::ty().ui.meta))
                    .line_height(px(18.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(t.subtle)
                    .child(tr("settings.appearance.style.title")),
            )
            .child(
                h_flex()
                    .items_center()
                    .gap(px(6.))
                    .children(toggle_all)
                    .child(self.new_style(&templates, t)),
            );

        let grid = div()
            .w_full()
            .grid()
            .grid_cols(4)
            .gap(px(CARD_GAP))
            .child(official)
            .children(packages);

        let variants = match &selected {
            None => Some(self.official_variants(state, &pack, dark, t, cx)),
            Some(id) => styles
                .iter()
                .find(|s| &s.id == id)
                .filter(|s| s.views.len() > 1)
                .map(|s| self.package_sidebars(state, s, &worn, dark, t, cx)),
        };
        let missing = missing.map(|id| {
            note(
                tf(
                    "settings.appearance.style.missing",
                    &[("name", display_name(&id).into())],
                ),
                t.danger,
            )
        });
        let problem = templates
            .read(cx)
            .diagnostic()
            .map(|error| note(error.to_owned(), t.danger));

        v_flex()
            .w_full()
            .px(px(10.))
            .gap(px(10.))
            .child(header)
            .child(grid)
            .children(missing)
            .children(problem)
            .children(variants)
    }

    /// Standalone Colors subsection for IDE View (where ADE's Style picker is hidden).
    pub(super) fn ide_colors(
        &self,
        state: &Preferences,
        t: Theme,
        cx: &App,
    ) -> SettingsSubsection {
        let dark = cx.is_dark();
        let pack = sub_theme_catalog::effective(state.sub_theme_ids.get(dark));
        SettingsSubsection::new()
            .title(tr("settings.appearance.style.colors"))
            .child(
                div()
                    .w_full()
                    .px(px(10.))
                    .py(px(4.))
                    .child(self.colors_picker(state, &pack, dark, t)),
            )
    }

    /// Compact "+ New style" header button and its menu: start a template from
    /// a copy of Official, open theme.rs, or open the exported styles folder.
    fn new_style(&self, templates: &Entity<ui_templates::TemplateStore>, t: Theme) -> PopoverMenu {
        let label: SharedString = tr("settings.appearance.style.new").into();
        let trigger = gpui_kit::base::Button::new("style-new")
            .debug_selector(|| "style-new".into())
            .accessibility_label(label.clone())
            .flex()
            .items_center()
            .gap(px(5.))
            .h(px(26.))
            .px(px(9.))
            .rounded(px(6.))
            .border_1()
            .border_color(t.border_subtle)
            .bg(theme::alpha(t.panel_raised, 0.72))
            .cursor(theme::clickable_cursor())
            .text_size(px(theme::ty().ui.meta))
            .text_color(t.muted)
            .hover(move |s| {
                s.border_color(t.border)
                    .bg(t.hover)
                    .text_color(t.text)
            })
            .child(Icon::new("plus").with_size(px(12.)).color(t.subtle))
            .child(label);
        let source = templates.clone();
        let folder = templates.clone();
        let colours = templates.clone();
        PopoverMenu::new("style-new-menu")
            .anchor(Anchor::TopRight)
            .offset(px(4.))
            .trigger(trigger)
            .menu(move |menu, _, _| {
                menu.item(
                    MenuItem::new(tr("settings.appearance.style.openSource"))
                        .icon("copy")
                        .selector("style-new-copy")
                        .on_click(move |_, cx| source.update(cx, |s, cx| s.open_source(cx))),
                )
                .item(
                    MenuItem::new(tr("settings.appearance.style.showTheme"))
                        .icon("plus")
                        .selector("style-new-colors")
                        .on_click(move |_, cx| colours.update(cx, |s, cx| s.open_theme(cx))),
                )
                .separator()
                .item(
                    MenuItem::new(tr("settings.appearance.style.folder"))
                        .product_icon(ProductIcon::Folder)
                        .selector("style-new-folder")
                        .on_click(move |_, cx| folder.update(cx, |s, cx| s.open_directory(cx))),
                )
            })
    }

    /// Official colour pills (shared between Official's variants in ADE and
    /// the standalone Colors subsection in IDE).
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
        let pills = h_flex()
            .flex_wrap()
            .gap(px(6.))
            .children(colours.into_iter().map(|(id, name)| {
                let prefs = self.preferences.clone();
                colour_pill(&id, name, id == lit, dark, t).on_click(move |_, _, cx| {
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
            .child(pills)
            .children(missing.map(|m| note(m, t.danger)))
            .children(font_override)
    }

    /// Official's own variants: its colours and its five sidebars.
    fn official_variants(
        &self,
        state: &Preferences,
        pack: &str,
        dark: bool,
        t: Theme,
        cx: &mut App,
    ) -> Div {
        let templates = ui_templates::global(cx);
        let layout = templates.read(cx).settings_layout(state);
        let sidebars = div()
            .w_full()
            .grid()
            .grid_cols(5)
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
                    layout_picture(choice, pack, dark, t),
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

        variants_panel(t)
            .child(variant_row(
                tr("settings.appearance.style.colors").into(),
                self.colors_picker(state, pack, dark, t),
                t,
            ))
            .child(variant_row(
                tr("settings.appearance.style.sidebar").into(),
                sidebars,
                t,
            ))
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
        variants_panel(t).child(variant_row(
            tr("settings.appearance.style.sidebar").into(),
            h_flex()
                .flex_wrap()
                .gap(px(6.))
                .children(cards.collect::<Vec<_>>()),
            t,
        ))
    }
}

/// The panel under the cards that holds the chosen style's variants.
fn variants_panel(t: Theme) -> Div {
    v_flex()
        .w_full()
        .gap(px(14.))
        .p(px(12.))
        .rounded(px(8.))
        .border_1()
        .border_color(t.border_subtle)
        .bg(theme::alpha(t.text, 0.025))
}

#[cfg(test)]
mod unit_tests {
    use super::*;
    use core::prelude::v1::test;

    fn style(id: &str, themed: bool, views: &[&str]) -> Style {
        Style {
            id: id.into(),
            themed,
            views: views.iter().map(|v| v.to_string()).collect(),
            colors: false,
            preview: None,
            picture: None,
            tint: None,
        }
    }

    #[test]
    fn collapsed_styles_show_featured_and_promote_selected() {
        let styles = [
            style("board", true, &[]),
            style("celadon", true, &[]),
            style("headline", true, &[]),
            style("metro", true, &[]),
            style("paper", true, &[]),
            style("soda", true, &[]),
        ];
        let collapsed: Vec<&str> = visible_styles(&styles, None, false)
            .into_iter()
            .map(|s| s.id.as_str())
            .collect();
        assert_eq!(collapsed, ["board", "paper", "soda"]);

        let promoted: Vec<&str> = visible_styles(&styles, Some("metro"), false)
            .into_iter()
            .map(|s| s.id.as_str())
            .collect();
        assert_eq!(promoted, ["metro", "board", "paper"]);

        let expanded: Vec<&str> = visible_styles(&styles, None, true)
            .into_iter()
            .map(|s| s.id.as_str())
            .collect();
        assert_eq!(
            expanded,
            ["board", "celadon", "headline", "metro", "paper", "soda"]
        );
    }

    #[test]
    fn package_ids_read_as_names() {
        assert_eq!(display_name("night-express"), "Night Express");
        assert_eq!(display_name("afterglow"), "Afterglow");
        assert_eq!(display_name("my_template"), "My Template");
    }

    /// One package is one look: choosing it sets its whole look and its
    /// sidebar together, and Official clears both.
    #[test]
    fn a_style_sets_its_look_and_sidebar_together() {
        let afterglow = style("afterglow", true, &["radio"]);
        let midnight = style("midnight", false, &["express", "sunset"]);
        let styles = [afterglow.clone(), midnight.clone()];
        let mut prefs = Preferences::default();
        assert_eq!(current(&prefs, &styles), (None, None));

        wear(&mut prefs, &afterglow);
        assert_eq!(
            prefs.experimental.workbench_template.as_deref(),
            Some("afterglow")
        );
        assert_eq!(
            prefs.experimental.left_sidebar_template,
            Some(("afterglow".into(), "radio".into()))
        );
        assert_eq!(current(&prefs, &styles), (Some("afterglow".into()), None));

        // A sidebar-only package wears Official for the rest.
        wear(&mut prefs, &midnight);
        assert_eq!(prefs.experimental.workbench_template, None);
        assert_eq!(
            prefs.experimental.left_sidebar_template,
            Some(("midnight".into(), "express".into()))
        );
        // Choosing it again keeps the sidebar already chosen from it.
        prefs.experimental.left_sidebar_template = Some(("midnight".into(), "sunset".into()));
        wear(&mut prefs, &midnight);
        assert_eq!(
            prefs.experimental.left_sidebar_template,
            Some(("midnight".into(), "sunset".into()))
        );
        assert_eq!(current(&prefs, &styles), (Some("midnight".into()), None));
    }

    /// A package that has gone missing is reported and Official stands in.
    #[test]
    fn a_missing_package_falls_back_to_official() {
        let mut prefs = Preferences::default();
        prefs.experimental.workbench_template = Some("gone".into());
        assert_eq!(current(&prefs, &[]), (None, Some("gone".into())));
    }
}
