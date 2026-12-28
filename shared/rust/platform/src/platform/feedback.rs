//! Help → Feedback delivery (`electron/main/ipc/feedback-ipc.mjs`) and the
//! screenshot preparation the dialog does before it (`prepareFeedbackScreenshot`
//! in `DesktopHelpLauncher.tsx`). A trimmed message (at most 2000 characters),
//! a contact email and an optional PNG, JPEG or WebP image of at most 3 MiB
//! whose bytes match its type go to the public feedback form as multipart
//! form data, with the app version, locale and platform; never workspace or
//! account data.
use std::time::Duration;

pub const DEFAULT_ENDPOINT: &str = "https://formspree.io/f/mlgqvydy";
pub const MAX_MESSAGE: usize = 2_000;
pub const MAX_EMAIL: usize = 254;
const MAX_LOCALE: usize = 80;
pub const MAX_SCREENSHOT: usize = 3 * 1024 * 1024;
/// The largest source image the dialog accepts before compressing it.
pub const MAX_SOURCE_SCREENSHOT: u64 = 20 * 1024 * 1024;
/// Compression scales the longer edge down to this.
const MAX_EDGE: u32 = 1_920;
const TIMEOUT: Duration = Duration::from_secs(15);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mime {
    Png,
    Jpeg,
    Webp,
}
impl Mime {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Png => "image/png",
            Self::Jpeg => "image/jpeg",
            Self::Webp => "image/webp",
        }
    }
    fn filename(self) -> &'static str {
        match self {
            Self::Png => "feedback-screenshot.png",
            Self::Jpeg => "feedback-screenshot.jpg",
            Self::Webp => "feedback-screenshot.webp",
        }
    }
    /// The type the bytes declare by their signature.
    pub fn sniff(bytes: &[u8]) -> Option<Self> {
        [Self::Png, Self::Jpeg, Self::Webp]
            .into_iter()
            .find(|mime| signature_matches(bytes, *mime))
    }
}

