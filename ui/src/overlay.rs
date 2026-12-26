//! 撮る所を選ぶ幕: 写した画面をそのまま敷いて暗くし、選んだ所だけ明るく見せる。モニターごとに 1 枚。
//!
//! 1 つの幕で 3 通りを済ませる（先に撮り方を選ばせない）: 引けば範囲・押せばその窓・F か Enter で画面全体。
//! 写した後の絵の上で選ぶので、開いていたメニューや動いている画面も、押した瞬間のまま撮れる。

use crate::imaging;
use crate::theme::{fs, pal, ui_font};
use gpui::prelude::*;
use gpui::{
    canvas, div, fill, point, px, rgb, rgba, size, App, Bounds, Context, CursorStyle, FocusHandle, KeyDownEvent, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, RenderImage, Window,
};
use ps_core::shot::{Area, Screen};
use std::rc::Rc;
use std::sync::Arc;

/// 選び終えた（None はやめた）。
type Done = Rc<dyn Fn(Option<Area>, &mut Window, &mut App)>;

pub struct Overlay {
    focus: FocusHandle,
    screen: Arc<Screen>,
    image: Option<Arc<RenderImage>>,
    /// 指の位置（画素。この画面の上に無ければ None）
    at: Option<(i32, i32)>,
    press: Option<(i32, i32)>,
    done: Done,
}

impl Overlay {
    pub fn new(
        screen: Arc<Screen>,
        done: impl Fn(Option<Area>, &mut Window, &mut App) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        Overlay { focus, image: imaging::opaque(&screen.image), at: screen.cursor, press: None, screen, done: Rc::new(done) }
    }

    /// 引いている途中にする（撮影の道具）。
    pub fn drag(&mut self, from: (i32, i32), to: (i32, i32)) {
        (self.press, self.at) = (Some(from), Some(to));
    }

    fn pixel(p: Point<Pixels>, window: &Window) -> (i32, i32) {
        let k = window.scale_factor();
        ((f32::from(p.x) * k) as i32, (f32::from(p.y) * k) as i32)
    }

    /// いま離せば撮れる所。
    fn target(&self) -> Option<Area> {
        let at = self.at?;
        Some(self.screen.pick(self.press.unwrap_or(at), at))
    }

    fn finish(&mut self, a: Option<Area>, window: &mut Window, cx: &mut Context<Self>) {
        let done = self.done.clone();
        self.press = None;
        done(a, window, cx);
    }

    fn on_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        match ev.keystroke.key.as_str() {
            "escape" => self.finish(None, window, cx),
            "f" | "enter" => self.finish(Some(self.screen.area()), window, cx),
            _ => {}
        }
    }
}

