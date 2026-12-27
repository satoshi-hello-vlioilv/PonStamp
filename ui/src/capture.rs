//! 画面キャプチャの画面: 撮る・書き込む（枠・矢印・文字・番号・マーカー・ペン・モザイク・印・切り抜き）・コピーと保存。
//!
//! 絵と元に戻す決まりは `ps_core::shot`（窓に依らない）。ここは指の位置を画像の画素に直し、選んだ道具で `Mark` を作って渡すだけ。
//! 引いている途中は、書き換わる所だけの小さな絵（`Mark::patch`）を重ねる（大きな画面でも指に遅れない・離した後と同じ絵になる）。

use crate::api::Take;
use crate::icons::{icon, Ic};
use crate::imaging;
use crate::merge::Merge;
use crate::reading::{Lasso, Read};
use crate::theme::{fs, pal, u};
use crate::widgets::{btn_primary, btn_small, hint, keycap, seg, seg_btn, tip, toast_box};
use gpui::prelude::*;
use gpui::{
    canvas, div, fill, img, point, px, rgb, rgba, size, AnyElement, Bounds, Context, CursorStyle, Entity, EventEmitter, FontWeight,
    KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ObjectFit, Pixels, Point, RenderImage, SharedString, Window,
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
/// 下の帯（撮った画像の並び）の高さ。
pub(crate) const STRIP: f32 = 90.0;
/// 札の下の段（時刻・保存済み・消す）の高さ。
pub(crate) const TILE_FOOT: f32 = 24.0;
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
    /// 手前に留める（番号の 1 枚）
    Pin(u64),
    /// 何枚かをまとめた 1 枚（画像と、表示倍率）
    Merged(Arc<Pixmap>, f32),
    /// 読み取った字をクリップボードへ
    Text(String),
    /// 並びから消した（元に戻せる枚数）
    Removed(usize),
}

/// 撮った 1 枚。
pub(crate) struct Shot {
    /// 撮った順の番号（並びが変わっても、同じ 1 枚を指し続ける）
    pub id: u64,
    pub doc: Doc,
    pub thumb: Option<Arc<RenderImage>>,
    /// 撮った時刻（15:30）
    pub at: String,
    /// 保存した後に変えていないか
    pub saved: bool,
    pub auto: Auto,
    /// 写っている字
    pub text: Read,
}

/// 撮ったときに、アプリが自分で置いた物（撮り損ねを捨てるときに、一緒に片付ける）。
#[derive(Default)]
pub(crate) struct Auto {
    /// クリップボードに置いた中身の番号
    pub copied: Option<u32>,
    /// 自動で保存したファイル
    pub file: Option<String>,
    /// 捨てた（置き終える前に捨てられたら、置いてすぐ片付ける）
    pub dropped: bool,
}

/// 書いた物を動かしている途中。
struct Move {
    index: usize,
    from: (f32, f32),
    /// 動かす物を除いた下地
    under: Arc<Pixmap>,
}

/// 印の道具（と PDF に押す画面）で選べる印。
#[derive(Clone)]
pub(crate) struct StampPick {
    pub name: String,
    pub s: Settings,
    pub thumb: Option<Arc<RenderImage>>,
    /// 地の透けた絵（選んだ札の色の上にも置ける）
    pub clear: Option<Arc<RenderImage>>,
}

pub struct CaptureView {
    pub(crate) shots: Vec<Shot>,
    pub(crate) cur: usize,
    last_id: u64,
    /// 並びから消した物（元に戻せる間だけ持つ）と、消す前に開いていた 1 枚
    removed: Vec<Shot>,
    was_open: Option<u64>,
    /// いま言う知らせ（コピー・保存できた、など）
    pub(crate) said: Option<SharedString>,
    pub(crate) stamps: Vec<StampPick>,
    stamp: usize,
    /// 撮り方ごとのショートカットキー（画面に出す字）
    pub(crate) keys: [String; 3],
    pub(crate) tool: Tool,
    /// 文字をコピーするための囲み
    pub(crate) lasso: Option<Lasso>,
    /// 何枚かを 1 枚にまとめている途中（この間、下の並びは選ぶ所になる）
    pub(crate) merge: Option<Merge>,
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
    pub(crate) old: Vec<Arc<RenderImage>>,
    /// 画像を描いた所（指の位置を画素に直す）
    place: Rc<Cell<Option<Bounds<Pixels>>>>,
}

