use super::Tiles;

#[test]
fn others_stay_readable_at_every_count() {
    let columns = |count, room, crowded| Tiles::others(count, room, crowded).columns;
    assert_eq!(columns(1, 351., false), 2);
    assert_eq!(columns(4, 351., false), 2);
    assert_eq!(columns(5, 351., false), 3);
    assert_eq!(
        columns(4, 351., true),
        3,
        "a phone on top leaves less height"
    );
    assert_eq!(columns(3, 541., false), 3);
    assert_eq!(columns(8, 541., false), 4);
    for count in 1..9 {
        for room in [220., 351., 541.] {
            let t = Tiles::others(count, room, false);
            assert!(t.width * t.columns as f32 + t.gap * (t.columns - 1) as f32 <= room);
            assert!(t.width > 60.);
        }
    }
}
