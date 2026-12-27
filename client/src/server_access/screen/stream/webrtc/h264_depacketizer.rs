//! RFC 6184 single NAL, STAP-A and FU-A to one bounded Annex-B access
//! unit. Missing fragments must never be handed to a platform decoder.
const START: &[u8] = &[0, 0, 0, 1];
const MAX_UNIT: usize = 16 * 1024 * 1024;

#[derive(Debug)]
pub(super) struct Damaged;

#[derive(Default)]
pub(super) struct H264Depacketizer {
    data: Vec<u8>,
    fragment: Option<u8>,
    timestamp: Option<u32>,
    discard: bool,
}

impl H264Depacketizer {
    fn reset(&mut self) {
        self.data.clear();
        self.fragment = None;
        self.discard = false;
    }

    pub(super) fn lost_packet(&mut self, timestamp: u32) {
        // A gap between two fragments invalidates the entire picture. A new
        // timestamp may already be an intact recovery keyframe.
        self.reset();
        self.discard = self.timestamp == Some(timestamp);
    }

    pub(super) fn push(
        &mut self,
        payload: &[u8],
        timestamp: u32,
        marker: bool,
    ) -> Result<Option<Vec<u8>>, Damaged> {
        if self.timestamp != Some(timestamp) {
            self.reset();
            self.timestamp = Some(timestamp);
        }
        if self.discard {
            return Ok(None);
        }
        if self.append(payload).is_err() || (marker && self.fragment.is_some()) {
            self.reset();
            self.discard = true;
            return Err(Damaged);
        }
        Ok(marker.then(|| std::mem::take(&mut self.data)))
    }

    fn extend(&mut self, bytes: &[u8]) -> Result<(), Damaged> {
        if bytes.len() > MAX_UNIT - self.data.len() {
            return Err(Damaged);
        }
        self.data.extend_from_slice(bytes);
        Ok(())
    }

    fn nal(&mut self, data: &[u8]) -> Result<(), Damaged> {
        if !matches!(data.first(), Some(header) if header & 0x80 == 0 && (1..=23).contains(&(header & 0x1f)))
        {
            return Err(Damaged);
        }
        self.extend(START)?;
        self.extend(data)
    }

    fn append(&mut self, payload: &[u8]) -> Result<(), Damaged> {
        let (&header, rest) = payload.split_first().ok_or(Damaged)?;
        if header & 0x80 != 0 {
            return Err(Damaged);
        }
        match header & 0x1f {
            1..=23 if self.fragment.is_none() => self.nal(payload),
            24 if self.fragment.is_none() && !rest.is_empty() => {
                let mut bytes = rest;
                while !bytes.is_empty() {
                    let (len, remaining) = bytes.split_at_checked(2).ok_or(Damaged)?;
                    let size = u16::from_be_bytes([len[0], len[1]]) as usize;
                    let (nal, remaining) = remaining.split_at_checked(size).ok_or(Damaged)?;
                    self.nal(nal)?;
                    bytes = remaining;
                }
                Ok(())
            }
            28 => {
                let (&flags, fragment) = rest.split_first().ok_or(Damaged)?;
                let start = flags & 0x80 != 0;
                let end = flags & 0x40 != 0;
                let nal = (header & 0xe0) | (flags & 0x1f);
                if start && !end && self.fragment.is_none() {
                    self.nal(&[nal])?;
                    self.fragment = Some(nal);
                } else if start || self.fragment != Some(nal) {
                    return Err(Damaged);
                }
                if end {
                    self.fragment = None;
                }
                self.extend(fragment)
            }
            _ => Err(Damaged),
        }
    }
}

#[cfg(test)]
#[path = "../../../../../../tests/regression/screen/unit/po_client/server_access/screen/stream/webrtc/h264_depacketizer.rs"]
mod unit_tests;
