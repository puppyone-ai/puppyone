use super::*;
use core::prelude::v1::test;

pub(super) const PNG: &[u8] = &[0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 1, 2, 3];

pub(super) fn request(message: &str, email: &str) -> Request {
    Request {
        message: message.into(),
        email: email.into(),
        locale: "en-US".into(),
        screenshot: None,
    }
}
pub(super) fn text(body: &[u8]) -> String {
    String::from_utf8_lossy(body).into_owned()
}

#[test]
fn a_trimmed_message_goes_out_without_workspace_or_account_data() {
    let (content_type, body) = form(
        &request("  The sidebar flickers.  ", " person@example.com "),
        " 0.4.0 ",
        "darwin",
        "2026-10-30T00:00:00.000Z",
        "B",
    )
    .unwrap();
    assert_eq!(content_type, "multipart/form-data; boundary=B");
    let body = text(&body);
    let fields: Vec<(&str, &str)> = body
        .split("--B")
        .filter_map(|part| {
            let (head, value) = part.split_once("\r\n\r\n")?;
            let name = head.split("name=\"").nth(1)?.split('"').next()?;
            Some((name, value.trim_end_matches("\r\n")))
        })
        .collect();
    assert_eq!(
        fields,
        [
            ("message", "The sidebar flickers."),
            ("email", "person@example.com"),
            ("appVersion", "0.4.0"),
            ("locale", "en-US"),
            ("platform", "darwin"),
            ("source", "PuppyOne Desktop"),
            ("subject", "PuppyOne Desktop Feedback · v0.4.0"),
            ("timestamp", "2026-10-30T00:00:00.000Z"),
            ("_gotcha", ""),
        ]
    );
    assert!(body.ends_with("--B--\r\n"));
    for word in ["path", "workspace", "account", "token"] {
        assert!(!body.to_lowercase().contains(word), "{word}");
    }
}

#[test]
fn empty_oversized_and_unreachable_feedback_fail_before_the_network() {
    let at = "2026-10-30T00:00:00.000Z";
    let fail = |r: &Request| form(r, "0.4.0", "darwin", at, "B").unwrap_err();
    assert_eq!(fail(&request("   ", "a@b.co")), Error::EmptyMessage);
    assert_eq!(
        fail(&request(&"x".repeat(2001), "a@b.co")),
        Error::MessageTooLong
    );
    assert!(
        form(
            &request(&"界".repeat(2000), "a@b.co"),
            "0.4.0",
            "darwin",
            at,
            "B"
        )
        .is_ok()
    );
    // An emoji is two UTF-16 units, as the textarea's maxLength counts.
    assert_eq!(
        fail(&request(&"🐶".repeat(1001), "a@b.co")),
        Error::MessageTooLong
    );
    assert_eq!(fail(&request("hi", "not-an-email")), Error::InvalidEmail);
    assert_eq!(fail(&request("hi", "a b@c.d")), Error::InvalidEmail);
    assert_eq!(
        fail(&request("hi", &format!("{}@b.co", "a".repeat(250)))),
        Error::InvalidEmail
    );
    assert!(endpoint(None).is_ok());
    assert!(endpoint(Some("http://127.0.0.1:9000/f")).is_ok());
    assert_eq!(endpoint(Some("http://example.com/f")), Err(Error::Endpoint));
    assert_eq!(
        endpoint(Some("https://u:p@example.com/f")),
        Err(Error::Endpoint)
    );
}

#[test]
fn an_attachment_must_match_its_type_and_size() {
    let mut r = request("See attached", "a@b.co");
    r.screenshot = Some(Screenshot {
        bytes: PNG.to_vec(),
        mime: Mime::Png,
    });
    let (_, body) = form(&r, "", "darwin", "t", "B").unwrap();
    let body = text(&body);
    assert!(body.contains(
        "name=\"attachment\"; filename=\"feedback-screenshot.png\"\r\nContent-Type: image/png"
    ));
    assert!(body.contains("PuppyOne Desktop Feedback · vunknown"));
    r.screenshot = Some(Screenshot {
        bytes: PNG.to_vec(),
        mime: Mime::Jpeg,
    });
    assert_eq!(
        form(&r, "", "darwin", "t", "B").unwrap_err(),
        Error::ScreenshotSignature
    );
    r.screenshot = Some(Screenshot {
        bytes: vec![0xff; MAX_SCREENSHOT + 1],
        mime: Mime::Jpeg,
    });
    assert_eq!(
        form(&r, "", "darwin", "t", "B").unwrap_err(),
        Error::ScreenshotSize
    );
}

#[test]
fn emails_follow_the_product_pattern() {
    for good in [
        "a@b.co",
        "first.last+tag@sub.example.org",
        "a@b.c.d",
        "名@例子.中国",
    ] {
        assert!(valid_email(good), "{good}");
    }
    for bad in [
        "", "a@b", "@b.co", "a@.co", "a@b.", "a@@b.co", "a@b@c.co", "a@b .co",
    ] {
        assert!(!valid_email(bad), "{bad}");
    }
}

#[test]
fn screenshots_are_sniffed_and_large_ones_are_compressed() {
    assert_eq!(Mime::sniff(PNG), Some(Mime::Png));
    assert_eq!(Mime::sniff(&[0xff, 0xd8, 0xff, 0]), Some(Mime::Jpeg));
    assert_eq!(Mime::sniff(b"RIFF\0\0\0\0WEBPVP8 "), Some(Mime::Webp));
    assert_eq!(
        prepare(b"GIF89a....".to_vec()),
        Err(PrepareError::Unsupported)
    );
    assert_eq!(prepare(PNG.to_vec()).unwrap().mime, Mime::Png);
    // A noisy 2400×1600 PNG over 3 MiB: scaled to a 1920px edge and
    // re-encoded under the limit.
    let mut seed = 7u32;
    let noisy = image::RgbaImage::from_fn(2400, 1600, |_, _| {
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        let [a, b, c, _] = seed.to_le_bytes();
        image::Rgba([a, b, c, 255])
    });
    let mut png = Vec::new();
    noisy
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .unwrap();
    assert!(png.len() > MAX_SCREENSHOT);
    let prepared = prepare(png).unwrap();
    assert!(prepared.bytes.len() <= MAX_SCREENSHOT);
    assert!(signature_matches(&prepared.bytes, prepared.mime));
    let decoded = image::load_from_memory(&prepared.bytes).unwrap();
    assert_eq!((decoded.width(), decoded.height()), (1920, 1280));
    // Pasted TIFF (or BMP) becomes a PNG.
    let mut bmp = Vec::new();
    image::RgbaImage::from_pixel(4, 4, image::Rgba([1, 2, 3, 255]))
        .write_to(&mut std::io::Cursor::new(&mut bmp), image::ImageFormat::Bmp)
        .unwrap();
    assert_eq!(prepare_pasted(bmp).unwrap().mime, Mime::Png);
}
