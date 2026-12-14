//! macOS `ImageIO` + `CoreGraphics` in-process static decoding, EXIF
//! orientation normalization, sRGB conversion, and Straight-BGRA rasterization.
use super::{
    DecodedFrame, DecodedImage, ImageInput, MAX_ANIMATION_FRAMES, MAX_DECODE_BYTES,
    clamp_decode_max_px, normalize_frame_delay_ms, unpremultiply_bgra,
};
use core_foundation_sys::{
    base::{CFGetTypeID, CFIndex, CFRelease, CFTypeRef, kCFAllocatorDefault},
    data::{CFDataCreate, CFDataRef},
    dictionary::{
        CFDictionaryCreate, CFDictionaryGetTypeID, CFDictionaryGetValue, CFDictionaryRef,
        kCFTypeDictionaryKeyCallBacks, kCFTypeDictionaryValueCallBacks,
    },
    number::{
        CFNumberCreate, CFNumberGetTypeID, CFNumberGetValue, CFNumberRef, kCFBooleanTrue,
        kCFNumberFloat64Type, kCFNumberSInt32Type,
    },
    string::CFStringRef,
    url::{CFURLCreateFromFileSystemRepresentation, CFURLRef},
};
use std::{ffi::c_void, os::unix::ffi::OsStrExt, path::Path, ptr};

pub(crate) type CGImageSourceRef = *const c_void;
pub(crate) type CGImageRef = *const c_void;
type CGColorSpaceRef = *const c_void;
type CGContextRef = *const c_void;

/// `kCGBitmapByteOrder32Little | kCGImageAlphaPremultipliedFirst` -> BGRA8888.
/// CoreGraphics requires premultiplied bitmap contexts; `rasterize_cgimage`
/// immediately unpremultiplies back to straight-alpha BGRA8888 for GPUI.
const BITMAP_INFO_BGRA_PREMUL: u32 = (2 << 12) | 2;
const INTERPOLATION_HIGH: i32 = 3;

#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct CgSize {
    pub(crate) width: f64,
    pub(crate) height: f64,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct CgRect {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

#[link(name = "ImageIO", kind = "framework")]
unsafe extern "C" {
    fn CGImageSourceCreateWithData(
        data: CFDataRef,
        options: CFDictionaryRef,
    ) -> CGImageSourceRef;
    fn CGImageSourceCreateWithURL(url: CFURLRef, options: CFDictionaryRef) -> CGImageSourceRef;
    fn CGImageSourceGetCount(isrc: CGImageSourceRef) -> usize;
    fn CGImageSourceCopyPropertiesAtIndex(
        isrc: CGImageSourceRef,
        index: usize,
        options: CFDictionaryRef,
    ) -> CFDictionaryRef;
    fn CGImageSourceCreateThumbnailAtIndex(
        isrc: CGImageSourceRef,
        index: usize,
        options: CFDictionaryRef,
    ) -> CGImageRef;

    static kCGImageSourceCreateThumbnailFromImageAlways: CFStringRef;
    static kCGImageSourceCreateThumbnailWithTransform: CFStringRef;
    static kCGImageSourceThumbnailMaxPixelSize: CFStringRef;
    static kCGImageSourceShouldCacheImmediately: CFStringRef;
    static kCGImagePropertyPixelWidth: CFStringRef;
    static kCGImagePropertyPixelHeight: CFStringRef;
    static kCGImagePropertyOrientation: CFStringRef;
    static kCGImagePropertyGIFDictionary: CFStringRef;
    static kCGImagePropertyGIFUnclampedDelayTime: CFStringRef;
    static kCGImagePropertyGIFDelayTime: CFStringRef;
    static kCGImagePropertyPNGDictionary: CFStringRef;
    static kCGImagePropertyAPNGUnclampedDelayTime: CFStringRef;
    static kCGImagePropertyAPNGDelayTime: CFStringRef;
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGImageGetWidth(image: CGImageRef) -> usize;
    fn CGImageGetHeight(image: CGImageRef) -> usize;
    fn CGColorSpaceCreateWithName(name: CFStringRef) -> CGColorSpaceRef;
    fn CGColorSpaceCreateDeviceRGB() -> CGColorSpaceRef;
    fn CGBitmapContextCreate(
        data: *mut c_void,
        width: usize,
        height: usize,
        bits_per_component: usize,
        bytes_per_row: usize,
        space: CGColorSpaceRef,
        bitmap_info: u32,
    ) -> CGContextRef;
    fn CGContextSetInterpolationQuality(c: CGContextRef, quality: i32);
    fn CGContextDrawImage(c: CGContextRef, rect: CgRect, image: CGImageRef);

    static kCGColorSpaceSRGB: CFStringRef;
}

pub(crate) struct CfOwned(pub(crate) CFTypeRef);
impl Drop for CfOwned {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: owned +1 CoreFoundation / CoreGraphics object.
            unsafe { CFRelease(self.0) };
        }
    }
}