/// `hasExpectedImageSignature`.
fn signature_matches(bytes: &[u8], mime: Mime) -> bool {
    match mime {
        Mime::Png => bytes.starts_with(&[0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
        Mime::Jpeg => bytes.starts_with(&[0xff, 0xd8, 0xff]),
        Mime::Webp => bytes.len() >= 12 && bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WEBP",
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Screenshot {
    pub bytes: Vec<u8>,
    pub mime: Mime,
}

/// Why a screenshot cannot be attached (`ScreenshotPreparationError`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrepareError {
    Unsupported,
    TooLarge,
}

/// `prepareFeedbackScreenshot`: a PNG, JPEG or WebP image of at most 20 MiB;
/// above 3 MiB it is scaled to a 1920px edge and re-encoded (lossless WebP,
/// else JPEG at 80% when that is still too large). The product re-encodes
/// as lossy WebP at 80%, which this image codec cannot write.
pub fn prepare(bytes: Vec<u8>) -> Result<Screenshot, PrepareError> {
    let mime = Mime::sniff(&bytes).ok_or(PrepareError::Unsupported)?;
    if bytes.is_empty() || bytes.len() as u64 > MAX_SOURCE_SCREENSHOT {
        return Err(PrepareError::TooLarge);
    }
    if bytes.len() <= MAX_SCREENSHOT {
        return Ok(Screenshot { bytes, mime });
    }
    compress(&bytes)
}

/// Clipboard images arrive in whatever format the pasteboard holds; the
/// product's renderer receives pasted images as PNG, so other formats are
/// transcoded before preparation.
pub fn prepare_pasted(bytes: Vec<u8>) -> Result<Screenshot, PrepareError> {
    if Mime::sniff(&bytes).is_some() {
        return prepare(bytes);
    }
    let image = image::load_from_memory(&bytes).map_err(|_| PrepareError::Unsupported)?;
    let mut png = Vec::new();
    image
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .map_err(|_| PrepareError::Unsupported)?;
    prepare(png)
}

fn compress(bytes: &[u8]) -> Result<Screenshot, PrepareError> {
    let image = image::load_from_memory(bytes).map_err(|_| PrepareError::TooLarge)?;
    let (w, h) = (image.width().max(1), image.height().max(1));
    let scale = (MAX_EDGE as f32 / w as f32)
        .min(MAX_EDGE as f32 / h as f32)
        .min(1.);
    let image = if scale < 1. {
        image.resize_exact(
            ((w as f32 * scale).round() as u32).max(1),
            ((h as f32 * scale).round() as u32).max(1),
            image::imageops::FilterType::Triangle,
        )
    } else {
        image
    };
    let mut webp = Vec::new();
    let rgba = image.to_rgba8();
    if image::codecs::webp::WebPEncoder::new_lossless(&mut webp)
        .encode(
            &rgba,
            rgba.width(),
            rgba.height(),
            image::ExtendedColorType::Rgba8,
        )
        .is_ok()
        && !webp.is_empty()
        && webp.len() <= MAX_SCREENSHOT
    {
        return Ok(Screenshot {
            bytes: webp,
            mime: Mime::Webp,
        });
    }
    let mut jpeg = Vec::new();
    let rgb = image.to_rgb8();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 80)
        .encode(
            &rgb,
            rgb.width(),
            rgb.height(),
            image::ExtendedColorType::Rgb8,
        )
        .map_err(|_| PrepareError::TooLarge)?;
    if jpeg.len() > MAX_SCREENSHOT {
        return Err(PrepareError::TooLarge);
    }
    Ok(Screenshot {
        bytes: jpeg,
        mime: Mime::Jpeg,
    })
}

/// `isValidFeedbackEmail` / `parseContactEmail`: `^[^\s@]+@[^\s@]+\.[^\s@]+$`.
pub fn valid_email(value: &str) -> bool {
    // JavaScript string lengths count UTF-16 code units.
    if value.is_empty() || value.encode_utf16().count() > MAX_EMAIL {
        return false;
    }
    let ok = |part: &str| !part.is_empty() && !part.chars().any(|c| c == '@' || c.is_whitespace());
    let Some((local, domain)) = value.split_once('@') else {
        return false;
    };
    // The domain needs a dot with something on both sides; the regex
    // backtracks to any such dot.
    ok(local)
        && !domain.contains('@')
        && domain
            .char_indices()
            .filter(|(_, c)| *c == '.')
            .any(|(i, _)| ok(&domain[..i]) && ok(&domain[i + 1..]))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    pub message: String,
    pub email: String,
    pub locale: String,
    pub screenshot: Option<Screenshot>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    EmptyMessage,
    MessageTooLong,
    InvalidEmail,
    ScreenshotSize,
    ScreenshotSignature,
    Endpoint,
    /// The service could not be reached.
    Unavailable,
    /// The service answered with an error.
    Rejected,
}

/// The validated form: `(content type, body)`.
pub fn form(
    request: &Request,
    app_version: &str,
    platform: &str,
    timestamp: &str,
    boundary: &str,
) -> Result<(String, Vec<u8>), Error> {
    let message = request.message.trim();
    if message.encode_utf16().count() > MAX_MESSAGE {
        return Err(Error::MessageTooLong);
    }
    if message.is_empty() {
        return Err(Error::EmptyMessage);
    }
    let email = request.email.trim();
    if !valid_email(email) {
        return Err(Error::InvalidEmail);
    }
    if let Some(shot) = &request.screenshot {
        if shot.bytes.is_empty() || shot.bytes.len() > MAX_SCREENSHOT {
            return Err(Error::ScreenshotSize);
        }
        if !signature_matches(&shot.bytes, shot.mime) {
            return Err(Error::ScreenshotSignature);
        }
    }
    let context = |value: &str| value.trim().chars().take(80).collect::<String>();
    let version = context(app_version);
    let subject = format!(
        "PuppyOne Desktop Feedback · v{}",
        if version.is_empty() {
            "unknown"
        } else {
            &version
        }
    );
    let locale: String = request.locale.trim().chars().take(MAX_LOCALE).collect();
    let mut body = Vec::new();
    let mut field = |name: &str, value: &str| {
        body.extend_from_slice(
            format!(
                "--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n"
            )
            .as_bytes(),
        );
    };
    field("message", message);
    field("email", email);
    field("appVersion", &version);
    field("locale", &locale);
    field("platform", &context(platform));
    field("source", "PuppyOne Desktop");
    field("subject", &subject);
    field("timestamp", timestamp);
    field("_gotcha", "");
    if let Some(shot) = &request.screenshot {
        body.extend_from_slice(
            format!(
                "--{boundary}\r\nContent-Disposition: form-data; name=\"attachment\"; filename=\"{}\"\r\nContent-Type: {}\r\n\r\n",
                shot.mime.filename(),
                shot.mime.as_str()
            )
            .as_bytes(),
        );
        body.extend_from_slice(&shot.bytes);
        body.extend_from_slice(b"\r\n");
    }
    body.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());
    Ok((format!("multipart/form-data; boundary={boundary}"), body))
}

/// `requireFeedbackEndpoint`: HTTPS, or HTTP on the loopback host, without
/// credentials; `PUPPYONE_FEEDBACK_ENDPOINT` replaces the public form.
pub fn endpoint(value: Option<&str>) -> Result<url::Url, Error> {
    let url = url::Url::parse(value.unwrap_or(DEFAULT_ENDPOINT)).map_err(|_| Error::Endpoint)?;
    if (url.scheme() != "https" && !(url.scheme() == "http" && loopback(&url)))
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err(Error::Endpoint);
    }
    Ok(url)
}

