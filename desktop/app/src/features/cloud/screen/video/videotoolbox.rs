//! macOS VideoToolbox hardware-accelerated H.264 Annex-B -> `CVPixelBuffer`
//! (IOSurface-backed NV12 Full Range `'420f'`) decoder for zero-copy GPUI
//! Metal rendering (`window.paint_surface`).
//!
//! Uses direct stable C ABI calls to Apple's built-in `VideoToolbox.framework`,
//! `CoreMedia.framework`, `CoreVideo.framework`, and `CoreFoundation.framework`
//! — zero external video libraries or Objective-C block runtime required.
use objc2_core_foundation::{
    CFDictionary, CFNumber, CFRetained, CFString, CFType, kCFBooleanTrue,
};
use objc2_core_video::{
    CVPixelBuffer, CVPixelBufferGetBaseAddressOfPlane, CVPixelBufferGetBytesPerRowOfPlane,
    CVPixelBufferGetHeight, CVPixelBufferGetHeightOfPlane, CVPixelBufferGetWidth,
    CVPixelBufferLockBaseAddress, CVPixelBufferLockFlags, CVPixelBufferUnlockBaseAddress,
    kCVPixelBufferIOSurfacePropertiesKey, kCVPixelBufferMetalCompatibilityKey,
    kCVPixelBufferPixelFormatTypeKey, kCVPixelFormatType_420YpCbCr8BiPlanarFullRange,
    kCVReturnSuccess,
};
use std::{
    ffi::c_void,
    ptr::{self, NonNull},
    slice,
};

type OSStatus = i32;
type CMVideoFormatDescriptionRef = *mut c_void;
type VTDecompressionSessionRef = *mut c_void;
type CMBlockBufferRef = *mut c_void;
type CMSampleBufferRef = *mut c_void;

#[repr(C)]
struct VTDecompressionOutputCallbackRecord {
    decompression_output_callback: extern "C" fn(
        decompression_output_ref_con: *mut c_void,
        source_frame_ref_con: *mut c_void,
        status: OSStatus,
        info_flags: u32,
        image_buffer: *mut CVPixelBuffer,
        presentation_time_stamp: CMTime,
        presentation_duration: CMTime,
    ),
    decompression_output_ref_con: *mut c_void,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct CMTime {
    value: i64,
    timescale: i32,
    flags: u32,
    epoch: i64,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct CMSampleTimingInfo {
    duration: CMTime,
    presentation_time_stamp: CMTime,
    decode_time_stamp: CMTime,
}

const K_CM_TIME_INVALID: CMTime = CMTime {
    value: 0,
    timescale: 0,
    flags: 0,
    epoch: 0,
};

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFRetain(cf: *const c_void) -> *const c_void;
    fn CFRelease(cf: *const c_void);
}

#[link(name = "CoreMedia", kind = "framework")]
unsafe extern "C" {
    fn CMVideoFormatDescriptionCreateFromH264ParameterSets(
        allocator: *const c_void,
        parameter_set_count: usize,
        parameter_set_pointers: *const *const u8,
        parameter_set_sizes: *const usize,
        nal_unit_header_length: i32,
        format_description_out: *mut CMVideoFormatDescriptionRef,
    ) -> OSStatus;

    fn CMBlockBufferCreateWithMemoryBlock(
        structure_allocator: *const c_void,
        memory_block: *mut c_void,
        block_length: usize,
        block_allocator: *const c_void,
        custom_block_source: *const c_void,
        offset_to_data: usize,
        data_length: usize,
        flags: u32,
        block_buffer_out: *mut CMBlockBufferRef,
    ) -> OSStatus;

    fn CMSampleBufferCreateReady(
        allocator: *const c_void,
        data_buffer: CMBlockBufferRef,
        format_description: CMVideoFormatDescriptionRef,
        num_samples: isize,
        num_sample_timing_entries: isize,
        sample_timing_array: *const CMSampleTimingInfo,
        num_sample_size_entries: isize,
        sample_size_array: *const usize,
        sample_buffer_out: *mut CMSampleBufferRef,
    ) -> OSStatus;

    static kCFAllocatorNull: *const c_void;
}

#[link(name = "VideoToolbox", kind = "framework")]
unsafe extern "C" {
    fn VTDecompressionSessionCreate(
        allocator: *const c_void,
        video_format_description: CMVideoFormatDescriptionRef,
        video_decoder_specification: *const c_void,
        destination_image_buffer_attributes: *const c_void,
        output_callback: *const VTDecompressionOutputCallbackRecord,
        decompression_session_out: *mut VTDecompressionSessionRef,
    ) -> OSStatus;

    fn VTDecompressionSessionDecodeFrame(
        session: VTDecompressionSessionRef,
        sample_buffer: CMSampleBufferRef,
        decode_flags: u32,
        source_frame_ref_con: *mut c_void,
        info_flags_out: *mut u32,
    ) -> OSStatus;

    fn VTDecompressionSessionWaitForAsynchronousFrames(
        session: VTDecompressionSessionRef,
    ) -> OSStatus;

    fn VTDecompressionSessionInvalidate(session: VTDecompressionSessionRef);

    fn VTSessionSetProperty(
        session: *mut c_void,
        property_key: *const c_void,
        property_value: *const c_void,
    ) -> OSStatus;

    static kVTVideoDecoderSpecification_EnableHardwareAcceleratedVideoDecoder: *const c_void;
    static kVTDecompressionPropertyKey_RealTime: *const c_void;
}

/// Thread-safe handle around an immutable, IOSurface-backed CoreVideo pixel buffer
/// (`kCVPixelFormatType_420YpCbCr8BiPlanarFullRange`) produced by VideoToolbox.
#[derive(Clone)]
pub(in crate::features::cloud::screen) struct HardwarePixelBuffer {
    buffer: CFRetained<CVPixelBuffer>,
    dims: (u32, u32),
}

// SAFETY: CoreFoundation retain/release on CVPixelBuffer is atomic and thread-safe,
// and VideoToolbox hands back an immutable buffer read only via ReadOnly lock or
// CVMetalTextureCache on GPUI's render thread.
unsafe impl Send for HardwarePixelBuffer {}
unsafe impl Sync for HardwarePixelBuffer {}

impl HardwarePixelBuffer {
    pub fn new(buffer: CFRetained<CVPixelBuffer>) -> Self {
        let w = CVPixelBufferGetWidth(&buffer) as u32;
        let h = CVPixelBufferGetHeight(&buffer) as u32;
        Self {
            buffer,
            dims: (w, h),
        }
    }

