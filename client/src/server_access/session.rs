//! An admitted, folder-scoped session may issue exactly one of these requests.
//! The browser never constructs a wire envelope from arbitrary UI JSON.
use po_contracts::server::{agent_session::AgentSessionRequest, protocol::Request};
use serde::Serialize;

#[derive(Serialize)]
#[serde(tag = "channel", rename_all = "snake_case")]
pub enum SessionRequest {
    Agent {
        #[serde(skip_serializing_if = "Option::is_none")]
        workspace: Option<String>,
        request: AgentSessionRequest,
    },
    Files {
        request: Request,
    },
}

impl SessionRequest {
    pub fn agent(
        request: AgentSessionRequest,
        workspace: Option<String>,
    ) -> Result<Self, &'static str> {
        if request
            .workspace_target(workspace.as_deref())
            .is_some_and(|result| result.is_err())
        {
            return Err("wrong_session");
        }
        Ok(Self::Agent { request, workspace })
    }
}
