//! 手前に留めた画像の窓: いつも手前にあり、見ながら別のアプリに入力できる。持って動かす・大きさを変える・コピー・閉じる。
//!
//! 留めたときの画像をそのまま見せる（後で書き込みを変えても、並びから消しても、留めた物は変わらない）。

use crate::card::CARD;
use crate::icons::{icon, Ic};
use crate::theme::{fs, pal, ui_font};
use crate::widgets::tip;
use crate::{imaging, popup};
use gpui::prelude::*;
use gpui::{
    div, img, point, px, rgb, App, Context, Div, FocusHandle, KeyDownEvent, MouseButton, ObjectFit, Pixels, RenderImage, ScrollDelta,
    ScrollEvent, Size, Stateful, Window, WindowControlArea, WindowHandle,
};
use ps_core::shot::{shrink, Area};
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use tiny_skia::Pixmap;

/// 大きさの段（画像の 1 画素 ＝ 画面の 1 画素 を 1 とする倍率）。
const STEPS: [f32; 11] = [0.25, 0.33, 0.5, 0.67, 0.8, 1.0, 1.25, 1.5, 2.0, 2.5, 3.0];
/// いちばん小さい窓（ボタンが収まる）。
const LEAST: (f32, f32) = (280.0, 72.0);
/// 見出しの帯の高さと、ボタンの働きを字でも書く幅。
const BAR: f32 = 36.0;
const WIDE: f32 = 480.0;
/// 枠の太さ。
const LINE: f32 = 2.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PinAct {
    Copy,
    /// 書き込みの画面で開く
    Edit,
    Close,
}

type On = Rc<dyn Fn(PinAct, &mut App)>;

pub struct Pin {
    image: Arc<Pixmap>,
    zoom: f32,
    /// 画面の表示倍率（画素 → 論理 px）
    dpr: f32,
    shown: Option<((u32, u32), Arc<RenderImage>)>,
    focus: FocusHandle,
    on: On,
}

impl Pin {
    pub fn new(image: Arc<Pixmap>, zoom: f32, dpr: f32, on: impl Fn(PinAct, &mut App) + 'static, cx: &mut Context<Self>) -> Pin {
        Pin { image, zoom, dpr, shown: None, focus: cx.focus_handle(), on: Rc::new(on) }
    }

    /// 1 段大きい・小さい倍率（もう無ければ None）。
    fn next(&self, up: bool) -> Option<f32> {
        if up {
            STEPS.into_iter().find(|&z| z > self.zoom + 0.01)
        } else {
            STEPS.into_iter().rev().find(|&z| z < self.zoom - 0.01)
        }
    }

    /// 1 段大きく・小さくする。
    pub fn step(&mut self, up: bool, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(z) = self.next(up) {
            self.zoom = z;
            let (w, h) = size_at(&self.image, z, self.dpr);
            place(window, Size { width: px(w), height: px(h) }, cx);
            cx.notify();
        }
    }

    pub fn act(&mut self, a: PinAct, window: &mut Window, cx: &mut Context<Self>) {
        if a == PinAct::Close {
            window.remove_window();
        }
        (self.on)(a, cx);
    }

