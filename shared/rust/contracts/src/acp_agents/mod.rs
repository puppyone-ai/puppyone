//! The built-in data-defined ACP products: each directory of
//! `assets/agents/acp/` holds one product's `agent.json` (the ACP registry
//! format) and its icon, embedded at build time (`build.rs`). The Agent engine
//! registers them as chat products; the desktop draws their icons from here
//! (`agents/acp/<id>/<file>`).

/// One built-in data-defined product.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BuiltinAcpAgent {
    /// PuppyOne's product id: the directory's name.
    pub id: &'static str,
    /// Every file in the directory, by name, in name order.
    pub files: &'static [(&'static str, &'static [u8])],
}

impl BuiltinAcpAgent {
    /// The entry's `agent.json`.
    pub fn agent_json(&self) -> Option<&'static str> {
        self.file("agent.json")
            .and_then(|bytes| std::str::from_utf8(bytes).ok())
    }

    /// One of its files.
    pub fn file(&self, name: &str) -> Option<&'static [u8]> {
        self.files
            .iter()
            .find(|(file, _)| *file == name)
            .map(|(_, bytes)| *bytes)
    }

    /// Where its files are addressed as assets (`agents/acp/<id>`).
    pub fn asset_dir(&self) -> String {
        format!("{ASSET_PREFIX}{}", self.id)
    }
}

/// The asset path every built-in entry's files live under.
pub const ASSET_PREFIX: &str = "agents/acp/";

static BUILTIN: &[BuiltinAcpAgent] = include!(concat!(env!("OUT_DIR"), "/builtin_acp_agents.rs"));

/// Every built-in entry, in directory-name order.
pub fn builtin_acp_agents() -> &'static [BuiltinAcpAgent] {
    BUILTIN
}

/// The bytes of `agents/acp/<id>/<file>`.
pub fn asset(path: &str) -> Option<&'static [u8]> {
    let (id, name) = path.strip_prefix(ASSET_PREFIX)?.split_once('/')?;
    BUILTIN
        .iter()
        .find(|agent| agent.id == id)
        .and_then(|agent| agent.file(name))
}

#[cfg(test)]
#[path = "../../../../../tests/regression/workspace/unit/po_contracts/acp_agents/tests.rs"]
mod unit_tests;
