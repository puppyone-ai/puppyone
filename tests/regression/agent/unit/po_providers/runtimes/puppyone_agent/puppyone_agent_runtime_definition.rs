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
