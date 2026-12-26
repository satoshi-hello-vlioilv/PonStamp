//! 画面キャプチャの画面: 撮る・書き込む（枠・矢印・文字・番号・マーカー・ペン・モザイク・印・切り抜き）・コピーと保存。
//!
//! 絵と元に戻す決まりは `ps_core::shot`（窓に依らない）。ここは指の位置を画像の画素に直し、選んだ道具で `Mark` を作って渡すだけ。
//! 引いている途中は、書き換わる所だけの小さな絵（`Mark::patch`）を重ねる（大きな画面でも指に遅れない・離した後と同じ絵になる）。

use crate::api::Take;
use crate::icons::{icon, Ic};
use crate::imaging;
use crate::theme::{fs, pal, u};
use crate::widgets::{btn_primary, btn_small, hint, keycap, seg, seg_btn, tip};
use gpui::prelude::*;
use gpui::{
    canvas, div, fill, img, point, px, rgb, rgba, size, AnyElement, Bounds, Context, CursorStyle, Entity, EventEmitter, FontWeight,
    KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ObjectFit, Pixels, Point, RenderImage, Window,
};
use gpui_component::input::{Input, InputEvent, InputState};
use ps_core::shot::mark::{COLORS, SIZES};
use ps_core::shot::{shrink, Area, Doc, Mark, Shape, Tool};
use ps_core::stamp::Settings;
use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use tiny_skia::Pixmap;

/// 覚えておく枚数（アプリを終えると消える。残したい物は保存する）。
const KEEP: usize = 8;
/// 見本の大きさの上限（画素）。
const THUMB: (f32, f32) = (260.0, 160.0);
/// 待ってから撮る秒数の選び。
const DELAYS: [(u64, &str); 3] = [(0, "すぐ"), (3, "3 秒後"), (5, "5 秒後")];

/// 画面の枠組み（MainView）への頼み。
pub enum Event {
    Take(Take, u64),
    Copy,
    Save,
    OpenFolder,
}

/// 撮った 1 枚。
pub(crate) struct Shot {
    pub doc: Doc,
    pub thumb: Option<Arc<RenderImage>>,
    /// 撮った時刻（15:30）
    pub at: String,
    /// 保存した後に変えていないか
    pub saved: bool,
}

/// 書いた物を動かしている途中。
struct Move {
    index: usize,
    from: (f32, f32),
    /// 動かす物を除いた下地
    under: Arc<Pixmap>,
}

/// 印の道具で選べる印。
pub(crate) struct StampPick {
    pub name: String,
    pub s: Settings,
    pub thumb: Option<Arc<RenderImage>>,
}

pub struct CaptureView {
    pub(crate) shots: Vec<Shot>,
    pub(crate) cur: usize,
    pub(crate) stamps: Vec<StampPick>,
    stamp: usize,
    /// 撮り方ごとのショートカットキー（画面に出す字）
    pub(crate) keys: [String; 3],
    tool: Tool,
    color: u32,
    size: usize,
    delay: u64,
    /// 引いている途中の書き込みと、その絵
    draft: Option<Mark>,
    draft_img: Option<(Area, Arc<RenderImage>)>,
    crop: Option<((f32, f32), (f32, f32))>,
    selected: Option<usize>,
    moving: Option<Move>,
    /// 字を入れている所
    text_at: Option<(f32, f32)>,
    in_text: Entity<InputState>,
    /// 画面に出している画像（縮めた物）と、それを作った条件
    shown: Option<Arc<RenderImage>>,
    shown_for: Option<(usize, Area, u32, u32)>,
    old: Vec<Arc<RenderImage>>,
    /// 画像を描いた所（指の位置を画素に直す）
    place: Rc<Cell<Option<Bounds<Pixels>>>>,
}

impl EventEmitter<Event> for CaptureView {}

