use super::*;
#[path = "../../../../architecture/native/source_roots.rs"]
mod source_roots;
/// Every literal icon name passed to the shared icon helpers must resolve.
#[test]
fn referenced_icons_exist() {
    let mut missing = vec![];
    let mut stack = source_roots::native_source_roots();
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
                continue;
            }
            if path.extension().is_none_or(|e| e != "rs") {
                continue;
            }
            let text = std::fs::read_to_string(&path).unwrap();
            for pattern in [
                "icon(\"",
                "icon_sized(\"",
                "menu_icon(\"",
                "icon_stroke(\"",
                "Icon::new(\"",
            ] {
                for (index, _) in text.match_indices(pattern) {
                    let rest = &text[index + pattern.len()..];
                    let Some(end) = rest.find('"') else { continue };
                    let name = &rest[..end];
                    let icon_like = !name.is_empty()
                        && name
                            .bytes()
                            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
                    if icon_like && !has_icon(name) {
                        missing.push(format!("{}: {name}", path.display()));
                    }
                }
            }
        }
    }
    assert!(missing.is_empty(), "missing icons: {missing:#?}");
    assert!(EMBEDDED.contains(&"icons/history.svg"));
    let variant = String::from_utf8(stroke_variant("icons/x@1.9.svg").unwrap()).unwrap();
    assert!(variant.contains("stroke-width=\"1.9\""));
    assert!(stroke_variant("icons/x@nan.svg").is_none());
}
