use std::path::Path;
pub fn live_entry(path: &Path, bytes: &[u8]) -> Result<Option<&'static str>, String> {
    let (field, name) = match path
        .to_str()
        .unwrap_or_default()
        .replace('\\', "/")
        .as_str()
    {
        "main.rs" => return Ok(Some("root")),
        "chat/turn.rs" => return Ok(Some("turn")),
        "chat/layout.rs" => ("chat", "view"),
        "chat/composer.rs" => ("composer", "view"),
        "theme.rs" => ("theme", "theme"),
        _ => return Ok(None),
    };
    // Existing trusted static templates export view() or theme(&mut Theme).
    // Parse signatures only; never infer capabilities from arbitrary source text.
    let file = syn::parse_file(std::str::from_utf8(bytes).map_err(|e| e.to_string())?)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    for item in file.items {
        if let syn::Item::Fn(f) = item
            && f.sig.ident == name
        {
            let live = if field == "theme" {
                matches!(f.sig.output, syn::ReturnType::Type(..))
            } else {
                !f.sig.inputs.is_empty()
            };
            return Ok(live.then_some(field));
        }
    }
    Err(format!("{}: expected fn {name}", path.display()))
}
