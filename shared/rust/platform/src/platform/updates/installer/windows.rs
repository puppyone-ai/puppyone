//! Windows out-of-process update installer (`release-and-ci.md`).
//!
//! Because Windows locks running `.exe` and `.dll` files, `prepare` stages the
//! SHA-512-verified NSIS installer (`.exe`) into the per-user update cache,
//! verifies its Authenticode signature via `WinVerifyTrust` and checks that
//! the signing certificate matches an expected publisher before accepting it.
//! On exit, `install_on_exit` spawns a detached PowerShell helper that waits
//! for this process PID to exit (aborting without installing and keeping the
//! staged installer if the process does not exit in time), runs the NSIS
//! installer silently (`/S`), and relaunches the installed executable only if
//! the installer exits with code 0. (NSIS performs an in-place overwrite with
//! no automatic binary rollback if the installer fails mid-run; failed runs do
//! not relaunch.)
use super::super::{Configuration, Signature, cache_path, disabled_reason};
use std::{
    ffi::c_void,
    os::windows::{ffi::OsStrExt, process::CommandExt},
    path::{Path, PathBuf},
    process::Stdio,
};
use windows::{
    Win32::{
        Foundation::{HWND, INVALID_HANDLE_VALUE, TRUST_E_NOSIGNATURE},
        Security::{
            Cryptography::{
                CERT_CONTEXT, CERT_FIND_SUBJECT_CERT, CERT_INFO, CERT_NAME_ATTR_TYPE,
                CERT_NAME_SIMPLE_DISPLAY_TYPE, CERT_QUERY_CONTENT_FLAG_PKCS7_SIGNED_EMBED,
                CERT_QUERY_ENCODING_TYPE, CERT_QUERY_FORMAT_FLAG_BINARY, CERT_QUERY_OBJECT_FILE,
                CMSG_SIGNER_INFO, CMSG_SIGNER_INFO_PARAM, CertCloseStore,
                CertFindCertificateInStore, CertFreeCertificateContext, CertGetNameStringW,
                CryptMsgClose, CryptMsgGetParam, CryptQueryObject, HCERTSTORE, PKCS_7_ASN_ENCODING,
                X509_ASN_ENCODING, szOID_COMMON_NAME, szOID_ORGANIZATION_NAME,
            },
            WinTrust::{
                WINTRUST_ACTION_GENERIC_VERIFY_V2, WINTRUST_DATA, WINTRUST_DATA_0,
                WINTRUST_FILE_INFO, WTD_CHOICE_FILE, WTD_REVOKE_NONE, WTD_STATEACTION_CLOSE,
                WTD_STATEACTION_VERIFY, WTD_UI_NONE, WTD_UICONTEXT_EXECUTE, WinVerifyTrust,
            },
        },
        System::Threading::{CREATE_NO_WINDOW, DETACHED_PROCESS},
    },
    core::{PCSTR, PCWSTR},
};

/// The Authenticode publisher names (CN, O or display name) a release trusts,
/// stamped at build time by `tools/release/targets/windows.py` from the signing
/// certificate's subject (`WINDOWS_SIGNER_SUBJECT`). Entries are separated by
/// `;` or newlines so legal names may contain commas; list the old and new
/// names during a certificate rotation. A build without it trusts no publisher,
/// so its updates stay disabled.
const EXPECTED_PUBLISHERS: Option<&str> = option_env!("PUPPYONE_WIN_EXPECTED_PUBLISHERS");