/// Sends the feedback; blocks for at most 15 seconds.
pub fn submit(request: &Request, app_version: &str) -> Result<(), Error> {
    let configured = std::env::var("PUPPYONE_FEEDBACK_ENDPOINT").ok();
    send_to(
        endpoint(configured.as_deref().filter(|v| !v.is_empty()))?,
        request,
        app_version,
    )
}

fn loopback(url: &url::Url) -> bool {
    matches!(url.host_str(), Some("127.0.0.1" | "localhost"))
}

fn send_to(url: url::Url, request: &Request, app_version: &str) -> Result<(), Error> {
    let boundary = format!("puppyone-feedback-{}", uuid::Uuid::new_v4().simple());
    let timestamp = crate::platform::telemetry::store::iso(chrono::Utc::now());
    let platform = crate::platform::build_identity::node_platform();
    let (content_type, body) = form(request, app_version, platform, &timestamp, &boundary)?;
    let version = app_version.trim();
    let agent = format!(
        "puppyone-desktop/{}",
        if version.is_empty() {
            "unknown"
        } else {
            version
        }
    );
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|_| Error::Unavailable)?;
    let status = runtime.block_on(async {
        let mut client =
            crate::platform::proxy::system(reqwest::Client::builder()).timeout(TIMEOUT);
        // Like Chromium, a loopback endpoint never goes through a proxy.
        if loopback(&url) {
            client = client.no_proxy();
        }
        let client = client.build().map_err(|_| Error::Unavailable)?;
        let response = client
            .post(url)
            .header("accept", "application/json")
            .header("user-agent", agent)
            .header("content-type", content_type)
            .body(body)
            .send()
            .await
            .map_err(|_| Error::Unavailable)?;
        Ok::<_, Error>(response.status())
    })?;
    if !status.is_success() {
        return Err(Error::Rejected);
    }
    Ok(())
}

#[cfg(test)]
#[path = "../../../../../tests/regression/platform/unit/po_platform/feedback.rs"]
mod unit_tests;

#[cfg(test)]
#[path = "../../../../../tests/regression/platform/integration/po_platform/feedback.rs"]
mod integration_tests;
