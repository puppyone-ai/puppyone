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
        let converted = convert_with(&original, &AtomicBool::new(false), &script, TIMEOUT).unwrap();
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
