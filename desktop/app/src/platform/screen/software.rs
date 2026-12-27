//! OpenH264 exposes I420 samples. Desktop renderers consume BGRA.
//! Honor the sender's H.264 range and matrix before handing frames to GPUI.
use super::{FrameSlot, ScreenFrame};
use h264_reader::nal::{Nal, RefNal, sps::SeqParameterSet};
use openh264::{decoder::Decoder, formats::YUVSource};
use yuv::{YuvPlanarImage, YuvRange, YuvStandardMatrix, yuv420_to_bgra};

#[derive(Clone, Copy)]
struct Color {
    range: YuvRange,
    matrix: YuvStandardMatrix,
}

impl Color {
    // Older VideoToolbox senders omitted the video signal description.
    const UNTAGGED: Self = Self {
        range: YuvRange::Limited,
        matrix: YuvStandardMatrix::Bt709,
    };

    fn from_access_unit(bytes: &[u8]) -> Option<Self> {
        // The parameter sets precede slices. Bound the work independently
        // of the size of the encoded picture.
        for nal in openh264::nal_units(&bytes[..bytes.len().min(4096)]).take(16) {
            let raw = nal.strip_prefix(&[0, 0, 1])?;
            match *raw.first()? & 0x1f {
                1..=5 => break,
                7 => {}
                _ => continue,
            }
            let sps = SeqParameterSet::from_bits(RefNal::new(raw, &[], true).rbsp_bits()).ok()?;
            let Some(signal) = sps.vui_parameters.and_then(|v| v.video_signal_type) else {
                return Some(Self::UNTAGGED);
            };
            let range = if signal.video_full_range_flag {
                YuvRange::Full
            } else {
                YuvRange::Limited
            };
            let matrix = match signal.colour_description.map(|c| c.matrix_coefficients) {
                Some(1) => YuvStandardMatrix::Bt709,
                Some(9) => YuvStandardMatrix::Bt2020,
                Some(5 | 6) => YuvStandardMatrix::Bt601,
                _ if range == YuvRange::Full => YuvStandardMatrix::Bt601,
                _ => Self::UNTAGGED.matrix,
            };
            return Some(Self { range, matrix });
        }
        None
    }
}

pub(crate) struct CpuDecoder {
    slot: FrameSlot,
    decoder: Option<Decoder>,
    color: Color,
}

impl CpuDecoder {
    pub(super) fn new(slot: FrameSlot) -> Self {
        Self {
            slot,
            decoder: Decoder::new().ok(),
            color: Color::UNTAGGED,
        }
    }
}

impl po_client::server_access::screen::stream::H264Decoder for CpuDecoder {
    fn decode_annex_b(&mut self, data: &[u8]) -> bool {
        let Some(decoder) = self.decoder.as_mut() else {
            return false;
        };
        if let Some(color) = Color::from_access_unit(data) {
            self.color = color;
        }
        let Ok(Some(image)) = decoder.decode(data) else {
            return false;
        };
        let (width, height) = image.dimensions();
        let size = width.saturating_mul(height);
        if !(1..=33_554_432).contains(&size) {
            return false;
        }
        let (ys, us, vs) = image.strides();
        let source = YuvPlanarImage {
            width: width as u32,
            height: height as u32,
            y_plane: image.y(),
            y_stride: ys as u32,
            u_plane: image.u(),
            u_stride: us as u32,
            v_plane: image.v(),
            v_stride: vs as u32,
        };
        let mut bgra = vec![0; size * 4];
        if yuv420_to_bgra(
            &source,
            &mut bgra,
            source.width * 4,
            self.color.range,
            self.color.matrix,
        )
        .is_err()
        {
            return false;
        }
        self.slot.publish(ScreenFrame {
            width: source.width,
            height: source.height,
            bgra,
        });
        true
    }
}
