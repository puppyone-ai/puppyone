use super::*;
use po_client::cloud_access::account::ScreenSocket;
use po_client::server_access::screen::stream::ScreenCommand;
use po_client::server_access::screen::stream::{H264Decoder, webrtc::run_session_tokio};
use puppyone_stream::{
    Access,
    peer::{StreamOptions, run_with_policy},
    signaling::{IncomingSignal, OutgoingSignal},
};
use std::time::{Duration, Instant};
use tokio::time::timeout;

fn take_cpu(slot: &FrameSlot) -> ScreenFrame {
    match slot.take().unwrap() {
        FramePayload::Cpu(image) => image,
        #[cfg(target_os = "macos")]
        FramePayload::Hardware(_) => panic!("expected CPU frame"),
    }
}

#[test]
fn machine_screen_h264_is_decodable_on_the_software_viewer() {
    let (slot, _) = FrameSlot::pair();
    let mut dec = CpuDecoder::new(slot.clone());
    let mut enc = puppyone_stream::encoder::H264Encoder::open(640, 360, 30, 1500).unwrap();
    // Decode the actual Retina-sized IDR and a display rotation on the
    // same OpenH264 viewer used by Windows. The slot may have just
    // received a completely different display.
    for (width, height) in [(640, 360), (1920, 1246), (1246, 1920)] {
        let size = width as usize * height as usize;
        let frame = [15u8, 80, 225, 255].repeat(size);
        let idr = enc.encode_bgra(&frame, width, height, true, false).unwrap();
        assert!(dec.decode_annex_b(&idr));
        let image = take_cpu(&slot);
        assert_eq!(
            (image.width, image.height, image.bgra.len()),
            (width, height, size * 4)
        );
        assert!(image.bgra[0] < image.bgra[1] && image.bgra[1] < image.bgra[2]);
        assert!(
            image.bgra[..3]
                .iter()
                .zip([15, 80, 225])
                .all(|(a, e)| a.abs_diff(e) <= 8),
            "sender and software viewer disagree: {:?}",
            &image.bgra[..4]
        );
    }
}

/// Each received IDR may belong to a different sender. Keep the
/// matrix and range associated with its SPS, including a resolution change.
#[test]
fn machine_screen_software_viewer_matches_the_senders_color_signal() {
    use openh264::{
        OpenH264API,
        encoder::{Encoder, EncoderConfig, VuiConfig},
        formats::YUVSlices,
    };
    let (slot, _) = FrameSlot::pair();
    let mut decoder = CpuDecoder::new(slot.clone());

    let mut check = |idr: &[u8], expected: [u8; 3]| {
        assert!(decoder.decode_annex_b(idr));
        let image = take_cpu(&slot);

        let offset = ((image.height / 2 * image.width + image.width / 2) * 4) as usize;
        let actual = &image.bgra[offset..offset + 4];
        assert_eq!(actual[3], 255);
        assert!(
            actual.iter().zip(expected).all(|(a, e)| a.abs_diff(e) <= 6),
            "{actual:?} vs {expected:?}"
        );
    };
    // A mid tone catches limited/full range confusion. These two
    // chromatic samples approximate the same green in 709 and 601.
    for (signal, [y, u, v], expected) in [
        (
            Some(VuiConfig::bt601().full_range(true)),
            [64, 128, 128],
            [64, 64, 64],
        ),
        (Some(VuiConfig::bt709()), [142, 91, 68], [67, 186, 39]),
        (Some(VuiConfig::bt601()), [126, 98, 72], [67, 186, 39]),
        (
            Some(VuiConfig::bt601().full_range(true)),
            [192, 128, 128],
            [192, 192, 192],
        ),
        // An untagged, legacy VideoToolbox IDR must also reset
        // a previous full range, BT.601 stream to limited BT.709.
        (None, [142, 91, 68], [67, 186, 39]),
    ] {
        let config = EncoderConfig::new().debug(false);
        let mut enc = Encoder::with_api_config(
            OpenH264API::from_source(),
            if let Some(signal) = signal {
                config.vui(signal)
            } else {
                config
            },
        )
        .unwrap();
        // Non-aligned dimensions exercise the decoder's padded strides.
        let (w, h) = (126, 66);
        let (luma, cb, cr) = (vec![y; w * h], vec![u; w * h / 4], vec![v; w * h / 4]);
        let data = YUVSlices::new((&luma, &cb, &cr), (w, h), (w, w / 2, w / 2));
        let stream = enc.encode(&data).unwrap().to_vec();
        check(&stream, expected);
    }
}

