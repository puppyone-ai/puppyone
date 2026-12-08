//! Pure-Rust WebRTC H.264 receive transport + DataChannel `"input"` sender.
//!
//! Pairs with the sandbox's `puppyone-stream` streamer via backend `/screen/signal`
//! (NDJSON SDP/ICE relay). Decoded H.264 frames go directly through macOS
//! VideoToolbox (`CVPixelBuffer`) into GPUI Metal with zero CPU copy.
// The session runs only on macOS; elsewhere `run_session` reports `Protocol`
// so the caller falls back to RFB, and the receive path is unused.
#![cfg_attr(not(target_os = "macos"), allow(dead_code, unused_imports))]
mod h264_depacketizer;
mod signaling;

use super::{FramePayload, FrameSlot, ScreenCommand, TransportError};
use crate::{
    cloud::auth::ScreenSocket,
    workspace::cloud::sandbox::IceServerSpec,
};
use h264_depacketizer::H264Depacketizer;
use signaling::{ClientSignal, ServerSignal, parse_server_signal, send_signal};
use std::{
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tokio::runtime::Runtime;
use webrtc::{
    api::{
        APIBuilder,
        interceptor_registry::register_default_interceptors,
        media_engine::MediaEngine,
        setting_engine::SettingEngine,
    },
    ice_transport::{
        ice_candidate::RTCIceCandidateInit,
        ice_server::RTCIceServer,
    },
    interceptor::registry::Registry,
    peer_connection::{
        configuration::RTCConfiguration,
        peer_connection_state::RTCPeerConnectionState,
        sdp::session_description::RTCSessionDescription,
    },
    rtcp::payload_feedbacks::picture_loss_indication::PictureLossIndication,
    rtp_transceiver::{
        RTCRtpTransceiverInit,
        rtp_codec::RTPCodecType,
        rtp_transceiver_direction::RTCRtpTransceiverDirection,
    },
};

fn webrtc_runtime() -> &'static Runtime {
    static RT: OnceLock<Runtime> = OnceLock::new();
    RT.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("puppyone-screen-webrtc")
            .enable_all()
            .build()
            .expect("WebRTC Tokio runtime")
    })
}

