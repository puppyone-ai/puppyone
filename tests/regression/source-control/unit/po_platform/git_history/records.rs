use super::*;
#[test]
fn malformed_frames_counts_and_snapshot_mismatches_are_rejected() {
    let head = format!(
        "\0{}\0\0Fixture\0fixture@example.invalid\02026-11-17T00:00:00Z\0Subject\0\0",
        "a".repeat(40)
    );
    let names = format!("{head}\nA\0file.txt\0");
    let stats = format!("{head}\n1\t0\tfile.txt\0");
    assert!(parse(&names, &stats).is_ok());
    for broken in [
        "\0bad-id\0".into(),
        format!("\0{}\0", "a".repeat(40)),
        format!("{head}\nA\0"),
        format!("{head}\nR100\0old.txt\0"),
        format!("{head}\nR255\0old.txt\0new.txt\0"),
        format!("{head}\nZ\0file.txt\0"),
        names.trim_end_matches('\0').into(),
    ] {
        assert!(
            parse(&broken, &stats).is_err(),
            "accepted names: {broken:?}"
        );
    }
    for broken in [
        format!("{head}\nnope\t0\tfile.txt\0"),
        format!("{head}\n4294967296\t0\tfile.txt\0"),
        format!("{head}\n1\t0\t\0old.txt\0"),
        format!("{stats}1\t0\tfile.txt\0"),
        stats.replace(&"a".repeat(40), &"b".repeat(40)),
        String::new(),
    ] {
        assert!(
            parse(&names, &broken).is_err(),
            "accepted stats: {broken:?}"
        );
    }
}
