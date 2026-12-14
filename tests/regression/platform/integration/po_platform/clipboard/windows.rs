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
        let enumerator = obj
            .EnumFormatEtc(DATADIR_GET.0 as u32)
            .expect("EnumFormatEtc");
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
        assert_eq!(
            src.GiveFeedback(DROPEFFECT_COPY),
            DRAGDROP_S_USEDEFAULTCURSORS
        );
    }
}
