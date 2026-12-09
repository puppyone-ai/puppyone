//! A sandboxed Agent on this computer's own Seatbelt: it works inside the
//! shared folder and cannot read credentials or write elsewhere in the home
//! directory.
use super::jsonl_rpc_connection::{ConnectionOptions, sandboxed_agent_spawner};
use std::path::PathBuf;
use tokio::io::AsyncReadExt;

fn run<F: std::future::Future>(future: F) -> F::Output {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("test runtime");
    tokio::task::LocalSet::new().block_on(&runtime, future)
}

fn shell(script: &str, cwd: &std::path::Path) -> ConnectionOptions {
    ConnectionOptions {
        executable_path: PathBuf::from("/bin/sh"),
        args: vec!["-c".into(), script.into()],
        cwd: cwd.to_path_buf(),
        ..ConnectionOptions::default()
    }
}

#[test]
fn a_sandboxed_agent_stays_in_the_shared_folder() {
    run(async {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = crate::platform::paths::canonical_user_path(dir.path()).expect("canonical tempdir");
        let spawner = sandboxed_agent_spawner("codex", root.clone())
            .expect("macOS Seatbelt must be available");

        // Inside the shared folder: writing works and TLS CLIs get a CA file.
        let mut inside = spawner(&shell(
            "echo ok > inside.txt && printf '%s' \"$SSL_CERT_FILE\"",
            &root,
        ))
        .expect("sandboxed shell spawn");
        let mut stdout = String::new();
        inside.stdout.read_to_string(&mut stdout).await.unwrap();
        let (code, _, _) = inside.exit.await;
        assert_eq!(code, Some(0));
        assert_eq!(
            std::fs::read_to_string(root.join("inside.txt"))
                .unwrap()
                .trim(),
            "ok"
        );
        assert!(!stdout.trim().is_empty(), "SSL_CERT_FILE is set on macOS");

        // Credentials and the rest of the home directory stay out of reach.
        let escape = std::env::var_os("HOME")
            .map(|home| PathBuf::from(home).join(".po-sandbox-escape-test"))
            .expect("HOME");
        let _ = std::fs::remove_file(&escape);
        let mut probe = spawner(&shell(
            "if ls \"$HOME/.ssh\" >/dev/null 2>&1; then echo read-ssh; fi; \
             if touch \"$HOME/.po-sandbox-escape-test\" 2>/dev/null; then echo wrote-home; fi;",
            &root,
        ))
        .expect("sandboxed probe spawn");
        let mut seen = String::new();
        probe.stdout.read_to_string(&mut seen).await.unwrap();
        let _ = probe.exit.await;
        let wrote = escape.exists();
        let _ = std::fs::remove_file(&escape);
        assert!(!seen.contains("read-ssh"), "{seen}");
        assert!(!seen.contains("wrote-home") && !wrote, "{seen}");
    });
}