// Both peers run in this process. Exchange only IPv4 loopback candidates so
// ICE cannot nominate a VPN, virtual NIC or a route through the LAN instead.
fn loopback_candidate(candidate: &str) -> bool {
    // RFC 8445: foundation, component, transport, priority, address, port, ...
    candidate.split_ascii_whitespace().nth(4) == Some("127.0.0.1")
        && candidate.contains(" typ relay")
}

// Run the same TURN-only path as production with a private, ephemeral relay.
async fn local_turn() -> (::webrtc::turn::server::Server, String) {
    use ::webrtc::{
        turn::{
            auth::{AuthHandler, generate_auth_key},
            relay::relay_static::RelayAddressGeneratorStatic,
            server::{
                Server,
                config::{ConnConfig, ServerConfig},
            },
        },
        util::vnet::net::Net,
    };
    use std::sync::Arc;
    struct User;
    impl AuthHandler for User {
        fn auth_handle(
            &self,
            user: &str,
            realm: &str,
            _addr: std::net::SocketAddr,
        ) -> Result<Vec<u8>, ::webrtc::turn::Error> {
            assert_eq!(user, "viewer");
            Ok(generate_auth_key(user, realm, "temporary"))
        }
    }
    let socket = tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let local = socket.local_addr().unwrap();
    let server = Server::new(ServerConfig {
        conn_configs: vec![ConnConfig {
            conn: Arc::new(socket),
            relay_addr_generator: Box::new(RelayAddressGeneratorStatic {
                relay_address: local.ip(),
                address: local.ip().to_string(),
                net: Arc::new(Net::new(None)),
            }),
        }],
        realm: "localhost".into(),
        auth_handler: Arc::new(User),
        channel_bind_timeout: Duration::ZERO,
        alloc_close_notify: None,
    })
    .await
    .unwrap();
    (server, format!("turn:{local}?transport=udp"))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn machine_screen_personal_sender_to_desktop_viewer() {
    personal_session(Access::View, (1024, 768)).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn machine_screen_preview_is_a_smaller_view_only_stream() {
    personal_session(Access::Preview, (512, 384)).await;
}

async fn personal_session(access: Access, expected: (u32, u32)) {
    // Real ICE, DTLS, H.264 and the production decoder. No desktop or OS input.
    let start = Instant::now();
    let (viewer, host) = ScreenSocket::personal_pair();
    let (to_host, from_viewer) = tokio::sync::mpsc::channel(64);
    let (to_viewer, mut from_host) = tokio::sync::mpsc::unbounded_channel();
    let (relay, url) = local_turn().await;
    let ice = puppyone_stream::signaling::IceServerConfig {
        urls: vec![url],
        username: Some("viewer".into()),
        credential: Some("temporary".into()),
    };
    let viewer_ice = po_client::application::screen::IceServerSpec {
        urls: ice.urls.clone(),
        username: ice.username.clone(),
        credential: ice.credential.clone(),
    };
    to_host
        .send(IncomingSignal::Config {
            ice_servers: vec![ice],
            region: Some("loopback".into()),
        })
        .await
        .unwrap();
    let (write, read) = host.into_split();
    let bridge = tokio::spawn(async move {
        loop {
            tokio::select! {
                msg = read.recv() => {
                    let Some(data) = msg else { break };
                    let signal = serde_json::from_slice(&data).unwrap();
                    if matches!(&signal, IncomingSignal::Ice { candidate, .. } if !loopback_candidate(candidate)) {
                        continue;
                    }
                    if to_host.send(signal).await.is_err() { break }
                }
                msg = from_host.recv() => {
                    let Some(signal) = msg else { break };
                    if matches!(&signal, OutgoingSignal::Ice { candidate, .. } if !loopback_candidate(candidate)) {
                        continue;
                    }
                    if write.send(serde_json::to_vec(&signal).unwrap()).await.is_err() { break }
                }
            }
        }
    });
    let mut server = tokio::spawn(run_with_policy(
        StreamOptions {
            display: "test".into(),
            test_pattern: true,
            fps: 30,
            bitrate_kbps: 4000,
        },
        from_viewer,
        to_viewer,
        access,
    ));
    let (cmd, rx) = async_channel::bounded(8);
    let (slot, wake) = FrameSlot::pair();
    let mut client = tokio::spawn(run_session_tokio(
        viewer,
        vec![viewer_ice],
        rx,
        || {},
        slot.clone(),
    ));
    tokio::select! {
        result = &mut client => panic!("viewer stopped before first frame: {result:?}"),
        result = &mut server => panic!("sender stopped before first frame: {result:?}"),
        frame = timeout(Duration::from_secs(10), wake.recv()) => {
            frame.expect("first frame timed out").expect("frame channel closed");
        }
    }
    let first = start.elapsed();
    let dimensions = |payload| match payload {
        FramePayload::Cpu(frame) => (frame.width, frame.height),
        #[cfg(target_os = "macos")]
        FramePayload::Hardware(pixel) => pixel.dims(),
    };
    let dims = dimensions(slot.take().unwrap());
    assert_eq!(dims, expected);
    eprintln!("first personal frame {dims:?} in {first:?}");
    // A view-only peer refuses control without tearing down the picture.
    for enabled in [true, false] {
        cmd.send(ScreenCommand::Control(enabled)).await.unwrap();
        // A publish can replace the frame after recv but before take. Its
        // queued wake then has no payload. As in the view, wait for a real
        // frame, keeping a single deadline over all coalesced notifications.
        let next = timeout(Duration::from_secs(3), async {
            loop {
                wake.recv().await.expect("frame channel closed");
                if let Some(frame) = slot.take() {
                    break dimensions(frame);
                }
            }
        })
        .await
        .expect("no frame after the control request");
        assert_eq!(next, expected);
        assert!(!client.is_finished());
    }
    // The sender and receiver measure separate parts of the pipeline.
    // Wait for a window containing a real data-channel report, then check
    // that the latest-frame slot is still publishing while input is denied.
    let report = timeout(Duration::from_secs(8), async {
        loop {
            wake.recv().await.unwrap();
            let r = slot.stats();
            if r.received_kbps > 0
                && r.bitrate_kbps > 0
                && r.decoded_fps > 0
                && r.encoder_fps > 0
                && r.input_rtt_us.is_some()
            {
                break r;
            }
        }
    })
    .await
    .expect("never received both RTP and sender performance data");
    eprintln!("personal screen {access:?} metrics {report:?}");
    if access == Access::Preview {
        assert!((400..=600).contains(&report.bitrate_kbps));
        // The first one-second window can straddle a frame boundary.
        assert!(report.encoder_fps <= 7);
    }
    assert_eq!(report.encoded_size, Some(expected));
    assert!(report.first_decode_ms.is_some());
    assert!(report.input_rtt_us.unwrap() < 3_000_000);
    assert!(report.skipped_frames.is_some());
    assert!(
        report
            .fps_limit
            .is_some_and(|limit| limit <= if access == Access::Preview { 6 } else { 60 })
    );
    assert!(report.encode_us > 0);
    assert!(report.write_us > 0);
    assert!(report.decode_us > 0);
    drop(cmd);
    timeout(Duration::from_secs(5), client)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    timeout(Duration::from_secs(5), server)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    bridge.abort();
    relay.close().await.unwrap();
}

#[cfg(target_os = "macos")]
#[path = "codecs.rs"]
mod codecs;
