//! Native H.264 receive loop shared by Desktop and Mobile.
use super::{
    super::{H264Decoder, H264Sink},
    h264_depacketizer::H264Depacketizer,
    metrics::{ReceiveWindow, SenderReports},
    packets::PacketWindow,
};
use std::{
    sync::{Arc, Weak},
    time::{Duration, Instant},
};
use webrtc::{
    peer_connection::RTCPeerConnection,
    rtcp::payload_feedbacks::picture_loss_indication::PictureLossIndication,
    track::track_remote::TrackRemote,
};

#[derive(Default)]
struct KeyframeRequests(Option<Instant>);

impl KeyframeRequests {
    fn due(&mut self, now: Instant) -> bool {
        if self
            .0
            .is_some_and(|last| now.saturating_duration_since(last) < Duration::from_millis(400))
        {
            return false;
        }
        self.0 = Some(now);
        true
    }

    async fn request(&mut self, peer: &Weak<RTCPeerConnection>, media_ssrc: u32) {
        if self.due(Instant::now())
            && let Some(pc) = peer.upgrade()
        {
            let _ = pc
                .write_rtcp(&[Box::new(PictureLossIndication {
                    sender_ssrc: 0,
                    media_ssrc,
                })])
                .await;
        }
    }
}

// CPU decoding and color conversion must not occupy a WebRTC runtime
// worker needed by the ICE and input channels. Keep one decode in flight,
// in order, to preserve P-frame references and avoid a second frame queue.
fn decode(decoder: &mut impl H264Decoder, data: &[u8]) -> bool {
    if tokio::runtime::Handle::current().runtime_flavor()
        == tokio::runtime::RuntimeFlavor::MultiThread
    {
        tokio::task::block_in_place(|| decoder.decode_annex_b(data))
    } else {
        decoder.decode_annex_b(data)
    }
}

pub(super) async fn video(
    track: Arc<TrackRemote>,
    peer: Weak<RTCPeerConnection>,
    sink: impl H264Sink,
    reports: SenderReports,
    connected: impl FnOnce(),
) {
    let mut connected = Some(connected);
    let media_ssrc = track.ssrc();
    let mut requests = KeyframeRequests::default();
    // A new track can already be delivering an intact IDR. Ask for
    // recovery only on actual damage or a decode failure.
    // Keep the pending read alive across the reordering deadline.
    let incoming =
        futures_util::stream::unfold((track, vec![0u8; 2048]), |(track, mut buf)| async {
            let (packet, _) = track.read(&mut buf).await.ok()?;
            Some((packet, (track, buf)))
        });
    tokio::pin!(incoming);
    let mut order = PacketWindow::default();
    let mut depacketizer = H264Depacketizer::default();
    let mut decoder = sink.create_decoder();
    let mut window = ReceiveWindow::default();
    let mut since = Instant::now();

    while let Some((packet, missing)) = order.next(&mut incoming).await {
        let timestamp = packet.header.timestamp;
        window.packet(packet.payload.len(), missing);
        if missing != 0 {
            depacketizer.lost_packet(timestamp);
            requests.request(&peer, media_ssrc).await;
        }
        match depacketizer.push(&packet.payload, timestamp, packet.header.marker) {
            Ok(Some(data)) => {
                let start = Instant::now();
                if decode(&mut decoder, &data) {
                    window.decoded(start.elapsed());
                    if let Some(cb) = connected.take() {
                        reports.first_decode(Instant::now());
                        cb();
                    }
                } else {
                    // Recover after a display switch or lost reference frame
                    // even if this session has already displayed pictures.
                    requests.request(&peer, media_ssrc).await;
                }
            }
            Ok(None) => {}
            Err(_) => requests.request(&peer, media_ssrc).await,
        }
        let now = Instant::now();
        if now.duration_since(since) >= Duration::from_secs(1) {
            sink.update_stats(window.finish(&reports, now, now.duration_since(since)));
            since = now;
        }
    }
}

#[cfg(test)]
#[path = "../../../../../../tests/regression/screen/unit/po_client/server_access/screen/stream/webrtc/receive.rs"]
mod unit_tests;