impl EventEmitter<Event> for CaptureView {}

/// 道具の列の幅。
const TOOLS: f32 = 142.0;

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
        Tool::Read => Ic::ScanText,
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
            last_id: 0,
            removed: vec![],
            was_open: None,
            said: None,
            stamps: vec![],
            stamp: 0,
            keys: Default::default(),
            tool: Tool::Frame,
            lasso: None,
            merge: None,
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
        self.last_id += 1;
        let at = chrono::Local::now().format("%H:%M").to_string();
        self.shots
            .insert(0, Shot { id: self.last_id, doc, thumb: thumb.clone(), at, saved: false, auto: Auto::default(), text: Read::Not });
        self.cur = 0;
        cx.notify();
        thumb
    }

    /// 覚えておく枚数を超えた、古い物を手放す（撮ったときだけ。まとめた物のためには、元の画像を手放さない）。
    pub(crate) fn trim(&mut self) {
        for s in self.shots.drain(KEEP.min(self.shots.len())..) {
            self.old.extend(s.thumb);
        }
    }

    pub(crate) fn open(&mut self, i: usize, cx: &mut Context<Self>) {
        self.reset(cx);
        self.cur = i.min(self.shots.len().saturating_sub(1));
        cx.notify();
    }

    /// その番号の 1 枚が、並びの何番目か。
    pub(crate) fn position(&self, id: u64) -> Option<usize> {
        self.shots.iter().position(|s| s.id == id)
    }

    /// いま開いている 1 枚の番号。
    pub(crate) fn open_id(&self) -> Option<u64> {
        self.shots.get(self.cur).map(|s| s.id)
    }

    /// 保存し終えた印を付ける（保存している間に、ほかの 1 枚を開いたり消したりしても取り違えない）。
    pub(crate) fn mark_saved(&mut self, id: u64, cx: &mut Context<Self>) {
        if let Some(s) = self.find(id) {
            s.saved = true;
        }
        cx.notify();
    }

    /// その番号の 1 枚（消した後でも、まだ戻せる間は見つかる）。
    pub(crate) fn find(&mut self, id: u64) -> Option<&mut Shot> {
        self.shots.iter_mut().chain(&mut self.removed).find(|s| s.id == id)
    }

    /// 並びから消す（保存したファイルは残る）。`forget` するまでは `restore` で戻せる。
    pub(crate) fn remove(&mut self, ids: &[u64], cx: &mut Context<Self>) {
        let open = self.open_id();
        if open.is_some_and(|id| ids.contains(&id)) {
            self.reset(cx);
            self.was_open = self.was_open.or(open);
        }
        // 開いている 1 枚は開いたまま。消したなら、その場所に来る隣を開く
        let before = self.shots[..self.cur.min(self.shots.len())].iter().filter(|s| !ids.contains(&s.id)).count();
        let (out, keep): (Vec<_>, Vec<_>) = std::mem::take(&mut self.shots).into_iter().partition(|s| ids.contains(&s.id));
        self.shots = keep;
        self.cur = before.min(self.shots.len().saturating_sub(1));
        self.shown_for = None;
        if !out.is_empty() {
            self.removed.extend(out);
            cx.emit(Event::Removed(self.removed.len()));
        }
        cx.notify();
    }

    /// 並びをすべて消す。
    pub(crate) fn remove_all(&mut self, cx: &mut Context<Self>) {
        let ids: Vec<_> = self.shots.iter().map(|s| s.id).collect();
        self.remove(&ids, cx);
    }

    /// 消した物を、撮った順の元の場所へ戻す（開いていた 1 枚を消していたら、それを開く）。
    /// 消した後に撮り足していても落とさず全部戻す（KEEP を超えた分は、次に撮ったときに古い物から外れる）。
    pub(crate) fn restore(&mut self, cx: &mut Context<Self>) {
        self.reset(cx);
        let open = self.was_open.take().or(self.open_id());
        self.shots.append(&mut self.removed);
        self.shots.sort_by_key(|s| std::cmp::Reverse(s.id));
        self.cur = self.shots.iter().position(|s| Some(s.id) == open).unwrap_or(0);
        cx.notify();
    }

    /// 消した物を手放す（もう戻せない）。
    pub(crate) fn forget(&mut self, cx: &mut Context<Self>) {
        self.was_open = None;
        self.old.extend(self.removed.drain(..).filter_map(|s| s.thumb));
        cx.notify();
    }

    /// 道具を選ぶ（撮影の道具も使う）。
    pub fn pick_tool(&mut self, t: Tool, cx: &mut Context<Self>) {
        self.reset(cx);
        self.tool = t;
        self.retry_reading();
        cx.notify();
    }

    /// 書き足す（撮影の道具・試験が、書き込んだ状態を作る）。
    pub fn add_mark(&mut self, shape: Shape, color: u32, cx: &mut Context<Self>) {
        let size = self.px_size();
        self.edit(cx, |d| d.add(Mark { shape, color, size }));
    }

    /// 途中の物をやめる。
    pub(crate) fn reset(&mut self, cx: &mut Context<Self>) {
        self.merge_stop(cx);
        self.lasso = None;
        (self.draft, self.crop, self.selected, self.moving, self.text_at) = (None, None, None, None, None);
        self.old.extend(self.draft_img.take().map(|(_, i)| i));
        self.shown_for = None;
        cx.notify();
    }

    /// 書き込みの基準の太さ（画素。撮った画面の表示倍率に合わせる）。
    pub(crate) fn px_size(&self) -> f32 {
        SIZES[self.size] * self.doc().map_or(1.0, Doc::scale)
    }

    /// いまの 1 枚を変え、絵と見本を作り直す。
    pub(crate) fn edit(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut Doc) -> bool) -> bool {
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
        if self.merge.is_some() {
            match ev.keystroke.key.as_str() {
                "escape" => self.merge_stop(cx),
                "enter" => self.merge_done(cx),
                _ => return false,
            }
            return true;
        }
        match ev.keystroke.key.as_str() {
            "z" if ctrl && m.shift => self.redo(cx),
            "z" if ctrl => self.undo(cx),
            "y" if ctrl => self.redo(cx),
            "c" if ctrl && self.copy_text(cx) => {} // 文字の道具では、選んだ文字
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
            Tool::Read => return self.lasso_from(p, cx),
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
        if self.lasso_to(p, cx) {
            return;
        }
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
        if self.lasso_end(cx) {
            return;
        }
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

    /// 使わなくなった絵を手放す（ホームで消しても残らないよう、どの画面でも描く前に呼ぶ）。
    pub(crate) fn sweep(&mut self, window: &mut Window) {
        if self.shots.is_empty() {
            self.old.extend(self.shown.take());
        }
        for i in self.old.drain(..) {
            let _ = window.drop_image(i);
        }
    }

    /// 画面に出す絵を、いまの大きさに合わせて作り直す（同じなら何もしない）。
    fn ensure_shown(&mut self, w: u32, h: u32, window: &mut Window) {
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
                                .when(wide && self.tool != Tool::Read, |d| d.child(div().text_size(u(fs::XS)).child("Ctrl+C"))),
                        )
                        .py(u(6.))
                        .tooltip(tip(if self.tool == Tool::Read {
                            "書き込んだ画像をコピー"
                        } else {
                            "書き込んだ画像をコピー（Ctrl+C）"
                        }))
                        .on_click(cx.listener(|this, _, window, cx| this.hand_over(Event::Copy, window, cx))),
                    )
                    .child(
                        btn_small(
                            "btnShotPin",
                            div().flex().items_center().gap(u(5.)).child(icon(Ic::Pin, 14.0, pal::MUTED)).child("手前に留める"),
                        )
                        .tooltip(tip("この画像を小さな窓で、いつも手前に出す（見ながら入力できる）"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            if let Some(id) = this.open_id() {
                                this.hand_over(Event::Pin(id), window, cx)
                            }
                        })),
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

    /// 左の道具の列（働きごとの組の間に、細い線を引く）。
    fn tools(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let line = || div().flex_none().h(px(1.)).mx(u(4.)).my(u(2.)).bg(rgb(pal::LINE)).into_any_element();
        let mut list = vec![];
        for (i, group) in Tool::GROUPS.into_iter().enumerate() {
            list.extend((i > 0).then(line));
            list.extend(group.iter().map(|t| self.tool_button(*t, cx).into_any_element()));
        }
        div()
            .id("shotTools")
            .flex()
            .flex_col()
            .flex_none()
            .w(u(TOOLS))
            .h_full()
            .overflow_y_scroll()
            .gap(u(2.))
            .p(u(10.))
            .border_r_1()
            .border_color(rgb(pal::LINE))
            .bg(rgb(pal::PANEL))
            .children(list)
    }

    fn tool_button(&self, t: Tool, cx: &mut Context<Self>) -> impl IntoElement {
        let on = self.tool == t;
        let tone = if on { pal::ACCENT } else { pal::TEXT };
        // 隠した方がよさそうな所が見つかっていれば、モザイクに数を出す（どの道具のときも気づける）
        let found = if t == Tool::Mosaic { self.to_hide() } else { 0 };
        div()
            .id(format!("tool-{}", t.label()))
            .flex()
            .flex_none()
            .items_center()
            .gap(u(9.))
            .px(u(10.))
            .h(u(29.))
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
            .when(found > 0, |d| {
                d.tooltip(tip(format!("隠した方がよさそうな所が {found} か所あります"))).child(
                    div()
                        .flex()
                        .items_center()
                        .justify_center()
                        .ml_auto()
                        .min_w(u(19.))
                        .h(u(19.))
                        .px(u(5.))
                        .rounded_full()
                        .bg(rgb(pal::FOCUS))
                        .text_color(rgb(pal::ON_FILL))
                        .text_size(u(fs::XS))
                        .font_weight(FontWeight::BOLD)
                        .child(found.to_string()),
                )
            })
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
            .children(self.reading_options(cx))
            // コピー・保存の知らせは、押したボタンのすぐ下のここに、使い方と入れ替えて出す（書き込んでいる画像に重ねない）
            .child(match self.said.clone() {
                Some(text) => {
                    div().flex().flex_1().min_w_0().justify_end().child(toast_box(false).child(div().min_w_0().truncate().child(text)))
                }
                None => div()
                    .flex_1()
                    .min_w_0()
                    .text_size(u(fs::SM))
                    .text_color(rgb(pal::MUTED))
                    .truncate()
                    .child(self.reading_guide().unwrap_or(t.guide())),
            })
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
        let marks = self.reading_marks(|a| to_view(a, point(px(0.), px(0.))), cx);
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
                    Tool::Text | Tool::Read => CursorStyle::IBeam,
                    _ => CursorStyle::Crosshair,
                })
                .on_mouse_down(MouseButton::Left, cx.listener(|this, ev: &MouseDownEvent, window, cx| this.down(ev, window, cx)))
                .child(picture)
                .children(outline)
                .children(marks)
                .children(typing)
                .into_any_element(),
        )
    }

    /// 下の帯: 撮った物の並び（新しい順。押すと開く）と、右端に説明・まとめて消すボタン。
    /// 消した知らせ（said）は、出ている間だけ説明と入れ替える（画像にも並びにも重ねず、並びの幅も取らない）。
    pub(crate) fn strip(&self, view: &Entity<Self>, said: Option<AnyElement>) -> impl IntoElement {
        let about = || {
            let keep = div().flex().items_center().gap(u(3.)).child("残す物は PNG保存").child(icon(Ic::Check, 12.0, pal::GOOD));
            hint("アプリを終えると消えます").child(keep).into_any_element()
        };
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(u(10.))
            .h(u(STRIP))
            .px(u(12.))
            .border_t_1()
            .border_color(rgb(pal::LINE))
            .bg(rgb(pal::CHIP))
            .child(hint("撮った画像").flex_none().child(div().child(format!("{} 枚", self.shots.len()))))
            .child(div().id("shotStrip").flex().flex_1().min_w_0().items_center().gap(u(6.)).overflow_x_scroll().children(
                self.strip_order().into_iter().map(|i| {
                    let v = view.clone();
                    let (id, order) = (self.shots[i].id, self.merge_order(self.shots[i].id));
                    let tile = self.thumb_tile(view, i, (92.0, 50.0), order.map_or(i == self.cur, |n| n > 0));
                    let tile = if order.is_some() { self.movable(view, tile, id) } else { tile };
                    tile.on_click(move |_, _, cx| {
                        v.update(cx, |v, cx| if order.is_some() { v.merge_toggle(id, cx) } else { v.open(i, cx) })
                    })
                }),
            ))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_none()
                    .items_end()
                    .gap(u(9.)) // 「元に戻す」と「すべて消す」を押し間違えないだけ離す
                    .map(|d| match self.merge_about(view) {
                        Some((about, all)) => d.child(about).child(all),
                        None => d
                            .child(said.unwrap_or_else(about))
                            .child(div().flex().gap(u(8.)).children(self.merge_button(view)).children(self.clear_button(view))),
                    }),
            )
    }

    /// まとめて消すボタン（2 枚から。消える枚数を言う: ホームには並びきらない物もあるため）。
    pub(crate) fn clear_button(&self, view: &Entity<Self>) -> Option<impl IntoElement> {
        let (view, n) = (view.clone(), self.shots.len());
        (n > 1).then(|| {
            btn_small(
                "btnShotClear",
                div().flex().items_center().gap(u(5.)).child(icon(Ic::Trash, 14.0, pal::MUTED)).child(format!("{n} 枚をすべて消す")),
            )
            .flex_none()
            .tooltip(tip("撮った画像をすべて消す（保存したファイルは残ります）"))
            .on_click(move |_, _, cx| view.update(cx, |v, cx| v.remove_all(cx)))
        })
    }

    /// 撮った 1 枚の札: 見本と、その下に撮った時刻・保存済みか・消すボタン（札を押したときの動きは呼ぶ側が付ける）。
    pub(crate) fn thumb_tile(&self, view: &Entity<Self>, i: usize, (w, h): (f32, f32), on: bool) -> gpui::Stateful<gpui::Div> {
        let (s, view) = (&self.shots[i], view.clone());
        let strip = view.clone();
        let (id, wide, order) = (s.id, w > 150.0, self.merge_order(s.id));
        let remove = div()
            .id(format!("shot-x-{i}"))
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .w(u(32.))
            .h_full()
            .hover(|st| st.bg(rgb(pal::ACCENT_SOFT)))
            .tooltip(tip(if s.saved {
                "この画像を消す（保存したファイルは残ります）"
            } else {
                "この画像を消す"
            }))
            .on_click(move |_, _, cx| {
                cx.stop_propagation(); // 札（開く）まで届かせない
                view.update(cx, |v, cx| v.remove(&[id], cx))
            })
            .child(icon(Ic::Trash, 15.0, pal::MUTED));
        div()
            .id(format!("shot-{i}"))
            .flex()
            .flex_col()
            .flex_none()
            .w(u(w))
            .rounded(u(7.))
            .border_2()
            .border_color(rgb(if on { pal::ACCENT } else { pal::CHIP_LINE }))
            .bg(rgb(pal::PANEL))
            .overflow_hidden()
            .cursor_pointer()
            .hover(|st| st.border_color(rgb(if on { pal::ACCENT } else { pal::MUTED })))
            .child(
                // 絵は枠の丸みでは切れないので、上の角を絵の側でも丸める
                div()
                    .h(u(h))
                    .relative()
                    .overflow_hidden()
                    .when(order == Some(0), |d| d.opacity(0.45))
                    .when_some(s.thumb.clone(), |d, im| d.child(img(im).size_full().rounded_t(u(5.)).object_fit(ObjectFit::Contain)))
                    .when_some(order.filter(|n| *n > 0), |d, n| {
                        d.child(
                            div()
                                .absolute()
                                .top(u(4.))
                                .left(u(4.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .size(u(20.))
                                .rounded_full()
                                .bg(rgb(pal::TEXT))
                                .text_color(rgb(pal::ON_FILL))
                                .text_size(u(fs::XS))
                                .font_weight(FontWeight::BOLD)
                                .child(n.to_string()),
                        )
                    }),
            )
            .child(div().flex().items_center().gap(u(4.)).h(u(TILE_FOOT)).border_t_1().border_color(rgb(pal::LINE)).map(|d| {
                if order.is_some_and(|n| n > 0) {
                    return d.child(self.tile_arrows(&strip, id));
                }
                d.pl(u(6.))
                    .child(hint(s.at.clone()))
                    .child(div().id(format!("shot-kept-{i}")).flex().flex_1().min_w_0().items_center().gap(u(3.)).when(s.saved, |d| {
                        d.tooltip(tip("保存済み")).child(icon(Ic::Check, 13.0, pal::GOOD)).when(wide, |d| d.child(hint("保存済み")))
                    }))
                    .when(order.is_none(), |d| d.child(remove))
            }))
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
        if self.merge.is_none() {
            self.sync_reading(cx);
        }
        let zoom = f32::from(u(1.0));
        let vs = window.viewport_size();
        let (w, h) = (f32::from(vs.width) / zoom, f32::from(vs.height) / zoom);
        if self.merge.is_some() {
            let paper = self.merge_paper((w - 80.0, (h - 180.0 - STRIP).max(120.0)), window, cx);
            return root
                .children(self.merge_bar(cx))
                .child(div().flex().flex_1().min_h_0().items_center().justify_center().overflow_hidden().children(paper));
        }
        // 道具の列と余白・見出しの帯と上の帯と決め事（およそ 190）と下の帯を除いた所
        let paper = self.paper((w - TOOLS - 40.0, (h - 192.0 - STRIP).max(120.0)), window, cx);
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
    }
}

#[cfg(test)]
mod tests {
    use crate::shell::{MainView, Page};
    use gpui::{Context, HeadlessAppContext};
    use ps_core::shot::sheet::{Lay, Sheet};
    use ps_core::shot::Tool;
    use std::time::Duration;

    fn open() -> HeadlessAppContext {
        crate::demo::headless(1280., 720.).0
    }

    fn on<R>(cx: &mut HeadlessAppContext, f: impl FnOnce(&mut MainView, &mut Context<MainView>) -> R) -> R {
        let out = cx.update(|cx| crate::on_main(cx, f)).expect("画面がありません");
        cx.run_until_parked();
        out
    }

    /// 並んでいる番号・開いている番号・保存済みの番号。
    fn state(cx: &mut HeadlessAppContext) -> (Vec<u64>, Option<u64>, Vec<u64>) {
        on(cx, |me, cx| {
            let v = me.capture.read(cx);
            (v.shots.iter().map(|s| s.id).collect(), v.open_id(), v.shots.iter().filter(|s| s.saved).map(|s| s.id).collect())
        })
    }

    fn take(cx: &mut HeadlessAppContext, n: usize) {
        for _ in 0..n {
            on(cx, |me, cx| {
                me.take_shot(tiny_skia::Pixmap::new(40, 30).unwrap(), 1.0, true, cx);
            });
        }
    }

    fn remove(cx: &mut HeadlessAppContext, ids: &'static [u64]) {
        on(cx, move |me, cx| me.capture.update(cx, |v, cx| v.remove(ids, cx)));
    }

    /// 消す・続けて消す・元に戻す: 開いている 1 枚を取り違えず、並びは撮った順に戻る。
    #[test]
    fn removed_shots_come_back_where_they_were() {
        let mut cx = open();
        take(&mut cx, 5);
        on(&mut cx, |me, cx| me.capture.update(cx, |v, cx| v.open(2, cx)));
        assert_eq!(state(&mut cx), (vec![5, 4, 3, 2, 1], Some(3), vec![]));
        remove(&mut cx, &[5]);
        assert_eq!(state(&mut cx), (vec![4, 3, 2, 1], Some(3), vec![]), "ほかを消しても、開いている 1 枚は開いたまま");
        remove(&mut cx, &[3]);
        assert_eq!(state(&mut cx), (vec![4, 2, 1], Some(2), vec![]), "開いている物を消すと、隣を開く");
        // 後から届いた知らせ（コピーし終えた）で、元に戻す道が消えない
        on(&mut cx, |me, cx| me.say("コピーしました", false, cx));
        assert!(on(&mut cx, |me, _| me.toasts.iter().flatten().any(|t| t.undo.is_some())));
        on(&mut cx, |me, cx| me.undo_last(cx));
        assert_eq!(state(&mut cx), (vec![5, 4, 3, 2, 1], Some(3), vec![]), "続けて消した分もまとめて戻り、開いていた物を開く");
        on(&mut cx, |me, cx| me.capture.update(cx, |v, cx| v.remove_all(cx)));
        assert_eq!(state(&mut cx), (vec![], None, vec![]));
        on(&mut cx, |me, cx| me.undo_last(cx));
        assert_eq!(state(&mut cx).0, [5, 4, 3, 2, 1]);
    }

    /// 「元に戻す」が消えたら、消した画像を手放す（見せたくない物を持ち続けない）。
    #[test]
    fn removed_shots_are_let_go_with_the_toast() {
        let mut cx = open();
        take(&mut cx, 3);
        remove(&mut cx, &[2]);
        cx.advance_clock(Duration::from_secs(9));
        cx.run_until_parked();
        assert!(on(&mut cx, |me, cx| me.capture.read(cx).removed.is_empty()));
        on(&mut cx, |me, cx| me.undo_last(cx));
        assert_eq!(state(&mut cx).0, [3, 1]);
    }

    /// 保存している間にその 1 枚を消しても、残った物に「保存済み」を付けない。
    #[test]
    fn saved_is_marked_on_the_shot_that_was_saved() {
        let mut cx = open();
        take(&mut cx, 2);
        cx.update(|cx| {
            crate::on_main(cx, |me, cx| {
                me.save_shot(cx);
                me.capture.update(cx, |v, cx| v.remove(&[2], cx));
            })
        });
        cx.run_until_parked();
        assert_eq!(state(&mut cx), (vec![1], Some(1), vec![]));
        on(&mut cx, |me, cx| me.undo_last(cx));
        assert_eq!(state(&mut cx), (vec![2, 1], Some(2), vec![2]));
    }

    /// 撮ったら自動で保存: 札から捨てるとファイルも片付き、元に戻すとまた保存する。置き終える前に捨てても残さない。
    #[test]
    fn a_discarded_shot_takes_its_file_with_it() {
        let mut cx = open();
        let next = |cx: &mut HeadlessAppContext| on(cx, |_, cx| crate::api::api(cx).0.next_name().unwrap());
        on(&mut cx, |me, cx| me.set_auto_save(true, cx));
        on(&mut cx, |me, cx| me.set_shot_name("手順_{連番}".into(), cx));
        take(&mut cx, 1);
        assert_eq!((state(&mut cx), next(&mut cx)), ((vec![1], Some(1), vec![1]), "手順_002".into()), "撮るだけで保存済みになる");
        on(&mut cx, |me, cx| me.discard_shot(1, cx));
        assert_eq!((state(&mut cx).0, next(&mut cx)), (vec![], "手順_001".into()), "ファイルも片付く");
        on(&mut cx, |me, cx| me.undiscard_shot(1, cx));
        assert_eq!((state(&mut cx), next(&mut cx)), ((vec![1], Some(1), vec![1]), "手順_002".into()));
        // 裏で置いている途中に捨てる
        cx.update(|cx| {
            crate::on_main(cx, |me, cx| {
                me.take_shot(tiny_skia::Pixmap::new(40, 30).unwrap(), 1.0, false, cx);
                me.discard_shot(2, cx);
            })
        });
        cx.run_until_parked();
        assert_eq!((state(&mut cx).0, next(&mut cx)), (vec![1], "手順_002".into()));
    }

    /// 本物のクリックで: ごみ箱を押すと 1 枚だけ消え、その下の札（押すと開く）には届かない。
    #[test]
    fn the_bin_removes_without_opening() {
        let (mut cx, win) = crate::demo::headless(1280., 720.);
        take(&mut cx, 5);
        let page = |cx: &mut HeadlessAppContext| on(cx, |me, cx| (me.page, me.shot_count(cx)));
        // 置き場の細かい寸法に依らないよう、ホームの並びの右下を下から細かく押していき、消えた所で見る
        let hit = (0..40).find_map(|i| {
            on(&mut cx, |me, cx| {
                me.page = Page::Home;
                cx.notify();
            });
            let position = gpui::point(gpui::px(492.), gpui::px(700. - i as f32 * 5.0));
            for down in [true, false] {
                cx.update_window(win, |_, window, cx| {
                    window.draw(cx).clear(cx);
                    let button = gpui::MouseButton::Left;
                    let ev = if down {
                        gpui::PlatformInput::MouseDown(gpui::MouseDownEvent { button, position, click_count: 1, ..Default::default() })
                    } else {
                        gpui::PlatformInput::MouseUp(gpui::MouseUpEvent { button, position, click_count: 1, ..Default::default() })
                    };
                    window.dispatch_event(ev, cx);
                })
                .expect("窓がありません");
                cx.run_until_parked();
            }
            let now = page(&mut cx);
            (now != (Page::Home, 5)).then_some(now)
        });
        assert_eq!(hit, Some((Page::Home, 4)));
    }

    /// まとめる: 撮った順に全部選ばれて始まり、外す・順を変えることができ、出来上がりは新しい 1 枚として並びに入る（元の画像は残る）。
    #[test]
    fn picked_shots_become_one_new_shot() {
        let mut cx = open();
        for (w, h) in [(300, 100), (200, 150), (120, 80), (90, 60)] {
            on(&mut cx, |me, cx| {
                me.take_shot(tiny_skia::Pixmap::new(w, h).unwrap(), 1.0, false, cx);
            });
        }
        let picked = on(&mut cx, |me, cx| {
            me.capture.update(cx, |v, cx| {
                v.merge_start(cx);
                let first = v.merge.as_ref().unwrap().picked.clone();
                v.merge_toggle(2, cx);
                v.merge_move(4, true, cx);
                v.merge_move(1, true, cx); // 先頭は動かない
                let now = v.merge.as_ref().unwrap().picked.clone();
                let shown: Vec<u64> = v.strip_order().iter().map(|i| v.shots[*i].id).collect();
                v.merge_set(Sheet { lay: Lay::Down, numbers: false }, cx);
                v.merge_done(cx);
                (first, now, shown)
            })
        });
        assert_eq!(picked, (vec![1, 2, 3, 4], vec![1, 4, 3], vec![1, 4, 3, 2]), "選んだ順・並びに出す順");
        cx.run_until_parked();
        let (ids, open, _) = state(&mut cx);
        assert_eq!((ids, open), (vec![5, 4, 3, 2, 1], Some(5)));
        // 覚えておく枚数いっぱいでも、まとめたために元の画像が消えることはない
        take(&mut cx, 3);
        on(&mut cx, |me, cx| {
            me.capture.update(cx, |v, cx| {
                v.merge_start(cx);
                v.merge_put(8, 1, cx);
                assert_eq!(v.merge.as_ref().unwrap().picked, [8, 1, 2, 3, 4, 5, 6, 7], "ドラッグで、落とした所へ");
                v.merge_done(cx);
            })
        });
        cx.run_until_parked();
        assert_eq!(state(&mut cx).0, [9, 8, 7, 6, 5, 4, 3, 2, 1]);
        on(&mut cx, |me, cx| me.capture.update(cx, |v, cx| v.open(4, cx)));
        let size = on(&mut cx, |me, cx| {
            let v = me.capture.read(cx);
            assert!(v.merge.is_none(), "まとめ終えたら、書き込みの画面に戻る");
            let a = v.doc().unwrap().view();
            (a.w, a.h)
        });
        assert_eq!(size, (300 + 48, 100 + 60 + 80 + 24 * 4));
    }

    /// 1 枚では始まらず、まとめている途中に撮ると、撮った物が開く。
    #[test]
    fn merging_ends_when_something_else_is_opened() {
        let mut cx = open();
        take(&mut cx, 2);
        let busy = |cx: &mut HeadlessAppContext| on(cx, |me, cx| me.capture.read(cx).merge.is_some());
        on(&mut cx, |me, cx| {
            me.capture.update(cx, |v, cx| {
                v.merge_start(cx);
                v.merge_all(false, cx);
                v.merge_done(cx); // 何も選んでいなければ、まとめない
            })
        });
        assert!(busy(&mut cx));
        take(&mut cx, 1);
        assert!(!busy(&mut cx));
        assert_eq!(state(&mut cx).0, [3, 2, 1]);
    }

    /// 囲んだ所の字が、表の形のままクリップボードに入る。隠した候補は消え、元に戻すとまた出る。
    #[test]
    fn enclosed_text_is_copied_and_found_places_are_hidden() {
        let mut cx = open();
        let screen = crate::demo::screen(1600, 1000, 1.25);
        on(&mut cx, |me, cx| {
            for a in screen.windows.iter().take(2) {
                me.take_shot(screen.cut(*a), 1.25, false, cx);
            }
            me.capture.update(cx, |v, cx| v.sync_reading(cx));
        });
        on(&mut cx, |me, cx| {
            me.capture.update(cx, |v, cx| {
                v.pick_tool(Tool::Read, cx);
                v.lasso_from((8.0, 60.0), cx);
                v.lasso_to((560.0, 150.0), cx);
                assert!(v.lasso_end(cx));
                assert!(v.copy_text(cx), "選んだ所は残り、Ctrl+C でもう 1 度コピーできる");
            })
        });
        let text = cx.update(|cx| cx.read_from_clipboard().and_then(|c| c.text()));
        assert_eq!(text.as_deref(), Some("品名\t数量\t単価\t金額\nノートパソコン\t12\t148,000\t1,776,000"));

        on(&mut cx, |me, cx| {
            me.capture.update(cx, |v, cx| {
                v.open(1, cx);
                v.sync_reading(cx);
            })
        });
        let left = on(&mut cx, |me, cx| {
            me.capture.update(cx, |v, cx| {
                let before = v.to_hide();
                v.hide_found(cx);
                let after = v.to_hide();
                v.undo(cx);
                [before, after, v.to_hide()]
            })
        });
        assert_eq!(left, [2, 0, 2]);
    }
}
