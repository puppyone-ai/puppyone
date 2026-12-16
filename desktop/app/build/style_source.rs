//! One registry generator for the shipped styles and a frozen developer
//! directory. Only module paths and function references are generated.
#[path = "../../ui-templates/src/areas.rs"]
mod areas;
#[path = "../../ui-templates/src/signature.rs"]
mod signature;
use std::{fs, path::Path};

pub fn generate(dir: &Path, id: &str) -> Result<String, String> {
    let mut modules = String::new();
    let mut build = String::new();
    let mut live = String::new();
    let mut regions = String::new();
    let mut board = String::new();
    let mut init = String::new();
    let mut next = 0usize;
    let mut pending = vec![dir.to_owned()];
    while let Some(folder) = pending.pop() {
        let mut paths = fs::read_dir(&folder)
            .map_err(|e| e.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;
        paths.sort_by_key(|p| p.file_name());
        for entry in paths {
            let path = entry.path();
            let ty = entry.file_type().map_err(|e| e.to_string())?;
            if ty.is_dir() {
                pending.push(path);
                continue;
            }
            if !ty.is_file() {
                return Err("Expected regular style files".into());
            }
            let rel = path.strip_prefix(dir).unwrap();
            let name = rel.to_str().ok_or("Invalid name")?.replace('\\', "/");
            if name.ends_with(".png") || name.ends_with(".jpg") {
                init.push_str(&format!(
                    "s.files.insert({name:?}.into(),include_bytes!({path:?}));\n"
                ));
                continue;
            }
            if !name.ends_with(".rs") {
                continue;
            }
            let (area, file) = name.rsplit_once('/').unwrap_or(("", &name));
            if area == "native" {
                // Insert only identifiers. Unknown fields fail compilation against Regions.
                let field = file.strip_suffix(".rs").unwrap();
                if field.is_empty() || !field.bytes().all(|b| b.is_ascii_lowercase() || b == b'_') {
                    return Err(format!("Invalid native region name: {name}"));
                }
                next += 1;
                modules.push_str(&format!("#[path={path:?}] mod part_{next};\n"));
                regions.push_str(&format!("r.{field}=Some(|ui| gpui_kit::IntoElement::into_any_element(part_{next}::view(ui)));\n"));
                continue;
            }
            if !areas::AREAS.contains(&area)
                && !matches!(
                    file,
                    "canvas.rs"
                        | "components.rs"
                        | "visuals.rs"
                        | "theme.rs"
                        | "main.rs"
                        | "native.rs"
                )
            {
                continue;
            }
            if !area.is_empty() && !areas::AREAS.contains(&area) {
                continue;
            }
            let stem = file.strip_suffix(".rs").unwrap();
            next += 1;
            let m = format!("part_{next}");
            modules.push_str(&format!("#[path={path:?}] mod {m};\n"));
            if name == "canvas.rs" {
                board = format!(
                    "b.theme.get_or_insert_with(Default::default).apply_swatches(if po_ui_templates::is_dark() {{ {m}::DARK }} else {{ {m}::LIGHT }})?;"
                );
            } else if name == "components.rs" {
                init.push_str(&format!("s.components=Some(|v,d| po_ui_templates::visuals::IntoComponentStyles::into_styles({m}::components(v,d),v,d));\n"));
            } else if name == "visuals.rs" {
                init.push_str(&format!("s.visuals=Some({m}::visuals);\n"));
            } else if name == "native.rs" {
                init.push_str(&format!(
                    "s.root=Some(|cx| gpui_kit::IntoElement::into_any_element({m}::view(cx)));\n"
                ));
            } else if let Some(field) =
                signature::live_entry(rel, &fs::read(&path).map_err(|e| e.to_string())?)?
            {
                let entry = if field == "theme" { "theme" } else { "view" };
                live.push_str(&format!("{field}:{m}::{entry},"));
            } else if name == "theme.rs" {
                build.push_str(&format!(
                    "b.theme=Some(po_ui_templates::theme::Snapshot::capture({m}::theme)?);\n"
                ));
            } else if area == "agent_sidebar" {
                build.push_str(&format!(
                    "b.sidebar.insert({stem:?}.into(),{m}::view().export()?);\n"
                ));
            } else if name == "chat/activity.rs" {
                build.push_str(&format!(
                    "po_ui_templates::bundle::install_activity(b,{m}::view)?;\n"
                ));
            } else {
                build.push_str(&format!(
                    "po_ui_templates::native::region(b,{area:?},{stem:?},{m}::view())?;\n"
                ));
            }
        }
    }
    if !live.is_empty() {
        init.push_str(&format!(
            "s.views=Some(puppyone_ui::Overrides{{{live}..Default::default()}});\n"
        ));
    }
    Ok(format!(
        r#"{modules}
    #[allow(unused_mut)]
    pub fn regions(mut r:po_ui_templates::native::Regions)->po_ui_templates::native::Regions {{
        {regions}
        r
    }}
    pub fn style()->po_ui_templates::native::GroupedStyle {{
        #[allow(unused_mut)]
        let mut s=po_ui_templates::native::GroupedStyle::with_component_type({id:?}, |b| {{
            let _=&b;
            {build}
            {board}
            Ok(())
        }});
        {init}
        s
    }}"#
    ))
}
