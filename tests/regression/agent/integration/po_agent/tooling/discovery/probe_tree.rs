//! Exercise the same real three-generation process tree on Unix and Windows.
//! No installed CLI, interpreter, system-wide process enumeration or PID kills.
use super::*;
use crate::agent::application::tests_support::run_local;
use crate::agent::runtime::tasks::Canceller;
use crate::platform::process;
use std::path::Path;
use std::process::Stdio;
use std::time::Instant;

const ROLE: &str = "PUPPYONE_TEST_BOUNDED_PROBE_ROLE";

fn fixture_args() -> Vec<String> {
    let (_, path) = module_path!().split_once("::").unwrap();
    vec![
        "--exact".into(),
        format!("{path}::probe_tree_fixture"),
        "--nocapture".into(),
    ]
}

#[test]
fn probe_tree_fixture() {
    let Ok(role) = std::env::var(ROLE) else {
        return;
    };
    if role == "bystander" {
        std::io::copy(&mut std::io::stdin(), &mut std::io::sink()).unwrap();
        return;
    }
    assert!(matches!(role.as_str(), "root" | "child" | "leaf"));
    let pid = std::process::id().to_string();
    std::fs::write(&role, pid).unwrap();
    if role == "leaf" {
        std::thread::sleep(Duration::from_secs(20));
        return;
    }
    let mut command = process::command(std::env::current_exe().unwrap());
    command
        .args(fixture_args())
        .env(ROLE, if role == "root" { "child" } else { "leaf" })
        .stdin(Stdio::null());
    if !Path::new("inherit").exists() {
        command.stdout(Stdio::null()).stderr(Stdio::null());
    }
    process::hide_console_std(&mut command);
    #[expect(
        clippy::zombie_processes,
        reason = "The exit fixture must leave live descendants for the outer probe to reclaim"
    )]
    let mut child = command.spawn().unwrap();
    if role == "root" {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !Path::new("leaf").exists() {
            assert!(Instant::now() < deadline, "grandchild did not start");
            std::thread::sleep(Duration::from_millis(5));
        }
        if Path::new("exit").exists() || Path::new("inherit").exists() {
            // Leave descendants behind, either detached from the wrapper's
            // output or holding its pipes open after the wrapper has exited.
            println!("wrapper finished");
            return;
        }
        if Path::new("overflow").exists() {
            println!("{}", "x".repeat(32 * 1024));
        }
    }
    child.wait().unwrap();
}

fn read_pid(directory: &Path, role: &str) -> Option<u32> {
    std::fs::read_to_string(directory.join(role))
        .ok()?
        .parse()
        .ok()
}

#[test]
fn default_probes_reclaim_descendants_on_all_exit_paths() {
    run_local(async {
        // An existing process with the exact same executable must survive.
        let mut unrelated = process::tokio_command(std::env::current_exe().unwrap());
        process::hide_console_window(&mut unrelated);
        let mut bystander = unrelated
            .args(fixture_args())
            .env(ROLE, "bystander")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        for mode in ["exit", "inherit", "overflow", "timeout", "cancel", "drop"] {
            let directory = tempfile::tempdir().unwrap();
            let root = directory.path();
            std::fs::write(root.join(mode), "").unwrap();
            let mut env: EnvMap = std::env::vars().collect();
            env.insert(ROLE.into(), "root".into());
            let controller = Canceller::new();
            let options = ProbeOptions {
                cwd: Some(root.to_path_buf()),
                env: Some(env),
                signal: Some(controller.signal()),
                timeout_ms: 10_000,
                ..Default::default()
            };
            let task = tokio::task::spawn_local(async move {
                run_bounded_process_probe(
                    std::env::current_exe().unwrap().to_str().unwrap(),
                    &fixture_args(),
                    options,
                )
                .await
            });
            let deadline = Instant::now() + Duration::from_secs(10);
            while read_pid(root, "leaf").is_none() {
                assert!(
                    Instant::now() < deadline,
                    "{mode}: grandchild did not start"
                );
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            let pids = ["root", "child", "leaf"].map(|role| read_pid(root, role).unwrap());
            match mode {
                "timeout" => {
                    tokio::time::pause();
                    tokio::time::advance(Duration::from_secs(10)).await;
                    tokio::time::resume();
                }
                "cancel" => controller.cancel(AgentError::new("cancel test")),
                "drop" => task.abort(),
                _ => {}
            }
            let outcome = task.await;
            match mode {
                "exit" | "inherit" => {
                    let result = outcome.unwrap().unwrap();
                    assert_eq!(result.code, Some(0));
                    assert!(result.stdout.contains("wrapper finished"));
                }
                "drop" => assert!(outcome.unwrap_err().is_cancelled()),
                _ => {
                    let message = outcome.unwrap().unwrap_err().message;
                    let expected = match mode {
                        "cancel" => "cancelled",
                        "timeout" => "timed out",
                        _ => "safety limit",
                    };
                    assert!(message.contains(expected), "{mode}: {message}");
                }
            }
            // The OS can reap descendants asynchronously after the job/group dies.
            let deadline = Instant::now() + Duration::from_secs(3);
            while pids.iter().any(|&pid| process::is_alive(pid)) {
                assert!(
                    Instant::now() < deadline,
                    "{mode}: surviving process in {pids:?}"
                );
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            assert!(
                bystander.try_wait().unwrap().is_none(),
                "{mode} killed a bystander"
            );
        }
        drop(bystander.stdin.take());
        assert!(
            tokio::time::timeout(Duration::from_secs(5), bystander.wait())
                .await
                .unwrap()
                .unwrap()
                .success()
        );
    });
}
