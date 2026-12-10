//! The engine's runtime registry names no product: it is built from the
//! bundles it is handed, and an engine with no product refuses to start.
use super::{DefaultRuntimeHostOptions, create_agent_runtime_host, create_default_agent_runtime_host};
use crate::agent::host::provider_registry::{builtin_bundles, default_runtime_id};
use core::prelude::v1::test;

const NO_RUNTIME: &str = "At least one Agent runtime must be registered.";

#[test]
fn without_installed_products_the_engine_has_no_runtime_and_no_default() {
    // This crate's tests never install the products crate.
    assert!(builtin_bundles().is_empty());
    assert_eq!(default_runtime_id(), None);
    let refused = create_default_agent_runtime_host(DefaultRuntimeHostOptions::default())
        .err()
        .expect("an engine with no product is refused");
    assert_eq!(refused.message, NO_RUNTIME);
}

#[test]
fn an_empty_bundle_list_is_refused() {
    let refused = create_agent_runtime_host(Vec::new(), DefaultRuntimeHostOptions::default())
        .err()
        .expect("refused");
    assert_eq!(refused.message, NO_RUNTIME);
}
