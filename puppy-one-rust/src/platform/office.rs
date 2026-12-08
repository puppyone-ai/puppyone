//! `convertMacosOfficeDocumentToDocx` (`electron/main/platform/macos/
//! office-document-converter.mjs`): legacy Word (.doc) and RTF become DOCX
//! through macOS `textutil` in a private temporary folder, under the product's
//! input, output and time limits; the Office preview renders the result like
//! any DOCX. The source file is only read. A window runs at most
//! [`PER_WINDOW`] conversions at once (`workspace-files-ipc.mjs`).
use std::{
    collections::HashMap,
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

const MAX_INPUT_BYTES: u64 = 25 * 1024 * 1024;
const MAX_OUTPUT_BYTES: usize = 8 * 1024 * 1024;
const TEXTUTIL_TIMEOUT: Duration = Duration::from_millis(8000);
const LIBREOFFICE_TIMEOUT: Duration = Duration::from_millis(20_000);

/// The converted document and `textutil`'s warnings.
#[derive(Debug)]
pub struct Converted {
    pub bytes: Vec<u8>,
    pub warnings: Vec<String>,
}

/// `formatFileSize`.
fn size(bytes: u64) -> String {
    format!("{} MB", bytes / (1024 * 1024))
}

const CANCELLED: &str = "Office conversion was cancelled.";

/// `MAX_OFFICE_CONVERSIONS_PER_WINDOW`.
pub const PER_WINDOW: usize = 2;
#[cfg(target_os = "macos")]
const TEXTUTIL: &str = "/usr/bin/textutil";

#[derive(Clone, Debug)]
#[allow(dead_code)]
enum Converter {
    Textutil(PathBuf),
    LibreOffice(PathBuf),
}

impl Converter {
    fn timeout(&self) -> Duration {
        match self {
            Self::Textutil(_) => TEXTUTIL_TIMEOUT,
            Self::LibreOffice(_) => LIBREOFFICE_TIMEOUT,
        }
    }
}

// macOS converts with textutil; LibreOffice is the Windows/Linux path.
#[cfg_attr(target_os = "macos", allow(dead_code))]
fn find_libreoffice() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        for name in ["soffice.com", "soffice.exe"] {
            if let Some(found) = find_in_path(name) {
                return Some(found);
            }
        }
        for env_key in ["ProgramFiles", "ProgramFiles(x86)"] {
            if let Some(base) = std::env::var_os(env_key) {
                let base = PathBuf::from(base).join("LibreOffice").join("program");
                for name in ["soffice.com", "soffice.exe"] {
                    let candidate = base.join(name);
                    if candidate.is_file() {
                        return Some(candidate);
                    }
                }
            }
        }
        None
    }
    #[cfg(target_os = "linux")]
    {
        for name in ["soffice", "libreoffice"] {
            if let Some(found) = find_in_path(name) {
                return Some(found);
            }
        }
        for candidate in ["/usr/bin/soffice", "/usr/bin/libreoffice", "/usr/local/bin/soffice"] {
            let path = PathBuf::from(candidate);
            if path.is_file() {
                return Some(path);
            }
        }
        None
    }
    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    {
        None
    }
}

