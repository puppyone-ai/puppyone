//! Reorder host controls without recreating the editor or rebinding commands.
use super::composer_toolbar;
use crate::features::ui_templates::Skin;
use gpui::{prelude::*, *};
use po_ui_templates::surface::{Region, Slot};

pub(crate) struct ComposerSlots {
    pub visual: Option<AnyElement>,
    pub editor: AnyElement,
    pub leading: Option<AnyElement>,
    pub picker: Option<AnyElement>,
    pub primary: AnyElement,
}

impl ComposerSlots {
    pub(crate) fn mount(self, frame: Div, skin: &Skin) -> Div {
        let root = skin.root(Region::Composer);
        let mut frame = root.paint.apply(frame, false).gap(px(root.gap as f32));
        let mut editor = Some(self.editor);
        let mut leading = self.leading;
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
                    for part in &node.children {
                        row = match part.slot {
                            Slot::Editor => {
                                row.child(div().flex_1().min_w_0().children(editor.take()))
                            }
                            Slot::Leading => row.children(leading.take()),
                            Slot::Picker => row.children(picker.take()),
                            Slot::Primary => row.children(primary.take()),
                            Slot::Spacer => row.child(div().flex_1()),
                            _ => row,
                        };
                    }
                    frame = frame.child(row);
                }
                _ => {}
            }
        }
        frame
    }
}
