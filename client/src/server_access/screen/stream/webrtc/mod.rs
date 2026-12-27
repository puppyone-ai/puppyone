//! Pure-Rust WebRTC H.264 receive transport + DataChannel `"input"` sender.
//!
//! Pairs with the sandbox's `puppyone-stream` streamer via backend `/screen/signal`
//! (NDJSON SDP/ICE relay). Decoded Annex-B H.264 access units are handed to the
//! caller's platform [`H264Sink`] (VideoToolbox on macOS/iOS, MediaCodec on Android).
pub mod h264_depacketizer;
mod metrics;
mod packets;
mod receive;
mod signaling;
mod turn_tls;

use super::{H264Sink, ScreenCommand, TransportError};
use po_transport::{auth::ScreenSocket, screen::IceServerSpec};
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
        APIBuilder, interceptor_registry::register_default_interceptors, media_engine::MediaEngine,
        setting_engine::SettingEngine,
    },
    ice_transport::{ice_candidate::RTCIceCandidateInit, ice_server::RTCIceServer},
    interceptor::registry::Registry,
    peer_connection::{
        configuration::RTCConfiguration, peer_connection_state::RTCPeerConnectionState,
        sdp::session_description::RTCSessionDescription,
    },
    rtp_transceiver::{
        RTCRtpTransceiverInit, rtp_codec::RTPCodecType,
        rtp_transceiver_direction::RTCRtpTransceiverDirection,
    },
};

