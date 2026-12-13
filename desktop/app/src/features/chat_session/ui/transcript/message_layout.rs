//! Only message furniture is reorderable. Selection, reveal, copy and
//! disclosure stay inside the same host-owned elements for the entire turn.
use super::view::TranscriptModel;
use gpui::{prelude::*, *};
use gpui_kit::base::v_flex;
use po_ui_templates::surface::{Region, Slot};

impl TranscriptModel {
    pub(super) fn message_layout(
        &self,
        region: Region,
        group: SharedString,
        body: AnyElement,
        actions: AnyElement,
        identity: &str,
        streaming: bool,
    ) -> AnyElement {
        let root = self.skin.root(region);
        let mut body = Some(body);
        let mut actions = Some(actions);
        let mut frame = root
            .paint
            .apply(v_flex().group(group).relative().min_w_0().w_full(), false)
            .gap(px(root.gap as f32))
            .when(region == Region::UserMessage, |d| d.items_end());
        for node in &root.children {
            frame = match node.slot {
                Slot::Body => frame.children(body.take()),
                Slot::Actions => frame.children(actions.take()),
                // Reserve the same line when the stream finishes.
                Slot::Indicator => frame.child(
                    node.paint
                        .apply(
                            div().debug_selector(|| "agent-template-indicator".into()),
                            true,
                        )
                        .opacity(if streaming { 1. } else { 0. })
                        .child("● ● ●"),
                ),
                Slot::Identity | Slot::Text => {
                    let label = if node.slot == Slot::Identity {
                        identity
                    } else {
                        &node.value
                    };
                    frame.child(
                        node.paint
                            .apply(div().min_w_0().max_w_full().truncate(), true)
                            .child(label.to_owned()),
                    )
                }
                _ => frame,
            };
        }
        frame.into_any_element()
    }
}