    fn key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let ctrl = ev.keystroke.modifiers.control;
        match ev.keystroke.key.as_str() {
            "escape" => self.act(PinAct::Close, window, cx),
            "c" if ctrl => self.act(PinAct::Copy, window, cx),
            "+" | "=" | ";" => self.step(true, window, cx),
            "-" => self.step(false, window, cx),
            _ => {}
        }
    }

    /// いまの大きさに縮めた絵（同じ大きさなら作り直さない）。
    fn picture(&mut self, window: &mut Window) -> Option<Arc<RenderImage>> {
        let k = self.zoom.min(1.0);
        let to = ((self.image.width() as f32 * k).round().max(1.0) as u32, (self.image.height() as f32 * k).round().max(1.0) as u32);
        if self.shown.as_ref().map(|s| s.0) != Some(to) {
            let next = imaging::opaque(&shrink(&self.image, Area::of(&self.image), to.0, to.1))?;
            if let Some((_, old)) = self.shown.replace((to, next)) {
                let _ = window.drop_image(old);
            }
        }
        self.shown.as_ref().map(|s| s.1.clone())
    }

    /// 帯のボタン。広い窓では働きを字でも書く（狭ければ絵だけにして、説明に書く）。
    fn button(&self, id: &'static str, name: Ic, label: Option<&'static str>, what: &'static str) -> Stateful<Div> {
        div()
            .id(id)
            .occlude()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .gap(px(5.))
            .h(px(28.))
            .min_w(px(28.))
            .rounded(px(7.))
            .cursor_pointer()
            .hover(|s| s.bg(rgb(pal::CHIP)))
            .tooltip(tip(what))
            .child(icon(name, 15.0, pal::TEXT))
            .when_some(label, |d, t| d.px(px(8.)).child(t))
    }

    /// 見出しの帯（画像の上の外。画像を隠さない）: 留めた印・大きさ・コピー・書き込む・閉じる。
    fn bar(&self, wide: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let act = |a: PinAct| cx.listener(move |this: &mut Self, _: &gpui::ClickEvent, window, cx| this.act(a, window, cx));
        let step = |up: bool| cx.listener(move |this: &mut Self, _: &gpui::ClickEvent, window, cx| this.step(up, window, cx));
        let line = || div().flex_none().w(px(1.)).h(px(18.)).mx(px(4.)).bg(rgb(pal::LINE));
        let label = |t: &'static str| wide.then_some(t);
        div()
            .flex()
            .flex_none()
            .items_center()
            .w_full()
            .h(px(BAR))
            .px(px(4.))
            .bg(rgb(pal::PANEL))
            .border_b_1()
            .border_color(rgb(pal::CHIP_LINE))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap(px(6.))
                    .pl(px(6.))
                    .text_color(rgb(pal::MUTED))
                    .child(icon(Ic::Pin, 14.0, pal::MUTED))
                    .when(wide, |d| d.child("手前に留めた画像")),
            )
            .child(
                self.button("pinSmaller", Ic::Minus, None, "小さく（ホイールでも）")
                    .when(self.next(false).is_none(), |d| d.opacity(0.35))
                    .on_click(step(false)),
            )
            .child(
                div()
                    .flex()
                    .flex_none()
                    .justify_center()
                    .w(px(40.))
                    .text_size(px(fs::XS))
                    .text_color(rgb(pal::MUTED))
                    .child(format!("{:.0}%", self.zoom * 100.0)),
            )
            .child(
                self.button("pinLarger", Ic::Plus, None, "大きく（ホイールでも）")
                    .when(self.next(true).is_none(), |d| d.opacity(0.35))
                    .on_click(step(true)),
            )
            .child(line())
            .child(self.button("pinCopy", Ic::Copy, label("コピー"), "この画像をコピー（Ctrl+C）").on_click(act(PinAct::Copy)))
            .child(self.button("pinEdit", Ic::Pencil, label("書き込む"), "書き込みの画面で開く").on_click(act(PinAct::Edit)))
            .child(line())
            .child(self.button("pinClose", Ic::X, None, "閉じる（Esc）").on_click(act(PinAct::Close)))
    }
}

impl Render for Pin {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let picture = self.picture(window);
        let size = |v: u32| px(v as f32 * self.zoom / self.dpr);
        let wide = f32::from(window.viewport_size().width) >= WIDE;
        div()
            .id("pin")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| this.key(ev, window, cx)))
            .on_scroll(cx.listener(|this, ev: &ScrollEvent, window, cx| {
                let y = match ev.delta {
                    ScrollDelta::Pixels(p) => f32::from(p.y),
                    ScrollDelta::Lines(l) => l.y,
                };
                if y != 0.0 {
                    this.step(y > 0.0, window, cx);
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    window.focus(&this.focus, cx);
                    window.start_window_move();
                }),
            )
            // 帯でも画像でも、どこを持っても動かせる
            .window_control_area(WindowControlArea::Drag)
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(pal::CHIP))
            .border_2()
            .border_color(rgb(pal::FOCUS))
            .text_size(px(fs::SM))
            .text_color(rgb(pal::TEXT))
            .font_family(ui_font())
            .child(self.bar(wide, cx))
            .child(div().flex().flex_1().min_h_0().items_center().justify_center().when_some(picture, |d, im| {
                d.child(img(im).w(size(self.image.width())).h(size(self.image.height())).object_fit(ObjectFit::Fill))
            }))
    }
}

/// 画面の半分に収まらないなら、収まる段まで小さくする（下の仕事を隠さない）。
fn fit(image: &Pixmap, dpr: f32, room: (f32, f32)) -> f32 {
    let fits = |z: f32| image.width() as f32 * z / dpr <= room.0 / 2.0 && image.height() as f32 * z / dpr <= room.1 / 2.0;
    STEPS.into_iter().rev().find(|&z| z <= 1.0 && fits(z)).unwrap_or(STEPS[0])
}

/// 窓の大きさ（論理 px）。
pub(crate) fn size_at(image: &Pixmap, zoom: f32, dpr: f32) -> (f32, f32) {
    let side = |v: u32, least: f32| (v as f32 * zoom / dpr + LINE * 2.0).max(least);
    (side(image.width(), LEAST.0), side(image.height(), LEAST.1) + BAR)
}

