//! Hidden top-level message owner: receives TaskbarCreated even with zero
//! project windows. All native calls run on the existing GPUI UI thread.
use super::{Action, Item, Menu, Row, Then, mark};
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
        let Some(png) = mark::notification(menu.count > 0, menu.away) else {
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
        // is NUL terminated and copied by AppendMenuW. IDs index `actions`.
        unsafe {
            let mut actions = vec![];
            let Some(popup) = build(&menu.rows, &mut actions) else {
                return;
            };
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
                && let Some(action) = actions.into_iter().nth(id as usize - 1)
            {
                let _ = self.tx.try_send(action);
            }
        }
    }
}

/// `rows` as a native menu. Destroying it destroys the submenus it owns.
///
/// # Safety
/// Call on the thread that shows the menu.
unsafe fn build(rows: &[Row], actions: &mut Vec<Action>) -> Option<HMENU> {
    // SAFETY: a fresh menu per level. Every label outlives its call.
    unsafe {
        let popup = CreatePopupMenu().ok()?;
        for (i, row) in rows.iter().enumerate() {
            if i > 0 && matches!(row, Row::Heading(_)) {
                let _ = AppendMenuW(popup, MF_SEPARATOR, 0, PCWSTR::null());
            }
            let (label, flags, id) = match row {
                Row::Separator => (String::new(), MF_SEPARATOR, 0),
                Row::Heading(text) => (escape(text), MF_STRING | MF_GRAYED, 0),
                Row::Item(item) => match &item.then {
                    Then::Nothing => (label(item), MF_STRING | MF_GRAYED, 0),
                    Then::Open(rows) => match build(rows, actions) {
                        Some(submenu) => (label(item), MF_POPUP, submenu.0 as usize),
                        None => continue,
                    },
                    Then::Do(action) => {
                        actions.push(action.clone());
                        (label(item), MF_STRING, actions.len())
                    }
                },
            };
            let text: Vec<u16> = label.encode_utf16().chain([0]).collect();
            let _ = AppendMenuW(popup, flags, id, PCWSTR(text.as_ptr()));
        }
        Some(popup)
    }
}

/// The second line stands at the right, where Windows writes shortcuts.
fn label(item: &Item) -> String {
    match &item.detail {
        Some(detail) => format!("{}\t{}", escape(&item.title), escape(detail)),
        None => escape(&item.title),
    }
}

/// `&` underlines the next letter and a tab starts the second column.
fn escape(text: &str) -> String {
    text.replace('&', "&&").replace('\t', " ")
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
