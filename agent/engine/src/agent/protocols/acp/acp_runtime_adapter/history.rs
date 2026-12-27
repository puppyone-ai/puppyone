//! ACP adapter history discovery, replay reading, forking, and deletion.
use super::*;

impl AcpRuntimeAdapter {
    /// `adapter.discoverSessions({ cursor, signal })`.
    pub async fn discover_sessions(
        &self,
        cursor: Option<String>,
        signal: Option<CancelSignal>,
    ) -> AgentResult<Value> {
        let inner = &self.0;
        inner.assert_usable()?;
        if let Some(signal) = signal.as_ref() {
            signal.check()?;
        }
        self.connect("history").await?;
        let result = async {
            let client = inner
                .client()
                .ok_or_else(|| AgentError::new("ACP client is closed."))?;
            discover_acp_history(
                &client,
                &inner.workspace_root,
                &inner.resumed_title,
                cursor.as_deref(),
                signal.as_ref(),
            )
            .await
        }
        .await;
        self.disconnect(
            &format!("{} ACP history discovery completed.", inner.display_name()),
            true,
        )
        .await?;
        result
    }

    /// `adapter.readHistory()`: this replay is never persisted and never a
    /// second transcript authority; it is only the initial projection for
    /// this process.
    pub fn read_history(&self) -> Vec<Value> {
        self.0.historical_events.borrow().clone()
    }

    /// `adapter.readHistoryResult()`.
    pub fn read_history_result(&self) -> AgentResult<Value> {
        let inner = &self.0;
        let coverage = inner
            .history_coverage
            .borrow()
            .clone()
            .unwrap_or_else(|| "unknown".into());
        let loads = inner
            .client()
            .and_then(|c| c.agent_capabilities())
            .is_some_and(|c| c.get("loadSession") == Some(&Value::Bool(true)));
        let reason = if coverage == "partial" {
            "read-limit"
        } else if loads {
            "replay-unverified"
        } else {
            "unsupported"
        };
        agent_history_read_result(&json!({
            "providerSessionId": inner.session(),
            "events": self.read_history(),
            "coverage": coverage,
            "reason": reason,
        }))
    }

    pub(super) async fn fork_inner(&self, request: Value) -> AgentResult<Value> {
        let inner = &self.0;
        inner.assert_idle()?;
        let name = inner.display_name();
        let (Some(client), Some(session_id)) = (inner.client(), inner.session()) else {
            return Err(AgentError::new(format!("No {name} ACP session is active.")));
        };
        let response = client
            .fork_session(
                Obj::new()
                    .set("sessionId", session_id)
                    .opt(
                        "messageId",
                        request.get("messageId").filter(|m| js::truthy(m)).cloned(),
                    )
                    .build(),
            )
            .await?;
        let id = required_id(
            present(response.get("sessionId"), response.get("forkedSessionId")),
            &format!("{name} forked ACP session id"),
        )?;
        Ok(json!({ "providerSessionId": id }))
    }

    pub(super) async fn delete_inner(&self, request: Value) -> AgentResult<Value> {
        let inner = &self.0;
        inner.assert_idle()?;
        if inner.client().is_none() {
            self.connect("session").await?;
        }
        let client = inner
            .client()
            .ok_or_else(|| AgentError::new("ACP client is closed."))?;
        let session_id = required_id(
            request.get("threadId"),
            &format!("{} ACP session id", inner.display_name()),
        )?;
        client
            .delete_session(json!({ "sessionId": session_id }))
            .await?;
        Ok(Value::Null)
    }
}
