//! Regenerate the built-in v4 packages after editing the public Rust examples.
//! Run cargo run --locked -p po-ui-templates --example pack_compositions
use po_ui_templates::{
    live::{self, Package},
    source::Registry,
    ui::{Input, Session, SessionId, State},
};
use std::{fs, path::Path, process::Command};

fn collect(
    root: &Path,
    source: &Path,
    output: &Path,
    registry: &mut Registry,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut entries = fs::read_dir(source)?.collect::<Result<Vec<_>, _>>()?;
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let path = entry.path();
        if path.is_dir() {
            collect(root, &path, output, registry)?;
        } else if path.extension().is_some_and(|e| e == "jpg" || e == "png") {
            let dest = output.join("static").join(path.strip_prefix(root)?);
            fs::create_dir_all(dest.parent().unwrap())?;
            fs::copy(&path, dest)?;
        } else if path.extension().is_some_and(|e| e == "rs") {
            let name = path.strip_prefix(root)?;
            let bytes = fs::read(&path)?;
            if !registry.add(name, &bytes)? {
                let native = output.join("static").join(name);
                fs::create_dir_all(native.parent().unwrap())?;
                fs::write(native, &bytes)?;
            }
            let dest = output.join("source").join(name);
            fs::create_dir_all(dest.parent().unwrap())?;
            fs::write(dest, bytes)?;
        }
    }
    Ok(())
}
fn main() -> Result<(), Box<dyn std::error::Error>> {
    if live::worker_requested() {
        live::worker_main();
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()?;
    let temp = tempfile::tempdir()?;
    let target = temp.path().join("target");
    let triple = "wasm32-unknown-unknown";
    let status = Command::new("cargo")
        .current_dir(&root)
        .args([
            "build",
            "--locked",
            "-p",
            "puppyone-ui",
            "--target",
            triple,
            "--release",
            "--target-dir",
        ])
        .arg(&target)
        .status()?;
    if !status.success() {
        return Err("portable SDK build failed".into());
    }
    let lib = target.join(triple).join("release");
    for entry in fs::read_dir(root.join("styles"))? {
        let source = entry?.path();
        if !source.join("main.rs").is_file() || source.ends_with("default") {
            continue;
        }
        let id = source.file_name().unwrap().to_str().unwrap();
        let dir = temp.path().join(id);
        let mut registry = Registry::default();
        collect(&source, &source, &dir, &mut registry)?;
        fs::write(
            dir.join("guest.rs"),
            registry.finish().ok_or("no view entry")?,
        )?;
        let status = Command::new("rustc")
            .current_dir(&dir)
            .args([
                "--edition=2024",
                "--target",
                triple,
                "--crate-type=cdylib",
                "--crate-name",
                "agent_view",
                "--extern",
                &format!("puppyone_ui={}", lib.join("libpuppyone_ui.rlib").display()),
                "-L",
                &format!("dependency={}", lib.join("deps").display()),
                "-L",
                &format!("dependency={}", target.join("release/deps").display()),
                "-Copt-level=s",
                "-Cpanic=abort",
                "-Cstrip=symbols",
                "guest.rs",
                "-o",
                "view.wasm",
            ])
            .status()?;
        if !status.success() {
            return Err(format!("failed to compile {id}").into());
        }
        let module = fs::read(dir.join("view.wasm"))?;
        let native = dir.join("static");
        let output = dir.join("published").join(id);
        if !native.exists() {
            fs::create_dir_all(&native)?;
            fs::copy(root.join("styles/default/agent_bench/workbench.rs"), {
                fs::create_dir_all(native.join("agent_bench"))?;
                native.join("agent_bench/workbench.rs")
            })?;
        }
        if !Command::new("cargo")
            .current_dir(&root)
            .env("PUPPYONE_TEMPLATE_SOURCE", &native)
            .args([
                "run",
                "--locked",
                "-q",
                "-p",
                "po-ui-templates",
                "--bin",
                "puppyone-template",
                "--",
            ])
            .arg(&output)
            .arg("--adaptive")
            .status()?
            .success()
        {
            return Err(format!("failed to export {id}").into());
        }
        let bytes = fs::read(output.join("manifest.json"))?;
        let manifest = Package::wrap(&bytes, id, &module)?;
        let pack = Package::parse(&manifest, id)?;
        for dark in [false, true] {
            for n in [0, 8, 160] {
                let input = Input {
                    dark,
                    active: (n > 0).then_some(SessionId(1)),
                    sessions: (1..=n)
                        .map(|i| {
                            Session::new(
                                i,
                                &format!("Chat {i}"),
                                &format!("Project {}", i % 4),
                                [State::Running, State::Waiting, State::Unread, State::Idle]
                                    [i as usize % 4],
                            )
                        })
                        .collect(),
                    ..Default::default()
                };
                live::evaluate(Command::new(std::env::current_exe()?), &module, &input)?;
            }
        }
        let dest = root.join("assets/ui-templates/presets").join(id);
        fs::create_dir_all(&dest)?;
        let old = fs::read(dest.join("manifest.json"))
            .ok()
            .and_then(|bytes| Package::parse(&bytes, id).ok());
        for (area, digest) in pack.base.light.images.iter().chain(&pack.base.dark.images) {
            let name = po_ui_templates::bundle::image_name(area, digest)?;
            fs::create_dir_all(dest.join(area))?;
            fs::copy(output.join(area).join(&name), dest.join(area).join(name))?;
        }
        fs::write(dest.join(pack.module_name()), module)?;
        fs::write(dest.join("manifest.json"), manifest)?;
        if let Some(p) = old.filter(|o| o.digest != pack.digest) {
            let path = dest.join(p.module_name());
            if fs::read(&path).is_ok_and(|b| p.verify(&b).is_ok()) {
                fs::remove_file(path)?;
            }
        }
        println!("Verified {id} on both appearances with 0, 8 and 160 sessions");
    }
    Ok(())
}