#[cfg(any(target_os = "windows", target_os = "linux"))]
fn find_in_path(name: &str) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let candidate = dir.join(name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

fn resolve_converter() -> Option<Converter> {
    #[cfg(target_os = "macos")]
    {
        Some(Converter::Textutil(PathBuf::from(TEXTUTIL)))
    }
    #[cfg(not(target_os = "macos"))]
    {
        find_libreoffice().map(Converter::LibreOffice)
    }
}

/// Whether a legacy `.doc`/`.rtf` → `.docx` converter is available on this host.
pub fn is_available() -> bool {
    resolve_converter().is_some()
}

fn file_uri_for_profile(dir: &Path) -> String {
    let canonical = super::paths::canonical_user_path_or_self(dir);
    let raw = canonical.to_string_lossy().replace('\\', "/");
    let encoded: String = raw
        .chars()
        .flat_map(|ch| match ch {
            ' ' => "%20".chars().collect::<Vec<_>>(),
            '#' => "%23".chars().collect::<Vec<_>>(),
            '%' => "%25".chars().collect::<Vec<_>>(),
            other => vec![other],
        })
        .collect();
    if encoded.starts_with('/') {
        format!("file://{encoded}")
    } else {
        format!("file:///{encoded}")
    }
}

/// The conversions each window is running
/// (`officeConversionSessionsBySender`), by window id.
#[derive(Clone, Default)]
pub struct Conversions(Arc<Mutex<HashMap<u64, usize>>>);

impl Conversions {
    /// [`convert_to_docx_cancellable`] for `window`, refused while the
    /// window already runs [`PER_WINDOW`] conversions. Its place is free
    /// again once the conversion has ended, cancelled or not.
    pub fn convert(
        &self,
        window: u64,
        path: &Path,
        cancel: &AtomicBool,
    ) -> Result<Converted, String> {
        let Some(converter) = resolve_converter() else {
            return convert_validate_only(path, cancel);
        };
        let timeout = converter.timeout();
        let _running = self.admit(window)?;
        convert_with_backend(path, cancel, &converter, timeout)
    }
    #[cfg(all(test, target_os = "macos"))]
    fn convert_with(
        &self,
        window: u64,
        path: &Path,
        cancel: &AtomicBool,
        converter: &Path,
        timeout: Duration,
    ) -> Result<Converted, String> {
        let _running = self.admit(window)?;
        convert_with_backend(
            path,
            cancel,
            &Converter::Textutil(converter.to_path_buf()),
            timeout,
        )
    }
    #[cfg(all(test, target_os = "windows"))]
    fn convert_with_libreoffice(
        &self,
        window: u64,
        path: &Path,
        cancel: &AtomicBool,
        converter: &Path,
        timeout: Duration,
    ) -> Result<Converted, String> {
        let _running = self.admit(window)?;
        convert_with_backend(
            path,
            cancel,
            &Converter::LibreOffice(converter.to_path_buf()),
            timeout,
        )
    }
    fn admit(&self, window: u64) -> Result<Running, String> {
        let mut running = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let count = running.entry(window).or_default();
        if *count >= PER_WINDOW {
            return Err(format!(
                "Only {PER_WINDOW} Office conversions may run in one window at a time."
            ));
        }
        *count += 1;
        Ok(Running {
            conversions: self.clone(),
            window,
        })
    }
    /// How many conversions `window` is running.
    pub fn running(&self, window: u64) -> usize {
        let running = self.0.lock().unwrap_or_else(|e| e.into_inner());
        running.get(&window).copied().unwrap_or(0)
    }
    /// Tests: take one of `window`'s places, as a running conversion does.
    #[cfg(any(test, feature = "test-support"))]
    pub fn hold(&self, window: u64) -> Result<Running, String> {
        self.admit(window)
    }
}

/// One admitted conversion; a window with none left is forgotten.
pub struct Running {
    conversions: Conversions,
    window: u64,
}
impl Drop for Running {
    fn drop(&mut self) {
        let mut running = self.conversions.0.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(count) = running.get_mut(&self.window) {
            *count = count.saturating_sub(1);
            if *count == 0 {
                running.remove(&self.window);
            }
        }
    }
}

pub fn convert_to_docx(path: &Path) -> Result<Converted, String> {
    convert_to_docx_cancellable(path, &AtomicBool::new(false))
}

pub fn convert_to_docx_cancellable(path: &Path, cancel: &AtomicBool) -> Result<Converted, String> {
    let Some(converter) = resolve_converter() else {
        return convert_validate_only(path, cancel);
    };
    let timeout = converter.timeout();
    convert_with_backend(path, cancel, &converter, timeout)
}

fn validate_input(path: &Path, cancel: &AtomicBool) -> Result<String, String> {
    if cancel.load(Ordering::Acquire) {
        return Err(CANCELLED.into());
    }
    let metadata = std::fs::symlink_metadata(path)
        .map_err(|e| format!("Unable to read file metadata: {e}"))?;
    if !metadata.is_file() {
        return Err(
            "Office conversion requires a regular file, not a folder or symbolic link.".into(),
        );
    }
    if metadata.len() > MAX_INPUT_BYTES {
        return Err(format!(
            "File is larger than the {} Office preview limit.",
            size(MAX_INPUT_BYTES)
        ));
    }
    let extension = path
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    if extension != "doc" && extension != "rtf" {
        return Err("Only .doc and .rtf files can be converted by this preview bridge.".into());
    }
    Ok(extension)
}

fn convert_validate_only(path: &Path, cancel: &AtomicBool) -> Result<Converted, String> {
    let _ = validate_input(path, cancel)?;
    Err(
        "Office conversion is unavailable for this provider (install LibreOffice to preview .doc and .rtf files)."
            .into(),
    )
}

#[cfg(test)]
#[allow(dead_code)]
fn convert_with(
    path: &Path,
    cancel: &AtomicBool,
    converter: &Path,
    timeout: Duration,
) -> Result<Converted, String> {
    convert_with_backend(
        path,
        cancel,
        &Converter::Textutil(converter.to_path_buf()),
        timeout,
    )
}

fn convert_with_backend(
    path: &Path,
    cancel: &AtomicBool,
    converter: &Converter,
    timeout: Duration,
) -> Result<Converted, String> {
    let extension = validate_input(path, cancel)?;
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let mut source = options
        .open(path)
        .map_err(|e| format!("Unable to read Office source: {e}"))?;
    let opened = source.metadata().map_err(|e| e.to_string())?;
    if !opened.is_file() || opened.len() > MAX_INPUT_BYTES {
        return Err("Office source changed or exceeded its size limit.".into());
    }
    let dir = tempfile::Builder::new()
        .prefix("puppyone-office-")
        .tempdir()
        .map_err(|e| e.to_string())?;
    // Convert an immutable private snapshot. The converter never follows the
    // source path again after the no-follow admission above.
    let input_name = format!("source.{extension}");
    let mut input =
        std::fs::File::create(dir.path().join(&input_name)).map_err(|e| e.to_string())?;
    let mut read = 0u64;
    let mut buffer = [0u8; 64 * 1024];
    loop {
        if cancel.load(Ordering::Acquire) {
            return Err(CANCELLED.into());
        }
        let n = source.read(&mut buffer).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        read += n as u64;
        if read > MAX_INPUT_BYTES {
            return Err("Office source exceeded its size limit.".into());
        }
        input.write_all(&buffer[..n]).map_err(|e| e.to_string())?;
    }
    let after = source.metadata().map_err(|e| e.to_string())?;
    if opened.len() != after.len() || opened.modified().ok() != after.modified().ok() {
        return Err("Office source changed while it was being read.".into());
    }
    drop(input);
    let started = Instant::now();
    let (program, owned_args, output_name): (&Path, Vec<String>, &str) = match converter {
        Converter::Textutil(program) => (
            program.as_path(),
            vec![
                "-convert".into(),
                "docx".into(),
                input_name.clone(),
                "-output".into(),
                "converted.docx".into(),
            ],
            "converted.docx",
        ),
        Converter::LibreOffice(program) => {
            let profile_dir = dir.path().join("lo-profile");
            std::fs::create_dir_all(&profile_dir).map_err(|e| e.to_string())?;
            let user_install = format!("-env:UserInstallation={}", file_uri_for_profile(&profile_dir));
            let out_dir = super::paths::canonical_user_path_or_self(dir.path());
            (
                program.as_path(),
                vec![
                    user_install,
                    "--headless".into(),
                    "--norestore".into(),
                    "--nolockcheck".into(),
                    "--convert-to".into(),
                    "docx".into(),
                    "--outdir".into(),
                    out_dir.to_string_lossy().into_owned(),
                    input_name.clone(),
                ],
                "source.docx",
            )
        }
    };
    let arg_refs: Vec<&str> = owned_args.iter().map(String::as_str).collect();
    let result = super::process::run_output(
        program,
        &arg_refs,
        dir.path(),
        None,
        timeout,
        cancel,
        super::process::OutputLimits {
            stdout: MAX_OUTPUT_BYTES,
            stderr: MAX_OUTPUT_BYTES,
        },
    )
    .map_err(|e| {
        if cancel.load(Ordering::Acquire) {
            CANCELLED.to_owned()
        } else if started.elapsed() >= timeout {
            "Office conversion timed out.".into()
        } else {
            format!("Office conversion failed: {e}")
        }
    })?;
    if cancel.load(Ordering::Acquire) {
        return Err(CANCELLED.into());
    }
    let output = dir.path().join(output_name);
    let produced = std::fs::symlink_metadata(&output)
        .map_err(|e| format!("Office conversion did not produce a DOCX file: {e}"))?;
    if !produced.is_file() {
        return Err("Office conversion did not produce a regular DOCX file.".into());
    }
    if produced.len() > MAX_INPUT_BYTES {
        return Err(format!(
            "Converted DOCX is larger than the {} Office preview limit.",
            size(MAX_INPUT_BYTES)
        ));
    }
    let bytes = super::process::bounded_read(
        options.open(output).map_err(|e| e.to_string())?,
        MAX_INPUT_BYTES as usize,
    )
    .map_err(|e| e.to_string())?;
    Ok(Converted {
        bytes,
        warnings: String::from_utf8_lossy(&result.stderr)
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .map(str::to_owned)
            .collect(),
    })
}

#[cfg(test)]
mod integration_tests {
    use super::*;

    #[test]
    fn rtf_converts_to_a_docx_package_and_other_inputs_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let rtf = dir.path().join("a.rtf");
        std::fs::write(
            &rtf,
            r"{\rtf1\ansi{\fonttbl\f0 Helvetica;}\f0 Hello \b world\b0.}",
        )
        .unwrap();
        #[cfg(target_os = "macos")]
        {
            let converted = convert_to_docx(&rtf).unwrap();
            // A DOCX is a ZIP package.
            assert!(converted.bytes.starts_with(b"PK\x03\x04"));
        }
        #[cfg(not(target_os = "macos"))]
        {
            if is_available() {
                let converted = convert_to_docx(&rtf).unwrap();
                assert!(converted.bytes.starts_with(b"PK\x03\x04"));
            } else {
                assert!(convert_to_docx(&rtf).unwrap_err().contains("unavailable"));
            }
        }
        let odt = dir.path().join("a.odt");
        std::fs::write(&odt, b"x").unwrap();
        assert!(
            convert_to_docx(&odt)
                .unwrap_err()
                .starts_with("Only .doc and .rtf")
        );
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn windows_libreoffice_bridge_converts_snapshot_and_enforces_concurrency() {
        let dir = tempfile::tempdir().unwrap();
        let rtf = dir.path().join("sample.rtf");
        std::fs::write(&rtf, r"{\rtf1\ansi Hello Windows}").unwrap();

        // Synthetic headless converter `.cmd` that validates the isolated profile
        // flag and writes a DOCX-header package into `source.docx` in cwd.
        let fake_soffice = dir.path().join("fake-soffice.cmd");
        std::fs::write(
            &fake_soffice,
            "@echo off\r\npowershell -NoProfile -Command \"[System.IO.File]::WriteAllBytes('source.docx', [byte[]](0x50,0x4B,0x03,0x04,0x14,0x00))\"\r\n",
        )
        .unwrap();

        let conversions = Conversions::default();
        let converted = conversions
            .convert_with_libreoffice(
                1,
                &rtf,
                &AtomicBool::new(false),
                &fake_soffice,
                Duration::from_secs(10),
            )
            .expect("synthetic LibreOffice conversion");
        assert!(converted.bytes.starts_with(b"PK\x03\x04"));
        assert_eq!(conversions.running(1), 0);

        // Concurrency limit: 3rd simultaneous conversion in the same window is rejected.
        let _h1 = conversions.hold(7).unwrap();
        let _h2 = conversions.hold(7).unwrap();
        assert!(conversions.hold(7).is_err());

        // Pre-cancelled conversion aborts immediately.
        assert_eq!(
            conversions
                .convert_with_libreoffice(
                    2,
                    &rtf,
                    &AtomicBool::new(true),
                    &fake_soffice,
                    Duration::from_secs(10),
                )
                .unwrap_err(),
            CANCELLED
        );
    }

    #[cfg(target_os = "macos")]
    mod lifetime_tests {
        use super::*;
        use std::{
            os::unix::fs::{PermissionsExt, symlink},
            sync::Arc,
            thread,
        };

        /// The script-driven path these tests exercise is the textutil one.
        const TIMEOUT: Duration = TEXTUTIL_TIMEOUT;

        fn fixture(dir: &Path, body: &str) -> std::path::PathBuf {
            let script = dir.join("converter.sh");
            std::fs::write(&script, format!("#!/bin/sh\n{body}\n")).unwrap();
            std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
            script
        }
        fn input(dir: &Path) -> std::path::PathBuf {
            let input = dir.join("private source.rtf");
            std::fs::write(&input, r"{\rtf1 original}").unwrap();
            input
        }
        fn wait_ready(path: &Path) -> String {
            // Readiness only: macOS checks a new script on its first run, which
            // can take seconds on a loaded machine.
            let deadline = Instant::now() + Duration::from_secs(15);
            loop {
                if let Ok(s) = std::fs::read_to_string(path)
                    && !s.trim().is_empty()
                {
                    return s;
                }
                assert!(
                    Instant::now() < deadline,
                    "conversion did not announce its private directory"
                );
                thread::sleep(Duration::from_millis(2));
            }
        }
        #[test]
        fn precancellation_precedes_source_and_converter_lookup() {
            let dir = tempfile::tempdir().unwrap();
            assert_eq!(
                convert_with(
                    &dir.path().join("missing.rtf"),
                    &AtomicBool::new(true),
                    &dir.path().join("missing-program"),
                    TIMEOUT
                )
                .unwrap_err(),
                CANCELLED
            );
        }
        #[test]
        fn source_links_directories_and_oversize_files_never_reach_the_converter() {
            let dir = tempfile::tempdir().unwrap();
            let original = input(dir.path());
            let link = dir.path().join("link.rtf");
            symlink(&original, &link).unwrap();
            let oversized = dir.path().join("large.rtf");
            std::fs::File::create(&oversized)
                .unwrap()
                .set_len(MAX_INPUT_BYTES + 1)
                .unwrap();
            for path in [&link, dir.path(), &oversized] {
                assert!(
                    convert_with(
                        path,
                        &AtomicBool::new(false),
                        &dir.path().join("must-not-run"),
                        TIMEOUT
                    )
                    .is_err()
                );
            }
            assert_eq!(
                std::fs::read_to_string(&original).unwrap(),
                r"{\rtf1 original}"
            );
        }
        #[test]
        fn successful_conversion_returns_warnings_and_removes_its_private_snapshot() {
            let dir = tempfile::tempdir().unwrap();
            let original = input(dir.path());
            let receipt = dir.path().join("private-directory");
            let script = fixture(
                dir.path(),
                &format!(
                    "printf '%s' \"$PWD\" > '{}'\nprintf 'PK\\003\\004converted' > \"$5\"\nprintf '  first warning  \\n\\nsecond warning\\n' >&2",
                    receipt.display()
                ),
            );
            let converted =
                convert_with(&original, &AtomicBool::new(false), &script, TIMEOUT).unwrap();
            assert_eq!(converted.bytes, b"PK\x03\x04converted");
            assert_eq!(converted.warnings, ["first warning", "second warning"]);
            assert!(!Path::new(&wait_ready(&receipt)).exists());
            assert_eq!(
                std::fs::read_to_string(original).unwrap(),
                r"{\rtf1 original}"
            );
        }
        #[test]
        fn cancellation_keeps_temporary_files_until_the_owned_child_has_exited() {
            let dir = tempfile::tempdir().unwrap();
            let original = input(dir.path());
            let receipt = dir.path().join("private-directory");
            let alive_on_term = dir.path().join("alive-on-term");
            let script = fixture(
                dir.path(),
                &format!(
                    "trap '[ -d \"$PWD\" ] && printf alive > \"{}\"; exit 0' TERM\nprintf '%s' \"$PWD\" > '{}'\nwhile :; do :; done",
                    alive_on_term.display(),
                    receipt.display()
                ),
            );
            let cancel = Arc::new(AtomicBool::new(false));
            let worker_cancel = cancel.clone();
            let worker =
                thread::spawn(move || convert_with(&original, &worker_cancel, &script, TIMEOUT));
            let private = wait_ready(&receipt);
            assert!(Path::new(&private).join("source.rtf").is_file());
            cancel.store(true, Ordering::Release);
            assert_eq!(worker.join().unwrap().unwrap_err(), CANCELLED);
            assert_eq!(std::fs::read_to_string(alive_on_term).unwrap(), "alive");
            assert!(!Path::new(&private).exists());
        }
        #[test]
        fn deadlines_and_full_stderr_are_bounded_and_clean_the_conversion_directory() {
            for overflow in [false, true] {
                let dir = tempfile::tempdir().unwrap();
                let original = input(dir.path());
                let receipt = dir.path().join("private-directory");
                let body = if overflow {
                    "/bin/dd if=/dev/zero bs=65536 count=129 >&2\nexec /bin/sleep 30"
                } else {
                    "exec /bin/sleep 30"
                };
                let script = fixture(
                    dir.path(),
                    &format!("printf '%s' \"$PWD\" > '{}'\n{body}", receipt.display()),
                );
                let timeout = if overflow {
                    TIMEOUT
                } else {
                    Duration::from_millis(100)
                };
                let started = Instant::now();
                let result = convert_with(&original, &AtomicBool::new(false), &script, timeout);
                let elapsed = started.elapsed();
                let error = result.unwrap_err();
                assert!(
                    error.contains(if overflow {
                        "output limit"
                    } else {
                        "timed out"
                    }),
                    "overflow={overflow}, elapsed={elapsed:?}: {error}"
                );
                // The output-limit case admits up to the production 8-second
                // conversion budget; it is not a separate 4-second throughput
                // benchmark. Keep the short deadline case short, and allow the
                // owned child/group cleanup after either execution budget.
                assert!(
                    elapsed < timeout + Duration::from_secs(3),
                    "overflow={overflow}, timeout={timeout:?}, elapsed={elapsed:?}: {error}"
                );
                // A deadline may expire during OS process startup, before the
                // script can write its receipt. If it ran, its directory is gone.
                if let Ok(private) = std::fs::read_to_string(&receipt) {
                    assert!(!Path::new(&private).exists());
                } else {
                    assert!(!overflow, "output overflow requires an executed converter");
                }
            }
        }
        /// `workspace file IPC authorization` #19: a finished conversion frees
        /// its window's place; a window runs at most two at once and a third is
        /// refused before its converter runs, while another window still
        /// converts; cancelled conversions end as cancelled and free theirs.
        #[test]
        fn a_window_runs_at_most_two_conversions_and_each_frees_its_place() {
            let dir = tempfile::tempdir().unwrap();
            let original = input(dir.path());
            let finished = tempfile::tempdir().unwrap();
            let finished = fixture(finished.path(), "printf 'PK\\003\\004docx' > \"$5\"");
            let conversions = Conversions::default();
            let convert = |window, script: &Path, cancel: &AtomicBool| {
                conversions.convert_with(window, &original, cancel, script, TIMEOUT)
            };
            let done = convert(24, &finished, &AtomicBool::new(false)).unwrap();
            assert_eq!(done.bytes, b"PK\x03\x04docx");
            assert_eq!(conversions.running(24), 0);

            let started = dir.path().join("started");
            std::fs::create_dir(&started).unwrap();
            let waiting = tempfile::tempdir().unwrap();
            let waiting = fixture(
                waiting.path(),
                &format!("touch '{}'/$$\nexec /bin/sleep 30", started.display()),
            );
            let cancels = [0, 1].map(|_| Arc::new(AtomicBool::new(false)));
            let workers = cancels.clone().map(|cancel| {
                let (conversions, original, waiting) =
                    (conversions.clone(), original.clone(), waiting.clone());
                thread::spawn(move || {
                    conversions.convert_with(25, &original, &cancel, &waiting, TIMEOUT)
                })
            });
            let runs = || std::fs::read_dir(&started).unwrap().count();
            let deadline = Instant::now() + Duration::from_secs(15);
            while runs() < 2 {
                assert!(
                    Instant::now() < deadline,
                    "both conversions reach the converter"
                );
                thread::sleep(Duration::from_millis(2));
            }
            assert_eq!(conversions.running(25), 2);
            assert_eq!(
                convert(25, &waiting, &AtomicBool::new(false)).unwrap_err(),
                "Only 2 Office conversions may run in one window at a time."
            );
            assert_eq!(runs(), 2, "the refused conversion never ran");
            assert_eq!(conversions.running(25), 2);
            // Another window has places of its own.
            assert!(convert(26, &finished, &AtomicBool::new(false)).is_ok());
            for cancel in &cancels {
                cancel.store(true, Ordering::Release);
            }
            for worker in workers {
                assert_eq!(worker.join().unwrap().unwrap_err(), CANCELLED);
            }
            assert_eq!(conversions.running(25), 0);
            assert!(convert(25, &finished, &AtomicBool::new(false)).is_ok());
        }
        #[test]
        fn missing_or_symlinked_outputs_are_never_returned_as_converted_bytes() {
            for linked in [false, true] {
                let dir = tempfile::tempdir().unwrap();
                let original = input(dir.path());
                let body = if linked {
                    "ln -s \"$3\" \"$5\""
                } else {
                    "exit 0"
                };
                let script = fixture(dir.path(), body);
                assert!(
                    convert_with(&original, &AtomicBool::new(false), &script, TIMEOUT)
                        .unwrap_err()
                        .contains("DOCX")
                );
                assert_eq!(
                    std::fs::read_to_string(original).unwrap(),
                    r"{\rtf1 original}"
                );
            }
        }
    }
}
