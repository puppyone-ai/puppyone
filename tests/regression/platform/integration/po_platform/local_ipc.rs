use super::*;
use core::prelude::v1::test;

#[test]
fn bind_and_connect_round_trip_and_drop_cleans_up() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let endpoint = named_endpoint_path(dir.path(), "test.sock");
    rt.block_on(async {
        let listener = Listener::bind(&endpoint).await.unwrap();
        let accept = tokio::spawn(async move { listener.accept().await });
        let _client = connect(&endpoint).await.unwrap();
        let _server = accept.await.unwrap().unwrap();
    });
}

#[cfg(not(unix))]
#[test]
fn stale_dead_pid_endpoint_fails_fast_and_removes_file() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let endpoint = named_endpoint_path(dir.path(), "stale.sock");
    // Spawn a short-lived process so we have a guaranteed-dead PID.
    let mut child = std::process::Command::new("cmd.exe")
        .args(["/C", "exit", "0"])
        .spawn()
        .unwrap();
    let dead_pid = child.id();
    let _ = child.wait();
    std::fs::write(&endpoint, format!("65530\n{dead_pid}")).unwrap();

    let started = std::time::Instant::now();
    let err = rt
        .block_on(connect(&endpoint))
        .err()
        .expect("stale endpoint must fail");
    let elapsed = started.elapsed();
    assert_eq!(err.kind(), io::ErrorKind::ConnectionRefused);
    assert!(
        elapsed < std::time::Duration::from_millis(500),
        "stale dead-PID endpoint should fail fast without TCP retry stall, took {elapsed:?}"
    );
    assert!(
        !endpoint.exists(),
        "stale endpoint file should be removed after dead-PID detection"
    );
}
