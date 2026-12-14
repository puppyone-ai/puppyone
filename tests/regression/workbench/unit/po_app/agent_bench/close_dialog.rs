use core::prelude::v1::test;
#[test]
fn dialog_width_fits_the_window() {
    assert_eq!(super::WIDTH.min(420. - 2. * super::INSET), 380.);
    assert_eq!(super::WIDTH.min(300. - 2. * super::INSET), 268.);
}
