//! Regenerate the built-in v4 packages after editing the public Rust examples.
//! Run cargo run --locked -p po-ui-templates --example pack_compositions
use po_ui_templates::{
    bundle::{Adaptive, Bundle},
    live::{self, Package},
    source::Registry,
    surface::Region,
    ui::{Input, Session, SessionId, State},
};
use std::{fs, path::Path, process::Command};

// Embed only the public author files from the checked-in, trusted examples.
// User-installed packages are always loaded as data by the client.
macro_rules! native_presets {
    ($($preset:ident),+) => {
        $(mod $preset {
            pub mod colors {
                include!(concat!("../../puppyone-ui/compositions/", stringify!($preset), "/theme.rs"));
            }
            pub mod activity {
                include!(concat!("../../puppyone-ui/compositions/", stringify!($preset), "/chat/activity.rs"));
            }
            pub mod markdown {
                include!(concat!("../../puppyone-ui/compositions/", stringify!($preset), "/chat/markdown.rs"));
            }
            pub mod composer {
                include!(concat!("../../puppyone-ui/compositions/", stringify!($preset), "/chat/composer.rs"));
            }
        })+
        fn native_parts(id: &str, dark: bool) -> Result<Bundle, String> {
            po_ui_templates::for_appearance(dark, || {
                let mut b = Bundle {schema_version:2, id:id.into(), ..Default::default()};
                match id {
                    $(stringify!($preset) => {
                        b.theme = Some(po_ui_templates::theme::Snapshot::capture($preset::colors::theme)?);
                        b.templates.insert(Region::Activity, $preset::activity::view().export(Region::Activity)?);
                        b.templates.insert(Region::Markdown, $preset::markdown::view().export(Region::Markdown)?);
                        b.templates.insert(Region::Composer, $preset::composer::view().export(Region::Composer)?);
                    })+
                    _ => return Err(format!("missing native parts for {id}")),
                }
                Ok(b)
            })
        }
    }
}
native_presets!(headline, receipt, board, wall, metro);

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
        } else if path.extension().is_some_and(|e| e == "rs") {
            let name = path.strip_prefix(root)?;
            let bytes = fs::read(&path)?;
            registry.add(name, &bytes)?;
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
    for entry in fs::read_dir(root.join("desktop/puppyone-ui/compositions"))? {
        let source = entry?.path();
        if !source.is_dir() {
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
        let bytes = serde_json::to_vec(&Adaptive {
            schema_version: 3,
            id: id.into(),
            light: native_parts(id, false)?,
            dark: native_parts(id, true)?,
        })?;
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
