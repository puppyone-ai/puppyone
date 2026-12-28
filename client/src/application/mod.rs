//! User-facing workflows and state shared by client applications.
#[cfg(not(target_arch = "wasm32"))]
pub mod account;
pub mod chat;
pub mod computers;
#[cfg(not(target_arch = "wasm32"))]
pub mod create_new;
pub mod deployment;
#[cfg(not(target_arch = "wasm32"))]
pub mod local_agent_ports;
#[cfg(not(target_arch = "wasm32"))]
pub mod preview;
pub mod requests;
pub mod screen;
#[cfg(not(target_arch = "wasm32"))]
pub mod settings;
#[cfg(not(target_arch = "wasm32"))]
pub mod workspace;
