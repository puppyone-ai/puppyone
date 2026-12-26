//! WebRTC PeerConnection managing the H.264 RTP video track, RTCP AIMD adaptive
//! bitrate control (ReceiverReport + NACK + PLI), event-driven XDamage capture
//! with still-frame text refinement, and `"input"` DataChannel + live stats.
use crate::capture::{FrameSource, SentFrame};
use crate::encoder::H264Encoder;
use crate::input::{parse_input_message, InputMessage};
use crate::signaling::{IncomingSignal, OutgoingSignal};
use anyhow::{anyhow, Result};
use bytes::Bytes;
use std::sync::{
    atomic::{AtomicBool, AtomicU32, Ordering},
    Arc, Mutex,
};
use std::time::{Duration, Instant};
use tokio::sync::mpsc;
use webrtc::{
    api::{
        interceptor_registry::register_default_interceptors,
        media_engine::{MediaEngine, MIME_TYPE_H264},
        setting_engine::SettingEngine,
        APIBuilder,
    },
    data_channel::{data_channel_message::DataChannelMessage, RTCDataChannel},
    ice_transport::ice_candidate::RTCIceCandidateInit,
    interceptor::registry::Registry,
    media::Sample,
    peer_connection::{
        configuration::RTCConfiguration, peer_connection_state::RTCPeerConnectionState,
        sdp::session_description::RTCSessionDescription,
    },
    rtcp::{
        payload_feedbacks::picture_loss_indication::PictureLossIndication,
        receiver_report::ReceiverReport,
        transport_feedbacks::transport_layer_nack::TransportLayerNack,
    },
    rtp_transceiver::rtp_codec::RTCRtpCodecCapability,
    track::track_local::{track_local_static_sample::TrackLocalStaticSample, TrackLocal},
};

#[derive(Clone, Debug)]
pub struct StreamOptions {
    pub display: String,
    pub fps: u32,
    pub bitrate_kbps: u32,
    pub test_pattern: bool,
}

pub use crate::quality::BitrateController;
use crate::quality::next_fps;

pub async fn run_peer_session(
    opts: StreamOptions,
    signal_rx: mpsc::Receiver<IncomingSignal>,
    signal_tx: mpsc::UnboundedSender<OutgoingSignal>,
) -> Result<()> {
    run_with_policy(opts, signal_rx, signal_tx, crate::Access::VirtualDesktop).await
}

pub async fn run_with_policy(
    opts: StreamOptions,
    signal_rx: mpsc::Receiver<IncomingSignal>,
    signal_tx: mpsc::UnboundedSender<OutgoingSignal>,
    access: crate::Access,
) -> Result<()> {
    session(opts, signal_rx, signal_tx, access, false).await
}

/// Only the in-process Windows diagnostics harness creates both loopback
/// peers. Neither signaling nor a missing TURN configuration can select it.
#[cfg(any(test, target_os = "windows"))]
pub async fn verify_loopback(
    opts: StreamOptions,
    signal_rx: mpsc::Receiver<IncomingSignal>,
    signal_tx: mpsc::UnboundedSender<OutgoingSignal>,
) -> Result<()> {
    session(opts, signal_rx, signal_tx, crate::Access::VirtualDesktop, true).await
}

