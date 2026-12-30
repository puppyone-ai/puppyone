#[allow(unused_imports)]
use super::*;

#[path = "probe_tree.rs"]
mod tree_tests;

#[test]
fn a_saturated_probe_queue_respects_deadlines_and_cancellation_before_launch() {
    use crate::agent::application::tests_support::run_local;
    use crate::agent::runtime::tasks::Canceller;
    run_local(async {
        tokio::time::pause();
        let slots = Semaphore::new(1);
        let busy = slots.acquire().await.unwrap();
        let cancel = Canceller::new();
        // The missing executable would return a spawn error if we reached it.
        let file = "/missing/queued-probe";
        let options = ProbeOptions {
            signal: Some(cancel.signal()),
            ..Default::default()
        };
        let queued = run_with_slots(file, &[], options, &slots);
        tokio::pin!(queued);
        assert!(futures_util::poll!(&mut queued).is_pending());
        cancel.cancel(AgentError::new("cancel queued probe"));
        assert!(queued.await.unwrap_err().message.contains("cancelled"));
        let error = run_with_slots(file, &[], ProbeOptions::default(), &slots)
            .await
            .unwrap_err();
        assert!(error.message.contains("timed out"));
        drop(busy);
        assert_eq!(slots.available_permits(), 1);
    });
}

#[cfg(unix)]
#[path = "probe_lifecycle_tests.rs"]
mod lifecycle_tests;

#[cfg(unix)]
mod unix_tests {
    use super::*;
    use crate::agent::application::tests_support::run_local;
    use std::pin::Pin;
    use std::task::{Context, Poll};
    use tokio::io::ReadBuf;

    struct ByteChunks<'a>(&'a [u8]);
    impl AsyncRead for ByteChunks<'_> {
        fn poll_read(
            mut self: Pin<&mut Self>,
            _: &mut Context<'_>,
            buf: &mut ReadBuf<'_>,
        ) -> Poll<std::io::Result<()>> {
            if !self.0.is_empty() && buf.remaining() > 0 {
                buf.put_slice(&self.0[..1]);
                self.0 = &self.0[1..];
            }
            Poll::Ready(Ok(()))
        }
    }
    #[test]
    fn unicode_probe_output_survives_byte_chunks_and_real_pipe_boundaries() {
        run_local(async {
            let text = "PATH=/工具/命令/bin\0";
            let bytes = read_bounded(
                ByteChunks(text.as_bytes()),
                Arc::new(AtomicUsize::new(0)),
                100,
            )
            .await
            .unwrap();
            assert_eq!(bytes, text.as_bytes());
            // Also exercise the public child-process path with more than one
            // read buffer, including multi-byte scalars spanning its boundary.
            let directory = tempfile::tempdir().unwrap();
            let file = directory.path().join("unicode.txt");
            let expected = text.repeat(1_024);
            std::fs::write(&file, &expected).unwrap();
            let result = run_bounded_process_probe(
                "/bin/cat",
                &[file.to_string_lossy().into_owned()],
                ProbeOptions {
                    max_output_bytes: expected.len(),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
            assert_eq!(result.stdout, expected);
            assert_eq!(result.code, Some(0));
            assert!(result.stderr.is_empty());
        });
    }
}

#[cfg(windows)]
mod windows_tests {
    use super::*;
    use crate::agent::application::tests_support::run_local;
    use std::path::Path;
    use std::time::Instant;

    fn cmd_exe() -> String {
        let root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
        Path::new(&root)
            .join("System32")
            .join("cmd.exe")
            .to_string_lossy()
            .into_owned()
    }

    #[test]
    fn windows_batch_probe_preserves_spaces_in_path_and_arguments() {
        run_local(async {
            let directory = tempfile::tempdir().unwrap();
            let nested = directory.path().join("space dir");
            std::fs::create_dir_all(&nested).unwrap();
            let script = nested.join("echo probe.cmd");
            std::fs::write(&script, "@echo off\r\necho [%~1][%~2]\r\n").unwrap();
            let result = run_bounded_process_probe(
                script.to_str().unwrap(),
                &["hello world".into(), "second arg".into()],
                ProbeOptions {
                    timeout_ms: 5_000,
                    ..Default::default()
                },
            )
            .await
            .unwrap();
            assert_eq!(result.code, Some(0));
            assert_eq!(result.stdout.trim(), "[hello world][second arg]");
            assert!(result.stderr.is_empty());
        });
    }

    #[test]
    fn windows_default_probe_timeout_returns_promptly() {
        run_local(async {
            let started = Instant::now();
            let error = run_bounded_process_probe(
                &cmd_exe(),
                &["/d".into(), "/c".into(), "ping -n 30 127.0.0.1 >nul".into()],
                ProbeOptions {
                    timeout_ms: 250,
                    ..Default::default()
                },
            )
            .await
            .unwrap_err();
            assert!(
                error.message.contains("timed out"),
                "unexpected probe error: {}",
                error.message
            );
            assert!(
                started.elapsed() < Duration::from_secs(3),
                "isolated Windows probe timeout took too long"
            );
        });
    }
}
