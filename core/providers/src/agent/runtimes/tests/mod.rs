//! Engine behaviour exercised through the real products: the tests that
//! moved here when the products left po-agent (the engine's own tests use
//! scripted runtimes and stay there).
mod unit_tests {
    mod control;
    mod history_discovery;
    mod history_source_scope;
    mod installation_registry;
    mod legacy_runtime_registry;
    mod legacy_session_format;
    mod runtime;
}

#[cfg(unix)]
mod integration_tests {
    mod connections;
    mod connections_registry;
    mod installation;
    mod legacy_local_agent_inventory;
    mod managed_installation_layout;
    mod parity;
    mod persistence;
    mod requests;
    mod terminal_launch;
    mod transports;
}