async fn session(
    opts: StreamOptions,
    mut signal_rx: mpsc::Receiver<IncomingSignal>,
    signal_tx: mpsc::UnboundedSender<OutgoingSignal>,
    access: crate::Access,
    loopback: bool,
) -> Result<()> {
    // The signaling bridge supplies TURN configuration before the offer.
    let mut ice_servers = Vec::new();
    let mut early_ice: Vec<RTCIceCandidateInit> = Vec::new();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(15);
    let offer_sdp = loop {
        let signal = if access == crate::Access::VirtualDesktop {
            signal_rx.recv().await
        } else {
            tokio::time::timeout_at(deadline, signal_rx.recv()).await?
        };
        match signal {
            Some(IncomingSignal::Config {
                ice_servers: servers,
                ..
            }) => {
                // Keep only UDP TURN URLs supported by webrtc-ice 0.17 to avoid
                // unnecessary gather warnings/delays on TCP/TLS entries.
                ice_servers = servers
                    .into_iter()
                    .filter_map(|mut s| {
                        s.urls
                            .retain(|u| u.starts_with("turn:") && !u.contains("transport=tcp"));
                        if s.urls.is_empty() { None } else { Some(s) }
                    })
                    .collect();
            }
            Some(IncomingSignal::Offer { sdp }) => break sdp,
            Some(IncomingSignal::Ice {
                candidate,
                sdp_mid,
                sdp_mline_index,
            }) => {
                anyhow::ensure!(early_ice.len() < 128, "too many pending candidates");
                early_ice.push(RTCIceCandidateInit {
                    candidate,
                    sdp_mid,
                    sdp_mline_index,
                    username_fragment: None,
                });
            }
            Some(IncomingSignal::Bye) | None => return Ok(()),
        }
    };

    let mut media_engine = MediaEngine::default();
    media_engine.register_default_codecs()?;
    let mut registry = Registry::new();
    registry = register_default_interceptors(registry, &mut media_engine)?;
    let mut setting = SettingEngine::default();
    setting.set_include_loopback_candidate(true);
    if loopback {
        setting.set_ip_filter(Box::new(|ip| ip.is_loopback()));
    }

    let api = APIBuilder::new()
        .with_media_engine(media_engine)
        .with_interceptor_registry(registry)
        .with_setting_engine(setting)
        .build();

    let config = if loopback {
        RTCConfiguration::default()
    } else {
        anyhow::ensure!(!ice_servers.is_empty(), "No supported TURN relay");
        RTCConfiguration {
            ice_transport_policy:
                webrtc::peer_connection::policy::ice_transport_policy::RTCIceTransportPolicy::Relay,
            ice_servers: ice_servers.into_iter().map(Into::into).collect(),
            ..Default::default()
        }
    };
    let pc = Arc::new(api.new_peer_connection(config).await?);

    let force_idr = Arc::new(AtomicBool::new(true));
    let peer_connected = Arc::new(AtomicBool::new(false));
    let running = Arc::new(AtomicBool::new(true));
    let target_bitrate = Arc::new(AtomicU32::new(opts.bitrate_kbps));
    let abr = Arc::new(Mutex::new(BitrateController::new(
        opts.bitrate_kbps,
        1024,
        768,
    )));
    let telemetry_dc: Arc<Mutex<Option<Arc<RTCDataChannel>>>> = Arc::new(Mutex::new(None));

    // Forward local ICE candidates to the viewer.
    let ice_tx = signal_tx.clone();
    pc.on_ice_candidate(Box::new(move |cand| {
        let ice_tx = ice_tx.clone();
        Box::pin(async move {
            if let Some(c) = cand {
                if let Ok(init) = c.to_json() {
                    let _ = ice_tx.send(OutgoingSignal::Ice {
                        candidate: init.candidate,
                        sdp_mid: init.sdp_mid,
                        sdp_mline_index: init.sdp_mline_index,
                    });
                }
            }
        })
    }));

    let (done_tx, mut done_rx) = mpsc::channel::<()>(1);
    let channel_done = done_tx.clone();
    let state_run = Arc::clone(&running);
    let state_conn = Arc::clone(&peer_connected);
    let state_idr = Arc::clone(&force_idr);
    pc.on_peer_connection_state_change(Box::new(move |state| {
        let state_run = Arc::clone(&state_run);
        let state_conn = Arc::clone(&state_conn);
        let state_idr = Arc::clone(&state_idr);
        let done_tx = done_tx.clone();
        Box::pin(async move {
            match state {
                RTCPeerConnectionState::Connected => {
                    // Instant IDR the millisecond ICE+DTLS completes -> minimal TTFF.
                    state_idr.store(true, Ordering::Release);
                    state_conn.store(true, Ordering::Release);
                }
                RTCPeerConnectionState::Failed
                | RTCPeerConnectionState::Disconnected
                | RTCPeerConnectionState::Closed => {
                    state_run.store(false, Ordering::Release);
                    let _ = done_tx.try_send(());
                }
                _ => {}
            }
        })
    }));

    // Handle DataChannel `"input"` for low-latency pointer, keyboard, resize, PLI, and live stats.
    let injector = Arc::new(Mutex::new(crate::desktop::Controller::open(
        &opts.display,
        opts.test_pattern || access == crate::Access::View,
        access == crate::Access::VirtualDesktop,
    )));
    let release = injector.clone();
    let dc_idr = Arc::clone(&force_idr);
    let dc_conn = Arc::clone(&peer_connected);
    let dc_slot = Arc::clone(&telemetry_dc);
    let input_bound = AtomicBool::new(false);
    pc.on_data_channel(Box::new(move |dc| {
        let accepted = dc.label() == "input" && !input_bound.swap(true, Ordering::AcqRel);
        let channel_done = channel_done.clone();
        let injector = Arc::clone(&injector);
        let dc_idr = Arc::clone(&dc_idr);
        let dc_conn = Arc::clone(&dc_conn);
        let dc_slot = Arc::clone(&dc_slot);
        Box::pin(async move {
            if !accepted {
                let _ = dc.close().await;
                return;
            }
            dc.on_close(Box::new(move || {
                let _ = channel_done.try_send(());
                Box::pin(async {})
            }));
            let dc_open_ref = Arc::downgrade(&dc);
            let dc_open_slot = Arc::clone(&dc_slot);
            let dc_open_idr = Arc::clone(&dc_idr);
            let dc_open_conn = Arc::clone(&dc_conn);
            dc.on_open(Box::new(move || {
                let dc_open_ref = dc_open_ref.clone();
                let dc_open_slot = Arc::clone(&dc_open_slot);
                let dc_open_idr = Arc::clone(&dc_open_idr);
                let dc_open_conn = Arc::clone(&dc_open_conn);
                Box::pin(async move {
                    if let Ok(mut slot) = dc_open_slot.lock() {
                        *slot = dc_open_ref.upgrade();
                    }
                    dc_open_idr.store(true, Ordering::Release);
                    dc_open_conn.store(true, Ordering::Release);
                })
            }));
            dc.on_message(Box::new(move |msg: DataChannelMessage| {
                if msg.data.len() > 1024 {
                    return Box::pin(async {});
                }
                if let Some(cmd) = parse_input_message(&msg.data).filter(|c| access.permits(*c)) {
                    if matches!(cmd, InputMessage::Pli | InputMessage::Resize { .. }) {
                        dc_idr.store(true, Ordering::Release);
                    }
                    if let Ok(mut guard) = injector.lock() {
                        guard.apply(cmd);
                    }
                }
                Box::pin(async {})
            }));
        })
    }));

    let video_track = Arc::new(TrackLocalStaticSample::new(
        RTCRtpCodecCapability {
            mime_type: MIME_TYPE_H264.to_owned(),
            ..Default::default()
        },
        "screen".to_owned(),
        "puppyone-cloud-computer".to_owned(),
    ));

    // Add outgoing H.264 track BEFORE `set_remote_description(offer)` so Pion/webrtc-rs
    // binds it directly onto the viewer's `m=video` recvonly transceiver.
    let rtp_sender = pc
        .add_track(Arc::clone(&video_track) as Arc<dyn TrackLocal + Send + Sync>)
        .await?;

    // Read RTCP packets: PLI triggers immediate IDR; ReceiverReport & NACK drive AIMD ABR.
    let pli_flag = Arc::clone(&force_idr);
    let rtcp_abr = Arc::clone(&abr);
    let rtcp_bitrate = Arc::clone(&target_bitrate);
    tokio::spawn(async move {
        let mut rtcp_buf = vec![0u8; 1500];
        while let Ok((pkts, _)) = rtp_sender.read(&mut rtcp_buf).await {
            let now = Instant::now();
            for pkt in pkts {
                if pkt
                    .as_any()
                    .downcast_ref::<PictureLossIndication>()
                    .is_some()
                {
                    pli_flag.store(true, Ordering::Release);
                } else if let Some(rr) = pkt.as_any().downcast_ref::<ReceiverReport>() {
                    if let Some(report) = rr.reports.first() {
                        if let Ok(mut ctrl) = rtcp_abr.lock() {
                            let next = ctrl.on_receiver_report(report.fraction_lost, now);
                            rtcp_bitrate.store(next, Ordering::Release);
                        }
                    }
                } else if let Some(nack) = pkt.as_any().downcast_ref::<TransportLayerNack>() {
                    let count: usize = nack.nacks.iter().map(|p| p.packet_list().len()).sum();
                    if let Ok(mut ctrl) = rtcp_abr.lock() {
                        let next = ctrl.on_nack_burst(count, now);
                        rtcp_bitrate.store(next, Ordering::Release);
                    }
                }
            }
        }
    });

    pc.set_remote_description(RTCSessionDescription::offer(offer_sdp)?)
        .await?;

    let answer = pc.create_answer(None).await?;
    let answer_sdp = answer.sdp.clone();
    pc.set_local_description(answer).await?;
    let _ = signal_tx.send(OutgoingSignal::Answer { sdp: answer_sdp });

    for cand in early_ice {
        let _ = pc.add_ice_candidate(cand).await;
    }

    // Start dedicated event-driven capture + libx264 encode thread feeding RTP samples.
    let capture_run = Arc::clone(&running);
    let capture_conn = Arc::clone(&peer_connected);
    let capture_idr = Arc::clone(&force_idr);
    let capture_bitrate = Arc::clone(&target_bitrate);
    let capture_abr = Arc::clone(&abr);
    let capture_dc = Arc::clone(&telemetry_dc);
    let capture_track = Arc::clone(&video_track);
    let ready_tx = signal_tx.clone();
    let rt_handle = tokio::runtime::Handle::current();
    #[cfg(target_os = "linux")]
    let synthetic = opts.test_pattern;
    let mut capture_join = tokio::task::spawn_blocking(move || {
        capture_and_encode_loop(
            opts,
            access,
            capture_run,
            capture_conn,
            capture_idr,
            capture_bitrate,
            capture_abr,
            capture_dc,
            capture_track,
            ready_tx,
            rt_handle,
        )
    });

    #[cfg(target_os = "linux")]
    let mut lock_check = tokio::time::interval(Duration::from_millis(750));
    #[cfg(target_os = "linux")]
    let check_desktop = access != crate::Access::VirtualDesktop && !synthetic;
    // Continue processing trickle ICE and Bye until session ends.
    loop {
        tokio::select! {
            _ = done_rx.recv() => break,
            locked = async {
                #[cfg(target_os = "linux")]
                if check_desktop {
                    lock_check.tick().await;
                    return !tokio::task::spawn_blocking(crate::portal::unlocked).await.unwrap_or(false);
                }
                std::future::pending::<bool>().await
            } => if locked {break},
            result = &mut capture_join => {
                if let Ok(mut controller)=release.lock(){controller.release();}
                running.store(false, Ordering::Release);
                let _ = pc.close().await;
                return result?;
            },
            msg = signal_rx.recv() => {
                match msg {
                    Some(IncomingSignal::Ice { candidate, sdp_mid, sdp_mline_index }) => {
                        let _ = pc.add_ice_candidate(RTCIceCandidateInit {
                            candidate,
                            sdp_mid,
                            sdp_mline_index,
                            username_fragment: None,
                        }).await;
                    }
                    Some(IncomingSignal::Bye) | None => break,
                    _ => {}
                }
            }
        }
    }

    if let Ok(mut controller) = release.lock() {
        controller.release();
    }
    running.store(false, Ordering::Release);
    let _ = pc.close().await;
    let _ = capture_join.await;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn capture_and_encode_loop(
    opts: StreamOptions,
    access: crate::Access,
    running: Arc<AtomicBool>,
    peer_connected: Arc<AtomicBool>,
    force_idr: Arc<AtomicBool>,
    target_bitrate: Arc<AtomicU32>,
    abr: Arc<Mutex<BitrateController>>,
    telemetry_dc: Arc<Mutex<Option<Arc<RTCDataChannel>>>>,
    video_track: Arc<TrackLocalStaticSample>,
    signal_tx: mpsc::UnboundedSender<OutgoingSignal>,
    rt: tokio::runtime::Handle,
) -> Result<()> {
    let mut source = {
        #[cfg(target_os = "linux")]
        if !opts.test_pattern
            && opts.display == "wayland"
            && access != crate::Access::VirtualDesktop
        {
            FrameSource::Wayland(crate::portal::Portal::open(
                access == crate::Access::Control,
            )?)
        } else {
            FrameSource::open(&opts.display, opts.test_pattern)?
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = access;
            FrameSource::open(&opts.display, opts.test_pattern)?
        }
    };
    let mut scratch = Vec::new();
    let first = source.grab(&mut scratch)?;
    let init_br = abr
        .lock()
        .map(|mut c| c.update_dims(first.width, first.height))
        .unwrap_or(opts.bitrate_kbps);
    target_bitrate.store(init_br, Ordering::Release);

    let mut encoder = H264Encoder::open(first.width, first.height, opts.fps, init_br)?;
    let _ = signal_tx.send(OutgoingSignal::Ready {
        width: first.width,
        height: first.height,
    });

    // A pull from a pipe (Wayland) may block until the desktop changes.
    // Keep its first frame, but never pin a macOS surface during negotiation.
    let mut pending_first = Some(first);
    #[cfg(target_os = "macos")]
    if matches!(source, FrameSource::Mac(_)) {
        drop(pending_first.take());
    }

    // Gate initial encoding until ICE+DTLS connects so the very first IDR keyframe
    // is never discarded before transport readiness (saves ~1-2s on cold/TURN TTFF).
    while running.load(Ordering::Acquire)
        && !signal_tx.is_closed()
        && !peer_connected.load(Ordering::Acquire)
    {
        std::thread::sleep(Duration::from_millis(15));
    }
    if !running.load(Ordering::Acquire) || signal_tx.is_closed() {
        return Ok(());
    }

    let use_damage = source.has_damage_ext();
    let mut fps = opts.fps.clamp(5, 60);
    let mut active_interval = Duration::from_secs_f64(1. / fps as f64);
    let idle_keepalive = Duration::from_millis(500); // ~2fps refresh while desktop is static
    let refine_delay = Duration::from_millis(250); // Crisp low-QP text pass after motion settles
    let mut last_sent = Instant::now() - idle_keepalive;
    let mut last_motion = Instant::now();
    let mut needs_refinement = false;
    let mut previous = SentFrame::default();
    let mut stats_window_start = Instant::now();
    let mut stats_frames: u32 = 0;

    while running.load(Ordering::Acquire) && !signal_tx.is_closed() {
        let tick_start = Instant::now();

        // Sync adaptive bitrate target from RTCP AIMD controller (live x264_encoder_reconfig).
        let desired_br = target_bitrate.load(Ordering::Acquire);
        if desired_br != encoder.bitrate_kbps() {
            encoder.set_bitrate(desired_br);
        }

        let idr_pending = force_idr.load(Ordering::Acquire);
        let refine_due = needs_refinement
            && !idr_pending
            && tick_start.saturating_duration_since(last_motion) >= refine_delay;
        let keepalive_due = tick_start.saturating_duration_since(last_sent) >= idle_keepalive;

        // Under XDamage, only grab from X11 when we have an actual damage event,
        // a pending IDR/refinement, or the 500ms idle keepalive expires (~0% idle CPU).
        let should_grab = if pending_first.is_some() || idr_pending || refine_due || keepalive_due {
            true
        } else if use_damage {
            let until_keepalive =
                idle_keepalive.saturating_sub(tick_start.saturating_duration_since(last_sent));
            let wait_cap = if needs_refinement {
                refine_delay
                    .saturating_sub(tick_start.saturating_duration_since(last_motion))
                    .min(until_keepalive)
            } else {
                until_keepalive
            };
            source.wait_damage(wait_cap.min(Duration::from_millis(100)))
        } else {
            true
        };

        if should_grab {
            let frame = match pending_first.take() {
                Some(f) => f,
                None => match source.grab(&mut scratch) {
                    Ok(f) => f,
                    Err(err) => {
                        let _ = signal_tx.send(OutgoingSignal::Error {
                            code: "capture_failed".into(),
                            message: Some(err.to_string()),
                        });
                        return Err(err);
                    }
                },
            };

            let resized = encoder.dims() != (frame.width, frame.height);
            if resized {
                if let Ok(mut ctrl) = abr.lock() {
                    let next = ctrl.update_dims(frame.width, frame.height);
                    target_bitrate.store(next, Ordering::Release);
                    encoder.set_bitrate(next);
                }
            }

            let idr = force_idr.swap(false, Ordering::AcqRel) || resized;
            let changed = resized || previous.changed(&frame.pixels);
            let now = Instant::now();
            let do_refine = !changed
                && !idr
                && needs_refinement
                && now.saturating_duration_since(last_motion) >= refine_delay;
            let do_keepalive = now.saturating_duration_since(last_sent) >= idle_keepalive;

            if idr || changed || do_refine || do_keepalive {
                let annex_b = encoder.encode_frame(&frame, idr, do_refine)?;
                previous.recycle(frame.pixels, !annex_b.is_empty(), &mut scratch);
                if !annex_b.is_empty() {
                    let sample_duration = now
                        .saturating_duration_since(last_sent)
                        .clamp(active_interval, idle_keepalive);
                    let sample = Sample {
                        data: Bytes::from(annex_b),
                        duration: sample_duration,
                        ..Default::default()
                    };
                    // Keep at most one outstanding write. A wedged transport must
                    // not hold a capture worker beyond the session lease.
                    rt.block_on(async {
                        tokio::time::timeout(Duration::from_secs(3), video_track.write_sample(&sample))
                            .await
                            .map_err(|_| anyhow!("video track stalled"))?
                            .map_err(|_| anyhow!("video track closed"))
                    })?;
                    last_sent = now;
                    stats_frames += 1;
                    if changed {
                        last_motion = now;
                        needs_refinement = true;
                    } else if do_refine {
                        needs_refinement = false;
                    }
                }
            } else {
                previous.recycle(frame.pixels, false, &mut scratch);
            }
        }

        // Emit 1Hz compact encoder telemetry over DataChannel `"input"` for client HUD.
        if stats_window_start.elapsed() >= Duration::from_secs(1) {
            let secs = stats_window_start.elapsed().as_secs_f32().max(0.1);
            let enc_fps = ((stats_frames as f32) / secs).round() as u32;
            let loss_permille = abr.lock().map(|c| c.last_loss_permille()).unwrap_or(0);
            if access != crate::Access::VirtualDesktop {
                fps = next_fps(fps, opts.fps, loss_permille);
                active_interval = Duration::from_secs_f64(1. / fps as f64);
            }
            let (w, h) = encoder.dims();
            let br = encoder.bitrate_kbps();
            if let Some(dc) = telemetry_dc.lock().ok().and_then(|g| g.clone()) {
                let msg = format!(
                    r#"{{"t":"s","br":{br},"fps":{enc_fps},"loss":{loss_permille},"w":{w},"h":{h}}}"#
                );
                let _ = rt.block_on(dc.send_text(msg));
            }
            stats_window_start = Instant::now();
            stats_frames = 0;
        }

        // Rate-limit active capture to target FPS without adding idle polling overhead.
        let elapsed = tick_start.elapsed();
        if elapsed < active_interval && should_grab {
            std::thread::sleep(active_interval - elapsed);
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "../../../../../tests/regression/screen/integration/puppyone_stream/peer.rs"]
mod integration_tests;
