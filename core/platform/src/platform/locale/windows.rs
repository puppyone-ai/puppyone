//! Windows preferred UI languages via `GetUserPreferredUILanguages` with
//! `GetUserDefaultLocaleName` fallback.
use windows::Win32::Globalization::{
    GetUserDefaultLocaleName, GetUserPreferredUILanguages, MUI_LANGUAGE_NAME,
};

pub(super) fn system_languages() -> Vec<String> {
    if let Some(langs) = preferred_ui_languages()
        && !langs.is_empty()
    {
        return langs;
    }
    if let Some(default_locale) = default_locale_name() {
        return vec![default_locale];
    }
    Vec::new()
}

fn preferred_ui_languages() -> Option<Vec<String>> {
    let mut num_languages: u32 = 0;
    let mut buf_len: u32 = 0;
    // SAFETY: Passing `None` for the output buffer queries required UTF-16 length.
    let ok = unsafe {
        GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut num_languages, None, &mut buf_len)
    };
    if ok.is_err() || buf_len == 0 {
        return None;
    }
    let mut buf = vec![0u16; buf_len as usize];
    // SAFETY: `buf` has the exact length reported by the first Win32 call.
    let ok = unsafe {
        GetUserPreferredUILanguages(
            MUI_LANGUAGE_NAME,
            &mut num_languages,
            Some(windows::core::PWSTR(buf.as_mut_ptr())),
            &mut buf_len,
        )
    };
    if ok.is_err() {
        return None;
    }
    let langs = buf
        .split(|&ch| ch == 0)
        .filter(|slice| !slice.is_empty())
        .filter_map(|slice| String::from_utf16(slice).ok())
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .collect();
    Some(langs)
}

fn default_locale_name() -> Option<String> {
    let mut buf = [0u16; 85];
    // SAFETY: `buf` is a fixed-size UTF-16 output buffer (`LOCALE_NAME_MAX_LENGTH = 85`).
    let len = unsafe { GetUserDefaultLocaleName(&mut buf) };
    if len <= 1 {
        return None;
    }
    let tag = String::from_utf16(&buf[..(len as usize - 1)]).ok()?;
    let trimmed = tag.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}
