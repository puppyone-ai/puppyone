//! Only message furniture is reorderable. Selection, reveal, copy and
//! disclosure stay inside the same host-owned elements for the entire turn.
use super::{message_footer::MessageActions, view::TranscriptModel};
use crate::features::ui_templates as parts;
use gpui::{prelude::*, *};
use gpui_kit::base::v_flex;
use po_ui_templates::surface::{Region, Slot};

impl TranscriptModel {
    pub(super) fn message_layout(
        &self,
        region: Region,
        group: SharedString,
        body: AnyElement,
        mut actions: MessageActions,
        identity: &str,
        streaming: bool,
    ) -> AnyElement {
        let render = match region {
            Region::UserMessage => self.skin.regions.user_message,
            Region::AssistantMessage => self.skin.regions.assistant_message,
            _ => None,
        };
        if let Some(render) = render {
            let mut ui = po_ui_templates::native::MessageUi {
                streaming,
                identity: identity.to_owned().into(),
                body: Some(body),
                actions: actions.bar,
                copy: actions.copy,
                timestamp: actions.timestamp,
            };
            let custom = render(&mut ui);
            return v_flex()
                .group(group)
                .relative()
                .w_full()
                .min_w_0()
                .children(ui.body)
                .child(custom)
                .children(ui.actions)
                .children(ui.copy)
                .into_any_element();
        }
        let root = self.skin.root(region);
        let mut body = Some(body);
        let children = parts::children(root, |n| {
            Some(match n.slot {
                // A user message's body paint is the bubble's own (see
                // `render_user_message`), never a second frame around it.
                Slot::Body if region == Region::UserMessage => body.take()?,
                Slot::Body => parts::decorate(n, body.take()?),
                Slot::Actions => actions.bar.take()?,
                Slot::Timestamp => actions.timestamp.take()?,
                Slot::Copy => actions.copy.take()?,
                Slot::Identity => parts::label(n, identity.to_owned()),
                Slot::Avatar => {
                    let letter = identity
                        .chars()
                        .find(|s| !s.is_whitespace())
                        .unwrap_or('·')
                        .to_uppercase()
                        .to_string();
                    n.paint
                        .apply(
                            div()
                                .debug_selector(|| "agent-template-avatar".into())
                                .size(px(24.))
                                .flex_none()
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded_full()
                                .overflow_hidden(),
                            true,
                        )
                        .child(letter)
                        .into_any_element()
                }
                Slot::Indicator => n
                    .paint
                    .apply(
                        div().debug_selector(|| "agent-template-indicator".into()),
                        true,
                    )
                    .opacity(if streaming { 1. } else { 0. })
                    .child("● ● ●")
                    .into_any_element(),
                _ => return None,
            })
        });
        let frame = root
            .paint
            .apply(
                v_flex().group(group).relative().min_w_0().w_full().when(
                    region == Region::UserMessage
                        && !self
                            .skin
                            .turn_style(po_ui_templates::ui::Kind::User)
                            .is_some_and(|s| s.compact == Some(true))
                        && self.skin.layout(Region::Layout).metrics.user_left != Some(true),
                    |d| d.items_end(),
                ),
                false,
            )
            .gap(px(root.gap_px() as f32))
            .children(children);
        frame.into_any_element()
    }
}