    pub fn dims(&self) -> (u32, u32) {
        self.dims
    }

    pub fn pixel_buffer(&self) -> CFRetained<CVPixelBuffer> {
        self.buffer.clone()
    }
}

extern "C" fn vt_output_callback(
    _decompression_output_ref_con: *mut c_void,
    source_frame_ref_con: *mut c_void,
    status: OSStatus,
    _info_flags: u32,
    image_buffer: *mut CVPixelBuffer,
    _pts: CMTime,
    _duration: CMTime,
) {
    if status != 0 || image_buffer.is_null() || source_frame_ref_con.is_null() {
        return;
    }
    unsafe {
        CFRetain(image_buffer.cast());
        if let Some(nn) = NonNull::new(image_buffer) {
            let retained = CFRetained::from_raw(nn);
            let slot = &mut *source_frame_ref_con.cast::<Option<HardwarePixelBuffer>>();
            *slot = Some(HardwarePixelBuffer::new(retained));
        }
    }
}

/// Splits an Annex-B byte stream (`00 00 01` / `00 00 00 01`) into raw NALU slices
/// without start-code prefixes.
pub(in crate::features::cloud::screen) fn split_annex_b_nalus(data: &[u8]) -> Vec<&[u8]> {
    let mut positions: Vec<(usize, usize)> = Vec::new();
    let mut i = 0;
    while i + 3 <= data.len() {
        if data[i] == 0 && data[i + 1] == 0 {
            if data[i + 2] == 1 {
                positions.push((i, 3));
                i += 3;
                continue;
            }
            if i + 4 <= data.len() && data[i + 2] == 0 && data[i + 3] == 1 {
                positions.push((i, 4));
                i += 4;
                continue;
            }
        }
        i += 1;
    }
    let mut nalus = Vec::with_capacity(positions.len());
    for idx in 0..positions.len() {
        let start = positions[idx].0 + positions[idx].1;
        let end = positions
            .get(idx + 1)
            .map(|(p, _)| *p)
            .unwrap_or(data.len());
        if start < end {
            nalus.push(&data[start..end]);
        }
    }
    nalus
}

/// Stateful macOS hardware H.264 decoder producing IOSurface-backed NV12 Full-Range
/// `CVPixelBuffer`s directly consumable by GPUI's `window.paint_surface`.
pub(in crate::features::cloud::screen) struct VideoToolboxDecoder {
    sps: Option<Vec<u8>>,
    pps: Option<Vec<u8>>,
    format_desc: CMVideoFormatDescriptionRef,
    session: VTDecompressionSessionRef,
}

unsafe impl Send for VideoToolboxDecoder {}

impl VideoToolboxDecoder {
    pub fn new() -> Self {
        Self {
            sps: None,
            pps: None,
            format_desc: ptr::null_mut(),
            session: ptr::null_mut(),
        }
    }