fn encode_input_command(cmd: ScreenCommand) -> String {
    match cmd {
        ScreenCommand::Pointer { mask, x, y } => {
            format!(r#"{{"t":"p","m":{mask},"x":{x},"y":{y}}}"#)
        }
        ScreenCommand::Key { down, keysym } => {
            format!(r#"{{"t":"k","d":{down},"s":{keysym}}}"#)
        }
        ScreenCommand::Resize { width, height } => {
            format!(r#"{{"t":"r","w":{width},"h":{height}}}"#)
        }
    }
}

/// Runs one WebRTC H.264 screen session until disconnect, error, or command channel close.
/// Returns `Ok(())` on graceful close or `Err(TransportError)` so the caller can
/// fall back cleanly to accelerated RFB when WebRTC cannot establish.
pub(in crate::features::cloud::screen) async fn run_session<F>(
    signal: ScreenSocket,
    ice_servers: Vec<IceServerSpec>,
    cmd_rx: async_channel::Receiver<ScreenCommand>,
    on_connected: F,
    slot: FrameSlot,
) -> Result<(), TransportError>
where
    F: FnOnce() + Send + 'static,
{
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (signal, ice_servers, cmd_rx, on_connected, slot);
        Err(TransportError::Protocol)
    }

    #[cfg(target_os = "macos")]
    {
        // Execute WebRTC PeerConnection on our dedicated Tokio multi-thread reactor
        // (GPUI's background executor is smol-based, whereas `webrtc-rs` requires Tokio).
        let (done_tx, done_rx) = async_channel::bounded::<Result<(), TransportError>>(1);
        webrtc_runtime().spawn(async move {
            let result =
                run_session_tokio(signal, ice_servers, cmd_rx, on_connected, slot).await;
            let _ = done_tx.send(result).await;
        });
        done_rx.recv().await.unwrap_or(Err(TransportError::Closed))
    }
}

#[cfg(target_os = "macos")]
async fn run_session_tokio<F>(
    signal: ScreenSocket,
    ice_servers: Vec<IceServerSpec>,
    cmd_rx: async_channel::Receiver<ScreenCommand>,
    on_connected: F,
    slot: FrameSlot,
) -> Result<(), TransportError>
where
    F: FnOnce() + Send + 'static,
{
    use crate::features::cloud::screen::video::videotoolbox::VideoToolboxDecoder;

    let (sig_tx, sig_rx) = signal.into_split();

    let mut m = MediaEngine::default();
    m.register_default_codecs()
        .map_err(|_| TransportError::Protocol)?;
    let mut registry = Registry::new();
    registry =
        register_default_interceptors(registry, &mut m).map_err(|_| TransportError::Protocol)?;
    let mut setting = SettingEngine::default();
    setting.set_include_loopback_candidate(true);
    let api = APIBuilder::new()
        .with_media_engine(m)
        .with_interceptor_registry(registry)
        .with_setting_engine(setting)
        .build();

    // Keep STUN and UDP TURN URLs supported by webrtc-ice 0.17 (e.g. Cloudflare
    // `turn:turn.cloudflare.com:3478?transport=udp` and `:443?transport=udp`) so ICE
    // gathering skips unsupported TCP/TLS entries cleanly.
    let rtc_servers = ice_servers
        .into_iter()
        .filter_map(|s| {
            let urls: Vec<String> = s
                .urls
                .into_iter()
                .filter(|u| {
                    u.starts_with("stun:")
                        || (u.starts_with("turn:") && !u.contains("transport=tcp"))
                })
                .collect();
            if urls.is_empty() {
                None
            } else {
                Some(RTCIceServer {
                    urls,
                    username: s.username.unwrap_or_default(),
                    credential: s.credential.unwrap_or_default(),
                })
            }
        })
        .collect();
    let pc = Arc::new(
        api.new_peer_connection(RTCConfiguration {
            ice_servers: rtc_servers,
            ..Default::default()
        })
        .await
        .map_err(|_| TransportError::Protocol)?,
    );

    pc.add_transceiver_from_kind(
        RTPCodecType::Video,
        Some(RTCRtpTransceiverInit {
            direction: RTCRtpTransceiverDirection::Recvonly,
            send_encodings: Vec::new(),
        }),
    )
    .await
    .map_err(|_| TransportError::Protocol)?;

    let pending_resize: Arc<std::sync::Mutex<Option<(u16, u16)>>> =
        Arc::new(std::sync::Mutex::new(None));
    let dc = pc
        .create_data_channel("input", None)
        .await
        .map_err(|_| TransportError::Protocol)?;
    let dc_for_open = Arc::clone(&dc);
    let resize_for_open = Arc::clone(&pending_resize);
    dc.on_open(Box::new(move || {
        let dc_for_open = Arc::clone(&dc_for_open);
        let resize_for_open = Arc::clone(&resize_for_open);
        Box::pin(async move {
            // Flush any resolution queued before SCTP opened, then request an immediate IDR.
            let queued = resize_for_open.lock().unwrap().take();
            if let Some((width, height)) = queued {
                let _ = dc_for_open
                    .send_text(encode_input_command(ScreenCommand::Resize { width, height }))
                    .await;
            }
            let _ = dc_for_open.send_text(r#"{"t":"pli"}"#).await;
        })
    }));
    let stats_slot = slot.clone();
    dc.on_message(Box::new(move |msg| {
        let stats_slot = stats_slot.clone();
        Box::pin(async move {
            if let Ok(v) = serde_json::from_slice::<serde_json::Value>(&msg.data)
                && v.get("t").and_then(|t| t.as_str()) == Some("s")
            {
                let mut cur = stats_slot.stats();
                if let Some(br) = v.get("br").and_then(|x| x.as_u64()) {
                    cur.bitrate_kbps = br as u32;
                }
                if let Some(fps) = v.get("fps").and_then(|x| x.as_u64()) {
                    cur.encoder_fps = fps as u32;
                }
                if let Some(loss) = v.get("loss").and_then(|x| x.as_u64()) {
                    cur.loss_permille = loss as u32;
                }
                stats_slot.update_stats(cur);
            }
        })
    }));

    let connected_once = Arc::new(AtomicBool::new(false));
    let on_connected = Arc::new(std::sync::Mutex::new(Some(on_connected)));

    let (end_tx, mut end_rx) = tokio::sync::mpsc::channel::<Result<(), TransportError>>(4);

    // Trickle local ICE candidates to sandbox.
    let ice_sig_tx = sig_tx.clone();
    pc.on_ice_candidate(Box::new(move |cand| {
        let ice_sig_tx = ice_sig_tx.clone();
        Box::pin(async move {
            if let Some(c) = cand
                && let Ok(init) = c.to_json()
            {
                let _ = send_signal(
                    &ice_sig_tx,
                    &ClientSignal::Ice {
                        candidate: init.candidate,
                        sdp_mid: init.sdp_mid,
                        sdp_mline_index: init.sdp_mline_index,
                    },
                )
                .await;
            }
        })
    }));

    let state_end_tx = end_tx.clone();
    let state_conn_flag = Arc::clone(&connected_once);
    let state_dc = Arc::clone(&dc);
    pc.on_peer_connection_state_change(Box::new(move |state| {
        let state_end_tx = state_end_tx.clone();
        let state_conn_flag = Arc::clone(&state_conn_flag);
        let state_dc = Arc::clone(&state_dc);
        Box::pin(async move {
            let state_str = format!("{state:?}");
            crate::platform::diagnostics::note(
                "[cloud-screen][webrtc] peer state",
                &[("state", &state_str)],
            );
            match state {
                RTCPeerConnectionState::Connected => {
                    let _ = state_dc.send_text(r#"{"t":"pli"}"#).await;
                }
                RTCPeerConnectionState::Failed | RTCPeerConnectionState::Disconnected => {
                    let err = if state_conn_flag.load(Ordering::Acquire) {
                        Err(TransportError::Closed)
                    } else {
                        Err(TransportError::Protocol)
                    };
                    let _ = state_end_tx.try_send(err);
                }
                RTCPeerConnectionState::Closed => {
                    let _ = state_end_tx.try_send(Ok(()));
                }
                _ => {}
            }
        })
    }));

    // Handle incoming H.264 RTP track -> VideoToolbox hardware decode -> zero-copy FrameSlot.
    let pc_for_pli = Arc::downgrade(&pc);
    let track_slot = slot.clone();
    let track_conn_flag = Arc::clone(&connected_once);
    let track_cb = Arc::clone(&on_connected);
    pc.on_track(Box::new(move |track, _, _| {
        let pc_for_pli = pc_for_pli.clone();
        let track_slot = track_slot.clone();
        let track_conn_flag = Arc::clone(&track_conn_flag);
        let track_cb = Arc::clone(&track_cb);
        Box::pin(async move {
            if track.kind() != RTPCodecType::Video {
                return;
            }
            // Request an immediate IDR keyframe via RTCP PLI.
            let media_ssrc = track.ssrc();
            if let Some(pc_ref) = pc_for_pli.upgrade() {
                let _ = pc_ref
                    .write_rtcp(&[Box::new(PictureLossIndication {
                        sender_ssrc: 0,
                        media_ssrc,
                    })])
                    .await;
            }

            let mut depkt = H264Depacketizer::default();
            let mut decoder = VideoToolboxDecoder::new();
            let mut rtp_buf = vec![0u8; 2048];
            let mut last_seq: Option<u16> = None;
            let mut last_pli = std::time::Instant::now();
            let mut rx_window = std::time::Instant::now();
            let mut rx_bytes: u64 = 0;
            let mut rx_pkts: u64 = 0;
            let mut rx_lost: u64 = 0;

            while let Ok((pkt, _)) = track.read(&mut rtp_buf).await {
                let seq = pkt.header.sequence_number;
                rx_bytes = rx_bytes.saturating_add(pkt.payload.len() as u64);
                rx_pkts = rx_pkts.saturating_add(1);
                if let Some(prev) = last_seq
                    && seq != prev.wrapping_add(1)
                {
                    let gap = seq.wrapping_sub(prev.wrapping_add(1));
                    if gap > 0 && gap < 1000 {
                        rx_lost = rx_lost.saturating_add(u64::from(gap));
                    }
                    if let Some(pc_ref) = pc_for_pli.upgrade() {
                        let _ = pc_ref
                            .write_rtcp(&[Box::new(PictureLossIndication {
                                sender_ssrc: 0,
                                media_ssrc,
                            })])
                            .await;
                        last_pli = std::time::Instant::now();
                    }
                }
                last_seq = Some(seq);

                if rx_window.elapsed() >= Duration::from_secs(1) {
                    let secs = rx_window.elapsed().as_secs_f64().max(0.1);
                    let recv_kbps = ((rx_bytes as f64 * 8.0) / (secs * 1000.0)).round() as u32;
                    let total = rx_pkts + rx_lost;
                    let loss_permille = (rx_lost * 1000).checked_div(total).unwrap_or(0) as u32;
                    let mut cur = track_slot.stats();
                    if cur.bitrate_kbps == 0 {
                        cur.bitrate_kbps = recv_kbps;
                    }
                    if loss_permille > cur.loss_permille {
                        cur.loss_permille = loss_permille;
                    }
                    track_slot.update_stats(cur);
                    rx_window = std::time::Instant::now();
                    rx_bytes = 0;
                    rx_pkts = 0;
                    rx_lost = 0;
                }

                if let Some(au) =
                    depkt.push(&pkt.payload, pkt.header.timestamp, pkt.header.marker)
                {
                    if let Some(hw_buf) = decoder.decode_annex_b(&au) {
                        if !track_conn_flag.swap(true, Ordering::AcqRel)
                            && let Some(cb) = track_cb.lock().unwrap().take()
                        {
                            cb();
                        }
                        track_slot.publish_payload(FramePayload::Hardware(hw_buf));
                    } else if !track_conn_flag.load(Ordering::Acquire)
                        && last_pli.elapsed() >= Duration::from_millis(400)
                        && let Some(pc_ref) = pc_for_pli.upgrade()
                    {
                        let _ = pc_ref
                            .write_rtcp(&[Box::new(PictureLossIndication {
                                sender_ssrc: 0,
                                media_ssrc,
                            })])
                            .await;
                        last_pli = std::time::Instant::now();
                    }
                }
            }
        })
    }));

    // Create and send SDP Offer to sandbox.
    let offer = pc
        .create_offer(None)
        .await
        .map_err(|_| TransportError::Protocol)?;
    let offer_sdp = offer.sdp.clone();
    pc.set_local_description(offer)
        .await
        .map_err(|_| TransportError::Protocol)?;
    send_signal(&sig_tx, &ClientSignal::Offer { sdp: offer_sdp })
        .await
        .map_err(|_| TransportError::Closed)?;

    // Pump signaling messages (Answer, trickle ICE, Error) from sandbox.
    let sig_pc = Arc::clone(&pc);
    let sig_end_tx = end_tx.clone();
    let sig_task = tokio::spawn(async move {
        let mut pending_ice: Vec<RTCIceCandidateInit> = Vec::new();
        let mut remote_set = false;
        while let Some(raw) = sig_rx.recv().await {
            let Some(msg) = parse_server_signal(&raw) else {
                continue;
            };
            match msg {
                ServerSignal::Answer { sdp } => {
                    if let Ok(desc) = RTCSessionDescription::answer(sdp)
                        && sig_pc.set_remote_description(desc).await.is_ok()
                    {
                        remote_set = true;
                        for cand in pending_ice.drain(..) {
                            let _ = sig_pc.add_ice_candidate(cand).await;
                        }
                    } else {
                        let _ = sig_end_tx.try_send(Err(TransportError::Protocol));
                        return;
                    }
                }
                ServerSignal::Ice {
                    candidate,
                    sdp_mid,
                    sdp_mline_index,
                } => {
                    let init = RTCIceCandidateInit {
                        candidate,
                        sdp_mid,
                        sdp_mline_index,
                        username_fragment: None,
                    };
                    if remote_set {
                        let _ = sig_pc.add_ice_candidate(init).await;
                    } else {
                        pending_ice.push(init);
                    }
                }
                ServerSignal::Error { code, message } => {
                    crate::platform::diagnostics::note(
                        "[cloud-screen][webrtc] sandbox signal error",
                        &[
                            ("code", &code),
                            ("message", message.as_deref().unwrap_or("")),
                        ],
                    );
                    let _ = sig_end_tx.try_send(Err(TransportError::Protocol));
                    return;
                }
                ServerSignal::Ready { .. } => {}
            }
        }
        // Signaling WebSocket closed before media established -> fail fast for VNC fallback.
        if !remote_set {
            let _ = sig_end_tx.try_send(Err(TransportError::Closed));
        }
    });

    // Forward input commands (`Pointer`, `Key`, `Resize`) over the `"input"` DataChannel.
    let dc_for_cmd = Arc::clone(&dc);
    let resize_for_cmd = Arc::clone(&pending_resize);
    let cmd_end_tx = end_tx.clone();
    let cmd_task = tokio::spawn(async move {
        while let Ok(cmd) = cmd_rx.recv().await {
            if let ScreenCommand::Resize { width, height } = cmd {
                *resize_for_cmd.lock().unwrap() = Some((width, height));
            }
            let payload = encode_input_command(cmd);
            if dc_for_cmd.send_text(payload).await.is_ok()
                && matches!(cmd, ScreenCommand::Resize { .. })
            {
                *resize_for_cmd.lock().unwrap() = None;
            }
        }
        let _ = cmd_end_tx.try_send(Ok(()));
    });

    // 12-second first-frame watchdog: cold-starting Xvnc+XFCE4 lazily inside a
    // brand-new sandbox plus ICE/TURN negotiation can take ~3-7s. Legacy images or
    // explicit `streamer_unavailable` errors still fail fast in <100ms via sig_task.
    let watchdog_flag = Arc::clone(&connected_once);
    let watchdog_end_tx = end_tx.clone();
    let watchdog_task = tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(12)).await;
        if !watchdog_flag.load(Ordering::Acquire) {
            crate::platform::diagnostics::note(
                "[cloud-screen][webrtc] first-frame watchdog expired",
                &[("timeout_s", "12")],
            );
            let _ = watchdog_end_tx.try_send(Err(TransportError::Protocol));
        }
    });

    let outcome = end_rx.recv().await.unwrap_or(Err(TransportError::Closed));

    watchdog_task.abort();
    sig_task.abort();
    cmd_task.abort();
    let _ = send_signal(&sig_tx, &ClientSignal::Bye).await;
    sig_tx.close();
    let _ = pc.close().await;
    outcome
}

#[cfg(test)]
mod unit_tests {
    use super::*;

    #[test]
    fn encodes_screen_commands_to_compact_datachannel_json() {
        assert_eq!(
            encode_input_command(ScreenCommand::Pointer {
                mask: 1,
                x: 512,
                y: 384
            }),
            r#"{"t":"p","m":1,"x":512,"y":384}"#
        );
        assert_eq!(
            encode_input_command(ScreenCommand::Key {
                down: true,
                keysym: 65
            }),
            r#"{"t":"k","d":true,"s":65}"#
        );
        assert_eq!(
            encode_input_command(ScreenCommand::Resize {
                width: 1024,
                height: 768
            }),
            r#"{"t":"r","w":1024,"h":768}"#
        );
    }

}

#[cfg(all(test, target_os = "macos", feature = "live-tests"))]
mod e2e_live_tests {
    use super::*;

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
                    username: v.get("username").and_then(|s| s.as_str()).map(str::to_owned),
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
                if test_resize && resized_dims == Some((1440, 900)) && slot.stats().encoder_fps > 0
                {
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
}
