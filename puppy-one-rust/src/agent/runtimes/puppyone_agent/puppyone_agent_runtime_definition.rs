//! `runtimes/puppyone-agent/puppyone-agent-runtime-definition.mjs`.
use super::model_connection_binding::ModelConnectionPort;
use super::puppyone_agent_adapter::PuppyOneAgentAdapter;
use super::puppyone_agent_discovery::{PuppyOneDiscoveryOptions, create_puppyone_agent_discovery};
use super::puppyone_agent_identity::{
    PUPPYONE_AGENT_RUNTIME_DESCRIPTOR, PUPPYONE_AGENT_RUNTIME_MANIFEST,
};
use super::puppyone_agent_public_identity::BUILT_IN_AGENT_DISPLAY_NAME;
use crate::agent::domain::agent_error::{AgentError, AgentResult};
use crate::agent::protocols::pi_rpc::pi_rpc_runtime_adapter::PiAdapterOptions;
use crate::agent::runtime::agent_runtime_port::AgentRuntimeAdapter;
use crate::agent::runtime::agent_runtime_registry::{RuntimeDefinition, RuntimeDiscovery};
use crate::agent::transports::jsonl_rpc_connection::{Spawner, sandboxed_agent_spawner};
use std::rc::Rc;

/// The code a conversation started from another computer gets when it asks
/// for the in-process Built-in Agent, which the folder sandbox cannot confine.
pub const REMOTE_SANDBOX_UNSUPPORTED: &str = "sandbox_unsupported";

/// `adapterFactory(options)`.
pub type PuppyOneAdapterFactory = Rc<
    dyn Fn(
        PiAdapterOptions,
        Option<Rc<dyn ModelConnectionPort>>,
    ) -> AgentResult<Rc<dyn AgentRuntimeAdapter>>,
>;

/// `createPuppyOneAgentRuntimeDefinition({ … })` inputs.
#[derive(Clone, Default)]
pub struct PuppyOneRuntimeDefinitionOptions {
    pub app_path: Option<String>,
    pub user_data_path: Option<String>,
    pub executable_path: Option<String>,
    pub model_connection_port: Option<Rc<dyn ModelConnectionPort>>,
    pub discovery: Option<Rc<dyn RuntimeDiscovery>>,
    pub adapter_factory: Option<PuppyOneAdapterFactory>,
    /// Launches the kernel in place of the bundled worker process (the
    /// native kernel); `None` spawns the worker.
    pub spawner: Option<Spawner>,
}

/// `createPuppyOneAgentRuntimeDefinition(options)`.
pub fn create_puppyone_agent_runtime_definition(
    options: PuppyOneRuntimeDefinitionOptions,
) -> RuntimeDefinition {
    let discovery = options.discovery.clone().unwrap_or_else(|| {
        Rc::new(create_puppyone_agent_discovery(
            PuppyOneDiscoveryOptions {
                app_path: options.app_path.clone(),
                user_data_path: options.user_data_path.clone(),
                executable_path: options.executable_path.clone(),
                ..Default::default()
            },
            None,
        ))
    });
    let factory = options.adapter_factory.clone().unwrap_or_else(|| {
        Rc::new(|options, port| {
            Ok(Rc::new(PuppyOneAgentAdapter::new(options, port)?) as Rc<dyn AgentRuntimeAdapter>)
        })
    });
    let port = options.model_connection_port.clone();
    let spawner = options.spawner.clone();
    RuntimeDefinition {
        manifest: PUPPYONE_AGENT_RUNTIME_MANIFEST.clone(),
        discovery,
        create_adapter: Rc::new(move |options| {
            let mut pi = PiAdapterOptions::new(
                options.readiness.clone(),
                &options.workspace_root,
                PUPPYONE_AGENT_RUNTIME_DESCRIPTOR.clone(),
                String::new(),
            );
            pi.on_event = options.on_event.clone();
            pi.on_exit = options.on_exit.clone();
            pi.on_session_persisted = options.on_session_persisted.clone();
            pi.spawner = match (options.sandbox_folder_root.clone(), spawner.clone()) {
                // The native kernel runs inside this app, not as a process the
                // folder sandbox could confine, so its tools would act with the
                // owner's full access: a conversation started from another
                // computer refuses it instead (there is no unsandboxed tier).
                (Some(_), Some(_)) => {
                    return Err(AgentError::coded(
                        REMOTE_SANDBOX_UNSUPPORTED,
                        format!(
                            "{BUILT_IN_AGENT_DISPLAY_NAME} can't work for another computer yet. \
                             Choose another Agent, such as Claude Code or Codex."
                        ),
                    ));
                }
                (Some(root), None) => Some(sandboxed_agent_spawner("puppyone-agent", root)?),
                (None, spawner) => spawner,
            };
            factory(pi, port.clone())
        }),
        dispose: None,
    }
}

#[cfg(test)]
mod unit_tests {
    use super::*;
    use crate::agent::runtime::agent_runtime_port::AdapterOptions;
    use std::cell::Cell;

    fn definition(in_process: bool, reached: Rc<Cell<bool>>) -> RuntimeDefinition {
        let kernel: Spawner = Rc::new(|_| Err(AgentError::new("not launched in this test")));
        create_puppyone_agent_runtime_definition(PuppyOneRuntimeDefinitionOptions {
            adapter_factory: Some(Rc::new(move |_, _| {
                reached.set(true);
                Err(AgentError::new("adapter reached"))
            })),
            spawner: in_process.then_some(kernel),
            ..Default::default()
        })
    }

    fn options(sandbox: Option<std::path::PathBuf>) -> AdapterOptions {
        AdapterOptions::detached(serde_json::json!({}), "/tmp").with_sandbox_folder_root(sandbox)
    }

    #[test]
    fn a_conversation_from_another_computer_refuses_the_in_process_built_in_agent() {
        let reached = Rc::new(Cell::new(false));
        let refused =
            (definition(true, reached.clone()).create_adapter)(options(Some(std::env::temp_dir())))
                .err()
                .expect("refused");
        assert_eq!(refused.code.as_deref(), Some(REMOTE_SANDBOX_UNSUPPORTED));
        assert!(
            refused.to_string().contains("Claude Code or Codex"),
            "{refused}"
        );
        assert!(
            !reached.get(),
            "no adapter, so no kernel, for a remote conversation"
        );

        // A conversation started on this computer still gets the Built-in Agent.
        let local = (definition(true, reached.clone()).create_adapter)(options(None))
            .err()
            .expect("the test factory stops here");
        assert_eq!(local.to_string(), "adapter reached");
        assert!(reached.get());
    }
}
