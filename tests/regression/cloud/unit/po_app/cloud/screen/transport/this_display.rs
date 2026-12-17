use super::*;

#[test]
fn previews_keep_the_display_aspect_within_bounds_and_never_upscale() {
    assert_eq!(fit(2880, 1800), (1600, 1000));
    assert_eq!(fit(3440, 1440), (1600, 670));
    assert_eq!(fit(1280, 800), (1280, 800));
    assert_eq!(fit(1, 1), (2, 2));
}

#[test]
fn a_frame_is_one_raw_rectangle_at_the_preview_size() {
    let message = update(4, 2, vec![7; 4 * 2 * 4], (2, 2)).unwrap();
    assert_eq!(&message[..4], &[0, 0, 0, 1]);
    assert_eq!(&message[8..12], &[0, 2, 0, 2]);
    assert_eq!(&message[12..16], &0i32.to_be_bytes());
    assert_eq!(message.len(), 16 + 2 * 2 * 4);
    assert!(update(4, 2, vec![0; 3], (2, 2)).is_none());
}

#[test]
fn the_synthetic_display_streams_frames_and_offers_no_control() {
    let cancel = Cancellation::default();
    let session = open(None, &cancel).unwrap();
    let caps = session.capabilities.unwrap();
    assert!(!caps.control);
    assert_eq!(caps.displays.len(), 1);
    let ConnectedScreen::Vnc(socket) = session.transport else {
        panic!("this display is an RFB source");
    };
    let (tx, rx) = socket.into_split();
    let mut inbox = Inbox {
        rx,
        buf: Vec::new(),
    };
    assert_eq!(inbox.take(12).unwrap(), b"RFB 003.008\n");
    send(&tx, b"RFB 003.008\n".to_vec()).unwrap();
    assert_eq!(inbox.take(2).unwrap(), [1, 1]);
    send(&tx, vec![1]).unwrap();
    assert_eq!(inbox.take(4).unwrap(), [0, 0, 0, 0]);
    send(&tx, vec![1]).unwrap();
    let init = inbox.take(24).unwrap();
    let (w, h) = (
        u16::from_be_bytes([init[0], init[1]]),
        u16::from_be_bytes([init[2], init[3]]),
    );
    inbox.take(8).unwrap();
    // A pointer event is consumed and ignored; the request is answered.
    let mut batch = vec![5, 1, 0, 1, 0, 1];
    batch.extend_from_slice(&[3, 0, 0, 0, 0, 0]);
    batch.extend_from_slice(&w.to_be_bytes());
    batch.extend_from_slice(&h.to_be_bytes());
    send(&tx, batch).unwrap();
    let header = inbox.take(16).unwrap();
    assert_eq!(&header[..4], &[0, 0, 0, 1]);
    inbox
        .take(usize::from(w) * usize::from(h) * 4)
        .expect("one full frame");
    cancel.cancel();
}
