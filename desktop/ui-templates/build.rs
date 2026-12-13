//! Build a source registry for the trusted author CLI only.
#[path = "src/areas.rs"]
mod areas;
use std::{env, fs, path::PathBuf};
fn main() {
    println!("cargo:rerun-if-env-changed=PUPPYONE_TEMPLATE_SOURCE");
    let dir = env::var_os("PUPPYONE_TEMPLATE_SOURCE")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("../../styles/default/agent_sidebar"))
        .canonicalize()
        .expect("author source directory");
    println!("cargo:rerun-if-changed={}", dir.display());
    println!("cargo:rustc-env=SIDEBAR_AUTHOR_DIR={}", dir.display());
    println!("cargo:rerun-if-changed=src/areas.rs");
    let areas = areas::AREAS;
    let theme = dir.join("theme.rs");
    let multi = theme.is_file() || areas.iter().any(|area| dir.join(area).is_dir());
    let mut code = format!("const MULTI:bool={multi};\n");
    let theme_fn = if theme.exists() {
        assert!(
            theme.is_file() && !theme.is_symlink(),
            "theme.rs must be a local file"
        );
        code.push_str(&format!("#[path={theme:?}] mod author_theme;\n"));
        "Some(author_theme::theme)"
    } else {
        "None"
    };
    code.push_str(&format!(
        "const THEME:Option<fn(&mut po_ui_templates::theme::Theme)>={theme_fn};\n"
    ));
    let (mut entries, mut surfaces) = (String::new(), String::new());
    let mut activity = String::new();
    for &area in areas {
        if !multi && area != "agent_sidebar" {
            continue;
        }
        let root = if multi { dir.join(area) } else { dir.clone() };
        if !root.exists() {
            continue;
        }
        assert!(root.is_dir() && !root.is_symlink());
        let mut sources: Vec<_> = fs::read_dir(root)
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| p.extension().is_some_and(|s| s == "rs"))
            .collect();
        sources.sort();
        for (i, path) in sources.iter().enumerate() {
            assert!(path.is_file() && !path.is_symlink());
            let id = path.file_stem().unwrap().to_str().unwrap();
            // The portable registry owns the turn, also when exporting a static fallback.
            if area == "chat" && id == "turn" {
                continue;
            }
            let module = format!("file_{area}_{i}").replace('/', "_");
            code.push_str(&format!("#[path={path:?}] mod {module};\n"));
            if area == "agent_sidebar" {
                entries.push_str(&format!("({id:?},{module}::view),\n"))
            } else if area == "chat" && id == "activity" {
                activity =
                    format!("po_ui_templates::bundle::install_activity(bundle,{module}::view)?;");
            } else {
                surfaces.push_str(&format!("({area:?},{id:?},{module}::view),\n"))
            }
        }
    }
    code.push_str(&format!(
        "const VIEWS:&[SourceView]=&[{entries}];\nconst SURFACES:&[SourceSurface]=&[{surfaces}];\n\
        fn install_activity(bundle:&mut po_ui_templates::bundle::Bundle)->Result<(),String>{{let _=&bundle;{activity}Ok(())}}"
    ));
    fs::write(
        PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("views.rs"),
        code,
    )
    .unwrap();
}
