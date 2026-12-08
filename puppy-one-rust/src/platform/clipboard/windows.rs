//! Windows system file clipboard (`CF_HDROP`) and OLE `DoDragDrop` drag-out
//! sessions (`IDataObject` + `IDropSource`).
use raw_window_handle::RawWindowHandle;
use std::{
    cell::{Cell, RefCell},
    mem::ManuallyDrop,
    os::windows::ffi::OsStrExt,
    path::PathBuf,
};
use windows::{
    Win32::{
        Foundation::{
            DRAGDROP_S_CANCEL, DRAGDROP_S_DROP, DRAGDROP_S_USEDEFAULTCURSORS, DV_E_FORMATETC,
            DV_E_TYMED, E_NOTIMPL, GlobalFree, HANDLE, HGLOBAL, OLE_E_ADVISENOTSUPPORTED, POINT,
            S_OK,
        },
        System::{
            Com::{
                DATADIR_GET, DVASPECT_CONTENT, FORMATETC, IAdviseSink, IDataObject,
                IDataObject_Impl, IEnumFORMATETC, IEnumSTATDATA, STGMEDIUM, STGMEDIUM_0,
                TYMED_HGLOBAL,
            },
            DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData},
            Memory::{GMEM_MOVEABLE, GMEM_ZEROINIT, GlobalAlloc, GlobalLock, GlobalUnlock},
            Ole::{
                DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_LINK, DoDragDrop, IDropSource,
                IDropSource_Impl, OleInitialize, OleUninitialize,
            },
            SystemServices::{MK_LBUTTON, MODIFIERKEYS_FLAGS},
        },
        UI::Shell::{DROPFILES, SHCreateStdEnumFmtEtc},
    },
    core::{BOOL, HRESULT, Ref, implement},
};

const CF_UNICODETEXT_FORMAT: u16 = 13;
const CF_HDROP_FORMAT: u16 = 15;

thread_local! {
    static OWN: RefCell<Option<Vec<PathBuf>>> = const { RefCell::new(None) };
    static IN_DRAG: Cell<bool> = const { Cell::new(false) };
}

fn build_hdrop_hglobal(paths: &[PathBuf]) -> Option<HGLOBAL> {
    let mut wide_paths: Vec<u16> = Vec::new();
    for path in paths {
        wide_paths.extend(path.as_os_str().encode_wide());
        wide_paths.push(0);
    }
    wide_paths.push(0); // final double-NUL terminator

    let header_size = std::mem::size_of::<DROPFILES>();
    let data_bytes = wide_paths.len() * std::mem::size_of::<u16>();
    let total_bytes = header_size + data_bytes;

    // SAFETY: allocates a movable HGLOBAL, writes DROPFILES + UTF-16 paths, unlocks it.
    unsafe {
        let hmem = GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, total_bytes).ok()?;
        let ptr = GlobalLock(hmem);
        if ptr.is_null() {
            let _ = GlobalFree(Some(hmem));
            return None;
        }
        let header = DROPFILES {
            pFiles: header_size as u32,
            pt: POINT { x: 0, y: 0 },
            fNC: BOOL(0),
            fWide: BOOL(1),
        };
        std::ptr::write_unaligned(ptr.cast::<DROPFILES>(), header);
        std::ptr::copy_nonoverlapping(
            wide_paths.as_ptr().cast::<u8>(),
            ptr.cast::<u8>().add(header_size),
            data_bytes,
        );
        let _ = GlobalUnlock(hmem);
        Some(hmem)
    }
}

fn build_unicode_text_hglobal(text: &str) -> Option<HGLOBAL> {
    let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    let byte_len = wide.len() * std::mem::size_of::<u16>();
    // SAFETY: allocates a movable HGLOBAL, writes NUL-terminated UTF-16 text, unlocks it.
    unsafe {
        let hmem = GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, byte_len).ok()?;
        let ptr = GlobalLock(hmem);
        if ptr.is_null() {
            let _ = GlobalFree(Some(hmem));
            return None;
        }
        std::ptr::copy_nonoverlapping(wide.as_ptr().cast::<u8>(), ptr.cast::<u8>(), byte_len);
        let _ = GlobalUnlock(hmem);
        Some(hmem)
    }
}

