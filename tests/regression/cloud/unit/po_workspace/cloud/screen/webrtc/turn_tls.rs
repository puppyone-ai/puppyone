use super::*;

fn spec(url: &str, username: &str) -> IceServerSpec {
    IceServerSpec {
        urls: vec![url.into()],
        username: Some(username.into()),
        credential: Some("temporary".into()),
    }
}

#[test]
fn only_authenticated_turn_tls_targets_are_eligible_and_443_keeps_its_issuer() {
    let mut servers = vec![
        spec("turns:relay.example:443?transport=tcp", ""),
        spec("stun:stun.example", "stun"),
        spec("turn:udp.example:443?transport=udp", "udp"),
        spec("turn:plain.example:443?transport=tcp", "plain"),
        spec("turns:dtls.example?transport=udp", "dtls"),
        spec("turns:127.0.0.1:443", "local"),
        spec("turns:injected@target.example:443", "bad"),
    ];
    assert!(select(&servers).is_none());
    servers.push(spec("turns:relay.example", "default"));
    assert_eq!(select(&servers).unwrap().0.port(), Some(5349));
    servers.push(spec("turns:secure.example:443?transport=tcp", "secure"));
    let (url, issuer) = select(&servers).unwrap();
    assert_eq!(url.as_str(), "https://secure.example/");
    assert_eq!(issuer.username.as_deref(), Some("secure"));
}

fn allocation() -> [u8; 24] {
    let mut packet = [0u8; 24];
    packet[..8].copy_from_slice(&[0, 3, 0, 4, 0x21, 0x12, 0xa4, 0x42]);
    packet
}

#[test]
fn binding_probes_and_malformed_packets_cannot_claim_the_adapter() {
    let mut packet = allocation();
    assert!(is_allocate(&packet));
    assert!(!is_allocate(&packet[..20]));
    packet[1] = 1;
    assert!(!is_allocate(&packet));
    packet[1] = 3;
    packet[4] = 0;
    assert!(!is_allocate(&packet));
    for header in [
        &[0u8; 2][..],
        &[0, 1, 0, 3],
        &[128, 0, 0, 0],
        &[64, 1, 255, 255],
    ] {
        assert!(frame_len(header).is_err());
    }
}

#[tokio::test]
async fn stream_reassembles_fragmented_stun_and_padded_channel_data_and_stops_on_eof() {
    let (mut writer, mut reader) = tokio::io::duplex(3);
    let channel_data = [0x40, 1, 0, 3, 4, 5, 6, 0];
    let bytes = [allocation().as_slice(), &channel_data, &allocation()[..7]].concat();
    let send = tokio::spawn(async move { writer.write_all(&bytes).await.unwrap() });
    let mut buf = vec![0; MAX_PACKET];
    assert_eq!(
        read_frame(&mut reader, &mut buf).await.unwrap(),
        allocation()
    );
    assert_eq!(
        read_frame(&mut reader, &mut buf).await.unwrap(),
        channel_data
    );
    assert_eq!(
        read_frame(&mut reader, &mut buf).await.unwrap_err().kind(),
        io::ErrorKind::UnexpectedEof
    );
    send.await.unwrap();
}
