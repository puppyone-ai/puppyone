use super::*;
use objc2_core_video::CVPixelBufferCreate;

#[test]
fn splits_three_and_four_byte_annex_b_start_codes() {
    let stream = [
        0, 0, 0, 1, 0x67, 0x42, 0xe0, // SPS
        0, 0, 1, 0x68, 0xce, // PPS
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
