use super::*;
use po_client::server_access::screen::stream::ScreenCommand;
use po_client::cloud_access::account::ScreenSocket;
use po_client::cloud_access::computers::sandbox::IceServerSpec;
use po_client::server_access::screen::stream::webrtc::{run_session_tokio, webrtc_runtime};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// Local Docker E2E test: connects our REAL production WebRTC H.264 receive pipeline +
/// macOS VideoToolbox hardware decoder directly to a live local Docker container running
/// `desktop-signal-relay.mjs` -> `Xvnc + XFCE4 + puppyone-stream`.
/// Run with `PUPPYONE_E2E_DOCKER_CONTAINER=<name> PUPPYONE_E2E_ICE_JSON=... cargo test --features live-tests --bin puppy-one-rust webrtc_e2e_against_local_docker -- --nocapture`.
#[test]
fn webrtc_e2e_against_local_docker() {
    use std::io::{BufRead, BufReader, Write};
    use std::process::{Command, Stdio};

    let container = std::env::var("PUPPYONE_E2E_DOCKER_CONTAINER")
        .expect("PUPPYONE_E2E_DOCKER_CONTAINER must be set");
    let ice_json = std::env::var("PUPPYONE_E2E_ICE_JSON").unwrap_or_else(|_| "[]".into());
    let raw_ice: Vec<serde_json::Value> = serde_json::from_str(&ice_json).unwrap_or_default();
    let ice_servers: Vec<IceServerSpec> = raw_ice
        .iter()
        .filter_map(|v| {
            let urls: Vec<String> = v
                .get("urls")?
                .as_array()?
                .iter()
                .filter_map(|u| u.as_str().map(str::to_owned))
                .collect();
            Some(IceServerSpec {
                urls,
                username: v
                    .get("username")
                    .and_then(|s| s.as_str())
                    .map(str::to_owned),
                credential: v
                    .get("credential")
                    .and_then(|s| s.as_str())
                    .map(str::to_owned),
            })
        })
        .collect();

    let mut child = Command::new("docker")
        .args([
            "exec",
            "-i",
            &container,
            "node",
            "/opt/puppyone-agent/desktop-signal-relay.mjs",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .expect("spawn docker exec desktop-signal-relay.mjs");
    let mut child_stdin = child.stdin.take().unwrap();
    let child_stdout = child.stdout.take().unwrap();

    // Inject backend-style initial `config` NDJSON line (with ICE/TURN servers).
    let config_line = serde_json::json!({
        "type": "config",
        "region": "local",
        "ice_servers": raw_ice,
    });
    writeln!(child_stdin, "{config_line}").unwrap();
    child_stdin.flush().unwrap();

    let (socket, peer_socket) = ScreenSocket::pair();
    let (peer_tx, peer_rx) = peer_socket.into_split();

    let force_relay = std::env::var("PUPPYONE_E2E_FORCE_RELAY").as_deref() == Ok("1");
    let rt = webrtc_runtime();
    // Forward client -> Docker stdin
    std::thread::spawn(move || {
        let rx = peer_rx;
        while let Some(bytes) = rt.block_on(rx.recv()) {
            if force_relay
                && let Ok(v) = serde_json::from_slice::<serde_json::Value>(&bytes)
                && v.get("type").and_then(|t| t.as_str()) == Some("ice")
                && let Some(c) = v.get("candidate").and_then(|c| c.as_str())
                && !c.contains(" typ relay ")
            {
                eprintln!("[e2e-relay-filter] drop client non-relay ICE: {c}");
                continue;
            }
            if let Ok(v) = serde_json::from_slice::<serde_json::Value>(&bytes)
                && v.get("type").and_then(|t| t.as_str()) == Some("ice")
                && let Some(c) = v.get("candidate").and_then(|c| c.as_str())
            {
                eprintln!("[e2e-ice] client -> docker: {c}");
            }
            if child_stdin.write_all(&bytes).is_err()
                || child_stdin.write_all(b"\n").is_err()
                || child_stdin.flush().is_err()
            {
                break;
            }
        }
    });
    // Forward Docker stdout -> client
    let rt_in = webrtc_runtime();
    std::thread::spawn(move || {
        let reader = BufReader::new(child_stdout);
        for line in reader.lines().map_while(Result::ok) {
            let trimmed = line.trim();
            if !trimmed.is_empty() {
                if force_relay
                    && let Ok(v) = serde_json::from_str::<serde_json::Value>(trimmed)
                    && v.get("type").and_then(|t| t.as_str()) == Some("ice")
                    && let Some(c) = v.get("candidate").and_then(|c| c.as_str())
                    && !c.contains(" typ relay ")
                {
                    eprintln!("[e2e-relay-filter] drop docker non-relay ICE: {c}");
                    continue;
                }
                if let Ok(v) = serde_json::from_str::<serde_json::Value>(trimmed) {
                    match v.get("type").and_then(|t| t.as_str()) {
                        Some("ice") => {
                            if let Some(c) = v.get("candidate").and_then(|c| c.as_str()) {
                                eprintln!("[e2e-ice] docker -> client: {c}");
                            }
                        }
                        Some("answer") => {
                            let len = v.get("sdp").and_then(|s| s.as_str()).map_or(0, str::len);
                            eprintln!("[e2e-sig] docker -> client: answer (sdp {len} bytes)");
                        }
                        other => {
                            eprintln!("[e2e-sig] docker -> client ({other:?}): {trimmed}");
                        }
                    }
                }
                let _ = rt_in.block_on(peer_tx.send(trimmed.as_bytes().to_vec()));
            }
        }
        peer_tx.close();
    });

    let test_resize = std::env::var("PUPPYONE_E2E_TEST_RESIZE").as_deref() == Ok("1");
    let started = std::time::Instant::now();
    let result = rt.block_on(async move {
        let (cmd_tx, cmd_rx) = async_channel::bounded::<ScreenCommand>(64);
        let (slot, wake_rx) = FrameSlot::pair();
        let connected = Arc::new(AtomicBool::new(false));
        let c2 = Arc::clone(&connected);
        let session = tokio::spawn(run_session_tokio(
            socket,
            ice_servers,
            cmd_rx,
            move || c2.store(true, Ordering::Release),
            slot.clone(),
        ));

        let mut frames = 0u32;
        let mut first_dims = None;
        let mut resized_dims = None;
        let mut resize_sent = false;
        let mut ttff_ms = None;
        let input_tx = cmd_tx.clone();
        let input_task = tokio::spawn(async move {
            for i in 0..50u16 {
                let _ = input_tx
                    .send(ScreenCommand::Pointer {
                        mask: 0,
                        x: 160 + (i % 30) * 18,
                        y: 180 + (i % 20) * 10,
                    })
                    .await;
                tokio::time::sleep(Duration::from_millis(80)).await;
            }
        });

        let deadline = tokio::time::Instant::now() + Duration::from_secs(24);
        while tokio::time::Instant::now() < deadline {
            if !test_resize && frames >= 10 {
                break;
            }
            if test_resize && resized_dims == Some((1440, 900)) && slot.stats().encoder_fps > 0 {
                break;
            }
            match tokio::time::timeout(Duration::from_secs(12), wake_rx.recv()).await {
                Ok(Ok(())) => {
                    if let Some(FramePayload::Hardware(buf)) = slot.take() {
                        let dims = buf.dims();
                        if ttff_ms.is_none() {
                            ttff_ms = Some(started.elapsed().as_millis());
                        }
                        if first_dims.is_none() {
                            first_dims = Some(dims);
                        }
                        if test_resize && frames >= 2 && !resize_sent {
                            resize_sent = true;
                            let _ = cmd_tx
                                .send(ScreenCommand::Resize {
                                    width: 1440,
                                    height: 900,
                                })
                                .await;
                        }
                        if dims == (1440, 900) {
                            resized_dims = Some(dims);
                        }
                        frames += 1;
                    }
                }
                _ => break,
            }
        }
        let stats = slot.stats();
        drop(cmd_tx);
        let _ = tokio::time::timeout(Duration::from_secs(5), input_task).await;
        let _ = tokio::time::timeout(Duration::from_secs(3), session).await;
        (
            connected.load(Ordering::Acquire),
            frames,
            first_dims,
            resized_dims,
            ttff_ms,
            stats,
        )
    });
    let _ = child.kill();
    let _ = child.wait();

    eprintln!("DOCKER_MACOS_WEBRTC_E2E_RESULT={result:?}");
    assert!(result.0, "WebRTC session did not connect");
    assert!(
        result.1 >= 2,
        "Expected >=2 VideoToolbox hardware frames, got {}",
        result.1
    );
    assert_eq!(result.2, Some((1024, 768)));
    if test_resize {
        assert_eq!(
            result.3,
            Some((1440, 900)),
            "Expected dynamic XRandR resize to deliver 1440x900 VideoToolbox frames"
        );
        assert!(
            result.5.bitrate_kbps >= 600,
            "Expected live encoder bitrate telemetry >= 600 kbps, got {:?}",
            result.5
        );
    }
}
