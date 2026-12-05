//! Collapsible per-computer Appearance & Banner disclosure card inside
//! `Settings › Cloud Computer` (`Page::CloudComputer`): collapsed by default
//! to a single summary row so functional switches stay front and center, and
//! expands on click to reveal a borderless live banner preview + 6 procedural
//! liveries (with Reroll) + Neutral.
use super::super::settings_workspace_surface::{SettingsEvent, SettingsWorkspaceSurface};
use crate::{
    localization::t as tr,
    theme::{self, Theme, metric},
    ui::{
        components::{
            ComputerBanner, ComputerIdentity, ComputerMark, Icon, computer_color_label_key,
        },
        livery::LiverySurface,
    },
    workspace::cloud::livery::{
        LiveryFamily, LiverySpec, format_livery_serial, livery_is_dark, reroll_livery_seed,
        resolve_machine_livery,
    },
};
use gpui::{prelude::*, *};
use gpui_kit::{
    base::{h_flex, v_flex},
    component::Sizable as _,
};

impl SettingsWorkspaceSurface {
    pub(super) fn select_cloud_computer_banner(
        &mut self,
        banner: ComputerBanner,
        cx: &mut Context<Self>,
    ) {
        let Some(project) = self.cloud_project.clone() else {
            return;
        };
        let identity = self
            .computer_page
            .identity
            .get_or_insert_with(ComputerIdentity::local_default);
        if identity.resolved_banner(&project, true) == banner && identity.banner == Some(banner) {
            return;
        }
        identity.set_banner(banner);
        cx.emit(SettingsEvent::CloudComputerBannerChanged { project, banner });
        cx.notify();
    }

    fn toggle_cloud_computer_banner_expanded(&mut self, cx: &mut Context<Self>) {
        self.computer_page.banner_expanded = !self.computer_page.banner_expanded;
        cx.notify();
    }

    /// Renders the collapsible per-computer Appearance / Banner card inside
    /// `Page::CloudComputer` (collapsed by default).
    pub(super) fn cloud_computer_banner_card(
        &self,
        project_key: &str,
        label: String,
        identity: &ComputerIdentity,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ui = &theme::ty().ui;
        let meta = ui.meta;
        let a = crate::features::desktop_agent::AgentTheme::new(&t);
        let expanded = self.computer_page.banner_expanded;
        let resolved_banner = identity.resolved_banner(project_key, true);
        let default_seed = resolve_machine_livery(project_key, None, None).seed;
        let current_livery = resolved_banner.livery_spec();
        let active_seed = current_livery.map_or(default_seed, |s| s.seed);
        let active_banner_label: String = match resolved_banner {
            ComputerBanner::Livery { family, seed } => format!(
                "{} {}",
                tr(family.label_key()),
                format_livery_serial(seed)
            ),
            ComputerBanner::Color { color } => tr(computer_color_label_key(color)).to_owned(),
            ComputerBanner::Neutral => tr("puppytwo.computer.bannerColorNone").to_owned(),
        };

        // Compact borderless banner swatch used in the collapsed summary header.
        let summary_chip: AnyElement = match resolved_banner {
            ComputerBanner::Livery { family, seed } => div()
                .w(px(30.))
                .h(px(15.))
                .rounded(px(4.))
                .overflow_hidden()
                .child(
                    LiverySurface::new(LiverySpec { family, seed })
                        .rounded(4.)
                        .preview_mode(true),
                )
                .into_any_element(),
            ComputerBanner::Color { color } => {
                let s = theme::computer_banner_surface(color, a.canvas, t.text, t.dark);
                div()
                    .w(px(30.))
                    .h(px(15.))
                    .rounded(px(4.))
                    .bg(s.bg)
                    .into_any_element()
            }
            ComputerBanner::Neutral => div()
                .w(px(30.))
                .h(px(15.))
                .rounded(px(4.))
                .bg(theme::mix(
                    a.text,
                    a.canvas,
                    if t.dark { 0.14 } else { 0.11 },
                ))
                .into_any_element(),
        };

        let header = h_flex()
            .id("cloud-computer-appearance-toggle")
            .debug_selector(|| "cloud-computer-appearance-toggle".into())
            .w_full()
            .p(px(14.))
            .gap(px(12.))
            .items_center()
            .justify_between()
            .cursor(theme::clickable_cursor())
            .hover(move |s| s.bg(t.hover))
            .on_click(cx.listener(|s, _, _, cx| {
                s.toggle_cloud_computer_banner_expanded(cx);
            }))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap(px(2.))
                    .child(
                        div()
                            .text_size(px(ui.label))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(t.text)
                            .child(tr("settings.appearance.title")),
                    )
                    .child(
                        div()
                            .text_size(px(meta))
                            .line_height(relative(1.4))
                            .text_color(t.subtle)
                            .child(tr("puppytwo.computer.bannerColorHint")),
                    ),
            )
            .child(
                h_flex()
                    .flex_shrink_0()
                    .gap(px(8.))
                    .items_center()
                    .child(ComputerMark::from_identity(identity).size(15.).still(true))
                    .child(summary_chip)
                    .child(
                        div()
                            .debug_selector(|| "cloud-computer-banner-livery-serial".into())
                            .when(current_livery.is_some(), |d| d.font_family(theme::mono()))
                            .text_size(px(ui.caption))
                            .text_color(t.muted)
                            .child(active_banner_label),
                    )
                    .child(
                        Icon::new(if expanded { "chevron-up" } else { "chevron-down" })
                            .with_size(px(14.))
                            .stroke(1.7)
                            .color(t.muted),
                    ),
            );

