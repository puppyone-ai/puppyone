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
    assert!(depkt.push(&stap, 9000, false).unwrap().is_none());

    // FU-A fragmented IDR (nal_header = 0x65: NRI=0x60, type=5).
    let fu_start = [0x60 | 28, 0x80 | 5, 0xaa, 0xbb];
    let fu_end = [0x60 | 28, 0x40 | 5, 0xcc, 0xdd];
    assert!(depkt.push(&fu_start, 9000, false).unwrap().is_none());
    let au = depkt.push(&fu_end, 9000, true).unwrap().unwrap();

    assert_eq!(
        au,
        vec![
            0, 0, 0, 1, 0x67, 0x42, 0xe0, 0, 0, 0, 1, 0x68, 0xce, 0, 0, 0, 1, 0x65, 0xaa, 0xbb,
            0xcc, 0xdd,
        ]
    );
}

#[test]
fn lost_fragment_invalidates_the_whole_picture_but_not_the_next_idr() {
    let mut d = H264Depacketizer::default();
    d.push(&[0x67, 7], 3000, false).unwrap();
    d.push(&[0x7c, 0x85, 8], 3000, false).unwrap();
    d.lost_packet(3000);
    assert!(d.push(&[0x7c, 0x45, 9], 3000, true).unwrap().is_none());
    assert_eq!(
        d.push(&[0x65, 4], 6000, true).unwrap(),
        Some(vec![0, 0, 0, 1, 0x65, 4])
    );
    d.push(&[0x7c, 0x85, 1], 9000, false).unwrap();
    d.lost_packet(12000);
    assert_eq!(
        d.push(&[0x65, 2], 12000, true).unwrap(),
        Some(vec![0, 0, 0, 1, 0x65, 2])
    );
}

#[test]
fn no_partial_nal_is_decoded_after_a_truncated_stap_or_invalid_fu() {
    for bad in [
        &[][..],
        &[24],
        &[24, 0, 1, 0x67, 0],
        &[24, 0, 1, 0x67, 0, 4, 2],
        &[24, 0, 0],
        &[24, 0, 1, 24],
        &[0x7c],
        &[0x7c, 0x45, 0x11],
        &[0x7c, 0xc5, 1],
        &[0x7c, 0x85, 0x11],
        &[0xff, 1],
        &[30, 1],
    ] {
        let mut rx = H264Depacketizer::default();
        rx.push(&[0x67, 0x42], 3, false).unwrap();
        assert!(rx.push(bad, 3, true).is_err(), "{bad:?}");
        assert!(rx.push(&[0x65, 2], 3, true).unwrap().is_none());
        assert_eq!(
            rx.push(&[0x65, 2], 4, true).unwrap(),
            Some(vec![0, 0, 0, 1, 0x65, 2])
        );
    }
}

#[test]
fn payloads_that_never_send_a_marker_are_bounded() {
    let mut rx = H264Depacketizer::default();
    let chunk = vec![1; 128 * 1024];
    for _ in 0..MAX_UNIT / chunk.len() - 1 {
        assert!(rx.push(&chunk, 0, false).unwrap().is_none());
    }
    assert!(rx.push(&chunk, 0, false).is_err());
    assert!(rx.data.is_empty());
    assert_eq!(
        rx.push(&[0x65, 1], 1, true).unwrap(),
        Some(vec![0, 0, 0, 1, 0x65, 1])
    );
}