/// Detached PowerShell helper script launched on quit.
///
/// Waits for `$PUPPYONE_UPDATE_PID` to exit for up to `PUPPYONE_UPDATE_MAX_WAIT_TICKS`
/// (default 200 × 100 ms = 20 s). If the process is still alive after the timeout,
/// aborts with exit code 1 without launching the installer and preserves the
/// staged payload for the next quit.
const INSTALL_HELPER_SCRIPT: &str = r#"
$pidToWait = [int]$env:PUPPYONE_UPDATE_PID
$payload = $env:PUPPYONE_UPDATE_PAYLOAD
$exe = $env:PUPPYONE_UPDATE_EXE
$relaunch = $env:PUPPYONE_UPDATE_RELAUNCH
$maxTicks = 200
if ($env:PUPPYONE_UPDATE_MAX_WAIT_TICKS) {
    $parsed = 0
    if ([int]::TryParse($env:PUPPYONE_UPDATE_MAX_WAIT_TICKS, [ref]$parsed) -and $parsed -gt 0) {
        $maxTicks = $parsed
    }
}
$exited = $false
for ($i = 0; $i -lt $maxTicks; $i++) {
    if (-not (Get-Process -Id $pidToWait -ErrorAction SilentlyContinue)) {
        $exited = $true
        break
    }
    Start-Sleep -Milliseconds 100
}
if (-not $exited -and (Get-Process -Id $pidToWait -ErrorAction SilentlyContinue)) {
    exit 1
}
if ($exe) {
    $normExe = [System.IO.Path]::GetFullPath($exe)
    for ($j = 0; $j -lt 20; $j++) {
        $lingering = @(Get-CimInstance Win32_Process -ErrorAction SilentlyContinue | Where-Object {
            $_.ExecutablePath -and ([System.IO.Path]::GetFullPath($_.ExecutablePath) -ieq $normExe)
        })
        if ($lingering.Count -eq 0) { break }
        if ($j -eq 10) {
            foreach ($p in $lingering) {
                Stop-Process -Id $p.ProcessId -Force -ErrorAction SilentlyContinue
            }
        }
        Start-Sleep -Milliseconds 200
    }
}
if (-not $payload -or -not $payload.ToLower().EndsWith('.exe') -or -not (Test-Path -LiteralPath $payload)) {
    exit 1
}
$proc = Start-Process -FilePath $payload -ArgumentList '/S' -Wait -PassThru
if ($proc.ExitCode -eq 0) {
    Remove-Item -LiteralPath $payload -Force -ErrorAction SilentlyContinue
    if ($relaunch -eq '1' -and $exe -and (Test-Path -LiteralPath $exe)) {
        Start-Process -FilePath $exe
    }
    exit 0
}
exit $proc.ExitCode
"#;

pub(super) struct Backend {
    exe: PathBuf,
    staging: PathBuf,
    expected_publishers: Vec<String>,
    staged: Option<(PathBuf, String)>,
}

#[derive(Debug, PartialEq, Eq)]
enum AuthenticodeError {
    Unsigned,
    Untrusted(i32),
    WrongPublisher(Vec<String>),
    Unreadable(String),
}

fn expected_publishers() -> Vec<String> {
    parse_publishers(EXPECTED_PUBLISHERS)
}

