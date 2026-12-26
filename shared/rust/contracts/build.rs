//! Embeds the built-in data-defined ACP products: every directory under
//! `assets/agents/acp/` (an `agent.json` and its icon) becomes one entry of
//! `acp_agents::builtin_acp_agents()`. Adding a product there needs no code.
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

fn main() {
    let manifest = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap());
    let root = manifest.join("../../../assets/agents/acp");
    println!("cargo:rerun-if-changed={}", root.display());
    let mut entries = String::from("&[\n");
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(&root)
        .map(|read| read.filter_map(Result::ok).map(|e| e.path()).filter(|p| p.is_dir()).collect())
        .unwrap_or_default();
    dirs.sort();
    for dir in dirs {
        println!("cargo:rerun-if-changed={}", dir.display());
        let id = dir.file_name().unwrap().to_string_lossy().into_owned();
        let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
            .unwrap()
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| p.is_file() && !hidden(p))
            .collect();
        files.sort();
        let _ = writeln!(entries, "    BuiltinAcpAgent {{ id: {id:?}, files: &[");
        for file in files {
            println!("cargo:rerun-if-changed={}", file.display());
            let name = file.file_name().unwrap().to_string_lossy().into_owned();
            let absolute = file.canonicalize().unwrap();
            let _ = writeln!(entries, "        ({name:?}, include_bytes!({:?}).as_slice()),", absolute);
        }
        entries.push_str("    ] },\n");
    }
    entries.push(']');
    let out = PathBuf::from(std::env::var_os("OUT_DIR").unwrap()).join("builtin_acp_agents.rs");
    std::fs::write(out, entries).unwrap();
}

fn hidden(path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.starts_with('.'))
}
