//! Create an author-only registry. The desktop library never includes this file.
use std::{env, fs, path::PathBuf};

fn main() {
    println!("cargo:rerun-if-env-changed=PUPPYONE_TEMPLATE_SOURCE");
    let dir = env::var_os("PUPPYONE_TEMPLATE_SOURCE")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("examples/official/agent_sidebar"));
    let dir = dir.canonicalize().expect("author source directory");
    println!("cargo:rerun-if-changed={}", dir.display());
    println!("cargo:rustc-env=SIDEBAR_AUTHOR_DIR={}", dir.display());
    let mut sources: Vec<_> = fs::read_dir(dir)
        .expect("list author sources")
        .map(|entry| entry.unwrap().path())
        .filter(|p| p.extension().is_some_and(|s| s == "rs"))
        .collect();
    sources.sort();
    let mut code = String::new();
    let mut entries = String::new();
    for (index, path) in sources.iter().enumerate() {
        let id = path.file_stem().unwrap().to_str().expect("UTF-8 filename");
        assert!(
            !path.is_symlink() && path.is_file(),
            "only regular .rs files"
        );
        code.push_str(&format!("#[path={path:?}] mod file_{index};\n"));
        entries.push_str(&format!("({id:?},file_{index}::view),\n"));
    }
    code.push_str(&format!("const VIEWS: &[SourceView] = &[{entries}];"));
    fs::write(
        PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("views.rs"),
        code,
    )
    .unwrap();
}
