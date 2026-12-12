//! 窓を出す・隠す（通知領域に常駐するとき、窓は閉じずに隠す）。Windows は窓の持ち手（HWND）を直に操る。ほかの OS は最小化で代える。

use gpui::Window;

/// 窓を出す（隠れていれば前へ）。
pub fn show(window: &mut Window) {
    #[cfg(windows)]
    imp::show(window);
    window.activate_window();
}

/// 窓を隠す。
pub fn hide(window: &mut Window) {
    #[cfg(windows)]
    imp::hide(window);
    #[cfg(not(windows))]
    window.minimize_window();
}

#[cfg(windows)]
mod imp {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{SetForegroundWindow, ShowWindow, SW_HIDE, SW_RESTORE, SW_SHOW};

    fn hwnd(window: &gpui::Window) -> Option<HWND> {
        match HasWindowHandle::window_handle(window).ok()?.as_raw() {
            RawWindowHandle::Win32(h) => Some(HWND(h.hwnd.get() as *mut core::ffi::c_void)),
            _ => None,
        }
    }

    pub fn show(window: &gpui::Window) {
        if let Some(h) = hwnd(window) {
            unsafe {
                let _ = ShowWindow(h, SW_SHOW);
                let _ = ShowWindow(h, SW_RESTORE);
                let _ = SetForegroundWindow(h);
            }
        }
    }

    pub fn hide(window: &gpui::Window) {
        if let Some(h) = hwnd(window) {
            unsafe {
                let _ = ShowWindow(h, SW_HIDE);
            }
        }
    }
}
