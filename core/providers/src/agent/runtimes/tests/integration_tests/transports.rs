#![allow(dead_code, unused_imports)]
//! `tests/unit/agent/events/electron.agent-jsonrpc.test.mjs`.
use crate::agent::transports::jsonl_rpc_connection::{
    ConnectionEvent, ConnectionOptions, JsonlRpcConnection, RequestOptions, rpc_error_code,
};
use crate::agent::transports::test_support::fake_spawner;
use crate::agent::application::tests_support::run_paused_local;
use core::prelude::v1::test;
use serde_json::json;
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

fn options(spawner: crate::agent::transports::jsonl_rpc_connection::Spawner) -> ConnectionOptions {
    ConnectionOptions {
        executable_path: PathBuf::from("/usr/local/bin/codex"),
        args: vec!["app-server".into(), "--listen".into(), "stdio://".into()],
        cwd: PathBuf::from("/workspace"),
        env: Some(Vec::new()),
        spawner: Some(spawner),
        ..Default::default()
    }
}

fn run<F: std::future::Future>(future: F) -> F::Output {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    tokio::task::LocalSet::new().block_on(&runtime, future)
}

#[test]
fn a_sandboxed_agent_keeps_what_it_needs_and_none_of_the_owners_other_secrets() {
    crate::install();
    use crate::agent::transports::jsonl_rpc_connection::sandboxed_agent_environment;
    let inherited = |pairs: &[(&str, &str)]| {
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect::<Vec<_>>()
    };
    let owner = inherited(&[
        ("PATH", "/usr/bin"),
        ("HOME", "/Users/a"),
        ("LANG", "zh_CN.UTF-8"),
        ("LC_ALL", "zh_CN.UTF-8"),
        ("HTTPS_PROXY", "http://127.0.0.1:7897"),
        ("SSL_CERT_FILE", "/etc/ssl/cert.pem"),
        ("ANTHROPIC_API_KEY", "model"),
        ("OPENAI_API_KEY", "model"),
        ("CLAUDE_CONFIG_DIR", "/Users/a/.claude"),
        ("CODEX_HOME", "/Users/a/.codex"),
        ("PUPPYONE_AGENT", "1"),
        ("GITHUB_TOKEN", "secret"),
        ("GH_TOKEN", "secret"),
        ("NPM_TOKEN", "secret"),
        ("SSH_AUTH_SOCK", "/tmp/agent.sock"),
        ("AWS_SECRET_ACCESS_KEY", "secret"),
        ("AWS_PROFILE", "prod"),
        ("GOOGLE_APPLICATION_CREDENTIALS", "/Users/a/key.json"),
        ("COPILOT_GITHUB_TOKEN", "secret"),
        ("KUBECONFIG", "/Users/a/.kube/config"),
        ("DATABASE_URL", "postgres://secret"),
    ]);
    let keys = |launcher: &str| {
        let mut kept: Vec<String> = sandboxed_agent_environment(launcher, owner.clone())
            .into_iter()
            .map(|(k, _)| k)
            .collect();
        kept.sort();
        kept
    };
    let claude = keys("claude");
    for needed in [
        "PATH",
        "HOME",
        "LANG",
        "LC_ALL",
        "HTTPS_PROXY",
        "SSL_CERT_FILE",
        "ANTHROPIC_API_KEY",
        "CLAUDE_CONFIG_DIR",
        "PUPPYONE_AGENT",
    ] {
        assert!(claude.contains(&needed.to_owned()), "claude lost {needed}");
    }
    assert!(!claude.contains(&"CODEX_HOME".to_owned()));
    assert!(keys("codex").contains(&"CODEX_HOME".to_owned()));
    for launcher in ["claude", "codex", "opencode", "puppyone-agent", "unknown"] {
        let kept = keys(launcher);
        for secret in [
            "GITHUB_TOKEN",
            "GH_TOKEN",
            "NPM_TOKEN",
            "SSH_AUTH_SOCK",
            "AWS_SECRET_ACCESS_KEY",
            "AWS_PROFILE",
            "GOOGLE_APPLICATION_CREDENTIALS",
            "COPILOT_GITHUB_TOKEN",
            "KUBECONFIG",
            "DATABASE_URL",
        ] {
            assert!(
                !kept.contains(&secret.to_owned()),
                "{launcher} kept {secret}"
            );
        }
    }
}
