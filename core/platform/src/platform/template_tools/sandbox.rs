//! Local authoring only. First resolve the bundled SDK with no author input.
//! Never retry a failed restricted build or export as an unrestricted command.
use super::*;

fn param(key: &str, path: &Path) -> Result<String, String> {
    let path = path.canonicalize().map_err(|e| format!("{key}: {e}"))?;
    Ok(format!(
        "{key}={}",
        path.to_str().ok_or("invalid author path")?
    ))
}

pub(super) fn export(
    tools: &Tools,
    sdk: &Path,
    source: &Path,
    output: &Path,
    target: &Path,
    cancel: &AtomicBool,
) -> Result<(), String> {
    let sandbox = Path::new("/usr/bin/sandbox-exec");
    let target_str = target.to_str().ok_or("invalid target")?;
    let source_str = source.to_str().ok_or("invalid source")?;
    let output_str = output.to_str().ok_or("invalid output")?;
    let vars = [
        ("CARGO_TARGET_DIR", target_str),
        ("CARGO_TERM_COLOR", "never"),
    ];
    // The SDK directory is content-addressed. Dependency downloads happen
    // only here, using the bundled Cargo files and bundled default sources.
    let ready = sdk.join(".native-ready");
    if !ready.is_file() || !target.join("debug/libpo_ui_templates.rlib").is_file() {
        tools.run(
            &tools.cargo,
            &[
                "build",
                "--quiet",
                "--jobs",
                "4",
                "--lib",
                "-p",
                "po-ui-templates",
            ],
            sdk,
            &vars,
            1800,
            cancel,
        )?;
        fs::write(&ready, b"").map_err(|e| e.to_string())?;
    }
    let home = PathBuf::from(env::var_os("HOME").ok_or("missing home")?);
    let tool_dir = |name: &str, var: &str| {
        tools
            .private
            .as_ref()
            .map(|p| p.join(name))
            .or_else(|| env::var_os(var).map(PathBuf::from))
            .unwrap_or_else(|| home.join(format!(".{name}")))
    };
    let scratch = tempfile::tempdir_in(target).map_err(|e| e.to_string())?;
    let tmp = scratch.path().to_str().ok_or("invalid scratch path")?;
    let policy = r#"(version 1)
(allow default)
(deny network*)
(deny file-write*)
(deny file-read-data (subpath (param "HOME_DIR")) (subpath "/Users") (subpath "/private/tmp") (subpath "/private/var/folders") (subpath "/Volumes"))
(allow file-read-data (subpath (param "SDK")) (subpath (param "SOURCE")) (subpath (param "TARGET"))
 (subpath (param "TOOLS")) (subpath (param "RUSTUP")) (subpath (string-append (param "CARGO") "/registry"))
 (subpath (string-append (param "CARGO") "/git")) (literal (string-append (param "CARGO") "/config.toml")))
(allow file-read-data file-write* (subpath (param "TARGET")) (literal "/dev/null")
 (subpath (string-append (param "RUSTUP") "/tmp"))
 (literal (string-append (param "CARGO") "/.package-cache"))
 (literal (string-append (param "CARGO") "/.package-cache-mutate"))
 (literal (string-append (param "CARGO") "/.global-cache"))
 (literal (string-append (param "CARGO") "/.global-cache-journal")))"#;
    let params = [
        param("HOME_DIR", &home)?,
        param("TOOLS", tools.cargo.parent().ok_or("invalid cargo path")?)?,
        param("RUSTUP", &tool_dir("rustup", "RUSTUP_HOME"))?,
        param("CARGO", &tool_dir("cargo", "CARGO_HOME"))?,
        param("SDK", sdk)?,
        param("SOURCE", source)?,
        param("TARGET", target)?,
    ];
    let mut args = Vec::new();
    for item in &params {
        args.extend(["-D", item.as_str()]);
    }
    args.extend([
        "-p",
        policy,
        tools.cargo.to_str().ok_or("invalid cargo path")?,
        "build",
        "--offline",
        "--quiet",
        "--jobs",
        "4",
        "--bin",
        "puppyone-template",
    ]);
    let mut env = vars.to_vec();
    env.extend([("TMPDIR", tmp), ("PUPPYONE_TEMPLATE_SOURCE", source_str)]);
    tools.run(sandbox, &args, sdk, &env, 1800, cancel)?;

    // Author Rust executes only here. It has no access to the Cargo cache,
    // the original draft, other styles, or previously published snapshots.
    let exporter = target.join("debug/puppyone-template");
    fs::create_dir_all(output).map_err(|e| e.to_string())?;
    let policy = r#"(version 1)
(deny default)
(allow process-exec (literal (param "EXPORTER")))
(allow sysctl-read file-read-metadata file-map-executable)
(allow file-read* (subpath "/System/Volumes/Preboot/Cryptexes") (subpath "/private/preboot/Cryptexes"))
(allow file-read* (literal "/") (subpath "/System") (subpath "/usr/lib") (subpath "/dev") (literal (param "EXPORTER")) (subpath (param "SOURCE")))
(allow file-read* file-write* (subpath (param "OUTPUT")) (literal "/dev/null"))"#;
    tools.run(
        sandbox,
        &[
            "-D",
            &param("EXPORTER", &exporter)?,
            "-D",
            &param("SOURCE", source)?,
            "-D",
            &param("OUTPUT", output)?,
            "-p",
            policy,
            exporter.to_str().ok_or("invalid exporter")?,
            output_str,
            "--adaptive",
        ],
        source,
        &[("TMPDIR", output_str)],
        20,
        cancel,
    )
}

#[cfg(test)]
mod integration_tests {
    use super::*;
    #[test]
    fn native_preview_can_export_but_cannot_access_neighbouring_files() {
        let cache = tempfile::tempdir().unwrap();
        let dir = cache.path();
        let sdk = dir.join("kit");
        let src = dir.join("static");
        let out = dir.join("output");
        fs::create_dir_all(sdk.join("src")).unwrap();
        fs::create_dir_all(&src).unwrap();
        fs::write(sdk.join("Cargo.toml"), "[package]\nname='po-ui-templates'\nversion='0.1.0'\nedition='2024'\n[[bin]]\nname='puppyone-template'\npath='src/main.rs'\n").unwrap();
        fs::write(sdk.join("src/lib.rs"), "").unwrap();
        fs::write(dir.join("private"), "private").unwrap();
        fs::write(
            sdk.join("src/main.rs"),
            r#"
        fn main(){
            let source=std::path::Path::new(env!("PUPPYONE_TEMPLATE_SOURCE"));
            assert!(std::fs::read(source.join("../private")).is_err());
            assert!(std::fs::write(source.join("../escaped"),"no").is_err());
            let out=std::path::PathBuf::from(std::env::args_os().nth(1).unwrap());
            std::fs::write(out.join("ok"), "success").unwrap();
        }"#,
        )
        .unwrap();
        build(dir, &sdk, &src, &out, &AtomicBool::new(false)).unwrap();
        assert_eq!(fs::read(out.join("ok")).unwrap(), b"success");
        assert!(!dir.join("escaped").exists());
        fs::write(sdk.join("src/main.rs"),r#"fn main(){println!("{}",include_str!(concat!(env!("PUPPYONE_TEMPLATE_SOURCE"), "/../private")));}"#).unwrap();
        assert!(
            build(dir, &sdk, &src, &out, &AtomicBool::new(false))
                .unwrap_err()
                .contains("Operation not permitted")
        );
    }
}
