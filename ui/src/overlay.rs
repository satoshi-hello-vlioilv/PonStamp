//! 撮る所を選ぶ幕: 写した画面をそのまま敷いて暗くし、選んだ所だけ明るく見せる。モニターごとに 1 枚。
//!
//! 選ぶ（引けば範囲・押せばその窓）と、枠のすぐ外に「撮る」が付く。確かめて、端をつかんで直してから撮れる。
//! 画面全体はボタンか F で、選ばずに撮れる。急ぐときは、ダブルクリックか Enter でも撮れる。
//! 写した後の絵の上で選ぶので、開いていたメニューや動いている画面も、キーを押した瞬間のまま撮れる。

use crate::imaging;
use crate::theme::{fs, pal, ui_font};
use crate::widgets::btn_primary;
use gpui::prelude::*;
use gpui::{
    canvas, div, fill, point, px, rgb, rgba, size, App, Bounds, ClickEvent, Context, CursorStyle, Div, EntityId, FocusHandle, KeyDownEvent,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, RenderImage, Size, Stateful, Window,
};
use ps_core::shot::{Area, Screen};
use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

/// 選び終えた（None はやめた）。
type Done = Rc<dyn Fn(Option<Area>, &mut Window, &mut App)>;

/// いま選んでいる幕（モニターごとの幕で 1 つを分け合う。選んだ所と「撮る」は、いつも 1 つだけ）。
pub type Turn = Rc<Cell<Option<EntityId>>>;

/// 押して引いている物（どちらも、押した所を持つ）: 新しく選ぶ・選んだ枠の端を動かす（元の枠と、動かす向き）。
#[derive(Clone, Copy)]
enum Hand {
    New((i32, i32)),
    Edge((i32, i32), Area, (i32, i32)),
}

/// 帯の高さ・「撮る」の帯の幅・使い方の帯の幅（重なりを見るための、いちばん長いとき）。
const BAR: f32 = 52.0;
const TAKE_W: f32 = 270.0;
const GUIDE_W: f32 = 640.0;
/// 帯を画面の下に出すときの、下の空き。
const LIFT: f32 = 48.0;
/// 枠の端の、つかめる幅。
const GRIP: f32 = 14.0;
/// 大きさの札の高さと幅（重なりを見るため）。
const TAG: (f32, f32) = (130.0, 36.0);

pub struct Overlay {
    focus: FocusHandle,
    screen: Arc<Screen>,
    image: Option<Arc<RenderImage>>,
    /// 指の位置（画素。まだこの画面に来ていなければ None）
    at: Option<(i32, i32)>,
    /// 指が絵の上に無い・帯の上にある（帯に載せただけでは、選びを消さない）
    away: bool,
    on_bar: bool,
    press: Option<Hand>,
    /// 選んだ所（「撮る」を待っている）
    held: Option<Area>,
    /// 使い方の帯を下に出しているか（枠が初めて付くときに決める。None はまだ）と、決めたときの画面の大きさ
    low: Option<bool>,
    view: Size<Pixels>,
    turn: Turn,
    done: Done,
}

impl Overlay {
    pub fn new(
        screen: Arc<Screen>,
        turn: Turn,
        done: impl Fn(Option<Area>, &mut Window, &mut App) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        Overlay {
            focus,
            image: imaging::opaque(&screen.image),
            at: screen.cursor,
            away: false,
            on_bar: false,
            press: None,
            held: None,
            low: None,
            view: Size::default(),
            screen,
            turn,
            done: Rc::new(done),
        }
    }

    /// 引いている途中にする（撮影の道具）。
    pub fn drag(&mut self, from: (i32, i32), to: (i32, i32)) {
        (self.press, self.at) = (Some(Hand::New(from)), Some(to));
    }

    /// 選び終えて「撮る」を待っている所にする（撮影の道具）。
    pub fn hold(&mut self, from: (i32, i32), to: (i32, i32)) {
        (self.held, self.at) = (Some(self.screen.pick(from, to)), Some(to));
    }

    /// 選んだ所（自己診断・試験）。
    pub fn held(&self) -> Option<Area> {
        self.held
    }

    fn pixel(p: Point<Pixels>, window: &Window) -> (i32, i32) {
        let k = window.scale_factor();
        ((f32::from(p.x) * k) as i32, (f32::from(p.y) * k) as i32)
    }

