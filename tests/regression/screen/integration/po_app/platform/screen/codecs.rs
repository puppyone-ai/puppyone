//! Same pixels in both directions. No display permission, real user content,
//! network or input. This measures codecs, including their color conversions,
//! independently of capture, compositor, relay and rendering.
use super::*;
use po_client::server_access::screen::stream::H264Sink;
use puppyone_stream::encoder::{H264Encoder, I420Planes, OpenH264Encoder};

fn text_grid(width: usize, height: usize) -> Vec<u8> {
    let mut frame = vec![247; width * height * 4];
    // Alternating one and two pixel stems, horizontal strokes, and a margin.
    // Vary line lengths deterministically and scroll one row between samples.
    for (y, line) in frame.chunks_exact_mut(width * 4).enumerate() {
        let len = width * (6 + (y / 24 * 71) % 5) / 10;
        for x in (0..len).step_by(13) {
            let shade = if y % 24 == 5 || y % 24 == 11 { 46 } else { 247 };
            if (5..18).contains(&(y % 24)) {
                for i in x..(x + 9).min(len) {
                    let ink = if matches!(i - x, 0 | 7 | 8) {
                        46
                    } else {
                        shade
                    };
                    line[4 * i..4 * i + 3].fill(ink);
                }
            }
        }
        for alpha in line[3..].iter_mut().step_by(4) {
            *alpha = 255;
        }
    }
    frame
}

fn measure(
    name: &str,
    dims: (u32, u32),
    kbps: u32,
    slot: &FrameSlot,
    mut encode: impl FnMut(&[u8], bool) -> Vec<u8>,
    mut decode: impl H264Decoder,
) {
    let (w, h) = dims;
    let mut frame = text_grid(w as usize, h as usize);
    let count = std::env::var("PUPPYONE_CODEC_SAMPLES")
        .ok()
        .and_then(|n| n.parse::<usize>().ok())
        .unwrap_or(3)
        .clamp(3, 600);
    let mut enc = Vec::new();
    let mut dec = Vec::new();
    let mut bytes = 0;
    let mut squared_error = 0.0;
    let mut samples = 0;
    let mut first = 0;
    let mut skipped = 0;
    let mut skip_streak = 0;
    let mut longest_skip = 0;
    let mut first_bytes = 0;
    let mut next = Instant::now();
    for index in 0..=count + 60 {
        if index > count && !enc.is_empty() {
            break;
        }
        std::thread::sleep(next.saturating_duration_since(Instant::now()));
        let start = Instant::now();
        next = start + std::time::Duration::from_secs_f64(1. / 30.);
        let packet = encode(&frame, index == 0);
        let encode_us = start.elapsed().as_micros();
        if packet.is_empty() {
            assert_ne!(index, 0, "first key frame missing");
            skipped += 1;
            skip_streak += 1;
            longest_skip = longest_skip.max(skip_streak);
            frame.rotate_left(w as usize * 4);
            continue;
        }
        let begin = Instant::now();
        assert!(
            decode.decode_annex_b(&packet),
            "{name} {dims:?} frame {index}"
        );
        let decode_us = begin.elapsed().as_micros();
        skip_streak = 0;
        // Occasional CPU readback is for comparison only. Keep it out of
        // decoder timings and never ask the live zero-copy path to do this.
        let sample = enc.len().is_multiple_of(10);
        let (width, height, output) = match slot.take().expect("decoded frame") {
            FramePayload::Hardware(pixel) if sample => {
                pixel.pixels(true).expect("test-only pixel readback")
            }
            FramePayload::Hardware(pixel) => (pixel.dims().0, pixel.dims().1, Vec::new()),
            FramePayload::Cpu(image) => (image.width, image.height, image.bgra),
        };
        assert_eq!((width, height), dims);
        if sample {
            assert_eq!(frame.len(), output.len());
            for (&a, &b) in frame.iter().zip(output.iter()).step_by(4 * 173) {
                let d = f64::from(a) - f64::from(b);
                squared_error += d * d;
                samples += 1;
            }
        }
        if index == 0 {
            first = encode_us + decode_us;
            first_bytes = packet.len();
        } else {
            enc.push(encode_us);
            dec.push(decode_us);
            bytes += packet.len();
        }
        frame.rotate_left(w as usize * 4);
    }
    let psnr = if samples > 0 && squared_error > 0. {
        Some((100. * (255_f64.powi(2) * f64::from(samples) / squared_error).log10()).round() / 10.)
    } else {
        None
    };
    let count = enc.len();
    assert!(count > 0, "no decodable follow-up frames");
    enc.sort_unstable();
    dec.sort_unstable();
    eprintln!(
        "codec-sample {}",
        serde_json::json!({
            "encoder_decoder":name, "width":w, "height":h, "target_kbps":kbps, "frames":count, "skipped":skipped,
            "first_bytes":first_bytes,"max_consecutive_skips":longest_skip,
            "first_pair_us":first, "p50_encode_us":enc[count/2], "p50_decode_us":dec[count/2],
            "p95_encode_us":enc[(count*95).div_ceil(100)-1], "p95_decode_us":dec[(count*95).div_ceil(100)-1],
            "mean_followup_bytes":bytes/count, "sampled_gray_psnr_db":psnr,
        })
    );
}

#[test]
fn screen_codecs_keep_the_same_dimensions_in_both_directions() {
    let mut profiles = vec![(1920, 1246, 4000), (2560, 1662, 4000), (2560, 1662, 8000)];
    if std::env::var_os("PUPPYONE_CODEC_SAMPLES").is_some() {
        profiles.push((1920, 1246, 1000));
    }
    for (w, h, kbps) in profiles {
        let (slot, _wake) = FrameSlot::pair();
        let mut native = H264Encoder::open(w, h, 30, kbps).unwrap();
        measure(
            "VideoToolbox-OpenH264",
            (w, h),
            kbps,
            &slot,
            |frame, key| native.encode_bgra(frame, w, h, key, false).unwrap(),
            CpuDecoder::new(slot.clone()),
        );
        drop(native);
        let mut software = OpenH264Encoder::open(30, kbps).unwrap();
        let mut planes = I420Planes::new(w, h);
        measure(
            "OpenH264-VideoToolbox",
            (w, h),
            kbps,
            &slot,
            |frame, key| {
                planes.fill_from_bgra(frame, w, h).unwrap();
                software.encode(&planes, key).unwrap()
            },
            slot.create_decoder(),
        );
    }
}
