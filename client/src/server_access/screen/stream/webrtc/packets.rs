//! In-order RTP delivery without waiting for the next frame. Retransmitted
//! or duplicate packets must not move the sequence backwards or trigger PLI.
use futures_util::{Stream, StreamExt};
use std::time::{Duration, Instant};
use webrtc::rtp::packet::Packet;

const REORDER_LIMIT: usize = 32;
const REORDER_DELAY: Duration = Duration::from_millis(20);

#[derive(Default)]
pub(super) struct PacketWindow {
    expected: Option<u16>,
    waiting: Vec<(Instant, Packet)>,
}

impl PacketWindow {
    fn insert(&mut self, packet: Packet, received: Instant) {
        let seq = packet.header.sequence_number;
        let expected = *self.expected.get_or_insert(seq);
        // Compare in the wrapping 16-bit sequence space. Once a packet has
        // been delivered or declared missing it cannot be applied twice.
        if seq.wrapping_sub(expected) < 0x8000
            && !self
                .waiting
                .iter()
                .any(|(_, p)| p.header.sequence_number == seq)
        {
            self.waiting.push((received, packet));
        }
    }

    fn deadline(&self) -> Option<Instant> {
        self.waiting
            .iter()
            .map(|(time, _)| *time)
            .min()
            .map(|time| time + REORDER_DELAY)
    }

    fn pop(&mut self, now: Instant) -> Option<(Packet, u16)> {
        let expected = self.expected?;
        let (index, missing) = self
            .waiting
            .iter()
            .enumerate()
            .map(|(i, (_, p))| (i, p.header.sequence_number.wrapping_sub(expected)))
            .min_by_key(|(_, gap)| *gap)?;
        if missing > 0 && self.waiting.len() < REORDER_LIMIT && self.deadline()? > now {
            return None;
        }
        let (_, packet) = self.waiting.swap_remove(index);
        self.expected = Some(packet.header.sequence_number.wrapping_add(1));
        Some((packet, missing))
    }

    pub(super) async fn next<S: Stream<Item = Packet> + Unpin>(
        &mut self,
        incoming: &mut S,
    ) -> Option<(Packet, u16)> {
        loop {
            if let Some(ready) = self.pop(Instant::now()) {
                return Some(ready);
            }
            // The pinned stream owns the in-flight TrackRemote read. A timer
            // expiring only drops StreamExt::next, never a half-completed read.
            let packet = if let Some(deadline) = self.deadline() {
                match tokio::time::timeout_at(deadline.into(), incoming.next()).await {
                    Ok(packet) => packet?,
                    Err(_) => continue,
                }
            } else {
                incoming.next().await?
            };
            self.insert(packet, Instant::now());
        }
    }
}

#[cfg(test)]
#[path = "../../../../../../tests/regression/screen/unit/po_client/server_access/screen/stream/webrtc/packets.rs"]
mod unit_tests;