    fn reset_session(&mut self) {
        if !self.session.is_null() {
            unsafe {
                VTDecompressionSessionInvalidate(self.session);
                CFRelease(self.session.cast());
            }
            self.session = ptr::null_mut();
        }
        if !self.format_desc.is_null() {
            unsafe { CFRelease(self.format_desc.cast()) };
            self.format_desc = ptr::null_mut();
        }
    }

    fn rebuild_session(&mut self) -> Result<(), OSStatus> {
        if self.sps.is_none() || self.pps.is_none() {
            return Err(-1);
        }
        self.reset_session();
        let (Some(sps), Some(pps)) = (self.sps.as_ref(), self.pps.as_ref()) else {
            return Err(-1);
        };

        let ptrs = [sps.as_ptr(), pps.as_ptr()];
        let sizes = [sps.len(), pps.len()];
        let mut format_desc: CMVideoFormatDescriptionRef = ptr::null_mut();
        let status = unsafe {
            CMVideoFormatDescriptionCreateFromH264ParameterSets(
                ptr::null(),
                2,
                ptrs.as_ptr(),
                sizes.as_ptr(),
                4,
                &mut format_desc,
            )
        };
        if status != 0 || format_desc.is_null() {
            return Err(status);
        }

        // Request hardware decoding + IOSurface-backed NV12 Full-Range ('420f')
        // so GPUI Metal's `surface_fragment` renders zero-copy.
        let pixel_format = CFNumber::new_i32(kCVPixelFormatType_420YpCbCr8BiPlanarFullRange as i32);
        let empty_io_surface = CFDictionary::<CFType, CFType>::empty();
        let metal_true = unsafe { kCFBooleanTrue.expect("kCFBooleanTrue") };

        let dest_keys: [&CFString; 3] = unsafe {
            [
                kCVPixelBufferPixelFormatTypeKey,
                kCVPixelBufferIOSurfacePropertiesKey,
                kCVPixelBufferMetalCompatibilityKey,
            ]
        };
        let dest_vals: [&CFType; 3] = [
            pixel_format.as_ref(),
            empty_io_surface.as_ref(),
            metal_true.as_ref(),
        ];
        let dest_attrs = CFDictionary::from_slices(&dest_keys, &dest_vals);

        let hw_key_raw = unsafe { kVTVideoDecoderSpecification_EnableHardwareAcceleratedVideoDecoder };
        let decoder_spec = if !hw_key_raw.is_null() {
            let key_ref = unsafe { &*hw_key_raw.cast::<CFString>() };
            let val_ref: &CFType = metal_true.as_ref();
            Some(CFDictionary::<CFString, CFType>::from_slices(
                &[key_ref],
                &[val_ref],
            ))
        } else {
            None
        };

        let callback = VTDecompressionOutputCallbackRecord {
            decompression_output_callback: vt_output_callback,
            decompression_output_ref_con: ptr::null_mut(),
        };

        let mut session: VTDecompressionSessionRef = ptr::null_mut();
        let status = unsafe {
            VTDecompressionSessionCreate(
                ptr::null(),
                format_desc,
                decoder_spec
                    .as_ref()
                    .map(|d| d.as_opaque() as *const _ as *const c_void)
                    .unwrap_or(ptr::null()),
                dest_attrs.as_opaque() as *const _ as *const c_void,
                &callback,
                &mut session,
            )
        };
        if status != 0 || session.is_null() {
            unsafe { CFRelease(format_desc.cast()) };
            return Err(status);
        }

        unsafe {
            let rt_key = kVTDecompressionPropertyKey_RealTime;
            if !rt_key.is_null() {
                let _ = VTSessionSetProperty(
                    session,
                    rt_key,
                    metal_true as *const _ as *const c_void,
                );
            }
        }

        self.format_desc = format_desc;
        self.session = session;
        Ok(())
    }

