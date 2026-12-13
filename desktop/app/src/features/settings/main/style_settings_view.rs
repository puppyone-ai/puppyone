//! Appearance's Style (`appearance-redesign/v1.1.html`): one package is one
//! whole look. Official and every installed package are picture cards, and
//! the selected one lists only its own colours and sidebars beneath it. A
//! package that brings only a sidebar wears Official for the rest.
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
    ui::components::{Icon, MenuItem, PopoverMenu, ProductIcon, SettingRow},
};
use gpui::{prelude::*, *};
use gpui_kit::{
    base::{h_flex, v_flex},
    component::Sizable as _,
};
use std::rc::Rc;

const CARD: f32 = 148.;
const PICTURE: f32 = 84.;
/// Three cards and their two 6px gaps.
const COLUMN: f32 = 3. * CARD + 2. * 6.;
const SIDEBAR_CARD: f32 = 80.;
const SIDEBAR_PICTURE: f32 = 60.;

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
    let bar = move |width: f32, color: Rgba| {
        div()
            .w(relative(width))
            .h(px(3.))
            .rounded_full()
            .bg(color)
    };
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

/// A picture that fills its frame, cropped from the top-left.
fn artwork(image: std::sync::Arc<RenderImage>, height: f32, t: Theme) -> Div {
    picture_frame(height, t).child(img(image).size_full().object_fit(ObjectFit::Cover))
}