impl Render for Overlay {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let k = window.scale_factor();
        let image = self.image.clone();
        let (iw, ih) = (self.screen.image.width() as f32 / k, self.screen.image.height() as f32 / k);
        let sel = self.target();
        let dragging = self.press.is_some();
        // 画素の四角 → 画面の四角
        let to_view = move |a: Area| Bounds {
            origin: point(px(a.x as f32 / k), px(a.y as f32 / k)),
            size: size(px(a.w as f32 / k), px(a.h as f32 / k)),
        };
        let picture = canvas(
            |_, _, _| {},
            move |_, _, window, _| {
                let all = Bounds { origin: point(px(0.), px(0.)), size: size(px(iw), px(ih)) };
                if let Some(im) = image {
                    let _ = window.paint_image(all, all, Default::default(), im, 0, false);
                }
                let veil = rgba(pal::SHADE);
                let Some(b) = sel.map(to_view) else {
                    window.paint_quad(fill(all, veil));
                    return;
                };
                // 選んだ所の上・下・左・右だけを暗くする
                let quad = |x: Pixels, y: Pixels, r: Pixels, btm: Pixels| Bounds { origin: point(x, y), size: size(r - x, btm - y) };
                let (w, h, z) = (px(iw), px(ih), px(0.));
                for q in [
                    quad(z, z, w, b.top()),
                    quad(z, b.bottom(), w, h),
                    quad(z, b.top(), b.left(), b.bottom()),
                    quad(b.right(), b.top(), w, b.bottom()),
                ] {
                    window.paint_quad(fill(q, veil));
                }
            },
        )
        .size_full();
        let frame = sel.map(|a| {
            let b = to_view(a);
            // 大きさの札は、選んだ所の左上の外（上に入らなければ中）
            let above = b.top() > px(34.);
            div().absolute().left(b.left()).top(b.top()).w(b.size.width).h(b.size.height).border_2().border_color(rgb(pal::PICK)).child(
                div()
                    .absolute()
                    .left(px(-2.))
                    .when(above, |d| d.top(px(-32.)))
                    .when(!above, |d| d.top(px(6.)).left(px(6.)))
                    .px(px(8.))
                    .py(px(3.))
                    .rounded(px(5.))
                    .bg(rgb(pal::TOAST))
                    .whitespace_nowrap()
                    .text_size(px(fs::SM))
                    .child(format!("{} × {}", a.w, a.h)),
            )
        });
        // 使い方の札は上。選んだ窓が上の端に近いときは、題名を隠さないよう下へ
        let low = sel.map(to_view).is_some_and(|b| b.top() < px(84.) && b.bottom() < px(ih - 120.));
        let key = |k: &'static str, what: &'static str| {
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .child(div().px(px(7.)).py(px(1.)).rounded(px(5.)).border_1().border_color(rgb(pal::TOAST_LINE)).child(k))
                .child(what)
        };
        div()
            .id("overlay")
            .track_focus(&self.focus)
            .relative()
            .size_full()
            .overflow_hidden()
            .bg(rgb(pal::TOAST))
            .text_color(rgb(pal::ON_FILL))
            .text_size(px(fs::MD))
            .font_family(ui_font())
            .cursor(CursorStyle::Crosshair)
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| this.on_key(ev, window, cx)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, ev: &MouseDownEvent, window, cx| {
                    let p = Self::pixel(ev.position, window);
                    (this.press, this.at) = (Some(p), Some(p));
                    cx.notify();
                }),
            )
            .on_mouse_down(MouseButton::Right, cx.listener(|this, _, window, cx| this.finish(None, window, cx)))
            .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, window, cx| {
                this.at = Some(Self::pixel(ev.position, window));
                cx.notify();
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, ev: &MouseUpEvent, window, cx| {
                    let Some(press) = this.press else { return };
                    let a = this.screen.pick(press, Self::pixel(ev.position, window));
                    this.finish(Some(a), window, cx);
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, ev: &MouseUpEvent, window, cx| {
                    let Some(press) = this.press else { return };
                    let a = this.screen.pick(press, Self::pixel(ev.position, window));
                    this.finish(Some(a), window, cx);
                }),
            )
            .on_hover(cx.listener(|this, over: &bool, _, cx| {
                // ほかのモニターへ移ったら、ここの選びを消す（引いている間は続ける）
                if !*over && this.press.is_none() {
                    this.at = None;
                    cx.notify();
                }
            }))
            .child(picture)
            .children(frame)
            .when(!dragging, |d| {
                d.child(
                    div()
                        .absolute()
                        .map(|d| if low { d.bottom(px(64.)) } else { d.top(px(24.)) })
                        .left_0()
                        .w_full()
                        .flex()
                        .justify_center()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(18.))
                                .px(px(18.))
                                .py(px(10.))
                                .rounded(px(10.))
                                .bg(rgb(pal::TOAST))
                                .shadow_lg()
                                .child(key("ドラッグ", "範囲を撮る"))
                                .child(key("クリック", "枠の付いた窓を撮る"))
                                .child(key("F", "画面全体"))
                                .child(key("Esc", "やめる")),
                        ),
                )
            })
    }
}
