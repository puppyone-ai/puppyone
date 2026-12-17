#![allow(dead_code, unused_imports)]
use crate::agent::tooling::connections::legacy_runtime_registry::*;
use core::prelude::v1::test;

#[test]
fn handles_resolve_aliases_to_one_interned_canonical_id() {
    crate::install();
    let a = Runtime::from_icon_key("claude-code").unwrap();
    let b = Runtime::from_icon_key("claude").unwrap();
    assert_eq!(a, b);
    assert!(std::ptr::eq(a.canonical_id(), b.canonical_id()));
    assert_eq!(a, Runtime::from_static("claude"));
    assert!(Runtime::from_icon_key("not-a-provider").is_none());
    assert!(Runtime::PUPPYONE.is_built_in());
    assert_eq!(
        Runtime::from_icon_key("built-in-agent"),
        Some(Runtime::PUPPYONE)
    );
}
