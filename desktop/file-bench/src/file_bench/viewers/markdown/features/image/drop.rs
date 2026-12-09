//! A dropped image's Markdown (product `features/image/markdownImageDropSyntax.ts`):
//! which names a document can reference as an image, and the
//! document-relative `![alt](destination)` it inserts.

/// `DROP_IMAGE_EXTENSIONS`.
const DROP_IMAGE_EXTENSIONS: [&str; 8] =
    ["png", "jpg", "jpeg", "gif", "webp", "svg", "avif", "bmp"];

/// `isDropImageName`: by extension only; the document decides, not the
/// file system.
pub fn is_drop_image_name(name: &str) -> bool {
    name.rsplit_once('.').is_some_and(|(_, extension)| {
        !extension.is_empty()
            && extension.chars().all(|c| c.is_ascii_alphanumeric())
            && DROP_IMAGE_EXTENSIONS.contains(&extension.to_ascii_lowercase().as_str())
    })
}

/// `splitWorkspacePath`: a workspace-relative path's segments, `None` for
/// absolute, scheme, backslash, control-character or escaping paths.
fn segments(path: &str) -> Option<Vec<&str>> {
    let scheme = path.split_once(':').is_some_and(|(head, _)| {
        head.starts_with(|c: char| c.is_ascii_alphabetic())
            && head
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "+.-".contains(c))
    });
    if path.is_empty() || path.starts_with('/') || scheme {
        return None;
    }
    if path.chars().any(|c| c == '\\' || c.is_ascii_control()) {
        return None;
    }
    let mut out = Vec::new();
    for segment in path.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                out.pop()?;
            }
            other => out.push(other),
        }
    }
    (!out.is_empty()).then_some(out)
}

/// `relativeMarkdownDestination`: `target` as seen from the folder of
/// `document`, both workspace-relative.
pub fn relative_destination(document: &str, target: &str) -> Option<String> {
    let document = segments(document)?;
    let target = segments(target)?;
    let folder = &document[..document.len() - 1];
    let shared = folder
        .iter()
        .zip(&target[..target.len() - 1])
        .take_while(|(a, b)| a == b)
        .count();
    let rest = target[shared..].join("/");
    Some(format!("{}{rest}", "../".repeat(folder.len() - shared)))
}

/// `escapeMarkdownDestination`: angle brackets protect spaces and
/// parentheses; percent-encoding protects `%`, `<`, `>`, `#` and `?`.
pub fn escape_destination(destination: &str) -> String {
    let normalized = destination
        .replace('\\', "/")
        .replace('%', "%25")
        .replace('<', "%3C")
        .replace('>', "%3E")
        .replace('#', "%23")
        .replace('?', "%3F");
    if normalized
        .chars()
        .any(|c| c.is_whitespace() || c == '(' || c == ')')
    {
        format!("<{normalized}>")
    } else {
        normalized
    }
}

/// `buildMarkdownImageSnippet`, with the file's name (less its extension)
/// as the alt text.
pub fn image_snippet(destination: &str, name: &str) -> String {
    let alt = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
    let alt = alt.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut escaped = String::with_capacity(alt.len());
    for c in alt.chars() {
        if matches!(c, '\\' | '[' | ']') {
            escaped.push('\\');
        }
        escaped.push(c);
    }
    format!("![{escaped}]({destination})")
}

#[cfg(test)]
mod unit_tests {
    use super::*;

    #[test]
    fn image_names_are_recognized_by_extension() {
        for name in [
            "a.png", "B.JPG", "c.jpeg", "d.gif", "e.webp", "f.svg", "g.avif", "h.bmp",
        ] {
            assert!(is_drop_image_name(name), "{name}");
        }
        for name in ["a.md", "png", "a.png.txt", "a.", "a.tiff"] {
            assert!(!is_drop_image_name(name), "{name}");
        }
    }

    #[test]
    fn destinations_are_relative_to_the_document_folder() {
        assert_eq!(
            relative_destination("a.md", "b.png").as_deref(),
            Some("b.png")
        );
        assert_eq!(
            relative_destination("docs/a.md", "docs/img/b.png").as_deref(),
            Some("img/b.png")
        );
        assert_eq!(
            relative_destination("docs/deep/a.md", "img/b.png").as_deref(),
            Some("../../img/b.png")
        );
        assert_eq!(
            relative_destination("docs/a.md", "docs2/b.png").as_deref(),
            Some("../docs2/b.png")
        );
        for bad in ["/abs.png", "c:/x.png", "../out.png", "a\\b.png", ""] {
            assert_eq!(relative_destination("a.md", bad), None, "{bad}");
        }
    }

    #[test]
    fn snippets_escape_their_destination_and_alt_text() {
        assert_eq!(escape_destination("img/a b.png"), "<img/a b.png>");
        assert_eq!(escape_destination("a(1).png"), "<a(1).png>");
        assert_eq!(escape_destination("a#1?%.png"), "a%231%3F%25.png");
        assert_eq!(escape_destination("a<b>.png"), "a%3Cb%3E.png");
        assert_eq!(
            image_snippet("x.png", "My  [shot]\n1.png"),
            "![My \\[shot\\] 1](x.png)"
        );
        assert_eq!(image_snippet("x.png", "noext"), "![noext](x.png)");
    }
}
