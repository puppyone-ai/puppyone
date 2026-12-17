use super::*;
use core::prelude::v1::test;

#[test]
fn a_telegram_start_link_fits_a_small_code() {
    let link =
        "https://t.me/Puppyoneofficial_bot?start=1Pyr9y6nZf7eA5TDV2J7aXDFHjuHwQjJ5UFAp-wVNmw";
    let matrix = Matrix::encode_text(link, QrCodeEcc::Medium).unwrap();
    // At 132px a module stays at least 3px wide on a 1x screen.
    assert!(matrix.size() + QUIET * 2 <= 44, "{}", matrix.size());
}
