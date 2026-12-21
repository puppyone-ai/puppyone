use super::{picker::Navigate, *};
use crate::{
    theme::{self, visuals},
    ui::{
        appearance::ActiveAppearance,
        components::{Button, ButtonVariant, Dialog, Icon, IconButton},
    },
};
use gpui_kit::{
    base::{Disableable, h_flex, v_flex},
    component::Sizable as _,
};

impl Render for Transfers {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.transfer_view(cx)
            .unwrap_or_else(|| Empty.into_any_element())
    }
}

impl Transfers {
    fn transfer_view(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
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
        let count = picker
            .current
            .as_ref()
            .map_or(picker.places.len(), |cur| cur.children.len());
        let loading = picker.pending.is_some();
        let shell = cx.weak_entity();
        let name = panel.path.file_name()?.to_string_lossy();
        let mut dialog = Dialog::new("file-transfer")
            .focus_handle(picker.focus.clone())
            .title(panel.action.label())
            .on_close(move |_, cx| {
                let _ = shell.update(cx, |s, cx| s.dismiss_picker(cx));
            })
            .child(
                div()
                    .truncate()
                    .text_color(t.muted)
                    .text_size(px(ty.label))
                    .child(name.into_owned()),
            );
        if let Some(cur) = &picker.current {
            let title = if cur.path.as_os_str().is_empty() {
                cur.title.clone()
            } else {
                format!("{} / {}", cur.title, cur.path.display())
            };
            dialog = dialog.child(
                h_flex()
                    .gap(px(spacing.tight))
                    .child(
                        IconButton::new("transfer-up", "arrow-left")
                            .small()
                            .label(tr("ade.files.back"))
                            .disabled(loading)
                            .on_click(
                                cx.listener(|s, _, _, cx| s.navigate_transfer(Navigate::Back, cx)),
                            ),
                    )
                    .child(div().flex_1().truncate().child(title)),
            );
        } else if picker.local_only && !loading {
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
        let list = if loading || count == 0 {
            let text = if loading {
                tr("ade.files.loading")
            } else if picker.current.is_none() {
                tr("ade.transfer.unavailable")
            } else {
                tr("ade.transfer.noFolders")
            };
            v_flex()
                .size_full()
                .justify_center()
                .items_center()
                .text_color(t.muted)
                .child(text)
                .into_any_element()
        } else {
            uniform_list(
                "transfer-folders",
                count,
                cx.processor(|s, range: std::ops::Range<usize>, _, cx| {
                    let Some(Panel {
                        stage: Stage::Choose(picker),
                        ws,
                        ..
                    }) = &s.transfer
                    else {
                        return Vec::new();
                    };
                    range
                        .filter_map(|index| {
                            let (title, icon, nav) = if let Some(cur) = &picker.current {
                                let node = cur.children.get(index)?;
                                (
                                    node.name.clone(),
                                    "folder",
                                    Navigate::Child(node.path.clone()),
                                )
                            } else {
                                let place = picker.places.get(index)?.clone();
                                let icon =
                                    if matches!(place.target, Some(WorkspaceTarget::Cloud(_))) {
                                        "cloud"
                                    } else {
                                        "monitor"
                                    };
                                (place.title.clone(), icon, Navigate::Open(place))
                            };
                            let blocked = matches!(&nav, Navigate::Open(place) if picker.blocked(place.target.as_ref(),ws));
                            let t = cx.palette();
                            let spacing = visuals::spacing();
                            Some(
                                h_flex()
                                    .id(("transfer-location", index))
                                    .debug_selector(move || format!("transfer-location-{index}"))
                                    .h(px(visuals::drawer().files.toolbar))
                                    .gap(px(spacing.inline))
                                    .px(px(spacing.normal))
                                    .rounded(px(visuals::corners().field))
                                    .child(Icon::new(icon))
                                    .child(div().flex_1().truncate().child(title))
                                    .when(blocked, |row| row.text_color(t.muted))
                                    .when(!blocked, |row| row
                                        .cursor_pointer()
                                        .hover(move |r| r.bg(t.hover))
                                        .child(Icon::new("chevron-right"))
                                        .on_click(cx.listener(move |s, _, _, cx| {
                                            s.navigate_transfer(nav.clone(), cx)
                                        }))),
                            )
                        })
                        .collect::<Vec<_>>()
                }),
            )
            .size_full()
            .into_any_element()
        };
        dialog = dialog.child(
            div()
                .h(px(visuals::drawer().files.toolbar * 6.))
                .child(list),
        );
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
                && (panel.path.parent() == Some(&cur.path)
                    || (panel.folder && cur.path.starts_with(&panel.path)));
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
                            s.choose_folder(cur.ws.clone(), cur.path.clone(), cx);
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