    /// 引いた範囲か（窓・画面全体でない）。
    fn is_range(&self, a: Area) -> bool {
        a != self.screen.area() && !self.screen.windows.contains(&a)
    }

    /// いま離すと選ばれる所。
    fn chosen(&self, hand: Hand, at: (i32, i32)) -> Area {
        match hand {
            // 選んだ範囲の中を押しただけなら、そのまま（選び直した範囲を、うっかり窓に替えない）
            Hand::New(p) => match self.held.filter(|&a| Screen::is_click(p, at) && self.is_range(a) && a.contains(p)) {
                Some(a) => a,
                None => self.screen.pick(p, at),
            },
            // つまみは端より太い。押した所と端のずれは残したまま、引いた分だけ動かす（押しただけなら動かさない）
            Hand::Edge(p, a, _) if Screen::is_click(p, at) => a,
            Hand::Edge(p, a, side) => {
                let end = |side: i32, from: i32, len: i32| if side < 0 { from } else { from + len };
                let to = (end(side.0, a.x, a.w) + at.0 - p.0, end(side.1, a.y, a.h) + at.1 - p.1);
                a.pulled(side, to).clip(self.screen.area()).unwrap_or(a)
            }
        }
    }

    /// 枠の付く所: 引いている途中・選んだ所・指の下の窓。ほかのモニターで選んでいるなら、無し。
    fn target(&self, me: EntityId) -> Option<Area> {
        if self.turn.get().is_some_and(|t| t != me) {
            return None;
        }
        match (self.press, self.at) {
            (Some(h), Some(at)) => Some(self.chosen(h, at)),
            (_, at) => self.held.or_else(|| at.filter(|_| !self.away || self.on_bar).map(|p| self.screen.window_at(p))),
        }
    }

    fn finish(&mut self, a: Option<Area>, window: &mut Window, cx: &mut Context<Self>) {
        let done = self.done.clone();
        self.press = None;
        done(a, window, cx);
    }

    /// 押し始める。ほかのモニターで選んでいた所は外れる。
    fn grab(&mut self, hand: Hand, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        (self.press, self.at) = (Some(hand), Some(Self::pixel(at, window)));
        window.focus(&self.focus, cx);
        if self.turn.replace(Some(cx.entity_id())) != Some(cx.entity_id()) {
            cx.refresh_windows();
        }
        cx.notify();
    }

    /// 離した: 選んだ所にして「撮る」を待つ。ダブルクリックなら（2 回目が端のつまみに当たっても）、そのまま撮る。
    fn release(&mut self, ev: &MouseUpEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(hand) = self.press else { return };
        let at = Self::pixel(ev.position, window);
        let a = self.chosen(hand, at);
        (self.press, self.held) = (None, Some(a));
        cx.notify();
        let (Hand::New(p) | Hand::Edge(p, ..)) = hand;
        if ev.click_count == 2 && Screen::is_click(p, at) {
            self.finish(Some(a), window, cx);
        }
    }

