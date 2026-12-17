#[cfg(test)]
#[path = "../../../../../../tests/regression/agent/integration/po_providers/runtimes/puppyone_agent/tests.rs"]
mod integration_tests;
pub mod bundle;
pub mod model_connection_binding;
pub mod model_connection_verifier;
pub mod native_kernel;
pub mod native_model_connections;
pub mod puppyone_agent_adapter;
pub mod puppyone_agent_approval;
pub mod puppyone_agent_discovery;
pub mod puppyone_agent_environment;
pub mod puppyone_agent_history_source;
pub mod puppyone_agent_identity;
pub mod puppyone_agent_kernel;
pub mod puppyone_agent_public_identity;
pub mod puppyone_agent_runtime_definition;
pub mod spec;
pub mod title_summarizer;
pub mod wire;
pub use crate::agent::model_connections::configuration;
pub(crate) mod model_client;
mod tools;

/// `verifyConnectionModel`: a two-step tool round trip — the model must call
/// `puppyone_connection_check` with the exact token, then answer the tool's
/// result with text. It may incur charges; nothing else is touched.
pub async fn verify(
    connection: &configuration::ModelConnection,
    account: &dyn crate::agent::model_connections::ComputeAccount,
) -> Result<(), String> {
    use serde_json::json;
    const TOKEN: &str = "puppyone-model-check";
    let tool = json!([{"type": "function", "function": {
        "name": "puppyone_connection_check",
        "description": "Return the supplied check token; no files or commands are used.",
        "parameters": {"type": "object", "properties": {"token": {"type": "string"}},
                       "required": ["token"], "additionalProperties": false}}}]);
    let mut context = vec![
        json!({"role": "system", "content": "This is a connection compatibility test. Call puppyone_connection_check with the exact token supplied by the user. Do not use any other tool."}),
        json!({"role": "user", "content": TOKEN}),
    ];
    let first =
        model_client::complete(connection, account, &context, tool.clone(), |_, _| {}).await?;
    let call = first
        .calls
        .iter()
        .find(|c| {
            c["function"]["name"] == "puppyone_connection_check"
                && serde_json::from_str::<serde_json::Value>(
                    c["function"]["arguments"].as_str().unwrap_or("{}"),
                )
                .is_ok_and(|a| a["token"] == TOKEN)
        })
        .cloned()
        .ok_or("VERIFICATION_FAILED")?;
    context[0] = json!({"role": "system", "content": "The connection check has completed. Reply with a short confirmation; do not call further tools."});
    context.push(first.message());
    context.push(
        json!({"role": "tool", "tool_call_id": call["id"], "content": "Connection check passed."}),
    );
    let second = model_client::complete(connection, account, &context, tool, |_, _| {}).await?;
    if second.text.trim().is_empty() {
        return Err("VERIFICATION_FAILED".into());
    }
    Ok(())
}
