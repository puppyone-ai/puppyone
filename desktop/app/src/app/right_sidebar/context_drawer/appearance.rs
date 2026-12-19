//! Inline Computer Appearance customization (icon shape, color, and Space livery banner).
use super::{ContextDrawer, ResolvedComputer};
use crate::theme::visuals;
use crate::{
    localization::t as tr,
    theme,
    ui::{
        appearance::ActiveAppearance,
        components::{
            COMPUTER_COLORS, ComputerBanner, ComputerMark, ComputerShape, Icon,
            computer_color_label_key, tooltip,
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

impl ContextDrawer {
    fn set_computer_shape(&mut self, key: String, shape: ComputerShape, cx: &mut Context<Self>) {
        let Some(sessions) = self.sessions.as_ref().and_then(WeakEntity::upgrade) else {
            return;
        };
        let mut identity = self.resolve_computer(cx).identity;
        if identity.shape == shape {
            return;
        }
        identity.shape = shape;
        sessions.update(cx, |s, cx| s.set_computer_identity(key, identity, cx));
        cx.notify();
    }

    fn set_computer_color(&mut self, key: String, color: u32, cx: &mut Context<Self>) {
        let Some(sessions) = self.sessions.as_ref().and_then(WeakEntity::upgrade) else {
            return;
        };
        let mut identity = self.resolve_computer(cx).identity;
        if identity.color == color {
            return;
        }
        if identity.banner
            == Some(ComputerBanner::Color {
                color: identity.color,
            })
        {
            identity.banner = Some(ComputerBanner::Color { color });
        }
        if identity.banner_color == Some(identity.color) {
            identity.banner_color = None;
        }
        identity.color = color;
        sessions.update(cx, |s, cx| s.set_computer_identity(key, identity, cx));
        cx.notify();
    }

    fn set_computer_banner(&mut self, key: String, banner: ComputerBanner, cx: &mut Context<Self>) {
        let Some(sessions) = self.sessions.as_ref().and_then(WeakEntity::upgrade) else {
            return;
        };
        let mut identity = self.resolve_computer(cx).identity;
        if identity.banner == Some(banner) && identity.banner_color.is_none() {
            return;
        }
        identity.set_banner(banner);
        sessions.update(cx, |s, cx| s.set_computer_identity(key, identity, cx));
        cx.notify();
    }

    /// Dedicated per-computer `Appearance` subview pushed from inline `Settings`:
    /// single live icon+banner preview, compact 6×2 icon grid + 8 icon colors,
    /// and a clean Banner picker (6 liveries with Reroll + Neutral, no duplicate color dots).
    pub(super) fn render_computer_appearance(
        &self,
        computer: &ResolvedComputer,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let drawer_metrics = visuals::drawer();
        let t = cx.palette();
        let ty = theme::ty();
        let a = crate::features::chat_session::AgentTheme::new(&t);
        let current_shape = computer.identity.shape;
        let current_color = computer.identity.color;
        let resolved_banner = computer
            .identity
            .resolved_banner(&computer.key, computer.hosted);
        let colors = t.drawer_colors();
        let tile_bg = colors.preview_tile;

        // Top subview bar (`‹ Settings / Appearance`), matching `context-preview-bar`.
        let back_fg = t.muted;
        let tint = t.hover;
        let sep_color = colors.preview_separator;
        let back_bar = h_flex()
            .debug_selector(|| "inspector-appearance-bar".into())
            .w_full()
            .h(px(drawer_metrics.settings.preview))
            .flex_shrink_0()
            .px(px(visuals::spacing().normal))
            .gap(px(visuals::spacing().inline))
            .items_center()
            .bg(t.auxiliary())
            .border_b_1()
            .border_color(t.divider)
            .child(
                h_flex()
                    .id("inspector-appearance-back")
                    .debug_selector(|| "inspector-appearance-back".into())
                    .flex_shrink_0()
                    .h(px(drawer_metrics.controls.button))
                    .pl(px(visuals::spacing().tight))
                    .pr(px(visuals::spacing().normal))
                    .gap(px(visuals::spacing().tight))
                    .items_center()
                    .rounded(px(visuals::corners().field))
                    .text_size(px(ty.left.content))
                    .line_height(px(ty.left.line_height))
                    .text_color(back_fg)
                    .cursor(theme::navigation_cursor())
                    .hover(move |s| s.bg(tint).text_color(t.text))
                    .on_click(cx.listener(|s, _, _, cx| s.set_appearance_open(false, cx)))
                    .child(
                        Icon::new("chevron-left")
                            .with_size(px(drawer_metrics.controls.small_icon))
                            .stroke(drawer_metrics.lines.settings)
                            .color(back_fg),
                    )
                    .child(tr("puppytwo.inspector.settings")),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .text_size(px(ty.left.content))
                    .line_height(px(ty.left.line_height))
                    .text_color(sep_color)
                    .child("/"),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(ty.left.content))
                    .line_height(px(ty.left.line_height))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.text)
                    .child(tr("settings.appearance.title")),
            );

        // Unified borderless live preview of icon + name + banner over composer card
        // (`36px` total strip with `7px` tucked behind composer -> `29px` visible band
        // across Livery, Color, and Neutral so toggling styles never shifts height).
        let top_strip: AnyElement = {
            let mut strip = div()
                .relative()
                .mx(px(visuals::spacing().content))
                .h(px(drawer_metrics.settings.preview))
                .rounded_t(px(visuals::corners().card))
                .overflow_hidden();
            let row_content: AnyElement = match resolved_banner {
                ComputerBanner::Livery { family, seed } => {
                    let spec = LiverySpec { family, seed };
                    let dark = livery_is_dark(family, seed);
                    let fg = theme::livery_banner_foreground(dark);
                    strip = strip.child(
                        div().absolute().inset_0().child(
                            LiverySurface::new(spec)
                                .rounded_top(visuals::corners().card)
                                .edge_scrim(true)
                                .preview_mode(true),
                        ),
                    );
                    h_flex()
                        .px(px(visuals::spacing().micro))
                        .gap(px(visuals::spacing().inline))
                        .items_center()
                        .child(
                            ComputerMark::from_identity(&computer.identity)
                                .size(drawer_metrics.settings.preview_mark)
                                .ink(fg.icon_ink, dark)
                                .still(true),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_size(px(ty.left.meta))
                                .line_height(px(ty.right.caption_line_height))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(fg.ink)
                                .child(computer.label.clone()),
                        )
                        .when(computer.hosted, |d| {
                            d.child(
                                div()
                                    .size(px(drawer_metrics.settings.preview_status))
                                    .rounded_full()
                                    .bg(t.success),
                            )
                        })
                        .child(
                            Icon::new("chevron-down")
                                .with_size(px(drawer_metrics.settings.preview_icon))
                                .stroke(drawer_metrics.lines.emphasis)
                                .color(fg.muted),
                        )
                        .into_any_element()
                }
                ComputerBanner::Color { color: hex } => {
                    let s = theme::computer_banner_surface(hex, a.canvas, t.text, t.dark);
                    strip = strip.bg(s.bg);
                    h_flex()
                        .px(px(visuals::spacing().micro))
                        .gap(px(visuals::spacing().inline))
                        .items_center()
                        .child(
                            ComputerMark::from_identity(&computer.identity)
                                .size(drawer_metrics.settings.preview_mark)
                                .still(true),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_size(px(ty.left.meta))
                                .line_height(px(ty.right.caption_line_height))
                                .text_color(s.ink)
                                .child(computer.label.clone()),
                        )
                        .when(computer.hosted, |d| {
                            d.child(
                                div()
                                    .size(px(drawer_metrics.settings.preview_status))
                                    .rounded_full()
                                    .bg(t.success),
                            )
                        })
                        .child(
                            Icon::new("chevron-down")
                                .with_size(px(drawer_metrics.settings.preview_icon))
                                .stroke(drawer_metrics.lines.emphasis)
                                .color(s.muted),
                        )
                        .into_any_element()
                }
                ComputerBanner::Neutral => {
                    strip = strip.bg(colors.preview_banner);
                    h_flex()
                        .px(px(visuals::spacing().micro))
                        .gap(px(visuals::spacing().inline))
                        .items_center()
                        .child(
                            ComputerMark::from_identity(&computer.identity)
                                .size(drawer_metrics.settings.preview_mark)
                                .still(true),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_size(px(ty.left.meta))
                                .line_height(px(ty.right.caption_line_height))
                                .text_color(t.text)
                                .child(computer.label.clone()),
                        )
                        .when(computer.hosted, |d| {
                            d.child(
                                div()
                                    .size(px(drawer_metrics.settings.preview_status))
                                    .rounded_full()
                                    .bg(t.success),
                            )
                        })
                        .child(
                            Icon::new("chevron-down")
                                .with_size(px(drawer_metrics.settings.preview_icon))
                                .stroke(drawer_metrics.lines.emphasis)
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
                        .h(px((drawer_metrics.settings.preview
                            - visuals::spacing().control)
                            .max(0.)))
                        .px(px(visuals::spacing().inline))
                        .items_center()
                        .child(row_content),
                )
                .into_any_element()
        };
        let banner_preview = v_flex()
            .debug_selector(|| "inspector-banner-preview".into())
            .w_full()
            .child(top_strip)
            .child(
                div()
                    .relative()
                    .mt(px(-visuals::spacing().control))
                    .w_full()
                    .h(px(drawer_metrics.settings.preview_overlap))
                    .rounded(px(visuals::corners().menu))
                    .border_1()
                    .border_color(a.composer_border)
                    .bg(a.composer_surface),
            );

        // Compact 6×2 computer icon grid + 8 icon color swatches.
        let mut shape_rows = v_flex().w_full().gap(px(visuals::spacing().compact));
        for chunk in ComputerShape::ALL.chunks(6) {
            let mut row = h_flex().w_full().gap(px(visuals::spacing().compact));
            for &shape in chunk {
                let selected = shape == current_shape;
                let key_for_click = computer.key.clone();
                let label = tr(shape.label_key());
                row = row.child(
                    div()
                        .id(SharedString::from(format!(
                            "inspector-shape-{}",
                            shape.id()
                        )))
                        .debug_selector(move || format!("inspector-shape-{}", shape.id()))
                        .flex_1()
                        .min_w_0()
                        .h(px(drawer_metrics.settings.shape))
                        .rounded(px(visuals::corners().card))
                        .bg(if selected { t.selected } else { tile_bg })
                        .border(px(if selected {
                            drawer_metrics.lines.selection
                        } else {
                            visuals::spacing().stroke
                        }))
                        .border_color(if selected {
                            t.text
                        } else {
                            theme::fade(t.border, 0.)
                        })
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor(theme::clickable_cursor())
                        .hover(move |s| s.bg(if selected { t.selected } else { t.hover }))
                        .tooltip(tooltip(label))
                        .on_click(cx.listener(move |s, _, _, cx| {
                            s.set_computer_shape(key_for_click.clone(), shape, cx);
                        }))
                        .child(
                            ComputerMark::new(shape, current_color)
                                .size(drawer_metrics.settings.shape_mark)
                                .still(true),
                        ),
                );
            }
            shape_rows = shape_rows.child(row);
        }

        let mut swatches = h_flex()
            .w_full()
            .gap(px(visuals::spacing().normal))
            .items_center();
        for &color in &COMPUTER_COLORS {
            let selected = color == current_color;
            let key_for_click = computer.key.clone();
            swatches = swatches.child(
                div()
                    .id(SharedString::from(format!("inspector-color-{color:x}")))
                    .debug_selector(move || format!("inspector-color-{color:x}"))
                    .size(px(drawer_metrics.settings.color))
                    .rounded_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .border(px(if selected {
                        drawer_metrics.lines.selection
                    } else {
                        0.
                    }))
                    .border_color(t.text)
                    .cursor(theme::clickable_cursor())
                    .tooltip(tooltip(tr(computer_color_label_key(color))))
                    .on_click(cx.listener(move |s, _, _, cx| {
                        s.set_computer_color(key_for_click.clone(), color, cx);
                    }))
                    .child(
                        div()
                            .size(px(drawer_metrics.settings.color_fill))
                            .rounded_full()
                            .bg(theme::computer_mark_body(color, t.dark)),
                    ),
            );
        }

        // Clean Banner picker: 6 liveries (3×2) + Reroll + Neutral (no duplicate solid-color dots).
        let preview_seed = resolved_banner
            .livery_spec()
            .map(|s| s.seed)
            .unwrap_or_else(|| resolve_machine_livery(&computer.key, None, None).seed);
        let active_livery = resolved_banner.livery_spec();
        let active_banner_label: String = match resolved_banner {
            ComputerBanner::Livery { family, seed } => {
                format!("{} {}", tr(family.label_key()), format_livery_serial(seed))
            }
            ComputerBanner::Color { color } => tr(computer_color_label_key(color)).to_owned(),
            ComputerBanner::Neutral => tr("puppytwo.computer.bannerColorNone").to_owned(),
        };

        let hover_ring = colors.preview_hover;
        let neutral_tile_bg = colors.neutral_tile;
        let banner_options: [Option<LiveryFamily>; 7] = [
            None,
            Some(LiveryFamily::Camo),
            Some(LiveryFamily::Stars),
            Some(LiveryFamily::Tartan),
            Some(LiveryFamily::Topo),
            Some(LiveryFamily::Crackle),
            Some(LiveryFamily::Signal),
        ];
        let mut livery_grid = v_flex().w_full().gap(px(visuals::spacing().inline));
        for chunk in banner_options.chunks(4) {
            let mut row = h_flex().w_full().gap(px(visuals::spacing().inline));
            for &opt in chunk {
                let key_for_click = computer.key.clone();
                let (id, sel, label, selected, target, swatch_inner): (
                    SharedString,
                    SharedString,
                    &'static str,
                    bool,
                    ComputerBanner,
                    AnyElement,
                ) = match opt {
                    None => (
                        "inspector-banner-color-none".into(),
                        "inspector-banner-color-none".into(),
                        tr("puppytwo.computer.bannerColorNone"),
                        resolved_banner == ComputerBanner::Neutral,
                        ComputerBanner::Neutral,
                        div()
                            .w_full()
                            .h(px(drawer_metrics.controls.button))
                            .rounded(px(visuals::corners().button))
                            .bg(neutral_tile_bg)
                            .into_any_element(),
                    ),
                    Some(family) => {
                        let fk = family.key();
                        let s = SharedString::from(format!("inspector-banner-livery-{fk}"));
                        (
                            s.clone(),
                            s,
                            tr(family.label_key()),
                            active_livery.is_some_and(|spec| spec.family == family),
                            ComputerBanner::Livery {
                                family,
                                seed: preview_seed,
                            },
                            div()
                                .w_full()
                                .h(px(drawer_metrics.controls.button))
                                .rounded(px(visuals::corners().button))
                                .overflow_hidden()
                                .child(
                                    LiverySurface::new(LiverySpec {
                                        family,
                                        seed: preview_seed,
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
                        .gap(px(visuals::spacing().mark))
                        .items_center()
                        .cursor(theme::clickable_cursor())
                        .on_click(cx.listener(move |s, _, _, cx| {
                            s.set_computer_banner(key_for_click.clone(), target, cx);
                        }))
                        .child(
                            div()
                                .w_full()
                                .p(px(visuals::spacing().micro))
                                .rounded(px(visuals::corners().card))
                                .border(px(drawer_metrics.lines.selection))
                                .border_color(ring_color)
                                .when(!selected, |d| d.hover(move |s| s.border_color(hover_ring)))
                                .child(swatch_inner),
                        )
                        .child(
                            div()
                                .max_w_full()
                                .truncate()
                                .text_size(px(ty.right.micro))
                                .line_height(px(ty.right.micro_line_height))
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

        let reroll_button = active_livery.map(|spec| {
            let next_seed = reroll_livery_seed(spec.seed);
            let key_for_click = computer.key.clone();
            h_flex()
                .id("inspector-banner-livery-reroll")
                .debug_selector(|| "inspector-banner-livery-reroll".into())
                .h(px(drawer_metrics.controls.compact))
                .px(px(visuals::spacing().control))
                .gap(px(visuals::spacing().tight))
                .items_center()
                .rounded(px(visuals::corners().button))
                .border_1()
                .border_color(t.border_subtle)
                .text_size(px(ty.right.micro))
                .line_height(px(ty.right.micro_line_height))
                .text_color(t.muted)
                .cursor(theme::clickable_cursor())
                .hover(move |s| s.bg(t.hover).text_color(t.text))
                .on_click(cx.listener(move |s, _, _, cx| {
                    s.set_computer_banner(
                        key_for_click.clone(),
                        ComputerBanner::Livery {
                            family: spec.family,
                            seed: next_seed,
                        },
                        cx,
                    );
                }))
                .child(
                    Icon::new("refresh-cw")
                        .with_size(px(drawer_metrics.settings.reset_icon))
                        .stroke(drawer_metrics.lines.emphasis),
                )
                .child(tr("puppytwo.computer.bannerReroll"))
        });

        let body = v_flex()
            .w_full()
            .px(px(visuals::spacing().section))
            .pt(px(visuals::spacing().section))
            .pb(px(visuals::spacing().dialog))
            .gap(px(visuals::spacing().panel))
            .child(banner_preview)
            .child(
                v_flex()
                    .w_full()
                    .gap(px(visuals::spacing().normal))
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(ty.left.meta))
                                    .line_height(px(ty.right.caption_line_height))
                                    .text_color(t.muted)
                                    .child(tr("puppytwo.computer.looksLike")),
                            )
                            .child(
                                div()
                                    .text_size(px(ty.right.micro))
                                    .line_height(px(ty.right.micro_line_height))
                                    .text_color(t.subtle)
                                    .child(tr(current_shape.label_key())),
                            ),
                    )
                    .child(shape_rows)
                    .child(swatches),
            )
            .child(
                v_flex()
                    .w_full()
                    .gap(px(visuals::spacing().normal))
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .gap(px(visuals::spacing().normal))
                            .child(
                                h_flex()
                                    .min_w_0()
                                    .items_center()
                                    .gap(px(visuals::spacing().inline))
                                    .child(
                                        div()
                                            .text_size(px(ty.left.meta))
                                            .line_height(px(ty.right.caption_line_height))
                                            .text_color(t.muted)
                                            .child(tr("puppytwo.computer.bannerColor")),
                                    )
                                    .child(
                                        div()
                                            .debug_selector(|| {
                                                "inspector-banner-livery-serial".into()
                                            })
                                            .min_w_0()
                                            .truncate()
                                            .when(active_livery.is_some(), |d| {
                                                d.font_family(theme::mono())
                                            })
                                            .text_size(px(ty.right.micro))
                                            .line_height(px(ty.right.micro_line_height))
                                            .text_color(t.subtle)
                                            .child(active_banner_label),
                                    ),
                            )
                            .children(reroll_button),
                    )
                    .child(livery_grid),
            );

        v_flex()
            .id("inspector-computer-appearance")
            .debug_selector(|| "inspector-computer-appearance".into())
            .size_full()
            .bg(t.auxiliary())
            .child(back_bar)
            .child(
                div()
                    .id("inspector-computer-appearance-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(body),
            )
            .into_any_element()
    }
}
