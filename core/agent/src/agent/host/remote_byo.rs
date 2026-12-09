//! Sanctioned public host facade for Personal BYO remote sandbox execution
//! (`po-agent::host::remote_byo`).
//!
//! Presentation and Cloud feature layers import from this facade rather than
//! reaching into `po-agent`'s internal `runtimes`, `application`, or
//! `transports` modules.
pub use crate::agent::runtimes::remote_byo_runner::{
    RemoteByoInspection, RemoteByoTurnOutcome, RemoteByoTurnRequest, RemoteByoUpdate,
    inspect_remote_byo_local, parse_remote_byo_inspection_account,
    parse_remote_byo_inspection_models, run_remote_byo_turn_local,
};
pub use crate::agent::transports::remote_process::{
    REMOTE_WORKSPACE_ROOT, RemoteExecConnector, RemoteExecTransport, RemoteProcessConfig,
    ScreenSocketExecTransport,
};