    fn on_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        match ev.keystroke.key.as_str() {
            "escape" => self.finish(None, window, cx),
            "f" => self.finish(Some(self.screen.area()), window, cx),
            "enter" => {
                if let Some(a) = self.target(cx.entity_id()) {
                    self.finish(Some(a), window, cx);
                }
            }
            _ => {}
        }
    }

    /// 選んだ枠の端と角（つかんで大きさを直す）。画面の端では、隠れないように中へ寄せる。
    fn grips(&self, a: Area, b: Bounds<Pixels>, view: Size<Pixels>, cx: &mut Context<Self>) -> Vec<Stateful<Div>> {
        let span = |side: i32, from: Pixels, len: Pixels, room: Pixels| match side {
            0 => (from, len),
            s => ((from + if s < 0 { px(0.) } else { len } - px(GRIP / 2.)).min(room - px(GRIP)).max(px(0.)), px(GRIP)),
        };
        // 角は端より後（上）に置く
        [(0, -1), (0, 1), (-1, 0), (1, 0), (-1, -1), (1, -1), (-1, 1), (1, 1)]
            .into_iter()
            .enumerate()
            .map(|(i, side)| {
                let ((x, w), (y, h)) =
                    (span(side.0, b.left(), b.size.width, view.width), span(side.1, b.top(), b.size.height, view.height));
                div()
                    .id(("veilGrip", i))
                    .occlude()
                    .absolute()
                    .left(x)
                    .top(y)
                    .w(w)
                    .h(h)
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor(edge_cursor(side))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                            cx.stop_propagation();
                            this.grab(Hand::Edge(Self::pixel(ev.position, window), a, side), ev.position, window, cx);
                        }),
                    )
                    .child(div().size(px(9.)).rounded(px(2.)).bg(rgb(pal::ON_FILL)).border_2().border_color(rgb(pal::CAPTURE)))
            })
            .collect()
    }

    /// 帯（使い方・「撮る」）。指を載せても、絵の選びは消さない。
    fn bar(&self, id: &'static str, cx: &mut Context<Self>) -> Stateful<Div> {
        div()
            .id(id)
            .occlude()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(10.))
            .h(px(BAR))
            .px(px(8.))
            .rounded(px(12.))
            .bg(rgb(pal::TOAST))
            // 暗い壁紙の上でも、帯の形が見えるように
            .border_1()
            .border_color(rgba(pal::TOAST_EDGE))
            .shadow_lg()
            .whitespace_nowrap()
            .cursor_default()
            .on_hover(cx.listener(|this, over: &bool, _, cx| {
                this.on_bar = *over;
                cx.notify();
            }))
    }

    /// 帯の、控えめなボタン（働きとキー）。押すと a を撮る（None はやめる）。
    fn button(&self, id: &'static str, what: &'static str, key: &'static str, a: Option<Area>, cx: &mut Context<Self>) -> Stateful<Div> {
        div()
            .id(id)
            .flex()
            .flex_none()
            .items_center()
            .gap(px(7.))
            .h(px(36.))
            .px(px(12.))
            .rounded(px(8.))
            .border_1()
            .border_color(rgb(pal::TOAST_LINE))
            .cursor_pointer()
            .hover(|s| s.bg(rgba(pal::TOAST_HOVER)))
            .child(what)
            .child(key_tag(key))
            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| this.finish(a, window, cx)))
    }

    /// 使い方の帯。選ぶ前は選び方と画面全体、選んだ後は直し方。
    fn guide(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let bar = self.bar("veilGuide", cx);
        let words = |t: &'static str| div().px(px(8.)).child(t);
        if self.held.is_some() {
            return bar.child(words("枠の端をつかむと大きさを直せます。選び直すには、ほかの所をクリックかドラッグします"));
        }
        bar.child(words("ドラッグで範囲、クリックで窓を選び、「撮る」を押します"))
            .child(self.button("veilWhole", "画面全体を撮る", "F", Some(self.screen.area()), cx))
            .child(self.button("veilStop", "やめる", "Esc", None, cx))
    }

    /// 選んだ所に付く「撮る」「やめる」。
    fn take(&self, a: Area, cx: &mut Context<Self>) -> Stateful<Div> {
        self.bar("veilTakeBar", cx)
            // 1 回目で選んだ所の上にこの帯が出たときも、ダブルクリックなら撮る（「やめる」に当てない）
            .capture_any_mouse_up(cx.listener(move |this, ev: &MouseUpEvent, window, cx| {
                if ev.button == MouseButton::Left && ev.click_count == 2 {
                    cx.stop_propagation();
                    this.finish(Some(a), window, cx);
                }
            }))
            .child(
                btn_primary("veilTake", div().flex().items_center().gap(px(8.)).child("撮る").child(key_tag("Enter")))
                    // 幕の寸法は画面の画素に合わせる（字の倍率で「撮る」だけ大きくならないように）
                    .h(px(36.))
                    .px(px(16.))
                    .py(px(0.))
                    .rounded(px(8.))
                    .text_size(px(fs::MD))
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| this.finish(Some(a), window, cx))),
            )
            .child(self.button("veilCancel", "やめる", "Esc", None, cx))
    }
}

/// 端を動かす向きの、指の形。
fn edge_cursor(side: (i32, i32)) -> CursorStyle {
    match side {
        (0, _) => CursorStyle::ResizeUpDown,
        (_, 0) => CursorStyle::ResizeLeftRight,
        (x, y) if x == y => CursorStyle::ResizeUpLeftDownRight,
        _ => CursorStyle::ResizeUpRightDownLeft,
    }
}

/// 塗りの上に載せる、キーの名前。
fn key_tag(k: &'static str) -> Div {
    div().px(px(6.)).rounded(px(4.)).border_1().border_color(rgb(pal::TOAST_LINE)).text_size(px(fs::XS)).child(k)
}

