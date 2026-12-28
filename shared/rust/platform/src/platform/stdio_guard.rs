//! A detached desktop may outlive the terminal that owns its diagnostic pipes.
//! Preserve other IO errors and panics; only broken stdio writes are harmless.
use std::io::{self, Write};

pub fn is_broken_stdio_write_error(error: &io::Error) -> bool {
    error.kind() == io::ErrorKind::BrokenPipe || {
        #[cfg(unix)]
        {
            error.raw_os_error() == Some(libc::EIO)
        }
        #[cfg(windows)]
        {
            // Under `#![windows_subsystem = "windows"]`, stdout/stderr may be
            // detached (`ERROR_INVALID_HANDLE` = 6) or connected to a closed
            // pipe (`ERROR_BROKEN_PIPE` = 109, `ERROR_NO_DATA` = 232).
            matches!(error.raw_os_error(), Some(6 | 109 | 232))
        }
        #[cfg(not(any(unix, windows)))]
        {
            false
        }
    }
}

pub fn write_line(writer: &mut impl Write, args: std::fmt::Arguments<'_>) -> io::Result<()> {
    match writer.write_fmt(format_args!("{args}\n")) {
        Err(error) if is_broken_stdio_write_error(&error) => Ok(()),
        result => result,
    }
}

/// Like `eprintln!`, but a closed terminal cannot crash the desktop.
#[macro_export]
macro_rules! diagnosticln {
    ($($argument:tt)*) => {{
        $crate::platform::stdio_guard::write_line(&mut std::io::stderr().lock(), format_args!($($argument)*))
            .expect("failed to write diagnostic");
    }};
}

/// The stdout equivalent for diagnostic/CLI output.
#[macro_export]
macro_rules! outputln {
    ($($argument:tt)*) => {{
        $crate::platform::stdio_guard::write_line(&mut std::io::stdout().lock(), format_args!($($argument)*))
            .expect("failed to write output");
    }};
}

#[cfg(all(test, unix))]
#[path = "../../../../../tests/regression/platform/integration/po_platform/stdio_guard.rs"]
mod integration_tests;

#[cfg(all(test, windows))]
#[path = "../../../../../tests/regression/platform/unit/po_platform/stdio_guard.rs"]
mod unit_tests;
