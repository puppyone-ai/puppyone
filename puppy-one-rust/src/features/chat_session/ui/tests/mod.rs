//! The product's presentation suites (`tests/unit/agent/{activity,transcript}`).
#[path = "."]
mod unit_tests {
    #[allow(unused_imports)]
    use super::*;

    mod timeline;
    mod tool_presentation;
}

#[path = "."]
mod component_tests {
    #[allow(unused_imports)]
    use super::*;

    mod empty_state;
}

#[path = "."]
mod integration_tests {
    #[allow(unused_imports)]
    use super::*;

    mod chat_view_model;
}
