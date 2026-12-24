//! 窓を出す・隠す（通知領域に常駐するとき、窓は閉じずに隠す）。Windows は窓の持ち手（HWND）を直に操る。ほかの OS は最小化で代える。
//! Windows の文字の並び（UTF-16）とレジストリの値の、ほかの部品と共通の小さな扱いもここに置く。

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
pub use imp::{from_wide, put_text};

#[cfg(windows)]
mod imp {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows::core::HSTRING;
    use windows::Win32::Foundation::HWND;
    use windows::Win32::System::Registry::{RegSetValueExW, HKEY, REG_SZ};
    use windows::Win32::UI::WindowsAndMessaging::{SetForegroundWindow, ShowWindow, SW_HIDE, SW_RESTORE, SW_SHOW};

    /// Windows が埋めた字の並び（0 で終わる UTF-16）を文字列に。
    pub fn from_wide(buf: &[u16]) -> String {
        String::from_utf16_lossy(buf.split(|&c| c == 0).next().unwrap_or(&[]))
    }

    /// 開いてあるレジストリのキーに文字列の値を書く（name が空なら既定の値）。失敗は Windows の説明の文。
    pub fn put_text(key: HKEY, name: &str, value: &str) -> Result<(), String> {
        let bytes: Vec<u8> = value.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
        let r = unsafe { RegSetValueExW(key, &HSTRING::from(name), None, REG_SZ, Some(&bytes)) };
        r.ok().map_err(|e| e.message())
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
