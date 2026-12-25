use super::*;
use crate::{
    theme::{self, visuals},
    ui::{
        appearance::ActiveAppearance,
        components::{Button, ButtonVariant, Dialog, FileTileIcon, Icon},
    },
};
use gpui_kit::{
    base::{Disableable, h_flex},
    component::Sizable as _,
};

impl Render for Transfers {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.transfer_view(window.viewport_size(), cx)
            .unwrap_or_else(|| Empty.into_any_element())
    }
}

impl Transfers {
    fn transfer_view(&self, viewport: Size<Pixels>, cx: &mut Context<Self>) -> Option<AnyElement> {
        let panel = self.transfer.as_ref()?;
        let spacing = visuals::spacing();
        let t = cx.palette();
        let ty = theme::ty().ui;
        let Stage::Choose(picker) = &panel.stage else {
            let (done, path) = match &panel.stage {
                Stage::Native => return None,
                Stage::Running => (false, None),
                Stage::Done(path, _timeout) => (true, path.clone()),
                _ => unreachable!(),
            };
            let message = if done && panel.folder {
                tr("ade.transfer.folderDone")
            } else {
                match (done, panel.action) {
                    (false, _) => tr("ade.transfer.running"),
                    (_, Action::Download) => tr("ade.transfer.downloaded"),
                    (_, Action::Upload | Action::UploadFolder) => tr("ade.transfer.uploaded"),
                    (_, Action::Copy) => tr("ade.transfer.copied"),
                    (_, Action::Move) => tr("ade.transfer.moved"),
                }
            };
            return Some(
                h_flex()
                    .absolute()
                    .right(px(spacing.normal))
                    .bottom(px(spacing.normal))
                    .gap(px(spacing.inline))
                    .px(px(spacing.normal))
                    .py(px(spacing.tight))
                    .rounded(px(visuals::corners().field))
                    .shadow_md()
                    .bg(t.panel)
                    .border_1()
                    .border_color(t.border)
                    .occlude()
                    .text_color(t.text)
                    .text_size(px(ty.label))
                    .child(Icon::new(if done { "check" } else { "arrow-right-left" }))
                    .child(message)
                    .when_some(path, |row, path| {
                        row.child(
                            Button::new("transfer-reveal")
                                .small()
                                .variant(ButtonVariant::Ghost)
                                .label(tr("ade.transfer.reveal"))
                                .on_click(cx.listener(move |s, _, _, cx| {
                                    cx.reveal_path(&path);
                                    s.transfer = None;
                                    cx.notify();
                                })),
                        )
                    })
                    .into_any_element(),
            );
        };
        let loading = picker.pending.is_some();
        let shell = cx.weak_entity();
        let browser = self.browser.read(cx);
        let name = panel.path.file_name()?.to_string_lossy().into_owned();
        let artwork = if panel.folder {
            FileTileIcon::folder(browser.icon_theme(cx))
        } else {
            FileTileIcon::file(name.clone(), browser.icon_theme(cx))
        };
        // Fit five standard Files tiles, or reflow within a smaller window.
        let files = visuals::files();
        let inset = spacing.panel;
        let frame = 2. * spacing.stroke;
        let window_gutter = 2. * spacing.panel;
        let width = (5. * files.tile_width
            + 4. * files.column_gap
            + 2. * files.grid_inset
            + 2. * inset
            + frame)
            .min((f32::from(viewport.width) - window_gutter).max(files.tile_width));
        let body_width = width - 2. * inset - frame;
        let heading = h_flex()
            .min_w_0()
            .items_center()
            .gap(px(spacing.normal))
            .text_size(px(theme::ty().left.content))
            .child(
                div()
                    .flex_none()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(t.text)
                    .child(panel.action.label()),
            )
            .child(div().flex_none().child(artwork.size_px(files.icon)))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_color(t.muted)
                    .child(name.clone()),
            );
        let mut dialog = Dialog::new("file-transfer")
            .focus_handle(picker.focus.clone())
            .width(width)
            .inset(inset)
            .header_bottom(spacing.normal)
            .body_padding(0., spacing.section)
            .center_header()
            .accessibility_label(format!("{} {}", panel.action.label(), name))
            .heading(heading)
            .on_close(move |_, cx| {
                let _ = shell.update(cx, |s, cx| s.dismiss_picker(cx));
            })
            .child(self.destination_browser(picker, body_width, viewport.height, cx));
        if picker.current.is_none() && picker.local_only && !loading {
            dialog = dialog.child(
                div()
                    .text_color(t.muted)
                    .text_size(px(ty.caption))
                    .child(tr(if picker.too_large {
                        "ade.transfer.large"
                    } else {
                        "ade.transfer.sameOnly"
                    })),
            );
        }
        if let Some(error) = picker.error {
            dialog = dialog.child(div().text_color(t.danger).child(error));
        }
        dialog = dialog.footer(
            Button::new("transfer-cancel")
                .label(tr("native.editor.externalDrop.cancel"))
                .on_click(cx.listener(|s, _, _, cx| s.dismiss_picker(cx))),
        );
        if !loading && picker.local_only && !picker.too_large && picker.current.is_none() {
            dialog = dialog.footer(
                Button::new("transfer-use-copy")
                    .label(Action::Copy.label())
                    .disabled(loading)
                    .on_click(cx.listener(|s, _, _, cx| {
                        if let Some(Panel {
                            action,
                            stage: Stage::Choose(p),
                            ..
                        }) = &mut s.transfer
                        {
                            *action = Action::Copy;
                            p.local_only = false;
                            p.error = None;
                            cx.notify();
                        }
                    })),
            );
        }
        if let Some(cur) = &picker.current {
            let same = Arc::ptr_eq(&cur.ws, &panel.ws)
                && (panel.path.parent() == Some(&cur.nav.current)
                    || (panel.folder && cur.nav.current.starts_with(&panel.path)));
            dialog = dialog.footer(
                Button::new("transfer-confirm")
                    .debug_selector(|| "transfer-confirm".into())
                    .variant(ButtonVariant::FilledPrimary)
                    .label(panel.action.confirm())
                    .disabled(loading || same)
                    .on_click(cx.listener(|s, _, _, cx| {
                        if let Some(Panel {
                            stage: Stage::Choose(p),
                            ..
                        }) = &s.transfer
                            && p.pending.is_none()
                            && let Some(cur) = &p.current
                        {
                            s.choose_folder(cur.ws.clone(), cur.nav.current.clone(), cx);
                        }
                    })),
            );
        }
        Some(dialog.into_any_element())
    }

    fn dismiss_picker(&mut self, cx: &mut Context<Self>) {
        if matches!(
            self.transfer.as_ref().map(|p| &p.stage),
            Some(Stage::Choose(_))
        ) {
            self.transfer = None;
            cx.notify();
        }
    }
}