/// 画像を手前に留める（右下の、次に撮ったときの札が出る所の上に出す。続けて留めたら、少しずつずらす）。dpr は撮った画面の表示倍率。
pub fn open(image: Arc<Pixmap>, dpr: f32, on: impl Fn(PinAct, &mut App) + 'static, cx: &mut App) {
    static COUNT: AtomicUsize = AtomicUsize::new(0);
    let shift = px((COUNT.fetch_add(1, Ordering::Relaxed) % 6) as f32 * 28.0);
    let room = cx.primary_display().map_or((1280.0, 720.0), |d| (d.bounds().size.width.into(), d.bounds().size.height.into()));
    let zoom = fit(&image, dpr, room);
    let size = size_at(&image, zoom, dpr);
    let at = popup::corner(size, cx) - point(shift, shift + px(CARD.1 + 16.0));
    popup::open(cx, at, size, true, move |_, cx| Pin::new(image, zoom, dpr, on, cx));
}

/// いま留めている窓（自己診断）。
pub fn all(cx: &App) -> Vec<WindowHandle<Pin>> {
    cx.windows().into_iter().filter_map(|w| w.downcast::<Pin>()).collect()
}

/// 窓の大きさを変える。画面の右・下に近い側は、その縁を動かさない（大きくしても画面の外へ出ない）。
#[cfg(windows)]
fn place(window: &mut Window, to: Size<Pixels>, cx: &App) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows::Win32::Foundation::{HWND, RECT};
    use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST};
    use windows::Win32::UI::WindowsAndMessaging::{GetClientRect, GetWindowRect, SetWindowPos, HWND_TOPMOST, SWP_NOACTIVATE};
    let Ok(RawWindowHandle::Win32(h)) = HasWindowHandle::window_handle(window).map(|h| h.as_raw()) else { return };
    let id = h.hwnd.get();
    let k = window.scale_factor();
    let want = ((f32::from(to.width) * k).round() as i32, (f32::from(to.height) * k).round() as i32);
    // いまの処理の中で大きさを変えると、変わった知らせがその場でもう 1 度入ってくるので、終わってから行う
    cx.foreground_executor()
        .spawn(async move {
            let h = HWND(id as *mut core::ffi::c_void);
            let (mut now, mut inner) = (RECT::default(), RECT::default());
            let mut info = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
            unsafe {
                if GetWindowRect(h, &mut now).is_err()
                    || GetClientRect(h, &mut inner).is_err()
                    || !GetMonitorInfoW(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST), &mut info).as_bool()
                {
                    return;
                }
                // 窓の枠の分を足す
                let (w, tall) = (now.right - now.left + want.0 - inner.right, now.bottom - now.top + want.1 - inner.bottom);
                let x = keep(now.left, now.right, w, info.rcWork.left, info.rcWork.right);
                let y = keep(now.top, now.bottom, tall, info.rcWork.top, info.rcWork.bottom);
                let _ = SetWindowPos(h, Some(HWND_TOPMOST), x, y, w, tall, SWP_NOACTIVATE);
            }
        })
        .detach();
}

#[cfg(not(windows))]
fn place(window: &mut Window, to: Size<Pixels>, _: &App) {
    window.resize(to);
}

/// 長さを len に変えるときの始まりの位置: 近い方の縁を動かさず、画面（from〜to）の中に収める。
#[cfg_attr(not(windows), allow(dead_code))]
fn keep(start: i32, end: i32, len: i32, from: i32, to: i32) -> i32 {
    let far = start + end > from + to;
    let at = if far { end - len } else { start };
    at.min(to - len).max(from)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_large_picture_starts_small_enough_to_work_beside() {
        let pm = Pixmap::new(2160, 1440).unwrap();
        let z = fit(&pm, 1.25, (1728.0, 1152.0));
        let (w, h) = size_at(&pm, z, 1.25);
        assert!(w <= 1728.0 / 2.0 + 4.0 && h <= 1152.0 / 2.0 + 4.0 + BAR && z == 0.5, "{z} {w}×{h}");
        assert_eq!(fit(&Pixmap::new(400, 200).unwrap(), 1.25, (1728.0, 1152.0)), 1.0, "小さい画像は、そのままの大きさ");
        assert_eq!(size_at(&Pixmap::new(20, 10).unwrap(), 1.0, 1.0), (LEAST.0, LEAST.1 + BAR), "ボタンの収まる大きさより小さくしない");
    }

    #[test]
    fn the_near_edge_stays_when_the_size_changes() {
        assert_eq!(keep(1500, 1900, 600, 0, 1920), 1300, "右に近ければ、右の縁が動かない");
        assert_eq!(keep(100, 300, 600, 0, 1920), 100, "左に近ければ、左の縁が動かない");
        assert_eq!(keep(50, 1900, 2400, 0, 1920), 0, "画面より大きければ、始まりを見せる");
    }
}
