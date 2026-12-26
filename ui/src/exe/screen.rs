//! 画面を写す（モニターごと）と、見えている窓の並び。
//!
//! Windows は GDI で、机の上（全モニター）を画素のまま写す。窓の四角は影を除いた見た目の枠（DWM）を使う。
//! ほかの OS（試験・開発）は作り物の画面を返す（同じ流れを Linux の本物の窓で確かめられる）。

use ps_core::shot::Screen;

/// いまの画面をすべて写す（1 枚目は、指のある画面）。
pub fn grab() -> Result<Vec<Screen>, String> {
    let mut all = imp::grab()?;
    all.sort_by_key(|s| s.cursor.is_none());
    if all.is_empty() {
        return Err("写せる画面がありません".into());
    }
    Ok(all)
}

#[cfg(windows)]
mod imp {
    use ps_core::shot::{Area, Screen};
    use std::sync::Arc;
    use tiny_skia::Pixmap;
    use windows::core::BOOL;
    use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT};
    use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS};
    use windows::Win32::Graphics::Gdi::{
        BitBlt, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, EnumDisplayMonitors, GetDC, GetMonitorInfoW, ReleaseDC,
        SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, CAPTUREBLT, DIB_RGB_COLORS, HDC, HMONITOR, MONITORINFO, SRCCOPY,
    };
    use windows::Win32::UI::HiDpi::{
        GetDpiForMonitor, SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, MDT_EFFECTIVE_DPI,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetClassNameW, GetCursorPos, GetWindowLongW, IsIconic, IsWindowVisible, GWL_EXSTYLE, WS_EX_TRANSPARENT,
    };

    fn area(r: RECT) -> Area {
        Area { x: r.left, y: r.top, w: r.right - r.left, h: r.bottom - r.top }
    }

    unsafe extern "system" fn on_monitor(m: HMONITOR, _: HDC, _: *mut RECT, out: LPARAM) -> BOOL {
        // SAFETY: out は monitors() が渡した Vec（この呼び出しの間だけ生きている）
        unsafe { (*(out.0 as *mut Vec<HMONITOR>)).push(m) };
        BOOL(1)
    }

    /// モニターの四角（机の上の座標）と表示倍率。
    fn monitors() -> Vec<(Area, f32)> {
        let mut list: Vec<HMONITOR> = vec![];
        unsafe {
            let _ = EnumDisplayMonitors(None, None, Some(on_monitor), LPARAM(&mut list as *mut _ as isize));
        }
        list.into_iter()
            .filter_map(|m| {
                let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
                let (mut x, mut y) = (96, 96);
                unsafe {
                    if !GetMonitorInfoW(m, &mut info).as_bool() {
                        return None;
                    }
                    let _ = GetDpiForMonitor(m, MDT_EFFECTIVE_DPI, &mut x, &mut y);
                }
                Some((area(info.rcMonitor), x as f32 / 96.0))
            })
            .filter(|(a, _)| a.w > 0 && a.h > 0)
            .collect()
    }

    /// 机の上の四角を写す。
    fn copy(a: Area) -> Result<Pixmap, String> {
        let mut pm = Pixmap::new(a.w as u32, a.h as u32).ok_or("画面の大きさが違います")?;
        unsafe {
            let desk = GetDC(None);
            if desk.is_invalid() {
                return Err("画面を写せません（この画面は撮れない状態です）".into());
            }
            let dc = CreateCompatibleDC(Some(desk));
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: a.w,
                    biHeight: -a.h, // 負 = 上から下
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits = std::ptr::null_mut();
            let result = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0).and_then(|bmp| {
                let before = SelectObject(dc, bmp.into());
                // CAPTUREBLT: 透ける窓（知らせ・メニューの影）も写す
                let r = BitBlt(dc, 0, 0, a.w, a.h, Some(desk), a.x, a.y, SRCCOPY | CAPTUREBLT);
                if r.is_ok() && !bits.is_null() {
                    // SAFETY: CreateDIBSection が、32 bit・w×h の画素の場所を bits に返した（bmp を消すまで有効）
                    let px = std::slice::from_raw_parts(bits as *const [u8; 4], a.w as usize * a.h as usize);
                    for (to, p) in pm.data_mut().as_chunks_mut::<4>().0.iter_mut().zip(px) {
                        *to = [p[2], p[1], p[0], 255];
                    }
                }
                SelectObject(dc, before);
                let _ = DeleteObject(bmp.into());
                r
            });
            let _ = DeleteDC(dc);
            ReleaseDC(None, desk);
            result.map_err(|e| format!("画面を写せません: {}", e.message()))?;
        }
        Ok(pm)
    }

    unsafe extern "system" fn on_window(h: HWND, out: LPARAM) -> BOOL {
        // SAFETY: out は windows() が渡した Vec（この呼び出しの間だけ生きている）
        let list = unsafe { &mut *(out.0 as *mut Vec<Area>) };
        if let Some(a) = window_area(h) {
            list.push(a);
        }
        BOOL(1)
    }

    /// 選べる窓なら、その見た目の四角（隠れた窓・最小化・別の机の窓・指が素通りする窓・机そのものは除く）。
    fn window_area(h: HWND) -> Option<Area> {
        unsafe {
            if !IsWindowVisible(h).as_bool() || IsIconic(h).as_bool() || GetWindowLongW(h, GWL_EXSTYLE) as u32 & WS_EX_TRANSPARENT.0 != 0 {
                return None;
            }
            let mut cloaked = 0u32;
            let _ = DwmGetWindowAttribute(h, DWMWA_CLOAKED, (&raw mut cloaked).cast(), size_of::<u32>() as u32);
            if cloaked != 0 {
                return None;
            }
            let mut name = [0u16; 32];
            let n = GetClassNameW(h, &mut name).max(0) as usize;
            if matches!(String::from_utf16_lossy(&name[..n]).as_str(), "Progman" | "WorkerW") {
                return None;
            }
            let mut r = RECT::default();
            DwmGetWindowAttribute(h, DWMWA_EXTENDED_FRAME_BOUNDS, (&raw mut r).cast(), size_of::<RECT>() as u32).ok()?;
            let a = area(r);
            (a.w >= 16 && a.h >= 16).then_some(a)
        }
    }

    /// 見えている窓（手前から順。机の上の座標）。
    fn windows() -> Vec<Area> {
        let mut list: Vec<Area> = vec![];
        unsafe {
            let _ = EnumWindows(Some(on_window), LPARAM(&mut list as *mut _ as isize));
        }
        list
    }

    pub fn grab() -> Result<Vec<Screen>, String> {
        // 裏の糸でも、倍率の違うモニターを画素のまま扱う
        unsafe {
            SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        }
        let mut at = POINT::default();
        let at = unsafe { GetCursorPos(&mut at) }.is_ok().then_some((at.x, at.y));
        let seen = windows();
        monitors()
            .into_iter()
            .map(|(m, scale)| {
                Ok(Screen {
                    x: m.x,
                    y: m.y,
                    scale,
                    image: Arc::new(copy(m)?),
                    windows: seen.iter().filter_map(|w| w.clip(m)).map(|w| w.moved(-m.x, -m.y)).collect(),
                    cursor: at.filter(|p| m.contains(*p)).map(|p| (p.0 - m.x, p.1 - m.y)),
                })
            })
            .collect()
    }
}

#[cfg(not(windows))]
mod imp {
    pub fn grab() -> Result<Vec<ps_core::shot::Screen>, String> {
        Ok(vec![ps_ui::demo::screen(1280, 720, 1.0)])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_screen_has_a_picture_and_its_windows_are_inside() {
        // 画面の無い所（CI の裏の仕事など）では写せないことがある。写せたときは形が正しいこと
        let Ok(all) = grab() else { return };
        for s in &all {
            assert!(s.scale >= 1.0 && s.image.width() > 0);
            assert!(s.windows.iter().all(|w| w.clip(s.area()) == Some(*w)), "窓は画面の中に切ってある");
            assert!(s.image.pixels().iter().all(|p| p.alpha() == 255), "写した画面は不透明");
        }
    }
}
