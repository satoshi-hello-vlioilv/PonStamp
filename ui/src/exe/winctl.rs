//! 窓を出す・隠す（通知領域に常駐するとき、窓は閉じずに隠す）。Windows は窓の持ち手（HWND）を直に操る。ほかの OS は最小化で代える。
//! Windows の文字の並び（UTF-16）を読む、ほかの部品と共通の小さな扱いもここに置く。

use gpui::Window;

/// 窓を出す（隠れていれば前へ）。
pub fn show(window: &mut Window) {
    #[cfg(windows)]
    imp::show(window);
    window.activate_window();
}

/// 窓を、机の上のその四角（画素）にぴったり重ねて、いちばん手前に出す（撮る所を選ぶ幕）。
pub fn cover(window: &mut Window, to: ps_core::shot::Area) {
    #[cfg(windows)]
    imp::cover(window, to);
    #[cfg(not(windows))]
    let _ = (window, to);
}

/// いま前に出る権利を、動いている窓に譲る（2 つ目の窓が頼むとき。譲らないと、撮る所を選ぶ幕がキーを受け取れない）。
pub fn let_front() {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{AllowSetForegroundWindow, ASFW_ANY};
        let _ = AllowSetForegroundWindow(ASFW_ANY);
    }
}

/// いつも手前に出る窓になっているか（自己診断。ほかの OS では確かめない）。
pub fn on_top(window: &Window) -> bool {
    #[cfg(windows)]
    return imp::on_top(window);
    #[cfg(not(windows))]
    {
        let _ = window;
        true
    }
}

/// 窓を隠す。
pub fn hide(window: &mut Window) {
    #[cfg(windows)]
    imp::hide(window);
    #[cfg(not(windows))]
    window.minimize_window();
}

#[cfg(windows)]
pub use imp::from_wide;

#[cfg(windows)]
mod imp {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Foundation::{POINT, RECT};
    use windows::Win32::Graphics::Gdi::ClientToScreen;
    use windows::Win32::UI::WindowsAndMessaging::{
        GetClientRect, GetWindowLongPtrW, IsIconic, SetForegroundWindow, SetWindowPos, ShowWindow, GWL_EXSTYLE, HWND_TOPMOST,
        SWP_SHOWWINDOW, SW_HIDE, SW_RESTORE, SW_SHOW, WS_EX_TOPMOST,
    };

    /// Windows が埋めた字の並び（0 で終わる UTF-16）を文字列に。
    pub fn from_wide(buf: &[u16]) -> String {
        String::from_utf16_lossy(buf.split(|&c| c == 0).next().unwrap_or(&[]))
    }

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
                // 最小化のときだけ戻す（いつも戻すと、広げてあった窓が小さくなる）
                if IsIconic(h).as_bool() {
                    let _ = ShowWindow(h, SW_RESTORE);
                }
                let _ = SetForegroundWindow(h);
            }
        }
    }

    pub fn cover(window: &gpui::Window, to: ps_core::shot::Area) {
        let Some(h) = hwnd(window) else { return };
        // 窓の枠の分だけ中身がずれることがあるので、置いてみて、中身のずれを測って 1 度だけ直す
        let (mut x, mut y, mut w, mut height) = (to.x, to.y, to.w, to.h);
        for _ in 0..2 {
            let (mut at, mut r) = (POINT::default(), RECT::default());
            unsafe {
                let _ = SetWindowPos(h, Some(HWND_TOPMOST), x, y, w, height, SWP_SHOWWINDOW);
                let _ = ClientToScreen(h, &mut at);
                let _ = GetClientRect(h, &mut r);
            }
            if (at.x, at.y, r.right, r.bottom) == (to.x, to.y, to.w, to.h) {
                break;
            }
            (x, y, w, height) = (x + to.x - at.x, y + to.y - at.y, w + to.w - r.right, height + to.h - r.bottom);
        }
        unsafe {
            let _ = SetForegroundWindow(h);
        }
    }

    pub fn on_top(window: &gpui::Window) -> bool {
        hwnd(window).is_some_and(|h| unsafe { GetWindowLongPtrW(h, GWL_EXSTYLE) } as u32 & WS_EX_TOPMOST.0 != 0)
    }

    pub fn hide(window: &gpui::Window) {
        if let Some(h) = hwnd(window) {
            unsafe {
                let _ = ShowWindow(h, SW_HIDE);
            }
        }
    }
}
