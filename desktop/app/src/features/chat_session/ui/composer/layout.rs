//! Reorder host controls without recreating the editor or rebinding commands.
use super::composer_toolbar;
use crate::features::ui_templates::Skin;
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
        let mut frame = root.paint.apply(frame, false).gap(px(root.gap as f32));
        let mut editor = Some(self.editor);
        let [mut attach, mut visibility, mut sync] = self.leading;
        let mut picker = self.picker;
        let mut primary = Some(self.primary);
        let mut visual = self.visual;
        for node in &root.children {
            match node.slot {
                Slot::Attachments => frame = frame.children(visual.take()),
                Slot::Editor => frame = frame.children(editor.take()),
                Slot::Row => {
                    let mut row = composer_toolbar().min_w_0();
                    if node.paint != Default::default() {
                        row = node.paint.apply(row, false);
                    }
                    if node.gap > 0 {
                        row = row.gap(px(node.gap as f32));
                    }
                    let mut present = false;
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
                                            .gap(px(6.))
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
                            Slot::Spacer => row.child(div().flex_1()),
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
