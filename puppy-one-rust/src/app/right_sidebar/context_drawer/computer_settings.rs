//! Inline Computer Settings overview and appearance customization for `ContextDrawer`.
use super::{ContextDrawer, ContextDrawerEvent};
use crate::{
    features::{cloud::ScreenState, settings::AdeFilesView},
    localization::t as tr,
    theme,
    ui::{
        appearance::ActiveAppearance,
        components::{
            Button, ButtonVariant, COMPUTER_COLORS, ComputerMark, ComputerShape, Icon, ProductIcon,
            tooltip,
        },
    },
};
use gpui::{prelude::*, *};
use gpui_kit::{base::{h_flex, v_flex}, component::Sizable as _};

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
        identity.color = color;
        sessions.update(cx, |s, cx| s.set_computer_identity(key, identity, cx));
        cx.notify();
    }



    /// Inline `Settings` tab (`v3.html` Design B): calm key-value overview of
    /// the active computer, inline appearance selector, and quick actions.
    pub(super) fn render_computer_settings(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.palette();
        let computer = self.resolve_computer(cx);
        let zebra = theme::alpha(t.hover, if t.dark { 0.42 } else { 0.58 });
        let screen = self.context.cloud_screen.read(cx);
        let screen_status = if screen.entry_available(cx) {
            if screen.state(cx) == ScreenState::Running {
                tr("puppytwo.inspector.statusRunning")
            } else {
                tr("puppytwo.inspector.screenReady")
            }
        } else {
            tr("puppytwo.inspector.screenUnavailable")
        };
        let status_label = if computer.hosted {
            tr("puppytwo.inspector.statusRunning")
        } else {
            tr("puppytwo.inspector.statusThisComputer")
        };

        let kv_row = |idx: usize, key_label: &str, value: AnyElement| {
            h_flex()
                .w_full()
                .h(px(32.))
                .px(px(10.))
                .gap(px(10.))
                .items_center()
                .rounded(px(7.))
                .when(idx % 2 == 1, |d| d.bg(zebra))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(px(13.))
                        .text_color(t.text)
                        .child(key_label.to_owned()),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .max_w(px(220.))
                        .text_size(px(12.))
                        .text_color(t.muted)
                        .child(value),
                )
        };

        let looks_like_val = h_flex()
            .gap(px(6.))
            .items_center()
            .child(
                ComputerMark::from_identity(&computer.identity)
                    .size(16.)
                    .still(true),
            )
            .child(tr(computer.identity.shape.label_key()).to_owned())
            .into_any_element();

        let status_val = h_flex()
            .gap(px(6.))
            .items_center()
            .when(computer.running, |d| {
                d.child(div().size(px(6.)).rounded_full().bg(t.success))
            })
            .child(status_label.to_owned())
            .into_any_element();

        let can_customize = self.sessions.as_ref().and_then(WeakEntity::upgrade).is_some();
        let current_shape = computer.identity.shape;
        let current_color = computer.identity.color;
        let tile_bg = if t.dark {
            theme::alpha(t.text, 0.05)
        } else {
            theme::mix(t.sidebar, t.canvas, 0.55)
        };

        let mut appearance_section = v_flex().w_full().pt(px(12.)).px(px(10.)).gap(px(10.));
        if can_customize {
            // 4×3 Hall-of-Fame unified flat computer gallery (`v1.html` Direction B).
            let mut shape_rows = v_flex().w_full().gap(px(6.));
            for chunk in ComputerShape::ALL.chunks(4) {
                let mut row = h_flex().w_full().gap(px(6.));
                for &shape in chunk {
                    let selected = shape == current_shape;
                    let key_for_click = computer.key.clone();
                    let label = tr(shape.label_key());
                    row = row.child(
                        v_flex()
                            .id(SharedString::from(format!(
                                "inspector-shape-{}",
                                shape.id()
                            )))
                            .debug_selector(move || format!("inspector-shape-{}", shape.id()))
                            .flex_1()
                            .min_w_0()
                            .h(px(54.))
                            .px(px(4.))
                            .gap(px(4.))
                            .rounded(px(9.))
                            .bg(if selected { t.selected } else { tile_bg })
                            .border(px(if selected { 1.5 } else { 1. }))
                            .border_color(if selected {
                                t.text
                            } else {
                                theme::fade(t.border, 0.)
                            })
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
                                    .size(24.)
                                    .still(true),
                            )
                            .child(
                                div()
                                    .max_w_full()
                                    .truncate()
                                    .text_size(px(10.5))
                                    .line_height(px(13.))
                                    .text_color(if selected { t.text } else { t.muted })
                                    .child(label),
                            ),
                    );
                }
                shape_rows = shape_rows.child(row);
            }
            let mut swatches = h_flex().w_full().gap(px(8.)).items_center();
            for &color in &COMPUTER_COLORS {
                let selected = color == current_color;
                let key_for_click = computer.key.clone();
                swatches = swatches.child(
                    div()
                        .id(SharedString::from(format!("inspector-color-{color:x}")))
                        .size(px(20.))
                        .rounded_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .border(px(if selected { 1.5 } else { 0. }))
                        .border_color(t.text)
                        .cursor(theme::clickable_cursor())
                        .on_click(cx.listener(move |s, _, _, cx| {
                            s.set_computer_color(key_for_click.clone(), color, cx);
                        }))
                        .child(
                            div()
                                .size(px(14.))
                                .rounded_full()
                                .bg(theme::computer_mark_body(color, t.dark)),
                        ),
                );
            }
            appearance_section = appearance_section.child(shape_rows).child(swatches);
        }

        let primary_action = if computer.hosted {
            Button::new("inspector-settings-cloud")
                .variant(ButtonVariant::Outline)
                .icon(Icon::new("monitor").with_size(px(13.5)))
                .label(tr("puppytwo.inspector.cloudComputerSettings"))
                .on_click(cx.listener(|_, _, _, cx| {
                    cx.emit(ContextDrawerEvent::OpenCloudComputerSettings);
                }))
        } else {
            Button::new("inspector-settings-publish")
                .variant(ButtonVariant::Outline)
                .icon(Icon::product(ProductIcon::Cloud).with_size(px(13.5)))
                .label(tr("puppytwo.inspector.publishToCloud"))
                .on_click(cx.listener(|_, _, _, cx| {
                    cx.emit(ContextDrawerEvent::BackUpToCloud);
                }))
        };

        let project_action = Button::new("inspector-settings-project")
            .variant(ButtonVariant::Outline)
            .icon(Icon::new("sliders-horizontal").with_size(px(13.5)))
            .label(tr("shell.navigation.projectSettings"))
            .on_click(cx.listener(|_, _, _, cx| {
                cx.emit(ContextDrawerEvent::OpenProjectSettings);
            }));

        let current_view = self.files_browser.read(cx).view_mode(cx);
        let seg_bg = if t.dark {
            theme::alpha(t.hover, 0.72)
        } else {
            theme::mix(t.hover, t.sidebar, 0.5)
        };
        let mut files_view_control = h_flex()
            .id("inspector-settings-files-view")
            .p(px(2.))
            .gap(px(1.))
            .rounded(px(8.))
            .bg(seg_bg)
            .items_center();
        for (mode, id, icon_name, label_key) in [
            (
                AdeFilesView::Grid,
                "inspector-settings-view-grid",
                "layout-grid",
                "ade.files.view.icons",
            ),
            (
                AdeFilesView::List,
                "inspector-settings-view-list",
                "list",
                "ade.files.view.list",
            ),
            (
                AdeFilesView::Tree,
                "inspector-settings-view-tree",
                "list-tree",
                "ade.files.view.outline",
            ),
        ] {
            let active = current_view == mode;
            let active_bg = if t.dark { t.selected } else { t.canvas };
            files_view_control = files_view_control.child(
                h_flex()
                    .id(id)
                    .debug_selector(move || id.into())
                    .h(px(22.))
                    .px(px(7.))
                    .gap(px(4.))
                    .items_center()
                    .rounded(px(6.))
                    .when(active, |d| d.bg(active_bg))
                    .cursor(theme::clickable_cursor())
                    .text_size(px(11.5))
                    .text_color(if active { t.text } else { t.muted })
                    .on_click(cx.listener(move |s, _, _, cx| {
                        s.files_browser
                            .update(cx, |fb, cx| fb.set_view_mode(mode, cx));
                        cx.notify();
                    }))
                    .child(
                        Icon::new(icon_name)
                            .with_size(px(13.))
                            .stroke(1.5)
                            .color(if active { t.text } else { t.muted }),
                    )
                    .child(tr(label_key)),
            );
        }

        let mut rows = v_flex()
            .w_full()
            .px(px(8.))
            .pt(px(8.))
            .pb(px(16.))
            .child(kv_row(
                0,
                tr("puppytwo.inspector.fieldName"),
                div().truncate().child(computer.label).into_any_element(),
            ))
            .child(kv_row(
                1,
                tr("puppytwo.inspector.fieldLooksLike"),
                looks_like_val,
            ))
            .child(kv_row(
                2,
                tr("puppytwo.inspector.fieldStatus"),
                status_val,
            ))
            .child(kv_row(
                3,
                tr("puppytwo.inspector.fieldWorkspace"),
                div()
                    .truncate()
                    .child(computer.workspace_label)
                    .into_any_element(),
            ));
        let files_view_row_idx = if computer.hosted {
            rows = rows.child(kv_row(
                4,
                tr("puppytwo.inspector.screen"),
                div().truncate().child(screen_status).into_any_element(),
            ));
            5
        } else {
            4
        };
        rows = rows
            .child(kv_row(
                files_view_row_idx,
                tr("puppytwo.inspector.fieldFilesView"),
                files_view_control.into_any_element(),
            ))
            .child(appearance_section)
            .child(
                h_flex()
                    .w_full()
                    .pt(px(16.))
                    .px(px(10.))
                    .gap(px(8.))
                    .flex_wrap()
                    .child(primary_action)
                    .child(project_action),
            );

        div()
            .id("inspector-computer-settings")
            .debug_selector(|| "inspector-computer-settings".into())
            .size_full()
            .overflow_y_scroll()
            .bg(t.canvas)
            .child(rows)
            .into_any_element()
    }
}