pub(crate) fn cf_url_from_path(path: &Path) -> Option<CfOwned> {
    let bytes = path.as_os_str().as_bytes();
    if bytes.is_empty() {
        return None;
    }
    // SAFETY: valid POSIX path byte slice.
    let url = unsafe {
        CFURLCreateFromFileSystemRepresentation(
            kCFAllocatorDefault,
            bytes.as_ptr(),
            bytes.len() as CFIndex,
            0,
        )
    };
    (!url.is_null()).then(|| CfOwned(url.cast()))
}

fn create_source(input: ImageInput<'_>) -> Option<CfOwned> {
    match input {
        ImageInput::File(path) => {
            let url = cf_url_from_path(path)?;
            // SAFETY: `url` is a valid CFURLRef.
            let src = unsafe { CGImageSourceCreateWithURL(url.0.cast(), ptr::null()) };
            (!src.is_null()).then(|| CfOwned(src.cast()))
        }
        ImageInput::Bytes { bytes, .. } => {
            if bytes.is_empty() {
                return None;
            }
            // SAFETY: `bytes` is live for the duration of `CFDataCreate` (which copies it).
            let data = unsafe {
                CFDataCreate(kCFAllocatorDefault, bytes.as_ptr(), bytes.len() as CFIndex)
            };
            if data.is_null() {
                return None;
            }
            let data = CfOwned(data.cast());
            // SAFETY: `data` is a valid CFDataRef.
            let src = unsafe { CGImageSourceCreateWithData(data.0.cast(), ptr::null()) };
            (!src.is_null()).then(|| CfOwned(src.cast()))
        }
    }
}

unsafe fn dict_i32(dict: CFDictionaryRef, key: CFStringRef) -> Option<i32> {
    if dict.is_null() {
        return None;
    }
    // SAFETY: `dict` is a valid CFDictionaryRef.
    let val = unsafe { CFDictionaryGetValue(dict, key.cast()) };
    if val.is_null() || unsafe { CFGetTypeID(val) != CFNumberGetTypeID() } {
        return None;
    }
    let mut out: i32 = 0;
    // SAFETY: `val` is verified as CFNumber.
    let ok = unsafe {
        CFNumberGetValue(
            val as CFNumberRef,
            kCFNumberSInt32Type,
            (&mut out as *mut i32).cast(),
        )
    };
    ok.then_some(out)
}

unsafe fn dict_f64(dict: CFDictionaryRef, key: CFStringRef) -> Option<f64> {
    if dict.is_null() {
        return None;
    }
    // SAFETY: `dict` is a valid CFDictionaryRef.
    let val = unsafe { CFDictionaryGetValue(dict, key.cast()) };
    if val.is_null() || unsafe { CFGetTypeID(val) != CFNumberGetTypeID() } {
        return None;
    }
    let mut out: f64 = 0.0;
    // SAFETY: `val` is verified as CFNumber.
    let ok = unsafe {
        CFNumberGetValue(
            val as CFNumberRef,
            kCFNumberFloat64Type,
            (&mut out as *mut f64).cast(),
        )
    };
    ok.then_some(out)
}

