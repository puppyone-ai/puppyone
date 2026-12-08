//! Windows Imaging Component (WIC) in-process native raster decoder.
//!
//! Unlocks Windows system-installed codecs (HEIC/HEIF, AVIF, TIFF, WebP, ICO,
//! BMP, PNG, JPEG, RAW) with in-process `IWICBitmapScaler` downscaling directly
//! into GPUI's Straight-Alpha BGRA8888 layout (`GUID_WICPixelFormat32bppBGRA`).
use super::{DecodeError, DecodedFrame, DecodedImage, ImageInput, MAX_DECODE_BYTES, clamp_decode_max_px};
use std::{os::windows::ffi::OsStrExt, path::Path};
use windows::{
    Win32::{
        Foundation::GENERIC_READ,
        Graphics::Imaging::{
            CLSID_WICImagingFactory, GUID_WICPixelFormat32bppBGRA, IWICBitmapDecoder,
            IWICBitmapSource, IWICImagingFactory, WICBitmapDitherTypeNone,
            WICBitmapInterpolationModeFant, WICBitmapPaletteTypeCustom,
            WICDecodeMetadataCacheOnDemand,
        },
        System::Com::{CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize},
    },
    core::{Interface as _, PCWSTR},
};

struct ComGuard(bool);

impl ComGuard {
    fn init_sta() -> Self {
        // SAFETY: standard COM apartment initialization; paired with `CoUninitialize`
        // only when `CoInitializeEx` returns S_OK or S_FALSE (`is_ok()`).
        let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        Self(hr.is_ok())
    }
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: balances the successful `CoInitializeEx` on this thread.
            unsafe { CoUninitialize() };
        }
    }
}

fn create_factory() -> Result<IWICImagingFactory, DecodeError> {
    // SAFETY: creates the standard in-process Windows Imaging Component factory.
    unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER) }
        .map_err(|e| DecodeError::Failed(format!("WIC factory unavailable: {e}")))
}

fn open_decoder(
    factory: &IWICImagingFactory,
    input: ImageInput<'_>,
) -> Result<IWICBitmapDecoder, DecodeError> {
    match input {
        ImageInput::File(path) => {
            let wide: Vec<u16> = path
                .as_os_str()
                .encode_wide()
                .chain(std::iter::once(0))
                .collect();
            // SAFETY: `wide` is NUL-terminated UTF-16 kept alive across the call.
            unsafe {
                factory.CreateDecoderFromFilename(
                    PCWSTR(wide.as_ptr()),
                    None,
                    GENERIC_READ,
                    WICDecodeMetadataCacheOnDemand,
                )
            }
            .map_err(|e| DecodeError::Failed(format!("WIC file decode failed: {e}")))
        }
        ImageInput::Bytes { bytes, .. } => {
            // SAFETY: `bytes` stays valid for the lifetime of `decoder` (created and
            // consumed synchronously before `decode_wic` returns).
            unsafe {
                let stream = factory
                    .CreateStream()
                    .map_err(|e| DecodeError::Failed(format!("WIC stream failed: {e}")))?;
                stream
                    .InitializeFromMemory(bytes)
                    .map_err(|e| DecodeError::Failed(format!("WIC stream init failed: {e}")))?;
                factory
                    .CreateDecoderFromStream(
                        &stream,
                        std::ptr::null(),
                        WICDecodeMetadataCacheOnDemand,
                    )
                    .map_err(|e| DecodeError::Failed(format!("WIC memory decode failed: {e}")))
            }
        }
    }
}