/// Encodes `paths` into a `DROPFILES` + UTF-16 double-NUL buffer and places it on
/// the Windows clipboard under `CF_HDROP` so Explorer can paste the files directly.
#[cfg_attr(any(test, feature = "test-support"), allow(dead_code))]
pub(super) fn write_files(paths: &[PathBuf]) -> bool {
    let Some(hmem) = build_hdrop_hglobal(paths) else {
        return false;
    };
    // SAFETY: Win32 clipboard ownership transfers the HGLOBAL to the OS on successful
    // `SetClipboardData`; on failure we explicitly free the allocation.
    unsafe {
        if OpenClipboard(None).is_err() {
            let _ = GlobalFree(Some(hmem));
            return false;
        }
        let ok = EmptyClipboard().is_ok()
            && SetClipboardData(CF_HDROP_FORMAT as u32, Some(HANDLE(hmem.0))).is_ok();
        let _ = CloseClipboard();
        if !ok {
            let _ = GlobalFree(Some(hmem));
        }
        ok
    }
}

#[implement(IDataObject)]
struct DragDataObject {
    files: Option<Vec<PathBuf>>,
    text: String,
}

impl DragDataObject {
    fn supports(&self, fmt: &FORMATETC) -> Result<u16, HRESULT> {
        if (fmt.tymed & TYMED_HGLOBAL.0 as u32) == 0 {
            return Err(DV_E_TYMED);
        }
        if fmt.dwAspect != DVASPECT_CONTENT.0 {
            return Err(DV_E_FORMATETC);
        }
        if fmt.cfFormat == CF_HDROP_FORMAT && self.files.is_some() {
            return Ok(CF_HDROP_FORMAT);
        }
        if fmt.cfFormat == CF_UNICODETEXT_FORMAT {
            return Ok(CF_UNICODETEXT_FORMAT);
        }
        Err(DV_E_FORMATETC)
    }
}

#[allow(non_snake_case)]
impl IDataObject_Impl for DragDataObject_Impl {
    fn GetData(&self, pformatetcin: *const FORMATETC) -> windows::core::Result<STGMEDIUM> {
        if pformatetcin.is_null() {
            return Err(DV_E_FORMATETC.into());
        }
        // SAFETY: caller supplies a valid `FORMATETC` pointer per COM contract.
        let fmt = unsafe { &*pformatetcin };
        let cf = self.supports(fmt).map_err(windows::core::Error::from)?;
        let hmem = match cf {
            CF_HDROP_FORMAT => self
                .files
                .as_deref()
                .and_then(build_hdrop_hglobal)
                .ok_or_else(|| windows::core::Error::from(DV_E_FORMATETC))?,
            CF_UNICODETEXT_FORMAT => build_unicode_text_hglobal(&self.text)
                .ok_or_else(|| windows::core::Error::from(DV_E_FORMATETC))?,
            _ => return Err(DV_E_FORMATETC.into()),
        };
        Ok(STGMEDIUM {
            tymed: TYMED_HGLOBAL.0 as u32,
            u: STGMEDIUM_0 { hGlobal: hmem },
            pUnkForRelease: ManuallyDrop::new(None),
        })
    }

    fn GetDataHere(
        &self,
        _pformatetc: *const FORMATETC,
        _pmedium: *mut STGMEDIUM,
    ) -> windows::core::Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn QueryGetData(&self, pformatetc: *const FORMATETC) -> HRESULT {
        if pformatetc.is_null() {
            return DV_E_FORMATETC;
        }
        // SAFETY: caller supplies a valid `FORMATETC` pointer per COM contract.
        let fmt = unsafe { &*pformatetc };
        match self.supports(fmt) {
            Ok(_) => S_OK,
            Err(hr) => hr,
        }
    }

    fn GetCanonicalFormatEtc(
        &self,
        _pformatectin: *const FORMATETC,
        pformatetcout: *mut FORMATETC,
    ) -> HRESULT {
        if !pformatetcout.is_null() {
            // SAFETY: caller owns `pformatetcout` buffer per COM contract.
            unsafe {
                (*pformatetcout).ptd = std::ptr::null_mut();
            }
        }
        HRESULT(0x0004_0130) // DATA_S_SAMEFORMATETC
    }

    fn SetData(
        &self,
        _pformatetc: *const FORMATETC,
        _pmedium: *const STGMEDIUM,
        _frelease: BOOL,
    ) -> windows::core::Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn EnumFormatEtc(&self, dwdirection: u32) -> windows::core::Result<IEnumFORMATETC> {
        if dwdirection != DATADIR_GET.0 as u32 {
            return Err(E_NOTIMPL.into());
        }
        let mut formats = Vec::new();
        if self.files.is_some() {
            formats.push(FORMATETC {
                cfFormat: CF_HDROP_FORMAT,
                ptd: std::ptr::null_mut(),
                dwAspect: DVASPECT_CONTENT.0,
                lindex: -1,
                tymed: TYMED_HGLOBAL.0 as u32,
            });
        }
        formats.push(FORMATETC {
            cfFormat: CF_UNICODETEXT_FORMAT,
            ptd: std::ptr::null_mut(),
            dwAspect: DVASPECT_CONTENT.0,
            lindex: -1,
            tymed: TYMED_HGLOBAL.0 as u32,
        });
        // SAFETY: standard Shell helper creating an `IEnumFORMATETC` over `formats`.
        unsafe { SHCreateStdEnumFmtEtc(&formats) }
    }

