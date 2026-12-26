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
            0, 0, 0, 1, 0x67, 0x42, 0xe0, 0, 0, 0, 1, 0x68, 0xce, 0, 0, 0, 1, 0x65, 0xaa, 0xbb,
            0xcc, 0xdd,
        ]
    );
}