pub fn webrtc_runtime() -> &'static Runtime {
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
        ScreenCommand::Control(enabled) => format!(r#"{{"t":"control","enabled":{enabled}}}"#),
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
pub async fn run_session<F, S>(
    signal: ScreenSocket,
    ice_servers: Vec<IceServerSpec>,
    cmd_rx: async_channel::Receiver<ScreenCommand>,
    on_connected: F,
    sink: S,
) -> Result<(), TransportError>
where
    F: FnOnce() + Send + 'static,
    S: H264Sink,
{
    run_owned(signal, ice_servers, Some(cmd_rx), on_connected, sink).await
}

/// A secondary never allocates a command queue. Only an authenticated
/// read-only subscription can use the paused-preview startup policy.
pub(crate) async fn run_preview(
    signal: ScreenSocket,
    ice_servers: Vec<IceServerSpec>,
    sink: impl H264Sink,
) -> Result<(), TransportError> {
    run_owned(signal, ice_servers, None, || {}, sink).await
}

async fn run_owned(
    signal: ScreenSocket,
    ice_servers: Vec<IceServerSpec>,
    cmd_rx: Option<async_channel::Receiver<ScreenCommand>>,
    on_connected: impl FnOnce() + Send + 'static,
    sink: impl H264Sink,
) -> Result<(), TransportError> {
    // Execute WebRTC PeerConnection on our dedicated Tokio multi-thread reactor
    // (GPUI's background executor is smol-based, whereas `webrtc-rs` requires Tokio).
    let (done_tx, done_rx) = async_channel::bounded::<Result<(), TransportError>>(1);
    webrtc_runtime().spawn(async move {
        // The UI future can disappear before its command sender does. Its
        // reply channel also owns the RTC worker and its negotiated resources.
        let result = run_until_closed(
            signal,
            ice_servers,
            cmd_rx,
            on_connected,
            sink,
            done_tx.closed(),
        )
        .await;
        let _ = done_tx.send(result).await;
    });
    done_rx.recv().await.unwrap_or(Err(TransportError::Closed))
}

pub async fn run_session_tokio<F, S>(
    signal: ScreenSocket,
    ice_servers: Vec<IceServerSpec>,
    cmd_rx: async_channel::Receiver<ScreenCommand>,
    on_connected: F,
    sink: S,
) -> Result<(), TransportError>
where
    F: FnOnce() + Send + 'static,
    S: H264Sink,
{
    run_until_closed(
        signal,
        ice_servers,
        Some(cmd_rx),
        on_connected,
        sink,
        std::future::pending(),
    )
    .await
}

async fn run_until_closed<F, S>(
    signal: ScreenSocket,
    ice_servers: Vec<IceServerSpec>,
    cmd_rx: Option<async_channel::Receiver<ScreenCommand>>,
    on_connected: F,
    sink: S,
    owner_closed: impl std::future::Future<Output = ()>,
) -> Result<(), TransportError>
where
    F: FnOnce() + Send + 'static,
    S: H264Sink,
{
    let started_at = std::time::Instant::now();
    tokio::pin!(owner_closed);
    let personal = signal.requires_live_signaling();
    let preview = personal && cmd_rx.is_none();
    let (sig_tx, sig_rx) = signal.into_split();

    let mut m = MediaEngine::default();
    m.register_default_codecs()
        .map_err(|_| TransportError::Protocol)?;
    let mut registry = Registry::new();
    registry =
        register_default_interceptors(registry, &mut m).map_err(|_| TransportError::Protocol)?;
    let mut setting = SettingEngine::default();
    setting.set_include_loopback_candidate(true);
    // Only TURN candidates are allowed. ICE's default two-second wait for
    // a higher-priority direct candidate cannot improve this connection.
    setting.set_relay_acceptance_min_wait(Some(Duration::ZERO));
    let api = APIBuilder::new()
        .with_media_engine(m)
        .with_interceptor_registry(registry)
        .with_setting_engine(setting)
        .build();

    let tls_offered = ice_servers
        .iter()
        .flat_map(|s| &s.urls)
        .any(|url| url.starts_with("turns:"));
    let fallback = if personal && tls_offered {
        tokio::select! {
            biased;
            _ = &mut owner_closed => return Ok(()),
            relay = turn_tls::Relay::prepare(&ice_servers) => relay,
        }
    } else {
        None
    };
    // No host or STUN candidates. TURN/TLS enters via the local UDP adapter.
    let mut rtc_servers: Vec<_> = ice_servers
        .into_iter()
        .filter_map(|s| {
            let urls: Vec<String> = s
                .urls
                .into_iter()
                .filter(|u| u.starts_with("turn:") && !u.contains("transport=tcp"))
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
    let relay = fallback.map(|(relay, server)| {
        rtc_servers.push(server);
        relay
    });
    if rtc_servers.is_empty() {
        return Err(TransportError::Protocol);
    }
    let pc = Arc::new(
        api.new_peer_connection(RTCConfiguration {
            ice_transport_policy:
                webrtc::peer_connection::policy::ice_transport_policy::RTCIceTransportPolicy::Relay,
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
    let (opened, mut ready) = tokio::sync::watch::channel(false);
    let connected_once = Arc::new(AtomicBool::new(false));
    let picture_ready = Arc::clone(&connected_once);
    let dc_for_open = Arc::downgrade(&dc);
    let resize_for_open = Arc::clone(&pending_resize);
    dc.on_open(Box::new(move || {
        let picture_ready = Arc::clone(&picture_ready);
        let dc_for_open = dc_for_open.clone();
        let opened = opened.clone();
        let resize_for_open = Arc::clone(&resize_for_open);
        Box::pin(async move {
            let Some(dc_for_open) = dc_for_open.upgrade() else {
                return;
            };
            let _ = opened.send(true);
            // Flush any resolution queued before SCTP opened.
            let queued = resize_for_open.lock().unwrap().take();
            if let Some((width, height)) = queued {
                let _ = dc_for_open
                    .send_text(encode_input_command(ScreenCommand::Resize {
                        width,
                        height,
                    }))
                    .await;
            }
            // The sender starts with a key frame. Give it a chance to arrive
            // before asking a slow or legacy peer for another large frame.
            let channel = Arc::downgrade(&dc_for_open);
            drop(dc_for_open);
            tokio::time::sleep(Duration::from_millis(400)).await;
            if !picture_ready.load(Ordering::Acquire)
                && let Some(dc) = channel.upgrade()
            {
                let _ = dc.send_text(r#"{"t":"pli"}"#).await;
            }
        })
    }));
    let reports = metrics::SenderReports::new(started_at);
    let probe_dc = Arc::downgrade(&dc);
    let sender_reports = reports.clone();
    let watchdog_reports = reports.clone();
    let preview_sink = preview.then(|| sink.clone());
    dc.on_message(Box::new(move |msg| {
        let now = std::time::Instant::now();
        let ping = sender_reports.receive(&msg.data, now);
        // A suspended preview has no RTP to drive the receive window.
        if let Some(sink) = preview_sink.as_ref()
            && sender_reports.preview_grace(now).is_some()
        {
            let snapshot = metrics::ReceiveWindow::default().finish(
                &sender_reports,
                now,
                Duration::from_secs(1),
            );
            if snapshot.budget_kbps == Some(0) {
                sink.update_stats(snapshot);
            }
        }
        if let Some(ping) = ping
            && let Some(dc) = probe_dc.upgrade()
        {
            // Never hold up incoming telemetry or queue behind a control burst.
            tokio::spawn(async move {
                let _ = tokio::time::timeout(Duration::from_millis(200), async {
                    if dc.buffered_amount().await < 4096 {
                        let _ = dc.send_text(ping).await;
                    }
                })
                .await;
            });
        }
        Box::pin(async {})
    }));

    let on_connected = Arc::new(std::sync::Mutex::new(Some(on_connected)));

    let (end_tx, mut end_rx) = tokio::sync::mpsc::channel::<Result<(), TransportError>>(4);

    // The personal Server drops the input lease when its data channel closes.
    // Mirror that boundary even when the video track is still delivering frames.
    if personal {
        let input_end = end_tx.clone();
        dc.on_close(Box::new(move || {
            let _ = input_end.try_send(Err(TransportError::Closed));
            Box::pin(async {})
        }));
    }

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
    pc.on_peer_connection_state_change(Box::new(move |state| {
        let state_end_tx = state_end_tx.clone();
        let state_conn_flag = Arc::clone(&state_conn_flag);
        Box::pin(async move {
            let state_str = format!("{state:?}");
            crate::platform::diagnostics::note(
                "[cloud-screen][webrtc] peer state",
                &[("state", &state_str)],
            );
            match state {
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

    let receiver = Arc::downgrade(&pc);
    let track_conn_flag = Arc::clone(&connected_once);
    pc.on_track(Box::new(move |track, _, _| {
        let receiver = receiver.clone();
        let sink = sink.clone();
        let connected = Arc::clone(&track_conn_flag);
        let callback = Arc::clone(&on_connected);
        let reports = reports.clone();
        Box::pin(async move {
            if track.kind() == RTPCodecType::Video {
                receive::video(track, receiver, sink, reports, move || {
                    if !connected.swap(true, Ordering::AcqRel)
                        && let Some(cb) = callback.lock().unwrap().take()
                    {
                        cb();
                    }
                })
                .await;
            }
        })
    }));

    // Create and send SDP Offer to sandbox.
    // Dropping the set closes the relay even on negotiation failure or cancellation.
    let mut relay_tasks = tokio::task::JoinSet::new();
    if let Some(relay) = relay {
        relay.start(Arc::downgrade(&pc), &mut relay_tasks);
    }
    let offer = pc
        .create_offer(None)
        .await
        .map_err(|_| TransportError::Protocol)?;
    let offer_sdp = offer.sdp.clone();
    pc.set_local_description(offer)
        .await
        .map_err(|_| TransportError::Protocol)?;
    let offer = ClientSignal::Offer { sdp: offer_sdp };
    let started = tokio::select! {
        biased;
        _ = &mut owner_closed => false,
        sent = send_signal(&sig_tx, &offer) => sent.is_ok(),
    };
    if !started {
        sig_tx.close();
        let _ = pc.close().await;
        return Err(TransportError::Closed);
    }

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
        if personal || !remote_set {
            let _ = sig_end_tx.try_send(Err(TransportError::Closed));
        }
    });

    // Forward input commands (`Pointer`, `Key`, `Resize`) over the `"input"` DataChannel.
    let dc_for_cmd = Arc::clone(&dc);
    let resize_for_cmd = Arc::clone(&pending_resize);
    let cmd_end_tx = end_tx.clone();
    let cmd_task = tokio::spawn(async move {
        let Some(cmd_rx) = cmd_rx else { return };
        while let Ok(cmd) = cmd_rx.recv().await {
            if let ScreenCommand::Resize { width, height } = cmd {
                *resize_for_cmd.lock().unwrap() = Some((width, height));
            }
            if personal && ready.wait_for(|v| *v).await.is_err() {
                let _ = cmd_end_tx.try_send(Err(TransportError::Closed));
                return;
            }
            let payload = encode_input_command(cmd);
            let sent = dc_for_cmd.send_text(payload).await.is_ok();
            if personal && !sent {
                crate::platform::diagnostics::note(
                    "[cloud-screen][webrtc] input channel failed",
                    &[],
                );
                let _ = cmd_end_tx.try_send(Err(TransportError::Closed));
                return;
            }
            if sent && matches!(cmd, ScreenCommand::Resize { .. }) {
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
    let watchdog_pc = Arc::clone(&pc);
    let watchdog_task = tokio::spawn(async move {
        // A portal may be waiting on the target user to choose a monitor.
        let seconds = if personal { 60 } else { 12 };
        let deadline = tokio::time::Instant::now() + Duration::from_secs(seconds);
        // ICE discards all candidate stats when it fails. Sample once while stalled.
        tokio::time::sleep(Duration::from_secs(6)).await;
        if !watchdog_flag.load(Ordering::Acquire) {
            let _ = tokio::time::timeout(
                Duration::from_secs(1),
                note_ice_progress(&watchdog_pc, tls_offered),
            )
            .await;
        }
        tokio::time::sleep_until(deadline).await;
        // Silence alone cannot extend the deadline. Neither a primary
        // nor a virtual desktop can opt into this through a wire message.
        while preview && !watchdog_flag.load(Ordering::Acquire) {
            let Some(grace) = watchdog_reports.preview_grace(std::time::Instant::now()) else {
                break;
            };
            tokio::time::sleep(grace).await;
        }
        if !watchdog_flag.load(Ordering::Acquire) {
            crate::platform::diagnostics::note(
                "[cloud-screen][webrtc] first-frame watchdog expired",
                &[("timeout_s", if personal { "60" } else { "12" })],
            );
            let _ = watchdog_end_tx.try_send(Err(TransportError::Protocol));
        }
    });

    let outcome = tokio::select! {
        biased;
        _ = &mut owner_closed => Ok(()),
        result = end_rx.recv() => result.unwrap_or(Err(TransportError::Closed)),
    };

    watchdog_task.abort();
    sig_task.abort();
    cmd_task.abort();
    // A stalled signaling queue must not hold a closed login's peer open.
    let _ = tokio::time::timeout(
        Duration::from_millis(250),
        send_signal(&sig_tx, &ClientSignal::Bye),
    )
    .await;
    sig_tx.close();
    let _ = pc.close().await;
    outcome
}

async fn note_ice_progress(pc: &webrtc::peer_connection::RTCPeerConnection, tls_offered: bool) {
    use webrtc::{ice::candidate::CandidateType, stats::StatsReportType};
    let mut local = [0u32; 3];
    let mut remote = [0u32; 3];
    let mut pairs = 0u32;
    let mut succeeded = 0u32;
    let mut nominated = 0u32;
    let mut failed = 0u32;
    for report in pc.get_stats().await.reports.values() {
        let (counts, candidate) = match report {
            StatsReportType::LocalCandidate(c) => (&mut local, c),
            StatsReportType::RemoteCandidate(c) => (&mut remote, c),
            StatsReportType::CandidatePair(pair) => {
                use webrtc::ice::candidate::CandidatePairState;
                succeeded += u32::from(pair.state == CandidatePairState::Succeeded);
                nominated += u32::from(pair.nominated);
                failed += u32::from(pair.state == CandidatePairState::Failed);
                pairs += 1;
                continue;
            }
            _ => continue,
        };
        match candidate.candidate_type {
            CandidateType::Host => counts[0] += 1,
            CandidateType::ServerReflexive | CandidateType::PeerReflexive => counts[1] += 1,
            CandidateType::Relay => counts[2] += 1,
            _ => {}
        }
    }
    crate::platform::diagnostics::note(
        "[cloud-screen][webrtc] waiting for video",
        &[
            ("ice", &pc.ice_connection_state().to_string()),
            ("tls_offered", &tls_offered.to_string()),
            ("local_host_reflexive_relay", &format!("{local:?}")),
            ("remote_host_reflexive_relay", &format!("{remote:?}")),
            ("pairs", &pairs.to_string()),
            ("succeeded", &succeeded.to_string()),
            ("nominated", &nominated.to_string()),
            ("failed", &failed.to_string()),
        ],
    );
}

#[cfg(test)]
#[path = "../../../../../../tests/regression/screen/unit/po_client/server_access/screen/stream/webrtc/mod.rs"]
mod unit_tests;
