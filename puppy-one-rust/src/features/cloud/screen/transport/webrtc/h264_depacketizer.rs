//! RFC 6184 RTP H.264 depacketizer (Single NAL, STAP-A, FU-A) assembling
//! complete Annex-B access units ready for macOS VideoToolbox decoding.

const ANNEX_B_START: [u8; 4] = [0, 0, 0, 1];

#[derive(Default)]
pub(super) struct H264Depacketizer {
    access_unit: Vec<u8>,
    fu_buf: Vec<u8>,
    in_fu: bool,
    last_timestamp: Option<u32>,
}

impl H264Depacketizer {
    /// Feeds one RTP packet payload (`timestamp` + `marker` bit).
    /// Returns a complete Annex-B access unit once the frame ends (`marker == true`).
    pub fn push(&mut self, payload: &[u8], timestamp: u32, marker: bool) -> Option<Vec<u8>> {
        if payload.is_empty() {
            return None;
        }
        // If a new RTP timestamp begins before a marker arrived (lost tail packet),
        // flush any incomplete fragment so the next access unit starts cleanly.
        if let Some(prev_ts) = self.last_timestamp
            && prev_ts != timestamp
        {
            self.access_unit.clear();
            self.fu_buf.clear();
            self.in_fu = false;
        }
        self.last_timestamp = Some(timestamp);

        let nal_type = payload[0] & 0x1f;
        match nal_type {
            // Single NAL unit packet (1..=23).
            1..=23 => {
                self.in_fu = false;
                self.fu_buf.clear();
                self.access_unit.extend_from_slice(&ANNEX_B_START);
                self.access_unit.extend_from_slice(payload);
            }
            // STAP-A (24): Single-Time Aggregation Packet containing 1+ length-prefixed NALUs.
            24 => {
                self.in_fu = false;
                self.fu_buf.clear();
                let mut offset = 1;
                while offset + 2 <= payload.len() {
                    let size = u16::from_be_bytes([payload[offset], payload[offset + 1]]) as usize;
                    offset += 2;
                    if size == 0 || offset + size > payload.len() {
                        break;
                    }
                    self.access_unit.extend_from_slice(&ANNEX_B_START);
                    self.access_unit
                        .extend_from_slice(&payload[offset..offset + size]);
                    offset += size;
                }
            }
            // FU-A (28): Fragmentation Unit spanning multiple RTP packets.
            28 => {
                if payload.len() < 2 {
                    return None;
                }
                let fu_indicator = payload[0];
                let fu_header = payload[1];
                let start = (fu_header & 0x80) != 0;
                let end = (fu_header & 0x40) != 0;
                let orig_nal_header = (fu_indicator & 0xe0) | (fu_header & 0x1f);

                if start {
                    self.fu_buf.clear();
                    self.fu_buf.extend_from_slice(&ANNEX_B_START);
                    self.fu_buf.push(orig_nal_header);
                    self.fu_buf.extend_from_slice(&payload[2..]);
                    self.in_fu = true;
                } else if self.in_fu {
                    self.fu_buf.extend_from_slice(&payload[2..]);
                }

                if end && self.in_fu {
                    self.access_unit.extend_from_slice(&self.fu_buf);
                    self.fu_buf.clear();
                    self.in_fu = false;
                }
            }
            _ => {}
        }

        if marker && !self.access_unit.is_empty() {
            Some(std::mem::take(&mut self.access_unit))
        } else {
            None
        }
    }
}

#[cfg(test)]
mod unit_tests {
    use super::*;

    #[test]
    fn reassembles_stap_a_and_fu_a_into_annex_b_access_unit() {
        let mut depkt = H264Depacketizer::default();

        // STAP-A carrying SPS + PPS with marker=false.
        let mut stap = vec![24u8];
        stap.extend_from_slice(&3u16.to_be_bytes());
        stap.extend_from_slice(&[0x67, 0x42, 0xe0]);
        stap.extend_from_slice(&2u16.to_be_bytes());
        stap.extend_from_slice(&[0x68, 0xce]);
        assert!(depkt.push(&stap, 9000, false).is_none());

        // FU-A fragmented IDR (nal_header = 0x65: NRI=0x60, type=5).
        let fu_start = [0x60 | 28, 0x80 | 5, 0xaa, 0xbb];
        let fu_end = [0x60 | 28, 0x40 | 5, 0xcc, 0xdd];
        assert!(depkt.push(&fu_start, 9000, false).is_none());
        let au = depkt.push(&fu_end, 9000, true).unwrap();

        assert_eq!(
            au,
            vec![
                0, 0, 0, 1, 0x67, 0x42, 0xe0,
                0, 0, 0, 1, 0x68, 0xce,
                0, 0, 0, 1, 0x65, 0xaa, 0xbb, 0xcc, 0xdd,
            ]
        );
    }
}
