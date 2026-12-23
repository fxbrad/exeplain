use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, POINT, WPARAM},
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            Shell::{
                NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW,
                Shell_NotifyIconW,
            },
            WindowsAndMessaging::{
                AppendMenuW, CreatePopupMenu, DestroyMenu, GetCursorPos, GetSystemMetrics, HICON,
                IMAGE_ICON, LR_DEFAULTCOLOR, LoadImageW, MF_CHECKED, MF_STRING, MF_UNCHECKED,
                PostMessageW, SM_CXSMICON, SetForegroundWindow, TPM_NONOTIFY, TPM_RETURNCMD,
                TrackPopupMenu, WM_NULL,
            },
        },
    },
    core::{PCWSTR, w},
};

use crate::settings;

const START: usize = 1;
const QUIT: usize = 2;

pub fn add(window: HWND, message: u32) {
    let mut icon = describe(window);
    icon.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
    icon.uCallbackMessage = message;
    for (slot, unit) in icon.szTip.iter_mut().zip("Exeplain".encode_utf16()) {
        *slot = unit;
    }
    unsafe {
        let size = GetSystemMetrics(SM_CXSMICON);
        let program = GetModuleHandleW(None).unwrap_or_default();
        if let Ok(image) = LoadImageW(
            Some(program.into()),
            PCWSTR(1 as _),
            IMAGE_ICON,
            size,
            size,
            LR_DEFAULTCOLOR,
        ) {
            icon.hIcon = HICON(image.0);
        }
        let _ = Shell_NotifyIconW(NIM_ADD, &icon);
    }
}

pub fn remove(window: HWND) {
    unsafe {
        let _ = Shell_NotifyIconW(NIM_DELETE, &describe(window));
    }
}

pub fn menu(window: HWND) -> bool {
    unsafe {
        let Ok(menu) = CreatePopupMenu() else {
            return false;
        };
        let starts = settings::starts_with_windows();
        let tick = if starts { MF_CHECKED } else { MF_UNCHECKED };
        let _ = AppendMenuW(menu, MF_STRING | tick, START, w!("Start with Windows"));
        let _ = AppendMenuW(menu, MF_STRING, QUIT, w!("Quit Exeplain"));
        let mut at = POINT::default();
        let _ = GetCursorPos(&mut at);
        let _ = SetForegroundWindow(window);
        let choice = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_NONOTIFY,
            at.x,
            at.y,
            None,
            window,
            None,
        );
        let _ = PostMessageW(Some(window), WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(menu);
        match choice.0 as usize {
            START => settings::set_starts_with_windows(!starts),
            QUIT => return true,
            _ => {}
        }
        false
    }
}

fn describe(window: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: window,
        uID: 1,
        ..Default::default()
    }
}