/// A package without a picture: a miniature window on its own page colour,
/// its lines in the default light or dark ink by the page's lightness.
fn tinted_picture(paper: Rgba, height: f32, t: Theme) -> Div {
    let light = paper.r * 0.299 + paper.g * 0.587 + paper.b * 0.114 > 0.55;
    let text = theme::pack_theme(theme::DEFAULT_PACK, !light).text;
    let ink = move |a: f32| theme::alpha(text, a);
    let bar = move |width: f32, a: f32| div().w(relative(width)).h(px(3.)).rounded_full().bg(ink(a));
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
    /// The Style row: the style cards, the chosen style's own variants, and
    /// any problem loading them.
    pub(super) fn style_row(&self, state: &Preferences, t: Theme, cx: &mut App) -> SettingRow {
        let dark = cx.is_dark();
        let templates = ui_templates::global(cx);
        let styles = templates.read(cx).styles();
        let (selected, missing) = current(state, &styles);
        let pack = sub_theme_catalog::effective(state.sub_theme_ids.get(dark), dark, cx);

        let prefs = self.preferences.clone();
        let official = choice_card(
            "style-official",
            Caption::new(tr("settings.appearance.style.official")),
            selected.is_none(),
            CARD,
            view_picture(WorkspaceView::Agent, &pack, dark, PICTURE, t),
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
        let packages = styles.iter().map(|style| {
            let prefs = self.preferences.clone();
            let picture = match (&style.picture, style.tint) {
                (Some(image), _) => artwork(image.clone(), PICTURE, t),
                (None, Some(tint)) => tinted_picture(tint, PICTURE, t),
                (None, None) => view_picture(WorkspaceView::Agent, &pack, dark, PICTURE, t),
            };
            let tag = (!style.themed).then(|| tr("settings.appearance.style.sidebarOnly").into());
            let chosen = style.clone();
            choice_card(
                format!("style-{}", style.id),
                Caption::new(display_name(&style.id)).tag(tag),
                selected.as_deref() == Some(style.id.as_str()),
                CARD,
                picture,
                t,
            )
            .on_click(move |_, _, cx| {
                prefs.update(cx, |p, cx| p.change(|p| wear(p, &chosen), cx))
            })
        });

        let grid = h_flex()
            .flex_wrap()
            .gap(px(6.))
            .w(px(COLUMN))
            .child(official)
            .children(packages)
            .child(self.new_style(&templates, dark, t, cx));

        let variants = match &selected {
            None => Some(self.official_variants(state, &pack, dark, t, cx)),
            Some(id) => styles
                .iter()
                .find(|s| &s.id == id)
                .filter(|s| s.views.len() > 1)
                .map(|s| self.package_sidebars(state, s, &pack, dark, t, cx)),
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

        SettingRow::new(tr("settings.appearance.style.title"))
            .control(
                v_flex()
                    .w(px(COLUMN))
                    .gap(px(10.))
                    .child(grid)
                    .children(missing)
                    .children(problem)
                    .children(variants),
            )
            .items_start()
            .py(px(7.))
    }

    /// The dashed "New style" card and its menu: start a template from a
    /// copy of Official, start a colour theme, or open either folder.
    fn new_style(
        &self,
        templates: &Entity<ui_templates::TemplateStore>,
        dark: bool,
        t: Theme,
        cx: &App,
    ) -> PopoverMenu {
        let card = choice_card(
            "style-new",
            Caption::new(tr("settings.appearance.style.new")),
            false,
            CARD,
            picture_frame(PICTURE, t)
                .bg(gpui::transparent_black())
                .border_dashed()
                .justify_center()
                .items_center()
                .child(Icon::new("plus").with_size(px(16.)).color(t.muted)),
            t,
        )
        .border_dashed();
        let source = templates.clone();
        let folder = templates.clone();
        let catalog = sub_theme_catalog::global(cx);
        let prefs = self.preferences.clone();
        let set_pack = Rc::new(move |id: String, cx: &mut App| {
            prefs.update(cx, |p, cx| p.change(|p| p.sub_theme_ids.set(dark, id), cx))
        });
        PopoverMenu::new("style-new-menu")
            .anchor(Anchor::TopLeft)
            .offset(px(4.))
            .trigger(card)
            .menu(move |menu, _, _| {
                let colours = catalog.clone();
                let colours_folder = catalog;
                menu.item(
                    MenuItem::new(tr("settings.appearance.style.copyOfficial"))
                        .icon("copy")
                        .selector("style-new-copy")
                        .on_click(move |_, cx| source.update(cx, |s, cx| s.open_source(cx))),
                )
                .item(
                    MenuItem::new(tr("settings.appearance.style.newColors"))
                        .icon("plus")
                        .selector("style-new-colors")
                        .on_click(move |_, cx| {
                            let Some(catalog) = colours.clone() else {
                                return;
                            };
                            let set_pack = set_pack.clone();
                            catalog.update(cx, |c, cx| c.create(move |id, cx| set_pack(id, cx), cx))
                        }),
                )
                .separator()
                .item(
                    MenuItem::new(tr("settings.appearance.style.folder"))
                        .product_icon(ProductIcon::Folder)
                        .selector("style-new-folder")
                        .on_click(move |_, cx| folder.update(cx, |s, cx| s.open_directory(cx))),
                )
                .item(
                    MenuItem::new(tr("settings.appearance.style.colorsFolder"))
                        .product_icon(ProductIcon::Folder)
                        .selector("style-new-colors-folder")
                        .on_click(move |_, cx| {
                            if let Some(catalog) = colours_folder.clone() {
                                catalog.update(cx, |c, cx| c.open_directory(cx))
                            }
                        }),
                )
            })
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
        let catalog = sub_theme_catalog::global(cx);
        let requested = state.sub_theme_ids.get(dark).to_owned();
        let (colours, known, diagnostics, error) = match &catalog {
            Some(catalog) => {
                let c = catalog.read(cx);
                (
                    c.selectable(dark),
                    c.contains(&requested),
                    c.diagnostics().to_vec(),
                    c.error.clone(),
                )
            }
            None => (
                theme::pack_choices()
                    .map(|(id, name)| (id.to_owned(), name.to_owned()))
                    .collect(),
                theme::pack_choices().any(|(id, _)| id == requested),
                vec![],
                None,
            ),
        };
        let offered = colours.iter().any(|(id, _)| *id == requested);
        let lit = if offered { requested.clone() } else { pack.to_owned() };
        let missing = (!offered && !known).then(|| {
            tf(
                "settings.appearance.themes.missing",
                &[("id", requested.clone().into())],
            )
        });
        let pills = h_flex().flex_wrap().gap(px(6.)).children(colours.into_iter().map(|(id, name)| {
            let prefs = self.preferences.clone();
            colour_pill(&id, name, id == lit, dark, t).on_click(move |_, _, cx| {
                let id = id.clone();
                prefs.update(cx, |p, cx| p.change(|p| p.sub_theme_ids.set(dark, id), cx))
            })
        }));

        let templates = ui_templates::global(cx);
        let layout = templates.read(cx).settings_layout(state);
        let sidebars = h_flex()
            .flex_wrap()
            .gap(px(6.))
            .children(LAYOUTS.into_iter().map(|(choice, key, slug)| {
                let prefs = self.preferences.clone();
                choice_card(
                    format!("experimental-left-sidebar-layout-{slug}"),
                    Caption::new(tr(&format!(
                        "settings.experimental.leftSidebarLayout.{key}"
                    ))),
                    layout == choice,
                    SIDEBAR_CARD,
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
        let diagnostics = (!diagnostics.is_empty()).then(|| {
            v_flex()
                .gap(px(4.))
                .text_size(px(theme::ty().ui.hint))
                .line_height(relative(1.45))
                .text_color(t.muted)
                .children(diagnostics.into_iter().map(|d| {
                    div().child(
                        gpui::StyledText::new(format!("{}: {}", d.source, sub_theme_catalog::describe(&d.message)))
                            .with_highlights([(
                                0..d.source.len(),
                                HighlightStyle {
                                    font_weight: Some(FontWeight::BOLD),
                                    ..Default::default()
                                },
                            )]),
                    )
                }))
        });

        variants_panel(t)
            .child(
                variant_row(
                    tr("settings.appearance.style.colors").into(),
                    v_flex()
                        .gap(px(6.))
                        .child(pills)
                        .children(missing.map(|m| note(m, t.danger)))
                        .children(error.map(|e| note(e, t.danger)))
                        .children(diagnostics)
                        .children(font_override),
                    t,
                ),
            )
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
                SIDEBAR_CARD,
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
            h_flex().flex_wrap().gap(px(6.)).children(cards.collect::<Vec<_>>()),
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
            picture: None,
            tint: None,
        }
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
        assert_eq!(prefs.experimental.workbench_template.as_deref(), Some("afterglow"));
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
