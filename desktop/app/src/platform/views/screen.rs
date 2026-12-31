//! Display surface abstraction decoupling GPU presentation and screenshot capture
//! from whether frames arrived as CPU BGRA8 buffers (accelerated RFB) or macOS
//! hardware VideoToolbox `CVPixelBuffer`s (WebRTC H.264 zero-copy Metal path).
#[cfg(target_os = "macos")]
use crate::platform::videotoolbox;

use crate::geometry::Rect;
use crate::platform::screen::trace::PaintSample;
use crate::platform::screen::{FramePayload, ScreenFrame};
#[cfg(target_os = "macos")]
use gpui::ContentMask;
use gpui::{App, Bounds, Canvas, Corners, Pixels, RenderImage, canvas, point, px, size};
use image::{Frame as ImageFrame, RgbaImage};
use std::sync::Arc;

impl PaintSample {
    /// A successful GPUI draw submission, not a claim about display scanout.
    fn painted(self, w: f32, h: f32, scale: f32, cx: &gpui::App) {
        if let Some(fields) = self.measure(std::time::Instant::now(), w, h, scale) {
            cx.background_executor()
                .spawn(async move {
                    crate::platform::diagnostics::info("screen.webrtc.sample", fields);
                })
                .detach();
        }
    }
}

/// A painted video surface ready for GPUI rendering and PNG snapshot capture.
#[derive(Clone)]
pub(crate) enum ScreenSurface {
    /// CPU-decoded BGRA8 GPU texture (accelerated RFB / software fallback).
    Cpu {
        image: Arc<RenderImage>,
        dims: (u32, u32),
    },
    /// Zero-copy macOS VideoToolbox IOSurface-backed NV12 `CVPixelBuffer`
    /// painted directly by GPUI's Metal YCbCr shader (`window.paint_surface`).
    #[cfg(target_os = "macos")]
    Hardware(videotoolbox::HardwarePixelBuffer),
}

impl ScreenSurface {
    pub fn from_payload(payload: FramePayload) -> Option<Self> {
        match payload {
            FramePayload::Cpu(frame) => Self::from_bgra_frame(frame),
            #[cfg(target_os = "macos")]
            FramePayload::Hardware(buf) => Some(Self::Hardware(buf)),
        }
    }

    pub fn from_bgra_frame(frame: ScreenFrame) -> Option<Self> {
        let dims = (frame.width, frame.height);
        let rgba = RgbaImage::from_raw(frame.width, frame.height, frame.bgra)?;
        Some(Self::Cpu {
            image: Arc::new(RenderImage::new(vec![ImageFrame::new(rgba)])),
            dims,
        })
    }

    pub fn dims(&self) -> (u32, u32) {
        match self {
            Self::Cpu { dims, .. } => *dims,
            #[cfg(target_os = "macos")]
            Self::Hardware(buf) => buf.dims(),
        }
    }

