//! Build a source registry for the trusted author CLI only.
use std::{env, fs, path::PathBuf};
fn main() {
    println!("cargo:rerun-if-env-changed=PUPPYONE_TEMPLATE_SOURCE");
    let dir = env::var_os("PUPPYONE_TEMPLATE_SOURCE")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("examples/official/agent_sidebar"))
        .canonicalize()
        .expect("author source directory");
    println!("cargo:rerun-if-changed={}", dir.display());
    println!("cargo:rustc-env=SIDEBAR_AUTHOR_DIR={}", dir.display());
    let areas = [
        "agent_sidebar",
        "agent_bench",
        "chat",
        "panels",
        "terminal",
        "context_drawer",
        "context_drawer/files",
        "context_drawer/screen",
        "context_drawer/browser",
        "context_drawer/history",
        "context_drawer/settings",
        "context_drawer/host_tools",
        "agent_sidebar/components",
    ];
    let multi = areas.iter().any(|area| dir.join(area).is_dir());
    let mut code = format!("const MULTI:bool={multi};\n");
    let (mut entries, mut surfaces) = (String::new(), String::new());
    for area in areas {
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
            let module = format!("file_{area}_{i}").replace('/', "_");
            code.push_str(&format!("#[path={path:?}] mod {module};\n"));
            if area == "agent_sidebar" {
                entries.push_str(&format!("({id:?},{module}::view),\n"))
            } else {
                surfaces.push_str(&format!("({area:?},{id:?},{module}::view),\n"))
            }
        }
    }
    code.push_str(&format!(
        "const VIEWS:&[SourceView]=&[{entries}];\nconst SURFACES:&[SourceSurface]=&[{surfaces}];"
    ));
    fs::write(
        PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("views.rs"),
        code,
    )
    .unwrap();
}