        let mut card = v_flex()
            .w_full()
            .rounded(px(metric::CONTROL_RADIUS + 2.))
            .border_1()
            .border_color(t.border_subtle)
            .overflow_hidden()
            .child(header);

        if !expanded {
            return card.into_any_element();
        }

        // Expanded content: unified borderless live preview (`36px` strip, `29px`
        // visible band across Livery, Color, and Neutral) + 6 liveries + Reroll + Neutral.
        let banner_strip: AnyElement = {
            let mut strip = div()
                .relative()
                .mx(px(10.))
                .h(px(36.))
                .rounded_t(px(8.))
                .overflow_hidden();
            let row_content: AnyElement = match resolved_banner {
                ComputerBanner::Livery { family, seed } => {
                    let spec = LiverySpec { family, seed };
                    let dark = livery_is_dark(family, seed);
                    let fg = theme::livery_banner_foreground(dark);
                    strip = strip.child(
                        div().absolute().inset_0().child(
                            LiverySurface::new(spec)
                                .rounded_top(8.)
                                .edge_scrim(true)
                                .preview_mode(true),
                        ),
                    );
                    h_flex()
                        .px(px(2.))
                        .gap(px(6.))
                        .items_center()
                        .child(
                            ComputerMark::from_identity(identity)
                                .size(14.)
                                .ink(fg.icon_ink, dark)
                                .still(true),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_size(px(12.))
                                .line_height(px(16.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(fg.ink)
                                .child(label),
                        )
                        .child(div().size(px(5.5)).rounded_full().bg(t.success))
                        .child(
                            Icon::new("chevron-down")
                                .with_size(px(11.))
                                .stroke(1.8)
                                .color(fg.muted),
                        )
                        .into_any_element()
                }
                ComputerBanner::Color { color } => {
                    let s = theme::computer_banner_surface(color, a.canvas, t.text, t.dark);
                    strip = strip.bg(s.bg);
                    h_flex()
                        .px(px(2.))
                        .gap(px(6.))
                        .items_center()
                        .child(ComputerMark::from_identity(identity).size(14.).still(true))
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_size(px(12.))
                                .line_height(px(16.))
                                .text_color(s.ink)
                                .child(label),
                        )
                        .child(div().size(px(5.5)).rounded_full().bg(t.success))
                        .child(
                            Icon::new("chevron-down")
                                .with_size(px(11.))
                                .stroke(1.8)
                                .color(s.muted),
                        )
                        .into_any_element()
                }
                ComputerBanner::Neutral => {
                    strip = strip.bg(theme::mix(
                        a.text,
                        a.canvas,
                        if t.dark { 0.09 } else { 0.075 },
                    ));
                    h_flex()
                        .px(px(2.))
                        .gap(px(6.))
                        .items_center()
                        .child(ComputerMark::from_identity(identity).size(14.).still(true))
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_size(px(12.))
                                .line_height(px(16.))
                                .text_color(t.text)
                                .child(label),
                        )
                        .child(div().size(px(5.5)).rounded_full().bg(t.success))
                        .child(
                            Icon::new("chevron-down")
                                .with_size(px(11.))
                                .stroke(1.8)
                                .color(t.muted),
                        )
                        .into_any_element()
                }
            };
            strip
                .child(
                    h_flex()
                        .relative()
                        .w_full()
                        .h(px(29.))
                        .px(px(6.))
                        .items_center()
                        .child(row_content),
                )
                .into_any_element()
        };

        let preview = v_flex()
            .debug_selector(|| "cloud-computer-banner-preview".into())
            .w_full()
            .max_w(px(340.))
            .child(banner_strip)
            .child(
                div()
                    .relative()
                    .mt(px(-7.))
                    .w_full()
                    .h(px(18.))
                    .rounded(px(9.))
                    .border_1()
                    .border_color(a.composer_border)
                    .bg(a.composer_surface),
            );

