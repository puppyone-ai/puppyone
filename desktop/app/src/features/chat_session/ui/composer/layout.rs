//! Reorder host controls without recreating the editor or rebinding commands.
use super::composer_toolbar;
use crate::features::ui_templates::Skin;
use crate::theme::visuals;
use gpui::{prelude::*, *};
use po_ui_templates::surface::{Region, Slot};

pub(crate) struct ComposerSlots {
    pub visual: Option<AnyElement>,
    pub editor: AnyElement,
    pub leading: [Option<AnyElement>; 3],
    pub picker: Option<AnyElement>,
    pub primary: AnyElement,
}

impl ComposerSlots {
    pub(crate) fn mount(self, frame: Div, skin: &Skin) -> Div {
        let root = skin.root(Region::Composer);
        let mut frame = root.paint.apply(frame, false).gap(px(root.gap_px() as f32));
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