fn parse_publishers(configured: Option<&str>) -> Vec<String> {
    configured
        .unwrap_or_default()
        .split([';', '\n'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect()
}

fn publisher_matches(signer_names: &[String], expected: &[String]) -> Option<String> {
    for candidate in signer_names {
        if expected
            .iter()
            .any(|allowed| candidate.eq_ignore_ascii_case(allowed))
        {
            return Some(candidate.clone());
        }
    }
    None
}

fn wide_nul(path: &Path) -> Vec<u16> {
    path.as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

fn read_cert_name(cert: *const CERT_CONTEXT, name_type: u32, oid: Option<PCSTR>) -> Option<String> {
    let param = oid.map(|o| o.as_ptr() as *const c_void);
    // SAFETY: `cert` is a valid certificate context; `None` queries buffer length.
    let len = unsafe { CertGetNameStringW(cert, name_type, 0, param, None) } as usize;
    if len <= 1 {
        return None;
    }
    let mut buf = vec![0u16; len];
    // SAFETY: `buf` is writable for `len` UTF-16 code units.
    let written = unsafe { CertGetNameStringW(cert, name_type, 0, param, Some(&mut buf)) } as usize;
    if written <= 1 {
        return None;
    }
    let end = buf
        .iter()
        .position(|&c| c == 0)
        .unwrap_or(written.saturating_sub(1));
    let text = String::from_utf16_lossy(&buf[..end]).trim().to_owned();
    (!text.is_empty()).then_some(text)
}

fn extract_signer_names(wide: &[u16]) -> Result<Vec<String>, AuthenticodeError> {
    let mut store = HCERTSTORE::default();
    let mut msg: *mut c_void = std::ptr::null_mut();
    // SAFETY: `wide` is a NUL-terminated UTF-16 path; `store` and `msg` receive
    // owned handles cleaned up before returning.
    unsafe {
        CryptQueryObject(
            CERT_QUERY_OBJECT_FILE,
            wide.as_ptr() as *const c_void,
            CERT_QUERY_CONTENT_FLAG_PKCS7_SIGNED_EMBED,
            CERT_QUERY_FORMAT_FLAG_BINARY,
            0,
            None,
            None,
            None,
            Some(&mut store),
            Some(&mut msg),
            None,
        )
    }
    .map_err(|e| AuthenticodeError::Unreadable(format!("CryptQueryObject failed: {e}")))?;

    let result = (|| -> Result<Vec<String>, AuthenticodeError> {
        if store.0.is_null() || msg.is_null() {
            return Err(AuthenticodeError::Unreadable(
                "Missing PKCS#7 signature store or message".into(),
            ));
        }
        let mut size = 0u32;
        // SAFETY: `msg` is an open CryptMsg handle; queries required buffer size.
        unsafe { CryptMsgGetParam(msg, CMSG_SIGNER_INFO_PARAM, 0, None, &mut size) }
            .map_err(|e| AuthenticodeError::Unreadable(format!("CryptMsgGetParam size: {e}")))?;
        if (size as usize) < std::mem::size_of::<CMSG_SIGNER_INFO>() {
            return Err(AuthenticodeError::Unreadable(
                "Truncated CMSG_SIGNER_INFO payload".into(),
            ));
        }
        let mut buf = vec![0u8; size as usize];
        // SAFETY: `buf` is writable for `size` bytes.
        unsafe {
            CryptMsgGetParam(
                msg,
                CMSG_SIGNER_INFO_PARAM,
                0,
                Some(buf.as_mut_ptr() as *mut c_void),
                &mut size,
            )
        }
        .map_err(|e| AuthenticodeError::Unreadable(format!("CryptMsgGetParam data: {e}")))?;
        // SAFETY: `buf` holds a valid `CMSG_SIGNER_INFO` at offset 0.
        let signer = unsafe { std::ptr::read_unaligned(buf.as_ptr() as *const CMSG_SIGNER_INFO) };
        let cert_info = CERT_INFO {
            Issuer: signer.Issuer,
            SerialNumber: signer.SerialNumber,
            ..Default::default()
        };
        let encoding = CERT_QUERY_ENCODING_TYPE(X509_ASN_ENCODING.0 | PKCS_7_ASN_ENCODING.0);
        // SAFETY: `store` is valid and `cert_info` borrows slices living in `buf`.
        let cert = unsafe {
            CertFindCertificateInStore(
                store,
                encoding,
                0,
                CERT_FIND_SUBJECT_CERT,
                Some(&cert_info as *const CERT_INFO as *const c_void),
                None,
            )
        };
        if cert.is_null() {
            return Err(AuthenticodeError::Unreadable(
                "Signer certificate not found in embedded PKCS#7 store".into(),
            ));
        }
        let mut names = Vec::new();
        for candidate in [
            read_cert_name(cert, CERT_NAME_ATTR_TYPE, Some(szOID_COMMON_NAME)),
            read_cert_name(cert, CERT_NAME_ATTR_TYPE, Some(szOID_ORGANIZATION_NAME)),
            read_cert_name(cert, CERT_NAME_SIMPLE_DISPLAY_TYPE, None),
        ]
        .into_iter()
        .flatten()
        {
            if !names
                .iter()
                .any(|existing: &String| existing.eq_ignore_ascii_case(&candidate))
            {
                names.push(candidate);
            }
        }
        // SAFETY: `cert` was returned by `CertFindCertificateInStore`.
        unsafe {
            let _ = CertFreeCertificateContext(Some(cert));
        }
        Ok(names)
    })();

    if !store.0.is_null() {
        // SAFETY: `store` was returned by `CryptQueryObject`.
        unsafe {
            let _ = CertCloseStore(Some(store), 0);
        }
    }
    if !msg.is_null() {
        // SAFETY: `msg` was returned by `CryptQueryObject`.
        unsafe {
            let _ = CryptMsgClose(Some(msg));
        }
    }
    result
}

fn verify_authenticode(path: &Path, expected: &[String]) -> Result<String, AuthenticodeError> {
    let wide = wide_nul(path);
    let mut file_info = WINTRUST_FILE_INFO {
        cbStruct: std::mem::size_of::<WINTRUST_FILE_INFO>() as u32,
        pcwszFilePath: PCWSTR(wide.as_ptr()),
        ..Default::default()
    };
    let mut action_guid = WINTRUST_ACTION_GENERIC_VERIFY_V2;
    let mut trust_data = WINTRUST_DATA {
        cbStruct: std::mem::size_of::<WINTRUST_DATA>() as u32,
        dwUIChoice: WTD_UI_NONE,
        fdwRevocationChecks: WTD_REVOKE_NONE,
        dwUnionChoice: WTD_CHOICE_FILE,
        Anonymous: WINTRUST_DATA_0 {
            pFile: &mut file_info,
        },
        dwStateAction: WTD_STATEACTION_VERIFY,
        dwUIContext: WTD_UICONTEXT_EXECUTE,
        ..Default::default()
    };
    // SAFETY: `trust_data` and `file_info` remain live for both the VERIFY and
    // CLOSE calls; `wide` stays live for the entire duration.
    let status = unsafe {
        WinVerifyTrust(
            HWND(INVALID_HANDLE_VALUE.0),
            &mut action_guid,
            &mut trust_data as *mut WINTRUST_DATA as *mut c_void,
        )
    };
    trust_data.dwStateAction = WTD_STATEACTION_CLOSE;
    unsafe {
        let _ = WinVerifyTrust(
            HWND(INVALID_HANDLE_VALUE.0),
            &mut action_guid,
            &mut trust_data as *mut WINTRUST_DATA as *mut c_void,
        );
    }
    if status == TRUST_E_NOSIGNATURE.0 {
        return Err(AuthenticodeError::Unsigned);
    }
    if status != 0 {
        return Err(AuthenticodeError::Untrusted(status));
    }
    let names = extract_signer_names(&wide)?;
    publisher_matches(&names, expected).ok_or(AuthenticodeError::WrongPublisher(names))
}

fn running_signature(exe: &Path, expected: &[String]) -> Signature {
    match verify_authenticode(exe, expected) {
        Ok(_) => Signature::Release,
        Err(AuthenticodeError::Unsigned) => Signature::Unsigned,
        Err(AuthenticodeError::WrongPublisher(_) | AuthenticodeError::Untrusted(_)) => {
            Signature::OtherCertificate
        }
        Err(AuthenticodeError::Unreadable(error)) => Signature::Unreadable(error),
    }
}

pub(super) fn open(config: &Configuration, packaged: bool) -> (Option<Backend>, Option<String>) {
    open_with(config, packaged, expected_publishers())
}

fn open_with(
    config: &Configuration,
    packaged: bool,
    expected: Vec<String>,
) -> (Option<Backend>, Option<String>) {
    let Ok(exe) = std::env::current_exe() else {
        return (
            None,
            Some("Auto updates are unavailable: unable to locate current executable.".into()),
        );
    };
    // A build that names no publisher trusts no certificate, its own included.
    let reason = disabled_reason(config, packaged, || {
        if expected.is_empty() {
            Signature::OtherCertificate
        } else {
            running_signature(&exe, &expected)
        }
    });
    if reason.is_some() {
        return (None, reason);
    }
    let staging = cache_path("prepared-update");
    if let Err(err) = std::fs::create_dir_all(&staging) {
        return (
            None,
            Some(format!("Auto updates are unavailable here: {err}")),
        );
    }
    (
        Some(Backend {
            exe,
            staging,
            expected_publishers: expected,
            staged: None,
        }),
        None,
    )
}

impl Backend {
    pub(super) fn prepare(&mut self, archive: &Path, version: &str) -> Result<(), String> {
        self.discard();
        let ext = archive
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase)
            .unwrap_or_default();
        if ext != "exe" {
            return Err(format!(
                "Unsupported Windows update payload '.{ext}': only signed .exe installers are accepted."
            ));
        }
        std::fs::create_dir_all(&self.staging).map_err(|e| e.to_string())?;
        let dest = self.staging.join(format!("puppyone-update-{version}.exe"));
        std::fs::copy(archive, &dest).map_err(|e| e.to_string())?;
        if let Err(err) = verify_authenticode(&dest, &self.expected_publishers) {
            let _ = std::fs::remove_file(&dest);
            return Err(match err {
                AuthenticodeError::Unsigned => {
                    "Refused Windows update installer: payload is not Authenticode signed.".into()
                }
                AuthenticodeError::Untrusted(code) => format!(
                    "Refused Windows update installer: Authenticode trust verification failed (0x{:08x}).",
                    code as u32
                ),
                AuthenticodeError::WrongPublisher(found) => format!(
                    "Refused Windows update installer: signer ({}) does not match expected publisher.",
                    if found.is_empty() {
                        "unknown".to_owned()
                    } else {
                        found.join(", ")
                    }
                ),
                AuthenticodeError::Unreadable(msg) => {
                    format!("Refused Windows update installer: {msg}")
                }
            });
        }
        self.staged = Some((dest, version.to_owned()));
        Ok(())
    }

    pub(super) fn discard(&mut self) {
        if let Some((path, _)) = self.staged.take() {
            let _ = std::fs::remove_file(path);
        }
    }

    pub(super) fn install_on_exit(&mut self, relaunch: bool) -> bool {
        let Some((payload, _version)) = self.staged.take() else {
            return false;
        };
        let pid = std::process::id();
        let relaunch_flag = if relaunch { "1" } else { "0" };
        crate::platform::process::command("powershell.exe")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-WindowStyle",
                "Hidden",
                "-Command",
                INSTALL_HELPER_SCRIPT,
            ])
            .env("PUPPYONE_UPDATE_PID", pid.to_string())
            .env("PUPPYONE_UPDATE_PAYLOAD", &payload)
            .env("PUPPYONE_UPDATE_EXE", &self.exe)
            .env("PUPPYONE_UPDATE_RELAUNCH", relaunch_flag)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags((CREATE_NO_WINDOW | DETACHED_PROCESS).0)
            .spawn()
            .is_ok()
    }
}

#[cfg(test)]
#[path = "../../../../../../../tests/regression/release/integration/po_platform/updates/installer/windows.rs"]
mod integration_tests;

#[cfg(all(test, feature = "native-probes"))]
#[path = "../../../../../../../tests/regression/release/native/po_platform/updates/installer/windows.rs"]
mod e2e_native_tests;