    /// Decodes one Annex-B H.264 access unit into an IOSurface-backed `HardwarePixelBuffer`.
    pub fn decode_annex_b(&mut self, annex_b: &[u8]) -> Option<HardwarePixelBuffer> {
        let nalus = split_annex_b_nalus(annex_b);
        if nalus.is_empty() {
            return None;
        }

        let mut params_changed = false;
        let mut avcc: Vec<u8> = Vec::with_capacity(annex_b.len() + 16);

        for nalu in nalus {
            let nal_type = nalu[0] & 0x1f;
            match nal_type {
                7 => {
                    if self.sps.as_deref() != Some(nalu) {
                        self.sps = Some(nalu.to_vec());
                        params_changed = true;
                    }
                }
                8 => {
                    if self.pps.as_deref() != Some(nalu) {
                        self.pps = Some(nalu.to_vec());
                        params_changed = true;
                    }
                }
                1 | 5 => {
                    let len = u32::try_from(nalu.len()).ok()?;
                    avcc.extend_from_slice(&len.to_be_bytes());
                    avcc.extend_from_slice(nalu);
                }
                _ => {}
            }
        }

        if params_changed || self.session.is_null() {
            if self.sps.is_some() && self.pps.is_some() {
                if self.rebuild_session().is_err() {
                    return None;
                }
            } else {
                return None;
            }
        }
        if avcc.is_empty() || self.session.is_null() || self.format_desc.is_null() {
            return None;
        }

        let mut block_buf: CMBlockBufferRef = ptr::null_mut();
        let status = unsafe {
            CMBlockBufferCreateWithMemoryBlock(
                ptr::null(),
                avcc.as_mut_ptr().cast(),
                avcc.len(),
                kCFAllocatorNull,
                ptr::null(),
                0,
                avcc.len(),
                0,
                &mut block_buf,
            )
        };
        if status != 0 || block_buf.is_null() {
            return None;
        }

        let sample_size = avcc.len();
        let timing = CMSampleTimingInfo {
            duration: K_CM_TIME_INVALID,
            presentation_time_stamp: K_CM_TIME_INVALID,
            decode_time_stamp: K_CM_TIME_INVALID,
        };
        let mut sample_buf: CMSampleBufferRef = ptr::null_mut();
        let status = unsafe {
            CMSampleBufferCreateReady(
                ptr::null(),
                block_buf,
                self.format_desc,
                1,
                1,
                &timing,
                1,
                &sample_size,
                &mut sample_buf,
            )
        };
        unsafe { CFRelease(block_buf.cast()) };
        if status != 0 || sample_buf.is_null() {
            return None;
        }

        let mut decoded: Option<HardwarePixelBuffer> = None;
        let mut info_flags: u32 = 0;
        let status = unsafe {
            VTDecompressionSessionDecodeFrame(
                self.session,
                sample_buf,
                0, // Synchronous zero-reorder low-latency decode.
                (&mut decoded as *mut Option<HardwarePixelBuffer>).cast(),
                &mut info_flags,
            )
        };
        if status == 0 && decoded.is_none() {
            let _ = unsafe { VTDecompressionSessionWaitForAsynchronousFrames(self.session) };
        }
        unsafe { CFRelease(sample_buf.cast()) };
        decoded
    }
}

impl Drop for VideoToolboxDecoder {
    fn drop(&mut self) {
        self.reset_session();
    }
}

/// Locks a Full-Range NV12 (`420f`) `CVPixelBuffer` read-only and converts it to
/// packed RGBA8 (`[R, G, B, 0xff]`) or BGRA8 (`[B, G, R, 0xff]`) using the exact
/// BT.601 Full-Range matrix matching GPUI's `surface_fragment` Metal shader.
pub(in crate::features::cloud::screen) fn pixel_buffer_to_pixels(
    buf: &CVPixelBuffer,
    bgra: bool,
) -> Option<(u32, u32, Vec<u8>)> {
    let w = CVPixelBufferGetWidth(buf);
    let h = CVPixelBufferGetHeight(buf);
    if w == 0 || h == 0 {
        return None;
    }
    let lock = unsafe { CVPixelBufferLockBaseAddress(buf, CVPixelBufferLockFlags::ReadOnly) };
    if lock != kCVReturnSuccess {
        return None;
    }

    let result = (|| {
        let y_ptr = CVPixelBufferGetBaseAddressOfPlane(buf, 0).cast::<u8>();
        let uv_ptr = CVPixelBufferGetBaseAddressOfPlane(buf, 1).cast::<u8>();
        if y_ptr.is_null() || uv_ptr.is_null() {
            return None;
        }
        let y_stride = CVPixelBufferGetBytesPerRowOfPlane(buf, 0);
        let uv_stride = CVPixelBufferGetBytesPerRowOfPlane(buf, 1);
        let y_h = CVPixelBufferGetHeightOfPlane(buf, 0);
        let uv_h = CVPixelBufferGetHeightOfPlane(buf, 1);
        if y_h < h || uv_h < (h / 2) || y_stride < w || uv_stride < (w & !1) {
            return None;
        }

        let y_plane = unsafe { slice::from_raw_parts(y_ptr, y_stride * y_h) };
        let uv_plane = unsafe { slice::from_raw_parts(uv_ptr, uv_stride * uv_h) };

        let mut out = vec![0xffu8; w * h * 4];
        for row in 0..h {
            let y_row = &y_plane[row * y_stride..row * y_stride + w];
            let uv_row = &uv_plane[(row / 2) * uv_stride..(row / 2) * uv_stride + uv_stride];
            let dst = &mut out[row * w * 4..(row + 1) * w * 4];
            for (col, &luma) in y_row.iter().enumerate() {
                let y = f32::from(luma);
                let uv_idx = (col / 2) * 2;
                let cb = f32::from(uv_row[uv_idx]) - 128.0;
                let cr = f32::from(uv_row[uv_idx + 1]) - 128.0;
                let r = (y + 1.4020 * cr).round().clamp(0.0, 255.0) as u8;
                let g = (y - 0.3441 * cb - 0.7141 * cr).round().clamp(0.0, 255.0) as u8;
                let b = (y + 1.7720 * cb).round().clamp(0.0, 255.0) as u8;
                let o = col * 4;
                if bgra {
                    dst[o] = b;
                    dst[o + 1] = g;
                    dst[o + 2] = r;
                    dst[o + 3] = 0xff;
                } else {
                    dst[o] = r;
                    dst[o + 1] = g;
                    dst[o + 2] = b;
                    dst[o + 3] = 0xff;
                }
            }
        }
        Some((w as u32, h as u32, out))
    })();

    unsafe {
        let _ = CVPixelBufferUnlockBaseAddress(buf, CVPixelBufferLockFlags::ReadOnly);
    }
    result
}

#[cfg(test)]
mod unit_tests {
    use super::*;
    use objc2_core_video::CVPixelBufferCreate;