    fn DAdvise(
        &self,
        _pformatetc: *const FORMATETC,
        _advf: u32,
        _padvsink: Ref<'_, IAdviseSink>,
    ) -> windows::core::Result<u32> {
        Err(OLE_E_ADVISENOTSUPPORTED.into())
    }

    fn DUnadvise(&self, _dwconnection: u32) -> windows::core::Result<()> {
        Err(OLE_E_ADVISENOTSUPPORTED.into())
    }

    fn EnumDAdvise(&self) -> windows::core::Result<IEnumSTATDATA> {
        Err(OLE_E_ADVISENOTSUPPORTED.into())
    }
}

#[implement(IDropSource)]
struct DragDropSource;

#[allow(non_snake_case)]
impl IDropSource_Impl for DragDropSource_Impl {
    fn QueryContinueDrag(
        &self,
        fescapepressed: BOOL,
        grfkeystate: MODIFIERKEYS_FLAGS,
    ) -> HRESULT {
        if fescapepressed.as_bool() {
            return DRAGDROP_S_CANCEL;
        }
        if (grfkeystate.0 & MK_LBUTTON.0) == 0 {
            return DRAGDROP_S_DROP;
        }
        S_OK
    }

    fn GiveFeedback(&self, _dweffect: DROPEFFECT) -> HRESULT {
        DRAGDROP_S_USEDEFAULTCURSORS
    }
}

struct OleGuard(bool);
impl OleGuard {
    fn init() -> Self {
        // SAFETY: balances with `OleUninitialize` only on successful init (`S_OK` / `S_FALSE`).
        let ok = unsafe { OleInitialize(None).is_ok() };
        Self(ok)
    }
}
impl Drop for OleGuard {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: balances the successful `OleInitialize` on this thread.
            unsafe { OleUninitialize() };
        }
    }
}

fn has_win32_window(window: &impl raw_window_handle::HasWindowHandle) -> bool {
    matches!(
        window.window_handle().map(|h| h.as_raw()),
        Ok(RawWindowHandle::Win32(_))
    )
}

fn run_ole_drag(
    window: &impl raw_window_handle::HasWindowHandle,
    files: Option<Vec<PathBuf>>,
    text: String,
    ended: impl FnOnce() + 'static,
) -> bool {
    if !has_win32_window(window) {
        return false;
    }
    if IN_DRAG.with(|flag| flag.replace(true)) {
        return false;
    }

    struct DragCleanup;
    impl Drop for DragCleanup {
        fn drop(&mut self) {
            OWN.with(|own| *own.borrow_mut() = None);
            IN_DRAG.with(|flag| flag.set(false));
        }
    }
    let _cleanup = DragCleanup;
    let _ole = OleGuard::init();

    if let Some(ref list) = files {
        OWN.with(|own| *own.borrow_mut() = Some(list.clone()));
    }

    let data_obj: IDataObject = DragDataObject { files, text }.into();
    let drop_source: IDropSource = DragDropSource.into();
    let mut effect = DROPEFFECT(0);

    // SAFETY: runs the modal Win32 OLE drag-and-drop loop on the UI thread with
    // valid COM objects (`data_obj`, `drop_source`).
    let _hr = unsafe {
        DoDragDrop(
            &data_obj,
            &drop_source,
            DROPEFFECT_COPY | DROPEFFECT_LINK,
            &mut effect,
        )
    };
    drop(_cleanup);
    ended();
    true
}

pub(super) fn begin_text_drag(
    window: &impl raw_window_handle::HasWindowHandle,
    text: &str,
    _icon_path: &str,
    ended: impl FnOnce() + 'static,
) -> bool {
    if text.is_empty() {
        return false;
    }
    run_ole_drag(window, None, text.to_owned(), ended)
}

pub(super) fn begin_file_drag(
    window: &impl raw_window_handle::HasWindowHandle,
    files: &[PathBuf],
    ended: impl FnOnce() + 'static,
) -> bool {
    let text = files
        .iter()
        .map(|f| f.to_string_lossy())
        .collect::<Vec<_>>()
        .join("\n");
    run_ole_drag(window, Some(files.to_vec()), text, ended)
}