/// Decodes frame 0 of `input` via Windows Imaging Component directly into
/// Straight-Alpha BGRA8888, downscaling in-process to `target_max_px`.
pub(crate) fn decode_wic(
    input: ImageInput<'_>,
    target_max_px: u32,
) -> Result<DecodedImage, DecodeError> {
    let _com = ComGuard::init_sta();
    let factory = create_factory()?;
    let decoder = open_decoder(&factory, input)?;

    // SAFETY: COM calls against valid `decoder` / `frame` / `scaler` / `converter` objects.
    unsafe {
        let frame = decoder
            .GetFrame(0)
            .map_err(|e| DecodeError::Failed(format!("WIC frame 0 failed: {e}")))?;
        let (mut nw, mut nh) = (0u32, 0u32);
        frame
            .GetSize(&mut nw, &mut nh)
            .map_err(|e| DecodeError::Failed(format!("WIC GetSize failed: {e}")))?;
        if nw == 0 || nh == 0 {
            return Err(DecodeError::Failed("WIC reported zero-sized image".into()));
        }

        let cap = clamp_decode_max_px(target_max_px, nw, nh);
        let max_dim = nw.max(nh);
        let (tw, th) = if max_dim > cap {
            let scale = (cap as f64) / (max_dim as f64);
            (
                ((nw as f64) * scale).round().max(1.0) as u32,
                ((nh as f64) * scale).round().max(1.0) as u32,
            )
        } else {
            (nw, nh)
        };

        let stride = tw
            .checked_mul(4)
            .ok_or_else(|| DecodeError::Failed("WIC stride overflow".into()))?;
        let total = (stride as usize)
            .checked_mul(th as usize)
            .ok_or_else(|| DecodeError::Failed("WIC buffer overflow".into()))?;
        if total > MAX_DECODE_BYTES {
            return Err(DecodeError::BudgetExceeded {
                size: total as u64,
                limit: MAX_DECODE_BYTES as u64,
            });
        }

        let source: IWICBitmapSource = if tw != nw || th != nh {
            let scaler = factory
                .CreateBitmapScaler()
                .map_err(|e| DecodeError::Failed(format!("WIC scaler failed: {e}")))?;
            scaler
                .Initialize(&frame, tw, th, WICBitmapInterpolationModeFant)
                .map_err(|e| DecodeError::Failed(format!("WIC scaler init failed: {e}")))?;
            scaler
                .cast()
                .map_err(|e| DecodeError::Failed(format!("WIC scaler cast failed: {e}")))?
        } else {
            frame
                .cast()
                .map_err(|e| DecodeError::Failed(format!("WIC frame cast failed: {e}")))?
        };

        let converter = factory
            .CreateFormatConverter()
            .map_err(|e| DecodeError::Failed(format!("WIC format converter failed: {e}")))?;
        converter
            .Initialize(
                &source,
                &GUID_WICPixelFormat32bppBGRA,
                WICBitmapDitherTypeNone,
                None,
                0.0,
                WICBitmapPaletteTypeCustom,
            )
            .map_err(|e| DecodeError::Failed(format!("WIC format convert init failed: {e}")))?;

        let mut bgra = vec![0u8; total];
        converter
            .CopyPixels(std::ptr::null(), stride, &mut bgra)
            .map_err(|e| DecodeError::Failed(format!("WIC CopyPixels failed: {e}")))?;

        Ok(DecodedImage {
            natural_width: nw,
            natural_height: nh,
            decoded_max_px: tw.max(th),
            frames: vec![DecodedFrame {
                width: tw,
                height: th,
                bgra,
                delay_ms: 100,
            }],
        })
    }
}

/// Transcodes `path` into PNG bytes in-process via WIC (supporting Windows
/// native HEIC/AVIF/TIFF/WebP codecs).
pub(crate) fn transcode_to_png_in_process(path: &Path, max_px: u32) -> Result<Vec<u8>, String> {
    let decoded = decode_wic(ImageInput::File(path), max_px).map_err(|e| e.to_string())?;
    let frame = decoded
        .frames
        .into_iter()
        .next()
        .ok_or_else(|| "WIC produced no frames".to_owned())?;
    let mut rgba = frame.bgra;
    for px in rgba.chunks_exact_mut(4) {
        px.swap(0, 2);
    }
    let img = image::RgbaImage::from_raw(frame.width, frame.height, rgba)
        .ok_or_else(|| "WIC frame dimensions mismatch".to_owned())?;
    let mut out = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(img)
        .write_to(&mut out, image::ImageFormat::Png)
        .map_err(|e| format!("PNG encoding failed: {e}"))?;
    Ok(out.into_inner())
}

#[cfg(test)]
mod integration_tests {
    use super::*;

    fn sample_png_bytes(width: u32, height: u32, rgba: [u8; 4]) -> Vec<u8> {
        let mut img = image::RgbaImage::new(width, height);
        for p in img.pixels_mut() {
            *p = image::Rgba(rgba);
        }
        let mut out = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgba8(img)
            .write_to(&mut out, image::ImageFormat::Png)
            .unwrap();
        out.into_inner()
    }

    #[test]
    fn wic_decodes_straight_bgra_from_bytes_and_scales_file_down() {
        // Straight-alpha pixel: R=200, G=100, B=50, A=128 -> BGRA = [50, 100, 200, 128]
        let png = sample_png_bytes(16, 8, [200, 100, 50, 128]);
        let decoded = decode_wic(
            ImageInput::Bytes {
                mime: Some("image/png"),
                bytes: &png,
            },
            128,
        )
        .expect("WIC byte decode");
        assert_eq!((decoded.natural_width, decoded.natural_height), (16, 8));
        assert_eq!(decoded.frames.len(), 1);
        let frame = &decoded.frames[0];
        assert_eq!((frame.width, frame.height), (16, 8));
        assert_eq!(&frame.bgra[..4], &[50, 100, 200, 128]);

        // Downscaling a larger file preserves aspect ratio and transcodes to PNG.
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("wide.png");
        std::fs::write(&file, sample_png_bytes(400, 200, [10, 20, 30, 255])).unwrap();
        let scaled = decode_wic(ImageInput::File(&file), 100).expect("WIC scaled decode");
        assert_eq!((scaled.natural_width, scaled.natural_height), (400, 200));
        assert_eq!((scaled.frames[0].width, scaled.frames[0].height), (100, 50));

        let transcoded = transcode_to_png_in_process(&file, 100).expect("WIC to_png");
        assert!(transcoded.starts_with(b"\x89PNG\r\n\x1a\n"));

        // Corrupt bytes fail cleanly.
        assert!(
            decode_wic(
                ImageInput::Bytes {
                    mime: None,
                    bytes: b"not an image",
                },
                64
            )
            .is_err()
        );
    }
}
