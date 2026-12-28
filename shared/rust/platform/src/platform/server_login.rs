//! Per-user login entry for the Server. Merely reading this module never
//! registers a program. Only the explicit settings toggle may change it.

#[cfg(windows)]
mod registry {
    use windows::{
        Win32::{
            Foundation::ERROR_FILE_NOT_FOUND,
            System::Registry::{
                HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegGetValueW,
                RegSetKeyValueW,
            },
        },
        core::{PCWSTR, w},
    };

    const KEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
    const NAME: PCWSTR = w!("PuppyOne Host");

    fn read() -> Result<Option<String>, ()> {
        let mut data = [0u16; 261];
        let mut size = std::mem::size_of_val(&data) as u32;
        // SAFETY: The output buffer holds 'size' bytes, both names are static
        // NUL-terminated strings and the API only accepts REG_SZ here.
        let result = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                KEY,
                NAME,
                RRF_RT_REG_SZ,
                None,
                Some(data.as_mut_ptr().cast()),
                Some(&mut size),
            )
        };
        if result == ERROR_FILE_NOT_FOUND {
            return Ok(None);
        }
        result.ok().map_err(|_| ())?;
        let value = data.get(..(size as usize / 2)).ok_or(())?;
        String::from_utf16(value.strip_suffix(&[0]).unwrap_or(value))
            .map(Some)
            .map_err(|_| ())
    }

    pub fn enabled(command: &str) -> bool {
        matches!(read(), Ok(Some(value)) if value == command)
    }

    pub fn set(command: &str, on: bool) -> bool {
        match read() {
            Ok(None) if on => {
                let data: Vec<u16> = command.encode_utf16().chain([0]).collect();
                // SAFETY: data lives through the synchronous call, including the NUL.
                let _ = unsafe {
                    RegSetKeyValueW(
                        HKEY_CURRENT_USER,
                        KEY,
                        NAME,
                        REG_SZ.0,
                        Some(data.as_ptr().cast()),
                        (data.len() * 2) as u32,
                    )
                };
            }
            Ok(Some(value)) if value == command && !on => {
                // SAFETY: Both names are static NUL-terminated strings.
                let _ = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, KEY, NAME) };
            }
            _ => {}
        }
        enabled(command)
    }
}

#[cfg(windows)]
pub use registry::{enabled, set};

#[cfg(not(windows))]
pub fn enabled(_: &str) -> bool {
    false
}
#[cfg(not(windows))]
pub fn set(_: &str, _: bool) -> bool {
    false
}