        let hover_ring = theme::alpha(t.text, 0.28);
        let neutral_tile_bg = theme::mix(a.text, a.canvas, if t.dark { 0.14 } else { 0.10 });
        let banner_options: [Option<LiveryFamily>; 7] = [
            None,
            Some(LiveryFamily::Camo),
            Some(LiveryFamily::Stars),
            Some(LiveryFamily::Tartan),
            Some(LiveryFamily::Topo),
            Some(LiveryFamily::Crackle),
            Some(LiveryFamily::Signal),
        ];
        let mut livery_grid = v_flex().w_full().max_w(px(340.)).gap(px(8.));
        for chunk in banner_options.chunks(4) {
            let mut row = h_flex().w_full().gap(px(8.));
            for &opt in chunk {
                let (id, sel, label, selected, target, swatch_inner): (
                    SharedString,
                    SharedString,
                    &'static str,
                    bool,
                    ComputerBanner,
                    AnyElement,
                ) = match opt {
                    None => (
                        "cloud-computer-banner-color-none".into(),
                        "cloud-computer-banner-color-none".into(),
                        tr("puppytwo.computer.bannerColorNone"),
                        resolved_banner == ComputerBanner::Neutral,
                        ComputerBanner::Neutral,
                        div()
                            .w_full()
                            .h(px(28.))
                            .rounded(px(6.))
                            .bg(neutral_tile_bg)
                            .into_any_element(),
                    ),
                    Some(family) => {
                        let fk = family.key();
                        let s = SharedString::from(format!("cloud-computer-banner-livery-{fk}"));
                        (
                            s.clone(),
                            s,
                            tr(family.label_key()),
                            current_livery.is_some_and(|spec| spec.family == family),
                            ComputerBanner::Livery {
                                family,
                                seed: active_seed,
                            },
                            div()
                                .w_full()
                                .h(px(28.))
                                .rounded(px(6.))
                                .overflow_hidden()
                                .child(
                                    LiverySurface::new(LiverySpec {
                                        family,
                                        seed: active_seed,
                                    })
                                    .rounded(6.)
                                    .preview_mode(true),
                                )
                                .into_any_element(),
                        )
                    }
                };
                let ring_color = if selected {
                    t.text
                } else {
                    theme::fade(t.border, 0.0)
                };
                row = row.child(
                    v_flex()
                        .id(id)
                        .debug_selector(move || sel.to_string())
                        .flex_1()
                        .min_w_0()
                        .items_center()
                        .gap(px(4.))
                        .cursor(theme::clickable_cursor())
                        .on_click(cx.listener(move |s, _, _, cx| {
                            s.select_cloud_computer_banner(target, cx);
                        }))
                        .child(
                            div()
                                .w_full()
                                .p(px(2.))
                                .rounded(px(8.))
                                .border(px(1.5))
                                .border_color(ring_color)
                                .when(!selected, |d| d.hover(move |s| s.border_color(hover_ring)))
                                .child(swatch_inner),
                        )
                        .child(
                            div()
                                .max_w_full()
                                .truncate()
                                .text_size(px(ui.caption))
                                .font_weight(if selected {
                                    FontWeight::MEDIUM
                                } else {
                                    FontWeight::NORMAL
                                })
                                .text_color(if selected { t.text } else { t.muted })
                                .child(label),
                        ),
                );
            }
            for _ in chunk.len()..4 {
                row = row.child(div().flex_1().min_w_0());
            }
            livery_grid = livery_grid.child(row);
        }

        let reroll_button = current_livery.map(|spec| {
            let next_seed = reroll_livery_seed(spec.seed);
            h_flex()
                .id("cloud-computer-banner-livery-reroll")
                .debug_selector(|| "cloud-computer-banner-livery-reroll".into())
                .h(px(24.))
                .px(px(8.))
                .gap(px(4.))
                .items_center()
                .rounded(px(6.))
                .border_1()
                .border_color(t.border_subtle)
                .text_size(px(ui.caption))
                .text_color(t.muted)
                .cursor(theme::clickable_cursor())
                .hover(move |s| s.bg(t.hover).text_color(t.text))
                .on_click(cx.listener(move |s, _, _, cx| {
                    s.select_cloud_computer_banner(
                        ComputerBanner::Livery {
                            family: spec.family,
                            seed: next_seed,
                        },
                        cx,
                    );
                }))
                .child(Icon::new("refresh-cw").with_size(px(11.)).stroke(1.8))
                .child(tr("puppytwo.computer.bannerReroll"))
        });

        card = card.child(
            v_flex()
                .w_full()
                .p(px(14.))
                .gap(px(12.))
                .border_t_1()
                .border_color(t.border_subtle)
                .child(preview)
                .child(
                    v_flex()
                        .w_full()
                        .max_w(px(340.))
                        .gap(px(8.))
                        .child(
                            h_flex()
                                .w_full()
                                .items_center()
                                .justify_between()
                                .gap(px(8.))
                                .child(
                                    div()
                                        .text_size(px(ui.caption))
                                        .text_color(t.muted)
                                        .child(tr("puppytwo.computer.bannerColor")),
                                )
                                .children(reroll_button),
                        )
                        .child(livery_grid),
                ),
        );

        card.into_any_element()
    }
}
