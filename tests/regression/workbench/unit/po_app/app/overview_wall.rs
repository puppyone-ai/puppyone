use super::{DeviceWall, Tracks, row_picture};

const LOOKS: [DeviceWall; 3] = [DeviceWall::Pictures, DeviceWall::Rows, DeviceWall::Overlay];

#[test]
fn pictures_are_two_large_columns_until_there_are_many_devices() {
    let of = |look, room, devices| Tracks::of(look, room, devices, 0);
    for (room, devices, columns) in [
        (220., 4, 1),
        (322., 4, 2),
        (506., 5, 2),
        (506., 6, 3),
        (451., 9, 2),
        (700., 4, 3),
    ] {
        let tracks = of(DeviceWall::Pictures, room, devices);
        assert_eq!(tracks.columns, columns, "{devices} devices in {room}");
        assert!(tracks.width >= 132.);
    }
    assert_eq!(of(DeviceWall::Overlay, 506., 9).columns, 2);
    for room in [220., 506., 1200.] {
        assert_eq!(of(DeviceWall::Rows, room, 9).columns, 1);
        assert!(row_picture(room) <= 196.);
    }
}

#[test]
fn every_look_fills_the_room_and_adds_one_column_at_a_time() {
    for look in LOOKS {
        for devices in [1, 4, 9] {
            let mut previous = 1;
            for room in 200..=1200 {
                let room = room as f32;
                let tracks = Tracks::of(look, room, devices, previous);
                assert!((previous..=previous + 1).contains(&tracks.columns));
                let used = (tracks.width + tracks.gap) * tracks.columns as f32 - tracks.gap;
                assert!((used - room).abs() < 0.01, "{look:?} in {room}");
                previous = tracks.columns;
            }
        }
    }
}
