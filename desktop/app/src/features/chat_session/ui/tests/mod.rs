//! The product's presentation suites (`tests/unit/agent/{activity,transcript}`).
#[path = "."]
mod unit_tests {
    #[allow(unused_imports)]
    use super::*;

    #[path = "../../../../../../../tests/regression/chat/unit/po_app/ui/tests/mobile_contract.rs"]
    mod mobile_contract;
    #[path = "../../../../../../../tests/regression/chat/unit/po_app/ui/tests/timeline.rs"]
    mod timeline;
    #[path = "../../../../../../../tests/regression/chat/unit/po_app/ui/tests/tool_presentation.rs"]
    mod tool_presentation;
}

#[path = "."]
mod component_tests {
    #[allow(unused_imports)]
    use super::*;

    #[path = "../../../../../../../tests/regression/chat/component/po_app/ui/tests/empty_state.rs"]
    mod empty_state;
}

#[path = "."]
mod integration_tests {
    #[allow(unused_imports)]
    use super::*;

    #[path = "../../../../../../../tests/regression/chat/integration/po_app/ui/tests/chat_view_model.rs"]
    mod chat_view_model;
}