/// 「撮る」の帯の置き場: 選んだ所の右下の外。下に入らなければ上、どちらにも入らなければ（最大化した窓など）中の下の中央。
fn take_place(b: Bounds<Pixels>, view: Size<Pixels>) -> Bounds<Pixels> {
    let (gap, bar, w) = (px(12.), px(BAR), px(TAKE_W));
    let (x, y) = if b.bottom() + gap + bar <= view.height {
        (b.right() - w, b.bottom() + gap)
    } else if b.top() >= gap + bar {
        (b.right() - w, b.top() - gap - bar)
    } else {
        (b.center().x - w / 2., b.bottom().min(view.height) - px(LIFT) - bar)
    };
    Bounds { origin: point(x.min(view.width - w - gap).max(gap), y), size: size(w, bar) }
}

/// 大きさの札の置き場: 選んだ所の左上の外。画面から出るか「撮る」に重なるなら、中・右・左・「撮る」の下と上の順に、空いた所。
fn tag_place(b: Bounds<Pixels>, take: Option<Bounds<Pixels>>, view: Size<Pixels>) -> Bounds<Pixels> {
    let (gap, tag) = (px(8.), size(px(TAG.0), px(TAG.1)));
    let at = |x: Pixels, y: Pixels| Bounds { origin: point(x.min(view.width - tag.width - gap).max(px(0.)), y), size: tag };
    let inside = at(b.left() + px(GRIP), b.top() + px(GRIP));
    [at(b.left(), b.top() - tag.height), inside, at(b.right() + gap, b.top()), at(b.left() - gap - tag.width, b.top())]
        .into_iter()
        .chain(take.into_iter().flat_map(|k| [at(b.left(), k.bottom() + gap), at(b.left(), k.top() - gap - tag.height)]))
        .find(|t| t.top() >= px(0.) && t.bottom() <= view.height && take.is_none_or(|k| !k.intersects(t)))
        .unwrap_or(inside)
}

/// 使い方の帯の置き場（上・下）。
fn guide_places(view: Size<Pixels>) -> [Bounds<Pixels>; 2] {
    let x = (view.width - px(GUIDE_W)) / 2.;
    [px(20.), view.height - px(LIFT + BAR)].map(|y| Bounds { origin: point(x, y), size: size(px(GUIDE_W), px(BAR)) })
}

