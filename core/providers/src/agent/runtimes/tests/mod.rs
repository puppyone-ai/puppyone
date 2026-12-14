//! Engine behaviour exercised through the real products: the tests that
//! moved here when the products left po-agent (the engine's own tests use
//! scripted runtimes and stay there).
mod unit_tests {
    #[path = "../../../../../../../tests/regression/agent/unit/po_providers/runtimes/tests/unit_tests/control.rs"]
    mod control;
    #[path = "../../../../../../../tests/regression/agent/unit/po_providers/runtimes/tests/unit_tests/history_discovery.rs"]
    mod history_discovery;
    #[path = "../../../../../../../tests/regression/agent/unit/po_providers/runtimes/tests/unit_tests/history_source_scope.rs"]
    mod history_source_scope;
    #[path = "../../../../../../../tests/regression/agent/unit/po_providers/runtimes/tests/unit_tests/installation_registry.rs"]
    mod installation_registry;
    #[path = "../../../../../../../tests/regression/agent/unit/po_providers/runtimes/tests/unit_tests/legacy_runtime_registry.rs"]
    mod legacy_runtime_registry;
    #[path = "../../../../../../../tests/regression/agent/unit/po_providers/runtimes/tests/unit_tests/legacy_session_format.rs"]
    mod legacy_session_format;
    #[path = "../../../../../../../tests/regression/agent/unit/po_providers/runtimes/tests/unit_tests/runtime.rs"]
    mod runtime;
}

#[cfg(unix)]
mod integration_tests {
    #[path = "../../../../../../../tests/regression/agent/integration/po_providers/runtimes/tests/integration_tests/connections.rs"]
    mod connections;
    #[path = "../../../../../../../tests/regression/agent/integration/po_providers/runtimes/tests/integration_tests/connections_registry.rs"]
    mod connections_registry;
    #[path = "../../../../../../../tests/regression/agent/integration/po_providers/runtimes/tests/integration_tests/installation.rs"]
    mod installation;
    #[path = "../../../../../../../tests/regression/agent/integration/po_providers/runtimes/tests/integration_tests/legacy_local_agent_inventory.rs"]
    mod legacy_local_agent_inventory;
    #[path = "../../../../../../../tests/regression/agent/integration/po_providers/runtimes/tests/integration_tests/managed_installation_layout.rs"]
    mod managed_installation_layout;
    #[path = "../../../../../../../tests/regression/agent/integration/po_providers/runtimes/tests/integration_tests/parity/mod.rs"]
    mod parity;
    #[path = "../../../../../../../tests/regression/agent/integration/po_providers/runtimes/tests/integration_tests/persistence.rs"]
    mod persistence;
    #[path = "../../../../../../../tests/regression/agent/integration/po_providers/runtimes/tests/integration_tests/requests.rs"]
    mod requests;
    #[path = "../../../../../../../tests/regression/agent/integration/po_providers/runtimes/tests/integration_tests/terminal_launch.rs"]
    mod terminal_launch;
    #[path = "../../../../../../../tests/regression/agent/integration/po_providers/runtimes/tests/integration_tests/transports.rs"]
    mod transports;
}
