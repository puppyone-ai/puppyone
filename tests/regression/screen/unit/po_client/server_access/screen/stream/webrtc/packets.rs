use super::*;

fn packet(seq: u16) -> Packet {
    let mut packet = Packet::default();
    packet.header.sequence_number = seq;
    packet
}

#[test]
fn reordering_across_wrap_neither_invents_loss_nor_replays_a_duplicate() {
    let mut rx = PacketWindow::default();
    let t = Instant::now();
    rx.insert(packet(65534), t);
    assert_eq!(rx.pop(t).unwrap().1, 0);
    rx.insert(packet(0), t);
    rx.insert(packet(0), t);
    assert!(rx.pop(t).is_none());
    rx.insert(packet(65535), t);
    let (p, lost) = rx.pop(t).unwrap();
    assert_eq!((p.header.sequence_number, lost), (65535, 0));
    let (p, lost) = rx.pop(t).unwrap();
    assert_eq!((p.header.sequence_number, lost), (0, 0));
    rx.insert(packet(65535), t);
    rx.insert(packet(0), t);
    assert!(rx.waiting.is_empty());
    rx.insert(packet(1), t);
    assert_eq!(rx.pop(t).unwrap().1, 0);
}

#[test]
fn gaps_are_reported_once_and_do_not_reset_the_oldest_deadline() {
    let mut rx = PacketWindow::default();
    let t = Instant::now();
    rx.insert(packet(12), t);
    rx.pop(t).unwrap();
    rx.insert(packet(18), t);
    rx.insert(packet(15), t + Duration::from_millis(7));
    assert!(rx.pop(t + Duration::from_millis(15)).is_none());
    let (p, lost) = rx.pop(t + REORDER_DELAY).unwrap();
    assert_eq!((p.header.sequence_number, lost), (15, 2));
    rx.insert(packet(13), t);
    let (p, lost) = rx.pop(t + REORDER_DELAY).unwrap();
    assert_eq!((p.header.sequence_number, lost), (18, 2));
    assert!(rx.pop(t + REORDER_DELAY).is_none());
}

#[test]
fn a_burst_cannot_build_an_unbounded_reordering_queue() {
    let mut rx = PacketWindow::default();
    let t = Instant::now();
    rx.insert(packet(12), t);
    rx.pop(t).unwrap();
    for i in 0..REORDER_LIMIT {
        assert!(rx.pop(t).is_none());
        rx.insert(packet(15 + i as u16), t);
    }
    assert_eq!(rx.pop(t).unwrap().1, 2);
}

#[tokio::test]
async fn missing_packet_does_not_hold_an_idle_desktop_until_another_frame_arrives() {
    let mut rx = PacketWindow::default();
    let mut stream =
        futures_util::stream::iter([packet(46), packet(48)]).chain(futures_util::stream::pending());
    assert_eq!(rx.next(&mut stream).await.unwrap().1, 0);
    let (packet, lost) = tokio::time::timeout(Duration::from_secs(2), rx.next(&mut stream))
        .await
        .unwrap()
        .unwrap();
    assert_eq!((packet.header.sequence_number, lost), (48, 1));
}
