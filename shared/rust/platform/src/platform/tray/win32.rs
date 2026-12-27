//! Hidden top-level message owner: receives TaskbarCreated even with zero
//! project windows. All native calls run on the existing GPUI UI thread.
use super::{Action, Menu, Row, icon};
use async_channel::Sender;
use std::{cell::RefCell, rc::Rc};
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM},
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            Shell::{
                NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW,
                Shell_NotifyIconW,
            },
            WindowsAndMessaging::*,
        },
    },
    core::{PCWSTR, w},
};

const CALLBACK: u32 = WM_APP + 42;

struct Owner {
    hwnd: HWND,
    restart: u32,
    menu: RefCell<Menu>,
    tx: Sender<Action>,
}

thread_local! {
    // Clone before calling Win32. TrackPopupMenu runs a nested message loop.
    static CURRENT: RefCell<Option<Rc<Owner>>> = const { RefCell::new(None) };
}

pub struct Tray(Rc<Owner>);

impl Tray {
    pub fn install(menu: &Menu, tx: Sender<Action>) -> Option<Self> {
        if CURRENT.with_borrow(Option::is_some) {
            return None;
        }
        // SAFETY: this class belongs to this module and never needs a pointer
        // into Rust state. The OS owns the class until process shutdown.
        unsafe {
            let class = w!("PuppyOneDesktopTray");
            let module = GetModuleHandleW(None).ok()?.into();
            let spec = WNDCLASSW {
                hInstance: module,
                lpszClassName: class,
                lpfnWndProc: Some(procedure),
                ..Default::default()
            };
            RegisterClassW(&spec);
            let hwnd = CreateWindowExW(
                WS_EX_TOOLWINDOW,
                class,
                w!("PuppyOne"),
                WS_POPUP,
                0,
                0,
                0,
                0,
                None,
                None,
                Some(module),
                None,
            )
            .ok()?;
            let owner = Rc::new(Owner {
                hwnd,
                restart: RegisterWindowMessageW(w!("TaskbarCreated")),
                menu: RefCell::new(menu.clone()),
                tx,
            });
            let tray = Self(owner.clone());
            CURRENT.set(Some(owner));
            tray.0.publish(true).then_some(tray)
        }
    }

    pub fn update(&mut self, menu: &Menu) {
        self.0.menu.replace(menu.clone());
        if !self.0.publish(false) {
            self.0.publish(true);
        }
    }
}

impl Owner {
    fn data(&self) -> NOTIFYICONDATAW {
        NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.hwnd,
            uID: 1,
            ..Default::default()
        }
    }

    fn publish(&self, add: bool) -> bool {
        let menu = self.menu.borrow().clone();
        let Some(png) = icon(menu.badge) else {
            return false;
        };
        let mut data = self.data();
        data.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
        data.uCallbackMessage = CALLBACK;
        let mut tip = [0u16; 128];
        for (slot, code) in tip.iter_mut().take(127).zip(menu.tooltip.encode_utf16()) {
            *slot = code;
        }
        data.szTip = tip;
        // SAFETY: valid PNG resource and initialized data. Shell makes its
        // own copy of the HICON before returning.
        unsafe {
            let Ok(handle) =
                CreateIconFromResourceEx(&png, true, 0x00030000, 0, 0, LR_DEFAULTCOLOR)
            else {
                return false;
            };
            data.hIcon = handle;
            let ok = Shell_NotifyIconW(if add { NIM_ADD } else { NIM_MODIFY }, &data).as_bool();
            let _ = DestroyIcon(handle);
            ok
        }
    }

    fn popup(&self) {
        let menu = self.menu.borrow().clone();
        // SAFETY: the menu is owned here until tracking returns. Every string
        // is NUL terminated and copied by AppendMenuW. IDs index this snapshot.
        unsafe {
            let Ok(popup) = CreatePopupMenu() else { return };
            for (i, row) in menu.rows.iter().enumerate() {
                let (label, flags) = match row {
                    Row::Separator => ("", MF_SEPARATOR),
                    Row::Label(s) => (s.as_str(), MF_STRING | MF_GRAYED),
                    Row::Item(s, _, checked) => {
                        (s.as_str(), if *checked { MF_CHECKED } else { MF_STRING })
                    }
                };
                let text: Vec<u16> = label.replace('&', "&&").encode_utf16().chain([0]).collect();
                let _ = AppendMenuW(popup, flags, i + 1, PCWSTR(text.as_ptr()));
            }
            let mut p = POINT::default();
            let _ = GetCursorPos(&mut p);
            let _ = SetForegroundWindow(self.hwnd);
            let id = TrackPopupMenu(
                popup,
                TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY,
                p.x,
                p.y,
                None,
                self.hwnd,
                None,
            )
            .0;
            let _ = PostMessageW(Some(self.hwnd), WM_NULL, WPARAM(0), LPARAM(0));
            let _ = DestroyMenu(popup);
            if id > 0
                && let Some(Row::Item(_, action, _)) = menu.rows.get(id as usize - 1)
            {
                let _ = self.tx.try_send(*action);
            }
        }
    }
}

unsafe extern "system" fn procedure(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if let Ok(Some(owner)) = CURRENT.try_with(|s| s.borrow().clone())
        && owner.hwnd == hwnd
    {
        if msg == CALLBACK {
            match l.0 as u32 {
                WM_LBUTTONUP | WM_RBUTTONUP | WM_CONTEXTMENU => owner.popup(),
                _ => {}
            }
            return LRESULT(0);
        }
        if msg == owner.restart && msg != 0 {
            owner.publish(true);
            return LRESULT(0);
        }
        if msg == WM_CLOSE {
            return LRESULT(0);
        }
    }
    // SAFETY: pass the original Win32 arguments through unmodified.
    unsafe { DefWindowProcW(hwnd, msg, w, l) }
}

impl Drop for Tray {
    fn drop(&mut self) {
        let _ = CURRENT.try_with(|s| s.take());
        // SAFETY: only this owner destroys its notification and message window.
        unsafe {
            let _ = Shell_NotifyIconW(NIM_DELETE, &self.0.data());
            let _ = DestroyWindow(self.0.hwnd);
        }
    }
}