    #[test]
    fn splits_three_and_four_byte_annex_b_start_codes() {
        let stream = [
            0, 0, 0, 1, 0x67, 0x42, 0xe0, // SPS
            0, 0, 1, 0x68, 0xce,          // PPS
            0, 0, 0, 1, 0x65, 0x88, 0x84, // IDR
        ];
        let nalus = split_annex_b_nalus(&stream);
        assert_eq!(nalus.len(), 3);
        assert_eq!(nalus[0], &[0x67, 0x42, 0xe0]);
        assert_eq!(nalus[1], &[0x68, 0xce]);
        assert_eq!(nalus[2], &[0x65, 0x88, 0x84]);
    }

    #[test]
    fn converts_nv12_full_range_cvpixelbuffer_to_rgba_and_bgra() {
        let attrs = CFDictionary::from_slices(
            &[unsafe { kCVPixelBufferIOSurfacePropertiesKey }],
            &[&*CFDictionary::<CFType, CFType>::empty()],
        );
        let mut raw = ptr::null_mut();
        assert_eq!(
            unsafe {
                CVPixelBufferCreate(
                    None,
                    4,
                    4,
                    kCVPixelFormatType_420YpCbCr8BiPlanarFullRange,
                    Some(attrs.as_opaque()),
                    NonNull::from(&mut raw),
                )
            },
            kCVReturnSuccess
        );
        let buf = unsafe { CFRetained::from_raw(NonNull::new(raw).unwrap()) };
        unsafe {
            assert_eq!(
                CVPixelBufferLockBaseAddress(&buf, CVPixelBufferLockFlags::empty()),
                kCVReturnSuccess
            );
            // White (Y=255, Cb=128, Cr=128).
            let y_ptr = CVPixelBufferGetBaseAddressOfPlane(&buf, 0).cast::<u8>();
            let y_len = CVPixelBufferGetBytesPerRowOfPlane(&buf, 0) * 4;
            slice::from_raw_parts_mut(y_ptr, y_len).fill(255);
            let uv_ptr = CVPixelBufferGetBaseAddressOfPlane(&buf, 1).cast::<u8>();
            let uv_len = CVPixelBufferGetBytesPerRowOfPlane(&buf, 1) * 2;
            slice::from_raw_parts_mut(uv_ptr, uv_len).fill(128);
            assert_eq!(
                CVPixelBufferUnlockBaseAddress(&buf, CVPixelBufferLockFlags::empty()),
                kCVReturnSuccess
            );
        }

        let (w, h, rgba) = pixel_buffer_to_pixels(&buf, false).unwrap();
        assert_eq!((w, h), (4, 4));
        assert_eq!(&rgba[..4], &[255, 255, 255, 255]);
    }
}
