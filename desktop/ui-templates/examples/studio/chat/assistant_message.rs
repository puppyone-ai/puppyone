use gpui_kit::{Styled, base::StyledExt, rgb, rgba};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    assistant_message()
        .p_3()
        .gap_1()
        .rounded_lg()
        .bg(rgba(0x527ea91c))
        .child(agent_identity().font_bold())
        .child(message_body())
        .child(streaming_indicator().text_color(rgb(0xff885c)))
        .child(message_actions())
}