fn tool_icon(t: Tool) -> Ic {
    match t {
        Tool::Select => Ic::MousePointer2,
        Tool::Crop => Ic::Crop,
        Tool::Pen => Ic::Pencil,
        Tool::Marker => Ic::Highlighter,
        Tool::Arrow => Ic::MoveUpRight,
        Tool::Frame => Ic::Square,
        Tool::Text => Ic::Type,
        Tool::Number => Ic::ListOrdered,
        Tool::Mosaic => Ic::Grid3x3,
        Tool::Stamp => Ic::Stamp,
    }
}

/// 撮り方の絵。
pub(crate) fn take_icon(t: Take) -> Ic {
    match t {
        Take::Region => Ic::Scan,
        Take::Full => Ic::Monitor,
        Take::Repeat => Ic::Repeat,
    }
}

impl CaptureView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let in_text = cx.new(|cx| InputState::new(window, cx).placeholder("字を入れて Enter"));
        cx.subscribe_in(&in_text, window, |this, _, ev: &InputEvent, window, cx| {
            if matches!(ev, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                this.put_text(window, cx);
            }
        })
        .detach();
        CaptureView {
            shots: vec![],
            cur: 0,
            stamps: vec![],
            stamp: 0,
            keys: Default::default(),
            tool: Tool::Frame,
            color: COLORS[0].0,
            size: 1,
            delay: 0,
            draft: None,
            draft_img: None,
            crop: None,
            selected: None,
            moving: None,
            text_at: None,
            in_text,
            shown: None,
            shown_for: None,
            old: vec![],
            place: Rc::default(),
        }
    }

    pub fn shot_count(&self) -> usize {
        self.shots.len()
    }

    pub(crate) fn doc(&self) -> Option<&Doc> {
        self.shots.get(self.cur).map(|s| &s.doc)
    }

    /// 撮った物を受け取り、いちばん新しい物として開く。→ 見本
    pub fn add(&mut self, image: Pixmap, scale: f32, cx: &mut Context<Self>) -> Option<Arc<RenderImage>> {
        self.reset(cx);
        let doc = Doc::new(Arc::new(image), scale);
        let thumb = imaging::shot_thumb(doc.flat(), doc.view(), THUMB.0, THUMB.1);
        self.shots.insert(0, Shot { doc, thumb: thumb.clone(), at: chrono::Local::now().format("%H:%M").to_string(), saved: false });
        for s in self.shots.drain(KEEP.min(self.shots.len())..) {
            self.old.extend(s.thumb);
        }
        self.cur = 0;
        cx.notify();
        thumb
    }

    pub(crate) fn open(&mut self, i: usize, cx: &mut Context<Self>) {
        self.reset(cx);
        self.cur = i.min(self.shots.len().saturating_sub(1));
        cx.notify();
    }

    /// 保存し終えた印を付ける。
    pub(crate) fn mark_saved(&mut self, cx: &mut Context<Self>) {
        if let Some(s) = self.shots.get_mut(self.cur) {
            s.saved = true;
        }
        cx.notify();
    }

    /// 道具を選ぶ（撮影の道具も使う）。
    pub fn pick_tool(&mut self, t: Tool, cx: &mut Context<Self>) {
        self.reset(cx);
        self.tool = t;
        cx.notify();
    }

    /// 書き足す（撮影の道具・試験が、書き込んだ状態を作る）。
    pub fn add_mark(&mut self, shape: Shape, color: u32, cx: &mut Context<Self>) {
        let size = self.px_size();
        self.edit(cx, |d| d.add(Mark { shape, color, size }));
    }

    /// 途中の物をやめる。
    fn reset(&mut self, cx: &mut Context<Self>) {
        (self.draft, self.crop, self.selected, self.moving, self.text_at) = (None, None, None, None, None);
        self.old.extend(self.draft_img.take().map(|(_, i)| i));
        self.shown_for = None;
        cx.notify();
    }

    /// 書き込みの基準の太さ（画素。撮った画面の表示倍率に合わせる）。
    fn px_size(&self) -> f32 {
        SIZES[self.size] * self.doc().map_or(1.0, Doc::scale)
    }

    /// いまの 1 枚を変え、絵と見本を作り直す。
    fn edit(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut Doc) -> bool) -> bool {
        let Some(s) = self.shots.get_mut(self.cur) else { return false };
        let done = f(&mut s.doc);
        if done {
            s.saved = false;
            let thumb = imaging::shot_thumb(s.doc.flat(), s.doc.view(), THUMB.0, THUMB.1);
            self.old.extend(std::mem::replace(&mut s.thumb, thumb));
            self.shown_for = None;
        }
        cx.notify();
        done
    }

    pub(crate) fn undo(&mut self, cx: &mut Context<Self>) {
        self.reset(cx);
        self.edit(cx, Doc::undo);
    }

    pub(crate) fn redo(&mut self, cx: &mut Context<Self>) {
        self.reset(cx);
        self.edit(cx, Doc::redo);
    }

    fn delete_selected(&mut self, cx: &mut Context<Self>) {
        if let Some(i) = self.selected.take() {
            self.edit(cx, |d| {
                d.remove(i);
                true
            });
        }
    }

    /// キー（画面の枠組みから渡る）。→ 使ったか
    pub(crate) fn key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        let m = ev.keystroke.modifiers;
        let ctrl = m.control || m.platform;
        match ev.keystroke.key.as_str() {
            "z" if ctrl && m.shift => self.redo(cx),
            "z" if ctrl => self.undo(cx),
            "y" if ctrl => self.redo(cx),
            "c" | "enter" if ctrl => cx.emit(Event::Copy),
            "s" if ctrl => cx.emit(Event::Save),
            "delete" | "backspace" if !ctrl => self.delete_selected(cx),
            "escape" => self.reset(cx),
            _ => return false,
        }
        true
    }

    // ------------------------------------------------------------ 指

    /// 窓の中の位置 → 画像の画素。
    fn pixel(&self, p: Point<Pixels>) -> Option<(f32, f32)> {
        let (b, v) = (self.place.get()?, self.doc()?.view());
        let k = v.w as f32 / f32::from(b.size.width).max(1.0);
        Some((v.x as f32 + f32::from(p.x - b.left()) * k, v.y as f32 + f32::from(p.y - b.top()) * k))
    }

    fn down(&mut self, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.text_at.is_some() {
            self.put_text(window, cx);
        }
        let Some(p) = self.pixel(ev.position) else { return };
        self.selected = None;
        let Some(doc) = self.doc() else { return };
        let shape = match self.tool {
            Tool::Select => {
                let hit = doc.hit(p);
                self.moving = hit.map(|index| Move { index, from: p, under: doc.without(index) });
                self.selected = hit;
                cx.notify();
                return;
            }
            Tool::Crop => {
                self.crop = Some((p, p));
                cx.notify();
                return;
            }
            Tool::Text => {
                self.text_at = Some(p);
                self.in_text.update(cx, |st, cx| st.set_value("", window, cx));
                let f = gpui::Focusable::focus_handle(self.in_text.read(cx), cx);
                window.focus(&f, cx);
                cx.stop_propagation();
                cx.notify();
                return;
            }
            Tool::Number => Shape::Number(p, doc.next_number()),
            Tool::Stamp => {
                let Some(s) = self.stamps.get(self.stamp) else { return };
                Shape::Stamp(p, Box::new(s.s.clone()))
            }
            Tool::Pen => Shape::Pen(vec![p]),
            Tool::Marker => Shape::Marker(vec![p]),
            Tool::Arrow => Shape::Arrow(p, p),
            Tool::Frame => Shape::Frame(p, p),
            Tool::Mosaic => Shape::Mosaic(p, p),
        };
        self.set_draft(Mark { shape, color: self.color, size: self.px_size() }, None, cx);
    }

    /// 途中の書き込みを決め、その所の絵を作る（under は下地。無ければいまの絵）。
    fn set_draft(&mut self, m: Mark, under: Option<&Pixmap>, cx: &mut Context<Self>) {
        let patch = match under {
            Some(pm) => m.patch(pm),
            None => self.doc().and_then(|d| m.patch(d.flat())),
        };
        let next = patch.and_then(|(a, pm)| Some((a, imaging::opaque(&pm)?)));
        self.old.extend(std::mem::replace(&mut self.draft_img, next).map(|(_, i)| i));
        self.draft = Some(m);
        cx.notify();
    }

    fn drag(&mut self, ev: &MouseMoveEvent, cx: &mut Context<Self>) {
        if ev.pressed_button != Some(MouseButton::Left) {
            return;
        }
        let Some(p) = self.pixel(ev.position) else { return };
        if let Some((_, to)) = &mut self.crop {
            *to = p;
            cx.notify();
            return;
        }
        if let Some(mv) = self.moving.take() {
            if let Some(m) = self.doc().and_then(|d| d.marks().get(mv.index)).map(|m| m.moved(p.0 - mv.from.0, p.1 - mv.from.1)) {
                if self.draft.is_none() {
                    self.shown_for = None; // 下地を、動かす物を除いた絵に替える
                }
                self.set_draft(m, Some(&mv.under), cx);
            }
            self.moving = Some(mv);
            return;
        }
        let Some(mut m) = self.draft.take() else { return };
        match &mut m.shape {
            Shape::Pen(v) => v.push(p),
            // マーカーは、ほぼ横に引けばまっすぐにする（字の行に沿わせる）
            Shape::Marker(v) => {
                let a = v[0];
                let flat = (p.1 - a.1).abs() < m.size * 4.0;
                if flat && v.iter().all(|q| q.1 == a.1) {
                    *v = vec![a, (p.0, a.1)];
                } else {
                    v.push(p);
                }
            }
            Shape::Arrow(_, b) | Shape::Frame(_, b) | Shape::Mosaic(_, b) => *b = p,
            Shape::Number(c, _) | Shape::Stamp(c, _) => *c = p,
            Shape::Text(..) => {}
        }
        self.set_draft(m, None, cx);
    }

    fn up(&mut self, _: &MouseUpEvent, cx: &mut Context<Self>) {
        if let Some((a, b)) = self.crop.take() {
            let i = |p: (f32, f32)| (p.0.round() as i32, p.1.round() as i32);
            self.edit(cx, |d| d.crop_to(Area::between(i(a), i(b))));
            return;
        }
        let m = self.draft.take();
        self.old.extend(self.draft_img.take().map(|(_, i)| i));
        if let Some(mv) = self.moving.take() {
            if let Some(m) = m {
                self.edit(cx, |d| {
                    d.replace(mv.index, m);
                    true
                });
            }
        } else if let Some(m) = m {
            self.edit(cx, |d| d.add(m));
        }
    }

    /// 入れた字を書き込む（空なら何もしない）。
    fn put_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(at) = self.text_at.take() else { return };
        let text = self.in_text.read(cx).value().to_string();
        self.in_text.update(cx, |st, cx| st.set_value("", window, cx));
        self.add_mark(Shape::Text(at, text), self.color, cx);
    }

    /// 打ちかけの字を書き込んでから、コピー・保存を頼む。
    fn hand_over(&mut self, what: Event, window: &mut Window, cx: &mut Context<Self>) {
        self.put_text(window, cx);
        cx.emit(what);
    }

    // ------------------------------------------------------------ 描く

    /// 画面に出す絵を、いまの大きさに合わせて作り直す（同じなら何もしない）。使わなくなった絵は手放す。
    fn ensure_shown(&mut self, w: u32, h: u32, window: &mut Window) {
        for i in self.old.drain(..) {
            let _ = window.drop_image(i);
        }
        let Some(doc) = self.doc() else { return };
        let key = (self.cur, doc.view(), w, h);
        if self.shown_for == Some(key) {
            return;
        }
        let flat = match (&self.moving, &self.draft) {
            (Some(mv), Some(_)) => mv.under.clone(),
            _ => doc.flat().clone(),
        };
        let next = imaging::opaque(&shrink(&flat, doc.view(), w, h));
        if let Some(old) = std::mem::replace(&mut self.shown, next) {
            let _ = window.drop_image(old);
        }
        self.shown_for = Some(key);
    }

    /// 撮るボタン（撮り方・キー）。
    pub(crate) fn take_button(&self, t: Take, short: bool, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        let label = match (t, short) {
            (Take::Region, true) => "範囲・窓を撮る",
            (Take::Full, true) => "画面全体",
            (Take::Repeat, true) => "同じ範囲",
            _ => t.action().label,
        };
        let key = self.keys[t as usize].clone();
        let said = if key.is_empty() { t.action().label.to_string() } else { format!("{}（{key}）", t.action().label) };
        btn_small(
            format!("take-{}", t.key()),
            div().flex().items_center().gap(u(6.)).child(icon(take_icon(t), 16.0, pal::CAPTURE)).child(label),
        )
        .tooltip(tip(said))
        .on_click(cx.listener(move |this, _, _, cx| cx.emit(Event::Take(t, this.delay))))
    }

    /// 上の帯: 撮る（左）・元に戻す・保存・コピー（右）。
    fn bar(&self, wide: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let doc = self.doc();
        let (undo, redo) = (doc.is_some_and(Doc::can_undo), doc.is_some_and(Doc::can_redo));
        let step = |id: &'static str, ic: Ic, off: bool, what: &'static str| {
            div()
                .id(id)
                .p(u(7.))
                .rounded(u(7.))
                .child(icon(ic, 18.0, pal::TEXT))
                .tooltip(tip(what))
                .when(off, |d| d.opacity(0.35))
                .when(!off, |d| d.cursor_pointer().hover(|s| s.bg(rgb(pal::CHIP))))
        };
        div()
            .flex()
            .flex_none()
            .items_center()
            .justify_between()
            .gap(u(10.))
            .px(u(16.))
            .py(u(8.))
            .border_b_1()
            .border_color(rgb(pal::LINE))
            .bg(rgb(pal::PANEL))
            .child(
                div().flex().items_center().gap(u(8.)).children(Take::ALL.map(|t| self.take_button(t, true, cx))).child(self.delay_seg(cx)),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(u(8.))
                    .child(step("btnUndo", Ic::Undo2, !undo, "元に戻す（Ctrl+Z）").on_click(cx.listener(|this, _, _, cx| this.undo(cx))))
                    .child(step("btnRedo", Ic::Redo2, !redo, "やり直す（Ctrl+Y）").on_click(cx.listener(|this, _, _, cx| this.redo(cx))))
                    .child(
                        btn_primary(
                            "btnShotCopy",
                            div()
                                .flex()
                                .items_center()
                                .gap(u(6.))
                                .child("コピー")
                                .when(wide, |d| d.child(div().text_size(u(fs::XS)).child("Ctrl+C"))),
                        )
                        .py(u(6.))
                        .tooltip(tip("書き込んだ画像をコピー（Ctrl+C）"))
                        .on_click(cx.listener(|this, _, window, cx| this.hand_over(Event::Copy, window, cx))),
                    )
                    .child(
                        btn_small("btnShotSave", "PNG保存")
                            .tooltip(tip("PNG で保存（Ctrl+S）"))
                            .on_click(cx.listener(|this, _, window, cx| this.hand_over(Event::Save, window, cx))),
                    )
                    .child(btn_small("btnShotFolder", "保存フォルダ").on_click(cx.listener(|_, _, _, cx| cx.emit(Event::OpenFolder)))),
            )
    }

    fn delay_seg(&self, cx: &mut Context<Self>) -> impl IntoElement {
        seg().children(DELAYS.map(|(s, name)| {
            seg_btn(format!("delay-{s}"), name, self.delay == s)
                .px(u(9.))
                .h(u(26.))
                .text_size(u(fs::SM))
                .tooltip(tip(if s == 0 {
                    "押すとすぐに撮る".to_string()
                } else {
                    format!("押してから {s} 秒待って撮る（画面を用意できる）")
                }))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.delay = s;
                    cx.notify();
                }))
        }))
    }

    /// 左の道具の列。
    fn tools(&self, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("shotTools")
            .flex()
            .flex_col()
            .flex_none()
            .w(u(124.))
            .h_full()
            .overflow_y_scroll()
            .gap(u(2.))
            .p(u(10.))
            .border_r_1()
            .border_color(rgb(pal::LINE))
            .bg(rgb(pal::PANEL))
            .children(Tool::ALL.map(|t| {
                let on = self.tool == t;
                let tone = if on { pal::ACCENT } else { pal::TEXT };
                div()
                    .id(format!("tool-{}", t.label()))
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(u(9.))
                    .px(u(10.))
                    .h(u(35.))
                    .rounded(u(8.))
                    .border_1()
                    .border_color(if on { rgb(pal::ACCENT).into() } else { gpui::transparent_black() })
                    .text_size(u(fs::SM))
                    .text_color(rgb(tone))
                    .when(on, |d| d.bg(rgb(pal::ACCENT_SOFT)).font_weight(FontWeight::BOLD))
                    .when(!on, |d| d.hover(|s| s.bg(rgb(pal::CHIP))))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.put_text(window, cx); // 打ちかけの字を、消さずに書き込む
                        this.pick_tool(t, cx)
                    }))
                    .child(icon(tool_icon(t), 17.0, tone))
                    .child(t.label())
            }))
    }

    /// 選んだ道具の決め事（印・色・太さ）と使い方。
    fn options(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.tool;
        let colors = COLORS.map(|(c, name)| {
            let on = self.color == c;
            div()
                .id(format!("ink-{c}"))
                .p(u(3.))
                .rounded_full()
                .border_2()
                .border_color(if on { rgb(pal::FOCUS).into() } else { gpui::transparent_black() })
                .cursor_pointer()
                .tooltip(tip(name))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.color = c;
                    cx.notify();
                }))
                .child(div().size(u(18.)).rounded_full().border_1().border_color(rgb(pal::CHIP_LINE)).bg(rgb(c)))
        });
        let sizes = seg().children(["小", "中", "大"].into_iter().enumerate().map(|(i, name)| {
            seg_btn(format!("ink-size-{i}"), name, self.size == i).h(u(26.)).text_size(u(fs::SM)).on_click(cx.listener(
                move |this, _, _, cx| {
                    this.size = i;
                    cx.notify();
                },
            ))
        }));
        let stamps = self.stamps.iter().enumerate().map(|(i, s)| {
            let on = self.stamp == i;
            div()
                .id(format!("ink-stamp-{i}"))
                .flex_none()
                .size(u(38.))
                .p(u(3.))
                .rounded(u(8.))
                // 印も朱なので、選んだ印は色のボタンと同じ青い輪で示す
                .border_2()
                .border_color(if on { rgb(pal::FOCUS).into() } else { gpui::transparent_black() })
                .bg(rgb(pal::PANEL))
                .cursor_pointer()
                .tooltip(tip(s.name.clone()))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.stamp = i;
                    cx.notify();
                }))
                .when_some(s.thumb.clone(), |d, im| d.child(img(im).size_full().object_fit(ObjectFit::Contain)))
        });
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(u(14.))
            .h(u(46.))
            .px(u(16.))
            .when(t == Tool::Stamp, |d| d.child(div().flex().gap(u(4.)).children(stamps.take(9))))
            .when(t.has_color(), |d| d.child(div().flex().items_center().gap(u(1.)).children(colors)))
            .when(t.has_size(), |d| d.child(sizes))
            .child(div().flex_1().min_w_0().text_size(u(fs::SM)).text_color(rgb(pal::MUTED)).child(t.guide()))
    }

    /// 画像と、その上の途中の物。
    fn paper(&mut self, room: (f32, f32), window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let view = self.doc()?.view();
        let zoom = f32::from(u(1.0));
        let dpr = window.scale_factor();
        // 等倍（画像の 1 画素＝画面の 1 画素）より大きくはしない
        let k = (room.0 * zoom * dpr / view.w as f32).min(room.1 * zoom * dpr / view.h as f32).min(1.0);
        let (pw, ph) = ((view.w as f32 * k).round().max(1.0), (view.h as f32 * k).round().max(1.0));
        self.ensure_shown(pw as u32, ph as u32, window);
        let (w, h) = (px(pw / dpr), px(ph / dpr));
        let per = k / dpr; // 画像の 1 画素が、画面の何 px か
        let to_view = move |a: Area, o: Point<Pixels>| Bounds {
            origin: point(o.x + px((a.x - view.x) as f32 * per), o.y + px((a.y - view.y) as f32 * per)),
            size: size(px(a.w as f32 * per), px(a.h as f32 * per)),
        };
        let (place, shown, draft) = (self.place.clone(), self.shown.clone(), self.draft_img.clone());
        let crop = self.crop.map(|(a, b)| Area::between((a.0 as i32, a.1 as i32), (b.0 as i32, b.1 as i32)));
        let picked = self.draft.is_none().then_some(self.selected).flatten();
        let ring = picked.and_then(|i| self.doc()?.marks().get(i)?.area(view));
        let picture = canvas(
            |_, _, _| {},
            move |b, _, window, _| {
                place.set(Some(b));
                if let Some(im) = shown {
                    let _ = window.paint_image(b, b, Default::default(), im, 0, false);
                }
                if let Some((a, im)) = draft {
                    let _ = window.paint_image(b, to_view(a, b.origin), Default::default(), im, 0, false);
                }
                if let Some(c) = crop.and_then(|c| c.clip(view)).map(|c| to_view(c, b.origin)) {
                    let quad = |l: Pixels, t: Pixels, r: Pixels, btm: Pixels| Bounds { origin: point(l, t), size: size(r - l, btm - t) };
                    for q in [
                        quad(b.left(), b.top(), b.right(), c.top()),
                        quad(b.left(), c.bottom(), b.right(), b.bottom()),
                        quad(b.left(), c.top(), c.left(), c.bottom()),
                        quad(c.right(), c.top(), b.right(), c.bottom()),
                    ] {
                        window.paint_quad(fill(q, rgba(pal::SHADE)));
                    }
                }
            },
        )
        .size_full();
        let outline = ring.map(|a| {
            let r = to_view(a, point(px(0.), px(0.)));
            div()
                .absolute()
                .left(r.left())
                .top(r.top())
                .w(r.size.width)
                .h(r.size.height)
                .border_1()
                .border_dashed()
                .border_color(rgb(pal::FOCUS))
        });
        let typing = self.text_at.map(|(x, y)| {
            let left = px((x - view.x as f32) * per).min(w - u(260.)).max(px(0.));
            let top = px((y - view.y as f32) * per).min(h - u(40.)).max(px(0.));
            div()
                .absolute()
                .left(left)
                .top(top)
                .w(u(260.))
                .rounded(u(8.))
                .border_2()
                .border_color(rgb(pal::FOCUS))
                .bg(rgb(pal::PANEL))
                .shadow_lg()
                .occlude()
                .child(Input::new(&self.in_text))
        });
        Some(
            div()
                .id("paper")
                .relative()
                .flex_none()
                .w(w)
                .h(h)
                .shadow_md()
                .cursor(match self.tool {
                    Tool::Select => CursorStyle::Arrow,
                    Tool::Text => CursorStyle::IBeam,
                    _ => CursorStyle::Crosshair,
                })
                .on_mouse_down(MouseButton::Left, cx.listener(|this, ev: &MouseDownEvent, window, cx| this.down(ev, window, cx)))
                .child(picture)
                .children(outline)
                .children(typing)
                .into_any_element(),
        )
    }

    /// 下の帯: 撮った物の並び（新しい順。押すと開く）。
    fn strip(&self, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("shotStrip")
            .flex()
            .flex_none()
            .items_center()
            .gap(u(8.))
            .px(u(16.))
            .py(u(8.))
            .border_t_1()
            .border_color(rgb(pal::LINE))
            .bg(rgb(pal::CHIP))
            .overflow_x_scroll()
            .child(div().flex_none().text_size(u(fs::XS)).text_color(rgb(pal::MUTED)).child("撮った画像"))
            .children(
                (0..self.shots.len())
                    .map(|i| self.thumb_tile(i, (92.0, 54.0), i == self.cur).on_click(cx.listener(move |this, _, _, cx| this.open(i, cx)))),
            )
            .child(hint("アプリを終えると消えます。残す物は PNG保存"))
    }

    /// 撮った 1 枚の見本の札（押したときの動きは呼ぶ側が付ける）。
    pub(crate) fn thumb_tile(&self, i: usize, (w, h): (f32, f32), on: bool) -> gpui::Stateful<gpui::Div> {
        let s = &self.shots[i];
        div()
            .id(format!("shot-{i}"))
            .relative()
            .flex_none()
            .w(u(w))
            .h(u(h))
            .rounded(u(7.))
            .border_2()
            .border_color(rgb(if on { pal::ACCENT } else { pal::CHIP_LINE }))
            .bg(rgb(pal::PANEL))
            .overflow_hidden()
            .cursor_pointer()
            .hover(|st| st.border_color(rgb(if on { pal::ACCENT } else { pal::MUTED })))
            .tooltip(tip(format!("{} に撮った画像{}", s.at, if s.saved { "（保存済み）" } else { "" })))
            .when_some(s.thumb.clone(), |d, im| d.child(img(im).size_full().rounded(u(5.)).object_fit(ObjectFit::Contain)))
    }

    /// まだ何も撮っていないときの画面。
    fn empty(&self, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .flex_1()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(u(18.))
            .child(div().p(u(18.)).rounded(u(20.)).bg(rgb(pal::CAPTURE_SOFT)).child(icon(Ic::Camera, 44.0, pal::CAPTURE)))
            .child(div().text_size(u(20.)).font_weight(FontWeight::BOLD).child("撮った画面に、枠・矢印・文字・印を書き込めます"))
            .child(
                btn_primary(
                    "btnFirstTake",
                    div().flex().items_center().gap(u(10.)).child(icon(Ic::Scan, 20.0, pal::ON_FILL)).child(Take::Region.action().label),
                )
                .px(u(26.))
                .py(u(12.))
                .text_size(u(fs::LG))
                .on_click(cx.listener(|this, _, _, cx| cx.emit(Event::Take(Take::Region, this.delay)))),
            )
            .child(div().flex().items_center().gap(u(8.)).text_color(rgb(pal::MUTED)).when(!self.keys[0].is_empty(), |d| {
                d.child("ほかのアプリを使っている間は").child(keycap(&self.keys[0])).child("で、いつでも撮れます")
            }))
            .child(div().flex().items_center().gap(u(8.)).child(self.take_button(Take::Full, false, cx)).child(self.delay_seg(cx)))
    }
}

