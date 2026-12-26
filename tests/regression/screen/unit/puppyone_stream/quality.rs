use super::*;

#[test]
fn intermittent_loss_is_not_a_clean_recovery() {
    let now = Instant::now();
    let mut c = BitrateController::new(2500, 1440, 900);
    for loss in [0, 2, 0, 1, 0] {
        assert_eq!(c.on_receiver_report(loss, now), 2500);
    }
    assert_eq!(c.on_receiver_report(0, now), 2800);
    c.on_receiver_report(128, now);
    assert_eq!(c.last_loss_permille(), 500);
}