pub(super) fn own_drag_files() -> Option<Vec<PathBuf>> {
    OWN.with(|own| own.borrow().clone())
}

#[cfg(test)]
mod integration_tests {
    use super::*;
    use windows::Win32::System::Ole::ReleaseStgMedium;

    #[test]
    fn drag_data_object_serves_hdrop_and_unicode_text() {
        let paths = vec![
            PathBuf::from(r"C:\Users\demo\alpha.md"),
            PathBuf::from(r"C:\Users\demo\beta.txt"),
        ];
        let text = paths
            .iter()
            .map(|p| p.to_string_lossy())
            .collect::<Vec<_>>()
            .join("\n");
        let obj: IDataObject = DragDataObject {
            files: Some(paths.clone()),
            text: text.clone(),
        }
        .into();

        let hdrop_fmt = FORMATETC {
            cfFormat: CF_HDROP_FORMAT,
            ptd: std::ptr::null_mut(),
            dwAspect: DVASPECT_CONTENT.0,
            lindex: -1,
            tymed: TYMED_HGLOBAL.0 as u32,
        };
        let text_fmt = FORMATETC {
            cfFormat: CF_UNICODETEXT_FORMAT,
            ptd: std::ptr::null_mut(),
            dwAspect: DVASPECT_CONTENT.0,
            lindex: -1,
            tymed: TYMED_HGLOBAL.0 as u32,
        };

        unsafe {
            assert_eq!(obj.QueryGetData(&hdrop_fmt), S_OK);
            assert_eq!(obj.QueryGetData(&text_fmt), S_OK);

            // Verify CF_HDROP payload layout (DROPFILES header + UTF-16 double-NUL list).
            let mut hdrop_med = obj.GetData(&hdrop_fmt).expect("CF_HDROP GetData");
            let ptr = GlobalLock(hdrop_med.u.hGlobal);
            assert!(!ptr.is_null());
            let header = std::ptr::read_unaligned(ptr.cast::<DROPFILES>());
            let f_wide = header.fWide;
            let p_files = header.pFiles;
            assert_eq!(p_files as usize, std::mem::size_of::<DROPFILES>());
            assert_eq!(f_wide, BOOL(1));
            let u16_start = ptr.cast::<u8>().add(header.pFiles as usize).cast::<u16>();
            let mut decoded = Vec::new();
            let mut offset = 0usize;
            loop {
                let mut len = 0usize;
                while *u16_start.add(offset + len) != 0 {
                    len += 1;
                }
                if len == 0 {
                    break;
                }
                let slice = std::slice::from_raw_parts(u16_start.add(offset), len);
                decoded.push(PathBuf::from(String::from_utf16_lossy(slice)));
                offset += len + 1;
            }
            let _ = GlobalUnlock(hdrop_med.u.hGlobal);
            ReleaseStgMedium(&mut hdrop_med);
            assert_eq!(decoded, paths);

            // Verify CF_UNICODETEXT payload.
            let mut text_med = obj.GetData(&text_fmt).expect("CF_UNICODETEXT GetData");
            let tptr = GlobalLock(text_med.u.hGlobal).cast::<u16>();
            assert!(!tptr.is_null());
            let mut tlen = 0usize;
            while *tptr.add(tlen) != 0 {
                tlen += 1;
            }
            let got_text = String::from_utf16_lossy(std::slice::from_raw_parts(tptr, tlen));
            let _ = GlobalUnlock(text_med.u.hGlobal);
            ReleaseStgMedium(&mut text_med);
            assert_eq!(got_text, text);

            // Verify EnumFormatEtc enumerates both formats.
            let enumerator = obj.EnumFormatEtc(DATADIR_GET.0 as u32).expect("EnumFormatEtc");
            let mut listed = [FORMATETC::default(); 4];
            let mut fetched = 0u32;
            let _ = enumerator.Next(&mut listed, Some(&mut fetched));
            assert_eq!(fetched, 2);
        }
    }

    #[test]
    fn drop_source_continues_on_lbutton_drops_on_release_and_cancels_on_escape() {
        let src: IDropSource = DragDropSource.into();
        unsafe {
            assert_eq!(src.QueryContinueDrag(true, MK_LBUTTON), DRAGDROP_S_CANCEL);
            assert_eq!(src.QueryContinueDrag(false, MK_LBUTTON), S_OK);
            assert_eq!(
                src.QueryContinueDrag(false, MODIFIERKEYS_FLAGS(0)),
                DRAGDROP_S_DROP
            );
            assert_eq!(src.GiveFeedback(DROPEFFECT_COPY), DRAGDROP_S_USEDEFAULTCURSORS);
        }
    }
}