impl Render for Overlay {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let k = window.scale_factor();
        let image = self.image.clone();
        let (iw, ih) = (self.screen.image.width() as f32 / k, self.screen.image.height() as f32 / k);
        let view = size(px(iw), px(ih));
        let me = cx.entity_id();
        let other = self.turn.get().is_some_and(|t| t != me);
        if other {
            self.held = None;
        }
        let sel = self.target(me);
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
        let held = self.held.filter(|_| !dragging).map(|a| (a, to_view(a)));
        let take = held.map(|(a, b)| (a, take_place(b, view)));
        let tag = sel.map(|a| tag_place(to_view(a), take.map(|t| t.1), view));
        let frame = sel.zip(tag).map(|(a, t)| {
            let b = to_view(a);
            let line =
                div().absolute().left(b.left()).top(b.top()).w(b.size.width).h(b.size.height).border_2().border_color(rgb(pal::PICK));
            let words = div()
                .absolute()
                .left(t.left())
                .top(t.top())
                .px(px(8.))
                .py(px(3.))
                .rounded(px(5.))
                .bg(rgb(pal::TOAST))
                .whitespace_nowrap()
                .text_size(px(fs::SM))
                .child(format!("{} × {}", a.w, a.h));
            [line, words]
        });
        // 使い方の帯は、選んだ所・札・「撮る」に重ならない側（上か下）に出す。選ぶ前は、一度決めた側から動かさない
        // （指の下の窓に合わせて動かすと、帯のボタンを押しに行く途中で逃げる）
        let places = guide_places(view);
        let busy: Vec<_> = sel.map(to_view).into_iter().chain(tag).chain(take.map(|t| t.1)).collect();
        let clear = |low: bool| !busy.iter().any(|b| b.intersects(&places[usize::from(low)]));
        // 開いてすぐは表示倍率が仮の値のことがあるので、画面の大きさが変わったら決め直す
        if std::mem::replace(&mut self.view, view) != view {
            self.low = None;
        }
        let now = self.low.unwrap_or(false);
        let low = if (self.low.is_none() || held.is_some()) && !clear(now) && clear(!now) { !now } else { now };
        if sel.is_some() {
            self.low = Some(low);
        }
        // 選んだ後でどちらにも空きが無ければ、出さない（撮る所を隠さない。「撮る」だけで足りる）
        let guide = (!dragging && !other && (held.is_none() || clear(low)))
            .then(|| div().absolute().top(places[usize::from(low)].top()).left_0().w_full().flex().justify_center().child(self.guide(cx)));
        let take = take.map(|(a, t)| {
            // 帯は見込みの幅より少し狭いので、枠と揃う側へ寄せる
            let place = div().absolute().left(t.left()).top(t.top()).w(t.size.width).flex();
            let b = to_view(a);
            let place = if b.intersects(&t) { place.justify_center() } else { place.when(b.right() >= t.right(), |d| d.justify_end()) };
            place.child(self.take(a, cx))
        });
        let grips = held.map_or(vec![], |(a, b)| self.grips(a, b, view, cx));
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
            .cursor(match self.press {
                Some(Hand::Edge(.., side)) => edge_cursor(side),
                _ => CursorStyle::Crosshair,
            })
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| this.on_key(ev, window, cx)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, ev: &MouseDownEvent, window, cx| {
                    this.grab(Hand::New(Self::pixel(ev.position, window)), ev.position, window, cx)
                }),
            )
            .on_mouse_down(MouseButton::Right, cx.listener(|this, _, window, cx| this.finish(None, window, cx)))
            .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, window, cx| {
                this.at = Some(Self::pixel(ev.position, window));
                cx.notify();
            }))
            .on_mouse_up(MouseButton::Left, cx.listener(|this, ev: &MouseUpEvent, window, cx| this.release(ev, window, cx)))
            .on_mouse_up_out(MouseButton::Left, cx.listener(|this, ev: &MouseUpEvent, window, cx| this.release(ev, window, cx)))
            // ほかのモニターへ移ったら、指の下の枠を消す（引いている間・選んだ後は続ける）
            .on_hover(cx.listener(|this, over: &bool, _, cx| {
                this.away = !*over;
                cx.notify();
            }))
            .child(picture)
            .children(frame.into_iter().flatten())
            .children(grips)
            .children(guide)
            .children(take)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{AnyWindowHandle, Entity, HeadlessAppContext, Modifiers, PlatformInput};
    use std::cell::RefCell;

    type Took = Rc<RefCell<Vec<Option<Area>>>>;

    struct Rig {
        cx: HeadlessAppContext,
        win: AnyWindowHandle,
        view: Entity<Overlay>,
        took: Took,
    }

    /// 表示倍率 1 の幕を開く。
    fn rig(w: f32, h: f32) -> Rig {
        rig_of(crate::demo::screen(w as u32, h as u32, 1.0))
    }

    /// 写した画面 screen の幕を開く。
    fn rig_of(screen: Screen) -> Rig {
        let (mut cx, _) = crate::demo::headless(1280., 720.);
        let took = Took::default();
        let (win, view) = open(&mut cx, screen, Turn::default(), took.clone());
        Rig { cx, win, view, took }
    }

    fn open(cx: &mut HeadlessAppContext, screen: Screen, turn: Turn, took: Took) -> (AnyWindowHandle, Entity<Overlay>) {
        let (w, h) = (screen.image.width() as f32, screen.image.height() as f32);
        let screen = Arc::new(screen);
        let win = cx
            .open_window(size(px(w), px(h)), move |window, cx| {
                cx.new(|cx| Overlay::new(screen, turn, move |a, _, _| took.borrow_mut().push(a), window, cx))
            })
            .expect("幕を開けません");
        cx.simulate_window_scale_factor_change(win.into(), 1.0);
        cx.run_until_parked();
        assert_eq!(cx.update(|cx| win.entity(cx).unwrap().read(cx).view), size(px(w), px(h)), "倍率 1 で開いている");
        (win.into(), cx.update(|cx| win.entity(cx)).expect("幕がありません"))
    }

    impl Rig {
        fn send(&mut self, ev: PlatformInput) {
            let _ = self.cx.update_window(self.win, |_, window, cx| window.dispatch_event(ev, cx));
            self.cx.run_until_parked();
        }

        fn to(&mut self, (x, y): (f32, f32), held: bool) {
            let pressed_button = held.then_some(MouseButton::Left);
            self.send(PlatformInput::MouseMove(MouseMoveEvent {
                position: point(px(x), px(y)),
                pressed_button,
                modifiers: Modifiers::default(),
            }));
        }

        fn drag(&mut self, from: (f32, f32), to: (f32, f32), click_count: usize) {
            let at = |p: (f32, f32)| point(px(p.0), px(p.1));
            let (button, modifiers) = (MouseButton::Left, Modifiers::default());
            self.to(from, false);
            self.send(PlatformInput::MouseDown(MouseDownEvent { button, position: at(from), modifiers, click_count, first_mouse: false }));
            self.to(to, true);
            self.send(PlatformInput::MouseUp(MouseUpEvent { button, position: at(to), modifiers, click_count }));
        }

        fn click(&mut self, p: (f32, f32)) {
            self.drag(p, p, 1);
        }

        fn key(&mut self, k: &'static str) {
            let key = gpui::Keystroke::parse(k).unwrap();
            let _ = self.cx.update_window(self.win, |_, window, cx| window.dispatch_keystroke(key, cx));
            self.cx.run_until_parked();
        }

        fn see<R>(&mut self, f: impl FnOnce(&Overlay) -> R) -> R {
            let view = self.view.clone();
            self.cx.update(|cx| f(view.read(cx)))
        }

        fn held(&mut self) -> Option<Area> {
            self.see(|o| o.held)
        }

        fn took(&self) -> Vec<Option<Area>> {
            self.took.borrow().clone()
        }
    }

    fn middle(a: Area) -> (f32, f32) {
        ((a.x + a.w / 2) as f32, (a.y + a.h / 2) as f32)
    }

    /// 押す・引くだけでは撮らず、「撮る」を押して初めて撮る。
    #[test]
    fn nothing_is_taken_until_the_button_is_pressed() {
        let mut r = rig(1280., 720.);
        let front = r.see(|o| o.screen.windows[0]);
        r.click(middle(front));
        assert_eq!((r.held(), r.took()), (Some(front), vec![]), "押した窓を選んで、待つ");
        r.drag((100., 100.), (400., 300.), 1);
        let range = Area { x: 100, y: 100, w: 300, h: 200 };
        assert_eq!((r.held(), r.took()), (Some(range), vec![]), "ほかの所を引けば、選び直せる");
        r.click((200., 200.));
        assert_eq!((r.held(), r.took()), (Some(range), vec![]), "選んだ範囲の中を押しても、捨てない");
        // 「撮る」は、帯の右寄せの 2 つのボタンの左
        let b = take_place(Bounds { origin: point(px(100.), px(100.)), size: size(px(300.), px(200.)) }, size(px(1280.), px(720.)));
        r.click((f32::from(b.right()) - 190., f32::from(b.top()) + BAR / 2.));
        assert_eq!(r.took(), vec![Some(range)]);
    }

    /// 端をつかむと、その端だけ動く。離しても撮らない。
    #[test]
    fn edges_can_be_pulled() {
        let mut r = rig(1280., 720.);
        r.drag((100., 100.), (400., 300.), 1);
        r.drag((400., 200.), (500., 260.), 1);
        assert_eq!(r.held(), Some(Area { x: 100, y: 100, w: 400, h: 200 }), "右の端");
        r.drag((100., 100.), (60., 80.), 1);
        assert_eq!(r.held(), Some(Area { x: 60, y: 80, w: 440, h: 220 }), "左上の角");
        r.click((63., 200.));
        assert_eq!(r.held(), Some(Area { x: 60, y: 80, w: 440, h: 220 }), "つまみを押しただけなら、動かない");
        r.drag((63., 200.), (83., 200.), 1);
        assert_eq!(r.held(), Some(Area { x: 80, y: 80, w: 420, h: 220 }), "引いた分だけ動く");
        assert_eq!(r.took(), vec![]);
    }

    /// 急ぐとき: ダブルクリック・Enter・F・Esc。
    #[test]
    fn keys_and_double_click_are_quick() {
        let mut r = rig(1280., 720.);
        let (all, front) = r.see(|o| (o.screen.area(), o.screen.windows[0]));
        r.to(middle(front), false);
        r.key("enter");
        r.key("f");
        r.key("escape");
        r.click(middle(front));
        r.drag(middle(front), middle(front), 2);
        assert_eq!(r.took(), vec![Some(front), Some(all), None, Some(front)]);
    }

    /// 使い方の帯は、押しに行っても逃げない（窓が上下に並び、帯のある側の窓へ入っても）。
    #[test]
    fn the_guide_stays_while_the_pointer_goes_to_it() {
        let top = Area { x: 100, y: 0, w: 1080, h: 360 };
        let mut screen = crate::demo::screen(1280, 720, 1.0);
        (screen.windows, screen.cursor) = (vec![top, Area { y: 360, ..top }], Some((300, 100)));
        let mut r = rig_of(screen);
        assert_eq!(r.see(|o| o.low), Some(true), "指の下の窓に重ならない、下に出る");
        let bar = guide_places(size(px(1280.), px(720.)))[1].center();
        let (x, y) = (f32::from(bar.x), f32::from(bar.y));
        for step in [300., 400., y - 40., y - 28., y, y + 5.] {
            r.to((x, step), false);
            assert_eq!(r.see(|o| o.low), Some(true), "{step}");
        }
        let me = r.view.entity_id();
        assert!(r.see(|o| o.target(me)).is_some(), "帯の上でも、枠は残る");
        // 画面全体のボタン（右から 2 つめ）
        r.click((x + 150., y));
        let all = r.see(|o| o.screen.area());
        assert_eq!((r.took(), r.held()), (vec![Some(all)], None));
    }

    /// 1 回目で「撮る」の帯が指の下に出ても、ダブルクリックは撮る（「やめる」の上でも、帯の端でも）。
    #[test]
    fn a_double_click_takes_even_under_the_buttons() {
        let all = Area { x: 0, y: 0, w: 1280, h: 720 };
        let bar = take_place(Bounds { origin: point(px(0.), px(0.)), size: size(px(1280.), px(720.)) }, size(px(1280.), px(720.)));
        for dx in [-117., -60., 60., 117.] {
            let mut r = rig_of(Screen { windows: vec![all], ..crate::demo::screen(1280, 720, 1.0) });
            let at = (f32::from(bar.center().x) + dx, f32::from(bar.center().y));
            r.click(at);
            assert_eq!((r.held(), r.took()), (Some(all), vec![]));
            r.drag(at, at, 2);
            assert_eq!(r.took(), vec![Some(all)], "{dx}");
        }
    }

    /// モニターが 2 枚でも、選んだ所は 1 つだけ。
    #[test]
    fn only_one_monitor_holds_the_choice() {
        let (mut cx, _) = crate::demo::headless(1280., 720.);
        let (turn, took) = (Turn::default(), Took::default());
        let screen = || crate::demo::screen(1280, 720, 1.0);
        let (w1, v1) = open(&mut cx, screen(), turn.clone(), took.clone());
        let (w2, v2) = open(&mut cx, screen(), turn, took.clone());
        let mut r = Rig { cx, win: w1, view: v1.clone(), took };
        r.drag((100., 100.), (400., 300.), 1);
        assert!(r.held().is_some());
        (r.win, r.view) = (w2, v2);
        r.drag((500., 100.), (700., 300.), 1);
        assert!(r.held().is_some());
        r.view = v1;
        assert_eq!(r.held(), None, "先に選んだモニターの方は外れる");
    }

    /// 「撮る」と大きさの札は、どこを選んでも画面の中に全部出て、重ならない。
    #[test]
    fn the_button_and_the_size_are_always_seen() {
        for (vw, vh) in [(1728., 1152.), (1280., 720.)] {
            let view = size(px(vw), px(vh));
            let all = Bounds { origin: point(px(0.), px(0.)), size: view };
            let (ws, hs) = ([4., 30., 200., 700., vw], [4., 19., 60., 300., vh]);
            let spots = |room: f32| [0., 16., 80., room / 2., room - 40., room].map(|v| v.clamp(0., room));
            for (w, h) in ws.into_iter().flat_map(|w| hs.map(|h| (w, h))) {
                for (x, y) in spots(vw - w).into_iter().flat_map(|x| spots(vh - h).map(|y| (x, y))) {
                    let b = Bounds { origin: point(px(x), px(y)), size: size(px(w), px(h)) };
                    let take = take_place(b, view);
                    let tag = tag_place(b, Some(take), view);
                    assert!(take.is_contained_within(&all), "撮る: {b:?} → {take:?}");
                    assert!(tag.is_contained_within(&all) && !tag.intersects(&take), "札: {b:?} → {tag:?}・撮る {take:?}");
                }
            }
        }
    }
}