    /// Paints the whole surface centred inside the element's own bounds (the
    /// Header's Computer peek). It draws the frame already on the GPU: the
    /// session's texture or the decoder's IOSurface, never a copy.
    pub fn paint_contained(&self, radius: f32) -> Canvas<()> {
        let surface = self.clone();
        let dims = self.dims();
        canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                let Some(shown) = contain(bounds, dims) else {
                    return;
                };
                match &surface {
                    Self::Cpu { image, .. } => {
                        let corners = Corners::all(px(radius));
                        let _ = window.paint_image(bounds, shown, corners, image.clone(), 0, false);
                    }
                    #[cfg(target_os = "macos")]
                    Self::Hardware(buf) => window.paint_surface(shown, buf.pixel_buffer()),
                }
            },
        )
    }

    /// Fills the element: the middle of the picture, cut to its shape.
    /// `faded` leaves out the colour where the pixels are an image.
    pub fn paint_filling(&self, radius: f32, faded: bool) -> Canvas<()> {
        self.paint_zoomed(1., radius, faded)
    }

    /// Only the colours of the picture: a few pixels of it, far larger than
    /// the element so that its edge is never seen.
    pub fn paint_colours(&self, radius: f32) -> Option<Canvas<()>> {
        Some(self.still(5)?.paint_zoomed(1.8, radius, false))
    }

    fn paint_zoomed(&self, zoom: f32, radius: f32, faded: bool) -> Canvas<()> {
        let surface = self.clone();
        let dims = self.dims();
        canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                let Some(shown) = cover(bounds, dims) else {
                    return;
                };
                let shown = Bounds::centered_at(shown.center(), shown.size.map(|side| side * zoom));
                match &surface {
                    Self::Cpu { image, .. } => {
                        let corners = Corners::all(px(radius));
                        let _ = window.paint_image(bounds, shown, corners, image.clone(), 0, faded);
                    }
                    #[cfg(target_os = "macos")]
                    Self::Hardware(buf) => {
                        window.with_content_mask(Some(ContentMask { bounds }), |window| {
                            window.paint_surface(shown, buf.pixel_buffer());
                        });
                    }
                }
            },
        )
    }

    pub fn drop_gpu_resources(self, cx: &mut App) {
        match self {
            Self::Cpu { image, .. } => cx.drop_image(image, None),
            #[cfg(target_os = "macos")]
            Self::Hardware(_) => {}
        }
    }

    /// A small CPU copy, independent of the live texture and the decoder's
    /// buffer pool, for showing what a machine last looked like.
    pub fn still(&self, max_width: u32) -> Option<Self> {
        let (w, h, bgra) = match self {
            Self::Cpu {
                image,
                dims: (w, h),
            } => {
                let bytes = image.as_bytes(0)?;
                let expected = (*w as usize).saturating_mul(*h as usize).saturating_mul(4);
                if expected == 0 || bytes.len() < expected {
                    return None;
                }
                (*w, *h, bytes[..expected].to_vec())
            }
            #[cfg(target_os = "macos")]
            Self::Hardware(buf) => buf.pixels(true)?,
        };
        let frame = RgbaImage::from_raw(w, h, bgra)?;
        let scale = (max_width as f32 / w as f32).min(1.);
        let (sw, sh) = (
            ((w as f32 * scale) as u32).max(1),
            ((h as f32 * scale) as u32).max(1),
        );
        let small = image::imageops::thumbnail(&frame, sw, sh);
        Some(Self::Cpu {
            image: Arc::new(RenderImage::new(vec![ImageFrame::new(small)])),
            dims: (sw, sh),
        })
    }

    /// A picture `encode_png` wrote.
    pub fn from_png(bytes: &[u8]) -> Option<Self> {
        let mut rgba = image::load_from_memory_with_format(bytes, image::ImageFormat::Png)
            .ok()?
            .into_rgba8();
        for pixel in rgba.chunks_exact_mut(4) {
            pixel.swap(0, 2); // RGBA -> BGRA
        }
        let dims = rgba.dimensions();
        Some(Self::Cpu {
            image: Arc::new(RenderImage::new(vec![ImageFrame::new(rgba)])),
            dims,
        })
    }

    /// Encodes the current frame as standard RGBA PNG bytes for clipboard copy.
    pub fn encode_png(&self) -> Option<Vec<u8>> {
        let (w, h, rgba) = match self {
            Self::Cpu {
                image,
                dims: (w, h),
            } => {
                let bgra = image.as_bytes(0)?;
                let expected = (*w as usize).saturating_mul(*h as usize).saturating_mul(4);
                if expected == 0 || bgra.len() < expected {
                    return None;
                }
                let mut rgba = bgra[..expected].to_vec();
                for pixel in rgba.chunks_exact_mut(4) {
                    pixel.swap(0, 2); // BGRA -> RGBA
                    pixel[3] = 0xff;
                }
                (*w, *h, rgba)
            }
            #[cfg(target_os = "macos")]
            Self::Hardware(buf) => buf.pixels(false)?,
        };
        let img = RgbaImage::from_raw(w, h, rgba)?;
        let mut encoded = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgba8(img)
            .write_to(&mut encoded, image::ImageFormat::Png)
            .ok()?;
        Some(encoded.into_inner())
    }

    /// Paints the surface into `picture` (window coordinates) inside the element at `rect`.
    pub fn paint(
        &self,
        rect: Rect,
        picture: Rect,
        radius: f32,
        sample: Option<PaintSample>,
    ) -> Canvas<()> {
        let offset = point(px(picture.x - rect.x), px(picture.y - rect.y));
        let extent = size(px(picture.w), px(picture.h));
        match self {
            Self::Cpu { image, .. } => {
                let image = image.clone();
                canvas(
                    |_, _, _| {},
                    move |bounds, _, window, cx| {
                        let picture = Bounds {
                            origin: bounds.origin + offset,
                            size: extent,
                        };
                        if window
                            .paint_image(bounds, picture, Corners::all(px(radius)), image, 0, false)
                            .is_ok()
                            && let Some(sample) = sample
                        {
                            sample.painted(
                                f32::from(extent.width),
                                f32::from(extent.height),
                                window.scale_factor(),
                                cx,
                            );
                        }
                    },
                )
            }
            #[cfg(target_os = "macos")]
            Self::Hardware(buf) => {
                let pixel_buffer = buf.pixel_buffer();
                canvas(
                    |_, _, _| {},
                    move |bounds, _, window, cx| {
                        let picture = Bounds {
                            origin: bounds.origin + offset,
                            size: extent,
                        };
                        window.paint_surface(picture, pixel_buffer.clone());
                        if let Some(sample) = sample {
                            sample.painted(
                                f32::from(extent.width),
                                f32::from(extent.height),
                                window.scale_factor(),
                                cx,
                            );
                        }
                    },
                )
            }
        }
    }
}

/// `frame` shown whole inside `bounds`, centred.
pub(crate) fn contain(bounds: Bounds<Pixels>, frame: (u32, u32)) -> Option<Bounds<Pixels>> {
    fitted(bounds, frame, f32::min)
}

/// `frame` large enough to leave nothing of `bounds` empty, centred.
fn cover(bounds: Bounds<Pixels>, frame: (u32, u32)) -> Option<Bounds<Pixels>> {
    fitted(bounds, frame, f32::max)
}

fn fitted(
    bounds: Bounds<Pixels>,
    (fw, fh): (u32, u32),
    pick: fn(f32, f32) -> f32,
) -> Option<Bounds<Pixels>> {
    let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
    let (fw, fh) = (fw as f32, fh as f32);
    if fw <= 0. || fh <= 0. || w <= 0. || h <= 0. {
        return None;
    }
    let scale = pick(w / fw, h / fh);
    let size = size(px(fw * scale), px(fh * scale));
    Some(Bounds {
        origin: point(
            bounds.origin.x + (bounds.size.width - size.width) / 2.,
            bounds.origin.y + (bounds.size.height - size.height) / 2.,
        ),
        size,
    })
}

#[cfg(test)]
#[path = "../../../../../tests/regression/screen/unit/po_app/platform/views/screen.rs"]
mod unit_tests;