impl Render for CaptureView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let root = div().id("capture").flex().flex_col().size_full().min_h_0();
        if self.shots.is_empty() {
            return root.child(self.empty(cx));
        }
        let zoom = f32::from(u(1.0));
        let vs = window.viewport_size();
        let (w, h) = (f32::from(vs.width) / zoom, f32::from(vs.height) / zoom);
        // 道具の列（124）と余白・見出しの帯と上の帯と決め事と下の帯（およそ 250）を除いた所
        let paper = self.paper((w - 124.0 - 40.0, (h - 262.0).max(120.0)), window, cx);
        root.on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _, cx| this.drag(ev, cx)))
            .on_mouse_up(MouseButton::Left, cx.listener(|this, ev: &MouseUpEvent, _, cx| this.up(ev, cx)))
            .on_mouse_up_out(MouseButton::Left, cx.listener(|this, ev: &MouseUpEvent, _, cx| this.up(ev, cx)))
            .child(self.bar(w >= 1180.0, cx))
            .child(
                div().flex().flex_1().min_h_0().child(self.tools(cx)).child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .child(self.options(cx))
                        .child(div().flex().flex_1().min_h_0().items_center().justify_center().overflow_hidden().children(paper)),
                ),
            )
            .child(self.strip(cx))
    }
}
