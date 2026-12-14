use super::*;
use core::prelude::v1::test;

#[test]
fn detached_gui_stdio_errors_are_ignored_while_other_errors_propagate() {
    struct Fails(i32);
    impl Write for Fails {
        fn write(&mut self, _: &[u8]) -> io::Result<usize> {
            Err(io::Error::from_raw_os_error(self.0))
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    for code in [6, 109, 232] {
        assert!(is_broken_stdio_write_error(&io::Error::from_raw_os_error(
            code
        )));
        write_line(&mut Fails(code), format_args!("diagnostic")).unwrap();
    }
    assert!(!is_broken_stdio_write_error(&io::Error::from_raw_os_error(
        5
    )));
    assert_eq!(
        write_line(&mut Fails(5), format_args!("diagnostic"))
            .unwrap_err()
            .raw_os_error(),
        Some(5)
    );
}
