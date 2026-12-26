//! Engine behaviour exercised through the real products: the tests that
//! moved here when the products left po-agent (the engine's own tests use
//! scripted runtimes and stay there).
#[path = "../../../../../../tests/regression/agent/unit/po_providers/runtimes/tests/unit_tests/mod.rs"]
mod unit_tests;

#[cfg(unix)]
#[path = "../../../../../../tests/regression/agent/integration/po_providers/runtimes/tests/integration_tests/mod.rs"]
mod integration_tests;
