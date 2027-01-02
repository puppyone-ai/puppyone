//! Local Desktop → local Server only. These are never Apps wire requests.
use super::Action;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::PathBuf};
use uuid::Uuid;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    /// Only App grants can authorize requests.
    #[default]
    Apps,
    /// Require a fresh single-use grant, even for previously allowed Apps.
    Ask,
    Block,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Decision {
    Pending,
    Once,
    Always,
    Deny,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rule {
    pub key: Uuid,
    pub source: Uuid,
    pub chat: bool,
    pub app: Option<String>,
    pub action: Action,
    pub operation: Option<String>,
    pub root: Option<PathBuf>,
    pub decision: Decision,
    pub expires: Option<u64>,
    pub fingerprint: Option<String>,
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct State {
    pub account: Uuid,
    pub device: Uuid,
    pub revision: u64,
    pub requests: bool,
    pub computers: BTreeMap<Uuid, Direction>,
    pub rules: Vec<Rule>,
    pub disabled: Vec<String>,
    pub apps: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Edit {
    Read,
    Requests(bool),
    Computer {
        source: Uuid,
        direction: Direction,
    },
    Decide {
        key: Uuid,
        decision: Decision,
        root: Option<PathBuf>,
    },
    Forget {
        key: Uuid,
    },
    Enabled {
        app: String,
        enabled: bool,
    },
}
