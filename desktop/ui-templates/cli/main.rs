//! Author tool for trusted local source only. The installation directory contains data only.
use po_ui_templates::{
    package::{Manifest, decode},
    sidebar::Sidebar,
};
use std::{env, fs, io::Write, path::Path};
type SourceView = (&'static str, fn() -> Sidebar);
include!(concat!(env!("OUT_DIR"), "/views.rs"));

fn publish(path: &Path, bytes: &[u8]) -> Result<(), Box<dyn std::error::Error>> {
    let mut file = tempfile::NamedTempFile::new_in(path.parent().ok_or("missing parent")?)?;
    file.write_all(bytes)?;
    file.write_all(b"\n")?;
    file.persist(path)?;
    Ok(())
}
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let dir = env::args_os()
        .nth(1)
        .map(std::path::PathBuf::from)
        .ok_or("usage: puppyone-template <output-directory>/<package-id>")?;
    let id = dir
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or("invalid package path")?;
    let manifest = serde_json::to_vec_pretty(&Manifest {
        id: id.into(),
        schema_version: 1,
        target: "agent_sidebar".into(),
        views: VIEWS.iter().map(|(id, _)| id.to_string()).collect(),
    })?;
    Manifest::parse(&manifest, id)?;
    let mut output = Vec::new();
    for (name, make) in VIEWS {
        let view = make().export().map_err(|e| format!("{name}.rs: {e}"))?;
        let bytes = serde_json::to_vec_pretty(&view)?;
        decode(&bytes, None)?;
        output.push((name, bytes));
    }
    let views = dir.join("agent_sidebar");
    fs::create_dir_all(&views)?;
    for (name, bytes) in output {
        publish(&views.join(format!("{name}.json")), &bytes)?;
    }
    publish(&dir.join("manifest.json"), &manifest)?;
    println!("Exported {} views to {}", VIEWS.len(), dir.display());
    Ok(())
}