fn oriented_dimensions_and_delay(src: CGImageSourceRef, index: usize) -> ((u32, u32), u32) {
    // SAFETY: `src` is a valid CGImageSourceRef.
    let props_raw = unsafe { CGImageSourceCopyPropertiesAtIndex(src, index, ptr::null()) };
    if props_raw.is_null() {
        return ((0, 0), 100);
    }
    let props = CfOwned(props_raw.cast());
    let dict: CFDictionaryRef = props.0.cast();
    // SAFETY: `dict` is a live CFDictionaryRef.
    unsafe {
        let w = dict_i32(dict, kCGImagePropertyPixelWidth)
            .unwrap_or(0)
            .max(0) as u32;
        let h = dict_i32(dict, kCGImagePropertyPixelHeight)
            .unwrap_or(0)
            .max(0) as u32;
        let orientation = dict_i32(dict, kCGImagePropertyOrientation).unwrap_or(1);
        let dims = if (5..=8).contains(&orientation) {
            (h, w)
        } else {
            (w, h)
        };

        let mut delay_sec = None;
        let gif_sub = CFDictionaryGetValue(dict, kCGImagePropertyGIFDictionary.cast());
        if !gif_sub.is_null() && CFGetTypeID(gif_sub) == CFDictionaryGetTypeID() {
            let sub: CFDictionaryRef = gif_sub.cast();
            delay_sec = dict_f64(sub, kCGImagePropertyGIFUnclampedDelayTime)
                .filter(|&d| d > 0.0)
                .or_else(|| dict_f64(sub, kCGImagePropertyGIFDelayTime).filter(|&d| d > 0.0));
        }
        if delay_sec.is_none() {
            let png_sub = CFDictionaryGetValue(dict, kCGImagePropertyPNGDictionary.cast());
            if !png_sub.is_null() && CFGetTypeID(png_sub) == CFDictionaryGetTypeID() {
                let sub: CFDictionaryRef = png_sub.cast();
                delay_sec = dict_f64(sub, kCGImagePropertyAPNGUnclampedDelayTime)
                    .filter(|&d| d > 0.0)
                    .or_else(|| {
                        dict_f64(sub, kCGImagePropertyAPNGDelayTime).filter(|&d| d > 0.0)
                    });
            }
        }
        let delay_ms = delay_sec
            .map(|s| normalize_frame_delay_ms((s * 1000.0).round() as u32))
            .unwrap_or(100);
        (dims, delay_ms)
    }
}

fn thumbnail_options(max_px: u32) -> Option<(CfOwned, CfOwned)> {
    let size = max_px.clamp(1, 8192) as i32;
    // SAFETY: stack i32 pointer valid for CFNumberCreate.
    let num = unsafe {
        CFNumberCreate(
            kCFAllocatorDefault,
            kCFNumberSInt32Type,
            (&size as *const i32).cast(),
        )
    };
    if num.is_null() {
        return None;
    }
    let num = CfOwned(num.cast());
    // SAFETY: ImageIO/CoreFoundation static keys and valid CF values.
    unsafe {
        let keys: [*const c_void; 4] = [
            kCGImageSourceCreateThumbnailFromImageAlways.cast(),
            kCGImageSourceCreateThumbnailWithTransform.cast(),
            kCGImageSourceShouldCacheImmediately.cast(),
            kCGImageSourceThumbnailMaxPixelSize.cast(),
        ];
        let values: [*const c_void; 4] = [
            kCFBooleanTrue.cast(),
            kCFBooleanTrue.cast(),
            kCFBooleanTrue.cast(),
            num.0,
        ];
        let dict = CFDictionaryCreate(
            kCFAllocatorDefault,
            keys.as_ptr(),
            values.as_ptr(),
            keys.len() as CFIndex,
            &kCFTypeDictionaryKeyCallBacks,
            &kCFTypeDictionaryValueCallBacks,
        );
        (!dict.is_null()).then(|| (num, CfOwned(dict.cast())))
    }
}

/// Rasterizes a `CGImageRef` in sRGB into a **straight-alpha BGRA8888**
/// [`DecodedFrame`].
pub(crate) fn rasterize_cgimage(image: CGImageRef, delay_ms: u32) -> Option<DecodedFrame> {
    if image.is_null() {
        return None;
    }
    // SAFETY: `image` is a valid CGImageRef.
    let width = unsafe { CGImageGetWidth(image) };
    let height = unsafe { CGImageGetHeight(image) };
    if width == 0 || height == 0 {
        return None;
    }
    let byte_len = width.checked_mul(height)?.checked_mul(4)?;
    if byte_len > MAX_DECODE_BYTES {
        return None;
    }
    let mut bgra = vec![0u8; byte_len];
    // SAFETY: CoreGraphics sRGB color space + BGRA premultiplied context over `bgra`.
    unsafe {
        let mut space = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
        if space.is_null() {
            space = CGColorSpaceCreateDeviceRGB();
        }
        if space.is_null() {
            return None;
        }
        let space = CfOwned(space.cast());
        let ctx = CGBitmapContextCreate(
            bgra.as_mut_ptr().cast(),
            width,
            height,
            8,
            width * 4,
            space.0.cast(),
            BITMAP_INFO_BGRA_PREMUL,
        );
        if ctx.is_null() {
            return None;
        }
        let ctx = CfOwned(ctx.cast());
        CGContextSetInterpolationQuality(ctx.0.cast(), INTERPOLATION_HIGH);
        CGContextDrawImage(
            ctx.0.cast(),
            CgRect {
                x: 0.0,
                y: 0.0,
                width: width as f64,
                height: height as f64,
            },
            image,
        );
    }
    unpremultiply_bgra(&mut bgra);
    Some(DecodedFrame {
        width: width as u32,
        height: height as u32,
        bgra,
        delay_ms,
    })
}

