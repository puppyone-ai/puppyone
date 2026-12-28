//! Permission choices travel in the existing advertised mode list and SubmitTurn.mode_id.
//! Only an explicit choice on a turn may change how its tools are approved. These
//! identifiers never denote a change to a folder grant or the process sandbox.
pub const DEFAULT: &str = "approval:default";
pub const UNTRUSTED: &str = "approval:untrusted";
pub const ON_REQUEST: &str = "approval:on-request";
pub const NEVER: &str = "approval:never";
pub const ACCEPT_EDITS: &str = "approval:accept-edits";

pub fn is_permission(mode: &str) -> bool {
    mode.starts_with("approval:")
}
