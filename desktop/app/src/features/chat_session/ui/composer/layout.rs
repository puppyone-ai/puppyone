//! Reorder host controls without recreating the editor or rebinding commands.
use super::super::pickers::session_menu::COMPOSER_ACTION;
use super::composer_toolbar;
use crate::features::ui_templates::Skin;
use crate::theme::visuals;
use gpui::{prelude::*, *};
use gpui_kit::base::v_flex;
use po_ui_templates::surface::{Region, Slot};

pub(crate) struct ComposerSlots {
    pub inks: po_ui_templates::native::Inks,
    pub focused: bool,
    pub launcher: bool,
    pub running: bool,
    pub can_send: bool,
    pub visual: Option<AnyElement>,
    pub editor: AnyElement,
    pub leading: [Option<AnyElement>; 3],
    pub permission: Option<AnyElement>,
    pub computers: Option<AnyElement>,
    pub picker: Option<AnyElement>,
    pub primary: AnyElement,
}

impl ComposerSlots {
    /// Keep the two actions on the last line as the same editor grows.
    /// Only the card receives the focus border and drag highlight.
    pub(super) fn mount_reply(self, frame: Div, skin: &Skin) -> (Div, Option<Div>) {
        let [attach, visibility, sync] = self.leading;
        let spacing = visuals::spacing();
        let row = composer_toolbar()
            .items_end()
            .min_w_0()
            .p(px(spacing.normal))
            .gap(px(spacing.tight))
            .children(attach)
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .min_h(px(COMPOSER_ACTION))
                    .justify_center()
                    .child(self.editor),
            )
            .child(self.primary);
        let card = skin
            .root(Region::Composer)
            .paint
            .apply(frame, false)
            .children(self.visual)
            .child(row);

        let controls = (self.permission.is_some()
            || self.computers.is_some()
            || visibility.is_some()
            || sync.is_some()
            || self.picker.is_some())
        .then(|| {
            composer_toolbar()
                .min_w_0()
                .mt(px(spacing.inline))
                .gap(px(spacing.tight))
                .children(self.permission)
                .children(self.computers)
                .children(visibility)
                .children(sync)
                .child(div().flex_1())
                .children(self.picker)
        });
        (card, controls)
    }

    pub(crate) fn mount(mut self, frame: Div, skin: &Skin) -> Div {
        // Keep attachment and permission together even when a skin moves the
        // leading slot. A mode-only provider still gets a working control.
        if let Some(permission) = self.permission.take() {
            self.leading[0] = Some(match self.leading[0].take() {
                Some(attach) => gpui_kit::base::h_flex()
                    .gap(px(visuals::spacing().tight))
                    .min_w_0()
                    .child(attach)
                    .child(permission)
                    .into_any_element(),
                None => permission,
            });
        }
        if let Some(computers) = self.computers {
            self.leading[0] = Some(
                gpui_kit::base::h_flex()
                    .min_w_0()
                    .gap(px(visuals::spacing().tight))
                    .children(
                        self.leading[0]
                            .take()
                            .map(|controls| div().flex_shrink_0().child(controls)),
                    )
                    .child(computers)
                    .into_any_element(),
            );
        }
        let root = skin.root(Region::Composer);
        let mut frame = root.paint.apply(frame, false).gap(px(root.gap_px() as f32));
        if let Some(render) = skin.regions.composer {
            let [attach, visibility, sync] = self.leading;
            let mut ui = po_ui_templates::native::ComposerUi {
                inks: self.inks,
                focused: self.focused,
                launcher: self.launcher,
                running: self.running,
                can_send: self.can_send,
                attachments: self.visual,
                editor: Some(self.editor),
                attach,
                visibility,
                sync,
                picker: self.picker,
                primary: Some(self.primary),
            };
            let content = render(&mut ui);
            frame = frame
                .children(ui.attachments)
                .children(ui.editor)
                .child(content);
            let rest = [ui.attach, ui.visibility, ui.sync, ui.picker, ui.primary];
            if rest.iter().any(Option::is_some) {
                frame = frame.child(
                    composer_toolbar()
                        .flex_wrap()
                        .children(rest.into_iter().flatten()),
                );
            }
            return frame;
        }
        let mut editor = Some(self.editor);
        let [mut attach, mut visibility, mut sync] = self.leading;
        let mut picker = self.picker;
        let mut primary = Some(self.primary);
        let mut visual = self.visual;
        // Preserve the real editor, model picker, file attachments and stop/send
        // controls when a template places them on one line.
        let inline = skin.compact_composer() && root.children.iter().any(|n| n.slot == Slot::Row);
        for node in &root.children {
            match node.slot {
                Slot::Attachments => frame = frame.children(visual.take()),
                Slot::Editor if !inline && skin.fill_composer() => {
                    frame = frame.child(div().flex_1().min_h_0().children(editor.take()));
                }
                Slot::Editor if !inline => frame = frame.children(editor.take()),
                Slot::Row => {
                    let mut row = composer_toolbar().min_w_0();
                    if node.paint != Default::default() {
                        row = node.paint.apply(row, false);
                    }
                    if node.gap_px() > 0 {
                        row = row.gap(px(node.gap_px() as f32));
                    }
                    if inline {
                        row = row
                            .px_0()
                            .flex_wrap()
                            .child(div().flex_1().min_w(px(110.)).children(editor.take()));
                    }
                    let mut present = inline;
                    for part in &node.children {
                        if part.slot != Slot::Spacer {
                            present |= match part.slot {
                                Slot::Attach => attach.is_some(),
                                Slot::Visibility => visibility.is_some(),
                                Slot::Sync => sync.is_some(),
                                Slot::Picker => picker.is_some(),
                                Slot::Leading => {
                                    attach.is_some() || visibility.is_some() || sync.is_some()
                                }
                                _ => true,
                            };
                        }
                        use crate::features::ui_templates::{decorate, label};
                        row = match part.slot {
                            Slot::Editor => {
                                row.child(div().flex_1().min_w_0().children(editor.take()))
                            }
                            Slot::Leading => {
                                let mut group: Vec<_> =
                                    [attach.take(), visibility.take(), sync.take()]
                                        .into_iter()
                                        .flatten()
                                        .collect();
                                match group.len() {
                                    0 => row,
                                    1 => row.children(group.pop()),
                                    _ => row.child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .min_w_0()
                                            .flex_shrink_1()
                                            .gap(px(visuals::spacing().inline))
                                            .children(group),
                                    ),
                                }
                            }
                            Slot::Text => row.child(label(part, part.value.clone())),
                            Slot::Attach => row.children(attach.take()),
                            Slot::Visibility => {
                                row.children(visibility.take().map(|e| decorate(part, e)))
                            }
                            Slot::Sync => row.children(sync.take().map(|e| decorate(part, e))),
                            Slot::Picker => row.children(picker.take().map(|e| decorate(part, e))),
                            Slot::Primary => row.children(primary.take()),
                            Slot::Spacer if !inline => row.child(div().flex_1()),
                            _ => row,
                        };
                    }
                    if present {
                        frame = frame.child(row);
                    }
                }
                _ => {}
            }
        }
        frame
    }
}