pub(crate) fn decode_imageio(
    input: ImageInput<'_>,
    target_max_px: u32,
) -> Result<DecodedImage, String> {
    let src = create_source(input).ok_or_else(|| "ImageIO rejected input".to_owned())?;
    // SAFETY: `src` is a valid CGImageSourceRef.
    let count = unsafe { CGImageSourceGetCount(src.0.cast()) };
    if count == 0 {
        return Err("image has no frames".into());
    }
    let ((mut nat_w, mut nat_h), first_delay) = oriented_dimensions_and_delay(src.0.cast(), 0);
    let max_px = clamp_decode_max_px(target_max_px, nat_w, nat_h);
    let (_num_guard, opts) =
        thumbnail_options(max_px).ok_or_else(|| "failed to build ImageIO options".to_owned())?;

    // Decode frame 0 first.
    // SAFETY: `src` and `opts` are valid CoreFoundation objects.
    let first_cg = unsafe { CGImageSourceCreateThumbnailAtIndex(src.0.cast(), 0, opts.0.cast()) };
    if first_cg.is_null() {
        return Err("ImageIO failed to decode thumbnail".into());
    }
    let first_cg = CfOwned(first_cg.cast());
    let first_frame = rasterize_cgimage(first_cg.0.cast(), first_delay)
        .ok_or_else(|| "failed to rasterize CGImage".to_owned())?;
    if nat_w == 0 || nat_h == 0 {
        nat_w = first_frame.width;
        nat_h = first_frame.height;
    }
    let decoded_max_px = first_frame.width.max(first_frame.height);
    let mut total_bytes = first_frame.byte_len();
    let mut frames = vec![first_frame];

    let max_frames = count.min(MAX_ANIMATION_FRAMES);
    for idx in 1..max_frames {
        let (_, delay) = oriented_dimensions_and_delay(src.0.cast(), idx);
        // SAFETY: `src` and `opts` are valid CoreFoundation objects.
        let cg = unsafe { CGImageSourceCreateThumbnailAtIndex(src.0.cast(), idx, opts.0.cast()) };
        if cg.is_null() {
            break;
        }
        let cg = CfOwned(cg.cast());
        let Some(frame) = rasterize_cgimage(cg.0.cast(), delay) else {
            break;
        };
        if total_bytes.saturating_add(frame.byte_len()) > MAX_DECODE_BYTES {
            break;
        }
        total_bytes += frame.byte_len();
        frames.push(frame);
    }

    Ok(DecodedImage {
        natural_width: nat_w,
        natural_height: nat_h,
        decoded_max_px,
        frames,
    })
}

pub(crate) fn transcode_to_png_in_process(path: &Path, max_px: u32) -> Result<Vec<u8>, String> {
    let decoded = decode_imageio(ImageInput::File(path), max_px)?;
    let frame = decoded
        .frames
        .into_iter()
        .next()
        .ok_or_else(|| "no frame decoded".to_owned())?;
    let mut rgba = frame.bgra;
    for px in rgba.chunks_exact_mut(4) {
        px.swap(0, 2);
    }
    let img = image::RgbaImage::from_raw(frame.width, frame.height, rgba)
        .ok_or_else(|| "invalid frame dimensions".to_owned())?;
    let mut cursor = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(img)
        .write_to(&mut cursor, image::ImageFormat::Png)
        .map_err(|e| e.to_string())?;
    Ok(cursor.into_inner())
}
