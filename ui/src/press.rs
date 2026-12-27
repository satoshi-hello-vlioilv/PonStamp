//! PDF に印を押す画面: PDF を開き、紙の上の押す所を押し、動かして直し、別の名前で保存する。
//!
//! PDF を読む・書き足すのは `ps_core::pdf`（窓に依らない）。ここは指の位置を紙の上の場所（見えている向きの左上から何 pt）に直し、
//! 押した印の並びを持つだけ。印は実際の寸法（mm）で置く。画面の見え方は、保存した PDF と同じ重ね方（`pdf::ink`）で作る。

use crate::api::{ask, Backend};
use crate::capture::StampPick;
use crate::icons::{icon, Ic};
use crate::imaging;
use crate::theme::{fs, pal, u};
use crate::widgets::{btn, btn_primary, btn_primary_if, btn_small, hint, seg, seg_btn, tip, toast_box};
use gpui::prelude::*;
use gpui::{
    canvas, div, img, point, px, rgb, AnyElement, Bounds, Context, CursorStyle, Div, EventEmitter, FontWeight, KeyDownEvent, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, ObjectFit, Pixels, Point, RenderImage, ScrollEvent, ScrollHandle, SharedString, Window,
};
use ps_core::pdf::{self, Paper, Put, PT_PER_MM};
use ps_core::stamp::{render, Opts, Settings};
use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use tiny_skia::Pixmap;

/// 左の印の列と、右のページの列の幅。
const STAMPS: f32 = 176.0;
pub(crate) const PAGES: f32 = 116.0;
/// 電子署名の断りの帯の高さ。
const SIGNED: f32 = 34.0;
/// ページの見本の大きさ（px）。
const LEAF: f32 = 160.0;
/// 枠を探す絵の細かさ（1 pt を何 px で見るか。画面の大きさに依らず、細い線も見える）。
const MAP: f32 = 2.0;
/// 印が合う枠の大きさ（印の一辺の何倍から何倍まで）。
const FITS: (f64, f64) = (0.8, 2.8);

/// 画面の枠組み（MainView）への頼み。
pub enum Event {
    /// PDF を選ぶ窓を出す
    Pick,
    /// 知らせ（失敗なら true）
    Say(String, bool),
    /// 前に開いていた PDF を閉じた（元に戻せる）
    Closed(String),
    /// 印を作る画面へ戻る
    Back,
}

/// 線で囲まれた枠の内側（pt。左・上・右・下）。
type Frame = (f64, f64, f64, f64);

/// 押した印 1 つ。
#[derive(Clone, PartialEq)]
pub(crate) struct Mark {
    page: usize,
    /// 印の真ん中（pt）
    at: (f64, f64),
    stamp: Arc<Settings>,
}

impl Mark {
    /// 印の一辺（pt）。
    fn side(&self) -> f64 {
        self.stamp.size() * PT_PER_MM
    }

    fn hit(&self, page: usize, (x, y): (f64, f64)) -> bool {
        let r = self.side() / 2.0;
        self.page == page && (x - self.at.0).abs() <= r && (y - self.at.1).abs() <= r
    }
}

/// ページの見本: 元の絵と、印を重ねて画面に出す絵（どの印を重ねたか）。
struct Leaf {
    page: Pixmap,
    shown: Option<Arc<RenderImage>>,
    marks: Vec<Mark>,
}

/// 開いている PDF と、押した印。
pub(crate) struct Open {
    path: PathBuf,
    pub(crate) name: String,
    paper: Arc<Paper>,
    page: usize,
    marks: Vec<Mark>,
    past: Vec<Vec<Mark>>,
    future: Vec<Vec<Mark>>,
    /// 保存した後に変えていないか
    saved: bool,
    /// 最後に保存した場所
    kept: Option<String>,
    /// ページの見本（裏の糸で順に描く）
    leaves: Vec<Option<Leaf>>,
}

/// 動かしている途中（何番目の印か・指が印の真ん中からどれだけずれているか）。
struct Move {
    index: usize,
    off: (f64, f64),
    before: Vec<Mark>,
}

pub struct PressView {
    pub(crate) open: Option<Open>,
    /// 1 つ前に開いていた PDF（知らせの「元に戻す」で戻せる間だけ）
    last: Option<Box<Open>>,
    pub(crate) stamps: Vec<StampPick>,
    pub(crate) stamp: usize,
    /// いま言う知らせ
    pub(crate) said: Option<SharedString>,
    selected: Option<usize>,
    moving: Option<Move>,
    /// 指のある所（pt。押す前の印の見本を出す）
    hover: Option<(f64, f64)>,
    /// 枠に合わせない（Alt を押している間）
    free: bool,
    /// 紙の幅いっぱいに見る（いつもは全体）
    wide: bool,
    /// 紙の送り。大きく見始めるときに真ん中へ出す高さ（pt）
    scroll: ScrollHandle,
    focus: Option<f64>,
    /// 読み込み・保存の途中
    busy: Option<&'static str>,
    /// 描いたページの絵（何ページ目・幅 px）と、頼んでいる物
    drawn: Option<(usize, u32, Arc<Pixmap>)>,
    asked: Option<(usize, u32)>,
    /// 枠を探す絵（何ページ目か）
    map: Option<(usize, Arc<Pixmap>)>,
    /// 描いた印（設定・一辺 px）と、押す前の見本
    inks: Vec<(Arc<Settings>, u32, Arc<Pixmap>)>,
    ghost: Option<(Settings, u32, Arc<RenderImage>)>,
    /// 画面に出している、印を重ねた絵
    shown: Option<Arc<RenderImage>>,
    stale: bool,
    old: Vec<Arc<RenderImage>>,
    place: Rc<Cell<Option<Bounds<Pixels>>>>,
}

impl EventEmitter<Event> for PressView {}

impl Default for PressView {
    fn default() -> Self {
        PressView {
            open: None,
            last: None,
            stamps: vec![],
            stamp: 0,
            said: None,
            selected: None,
            moving: None,
            hover: None,
            free: false,
            wide: false,
            scroll: ScrollHandle::new(),
            focus: None,
            busy: None,
            drawn: None,
            asked: None,
            map: None,
            inks: vec![],
            ghost: None,
            shown: None,
            stale: true,
            old: vec![],
            place: Rc::default(),
        }
    }
}

impl PressView {
    // ------------------------------------------------------------ 開く・保存する

    /// ファイルを読んで開く（裏の糸で）。
    pub fn load(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let from = path.clone();
        self.read(path, move || std::fs::read(&from).map_err(|e| format!("ファイルを読めませんでした（{}）: {e}", from.display())), cx);
    }

    /// 中身を渡して開く（撮影の道具・試験も使う）。
    pub fn read(&mut self, path: PathBuf, body: impl FnOnce() -> Result<Vec<u8>, String> + Send + 'static, cx: &mut Context<Self>) {
        self.busy = Some("PDF を開いています…");
        cx.notify();
        ask(
            cx,
            move |_| Paper::open(body()?),
            move |me: &mut Self, r, cx| {
                me.busy = None;
                match r {
                    Ok(paper) => me.show(path, paper, cx),
                    Err(e) => cx.emit(Event::Say(e, true)),
                }
                cx.notify();
            },
        );
    }

    fn show(&mut self, path: PathBuf, paper: Paper, cx: &mut Context<Self>) {
        let n = paper.pages();
        let name = path.to_string_lossy().rsplit(['\\', '/']).next().unwrap_or_default().to_string();
        let next = Open {
            path,
            name,
            paper: Arc::new(paper),
            page: 0,
            marks: vec![],
            past: vec![],
            future: vec![],
            saved: true,
            kept: None,
            leaves: (0..n).map(|_| None).collect(),
        };
        // 保存していない印があれば、前の PDF を捨てずに、元に戻せるようにする
        if let Some(was) = self.open.replace(next).filter(|o| !o.saved) {
            cx.emit(Event::Closed(was.name.clone()));
            self.last = Some(Box::new(was));
        }
        self.turn(0, cx);
        self.draw_leaves(cx);
    }

    /// 前に開いていた PDF に戻す。
    pub(crate) fn restore(&mut self, cx: &mut Context<Self>) {
        if let Some(was) = self.last.take() {
            let page = was.page;
            self.open = Some(*was);
            self.turn(page, cx);
        }
    }

    /// ページの見本を、裏の糸で 1 枚ずつ描く（途中で別の PDF を開いたらやめる）。
    fn draw_leaves(&mut self, cx: &mut Context<Self>) {
        let Some(paper) = self.open.as_ref().map(|o| o.paper.clone()) else { return };
        cx.spawn(async move |this, cx| {
            for i in 0..paper.pages() {
                let p = paper.clone();
                let leaf = cx.background_executor().spawn(async move {
                    let (w, h) = p.size(i);
                    p.draw(i, LEAF / w.max(h).max(1.0) as f32).ok()
                });
                let leaf = leaf.await;
                let same = this.update(cx, |me, cx| {
                    let Some(o) = me.open.as_mut().filter(|o| Arc::ptr_eq(&o.paper, &paper)) else { return false };
                    o.leaves[i] = leaf.map(|page| Leaf { shown: imaging::opaque(&page), page, marks: vec![] });
                    me.stale = true;
                    cx.notify();
                    true
                });
                if !same.unwrap_or(false) {
                    return;
                }
            }
        })
        .detach();
    }

    /// 別の名前で保存する（元の PDF は変えない）。
    pub(crate) fn save(&mut self, cx: &mut Context<Self>) {
        let Some(o) = self.open.as_ref().filter(|o| !o.marks.is_empty() && self.busy.is_none()) else { return };
        // 保存した後に変えていなければ、同じ物をもう 1 つ作らない
        if let Some(at) = o.kept.as_ref().filter(|_| o.saved) {
            return cx.emit(Event::Say(crate::shell::saved_text(at), false));
        }
        let (paper, path, marks) = (o.paper.clone(), o.path.clone(), o.marks.clone());
        self.busy = Some("保存しています…");
        cx.notify();
        let (of, sent) = (paper.clone(), marks.clone());
        ask(
            cx,
            move |b| b.save_pdf(&path, paper.stamped(&puts(&marks))?),
            move |me: &mut Self, r, cx| {
                me.busy = None;
                match r {
                    Ok(at) => {
                        if let Some(o) = me.open.as_mut().filter(|o| Arc::ptr_eq(&o.paper, &of)) {
                            (o.saved, o.kept) = (o.marks == sent, Some(at.clone()));
                        }
                        cx.emit(Event::Say(crate::shell::saved_text(&at), false));
                    }
                    Err(e) => cx.emit(Event::Say(format!("保存できませんでした：{e}"), true)),
                }
                cx.notify();
            },
        );
    }

    /// 保存していない PDF（1 つ前の物も）を、その場で保存する（アプリを開き直す前に）。
    pub(crate) fn save_now(&mut self, backend: &dyn Backend) -> Result<(), String> {
        let mut all = Ok(());
        for o in self.last.as_deref_mut().into_iter().chain(self.open.as_mut()).filter(|o| !o.saved && !o.marks.is_empty()) {
            let r = o.paper.stamped(&puts(&o.marks)).and_then(|body| backend.save_pdf(&o.path, body));
            all = all.and(r.map(|at| (o.saved, o.kept) = (true, Some(at))));
        }
        all
    }

    // ------------------------------------------------------------ 押す・直す

    /// ページを開く。
    pub(crate) fn turn(&mut self, page: usize, cx: &mut Context<Self>) {
        if let Some(o) = &mut self.open {
            o.page = page.min(o.leaves.len().saturating_sub(1));
        }
        (self.selected, self.moving, self.hover, self.asked, self.map, self.stale) = (None, None, None, None, None, true);
        cx.notify();
    }

    fn step_page(&mut self, by: isize, cx: &mut Context<Self>) {
        if let Some(to) = self.open.as_ref().and_then(|o| o.page.checked_add_signed(by).filter(|p| *p < o.leaves.len())) {
            self.turn(to, cx);
        }
    }

    /// 押した印の並びを変える（元に戻せる）。
    fn change(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut Vec<Mark>)) {
        if let Some(o) = &mut self.open {
            o.past.push(o.marks.clone());
            o.future.clear();
            o.saved = false;
            f(&mut o.marks);
            self.stale = true;
            cx.notify();
        }
    }

    /// 一辺 side（pt）の印を at に置くとき、本当に置く所と、合わせた枠（線で囲まれた、印の入る欄の中なら、その真ん中）。
    fn aim(&self, side: f64, at: (f64, f64)) -> ((f64, f64), Option<Frame>) {
        let page = self.open.as_ref().map(|o| o.page);
        let found = self.map.as_ref().filter(|m| !self.free && Some(m.0) == page).and_then(|(_, map)| {
            let k = f64::from(MAP);
            pdf::frame_at(map, ((at.0 * k) as i32, (at.1 * k) as i32), (side * FITS.0 * k) as f32, (side * FITS.1 * k) as f32)
                .map(|f| (f64::from(f.0) / k, f64::from(f.1) / k, f64::from(f.2) / k, f64::from(f.3) / k))
        });
        (found.map_or(at, |f| ((f.0 + f.2) / 2.0, (f.1 + f.3) / 2.0)), found)
    }

    /// いま選んでいる印を、at（pt）に押す。
    pub(crate) fn press(&mut self, at: (f64, f64), cx: &mut Context<Self>) {
        let (Some(s), Some(o)) = (self.stamps.get(self.stamp), &self.open) else { return };
        let mark = Mark { page: o.page, at, stamp: Arc::new(s.s.clone()) };
        let mark = Mark { at: self.within(&mark, self.aim(mark.side(), at).0), ..mark };
        // 同じ所に同じ印がもうあれば、重ねずにそれを選ぶ（枠の中の 2 度押しで、気づかずに 2 つにしない）
        if let Some(i) = o.marks.iter().position(|m| *m == mark) {
            (self.selected, self.hover) = (Some(i), None);
            return cx.notify();
        }
        self.change(cx, |m| m.push(mark));
        self.selected = self.open.as_ref().map(|o| o.marks.len() - 1);
        self.hover = None;
    }

    /// 紙からはみ出さない場所に直す。
    fn within(&self, m: &Mark, (x, y): (f64, f64)) -> (f64, f64) {
        let (w, h) = self.open.as_ref().map_or((0.0, 0.0), |o| o.paper.size(m.page));
        let r = m.side() / 2.0;
        (x.clamp(r, (w - r).max(r)), y.clamp(r, (h - r).max(r)))
    }

    fn swap(&mut self, back: bool, cx: &mut Context<Self>) {
        self.selected = None;
        let Some(o) = &mut self.open else { return };
        let (from, to) = if back { (&mut o.past, &mut o.future) } else { (&mut o.future, &mut o.past) };
        if let Some(m) = from.pop() {
            to.push(std::mem::replace(&mut o.marks, m));
            o.saved = false;
            self.stale = true;
            cx.notify();
        }
    }

    pub(crate) fn undo(&mut self, cx: &mut Context<Self>) {
        self.swap(true, cx)
    }

    fn remove(&mut self, i: usize, cx: &mut Context<Self>) {
        self.selected = None;
        self.change(cx, |m| {
            if i < m.len() {
                m.remove(i);
            }
        });
    }

    /// 押した印の数。
    pub fn count(&self) -> usize {
        self.open.as_ref().map_or(0, |o| o.marks.len())
    }

    /// 選んだ印を、矢印のキーで 0.5 mm ずつ動かす。
    fn nudge(&mut self, by: (f64, f64), cx: &mut Context<Self>) -> bool {
        let Some((i, m)) = self.selected.and_then(|i| Some((i, self.open.as_ref()?.marks.get(i)?.clone()))) else { return false };
        let k = 0.5 * PT_PER_MM;
        let at = self.within(&m, (m.at.0 + by.0 * k, m.at.1 + by.1 * k));
        self.change(cx, |v| v[i].at = at);
        true
    }

    /// キー（画面の枠組みから渡る）。→ 使ったか
    pub(crate) fn key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        if self.open.is_none() {
            return false;
        }
        let m = ev.keystroke.modifiers;
        let ctrl = m.control || m.platform;
        match ev.keystroke.key.as_str() {
            "z" if ctrl && m.shift => self.swap(false, cx),
            "z" if ctrl => self.undo(cx),
            "y" if ctrl => self.swap(false, cx),
            "s" if ctrl => self.save(cx),
            "o" if ctrl => cx.emit(Event::Pick),
            "delete" | "backspace" if !ctrl => match self.selected {
                Some(i) => self.remove(i, cx),
                None => return false,
            },
            "escape" if self.selected.is_some() => {
                self.selected = None;
                cx.notify();
            }
            "pageup" => self.step_page(-1, cx),
            "pagedown" => self.step_page(1, cx),
            "left" => return self.nudge((-1.0, 0.0), cx),
            "right" => return self.nudge((1.0, 0.0), cx),
            "up" => return self.nudge((0.0, -1.0), cx),
            "down" => return self.nudge((0.0, 1.0), cx),
            _ => return false,
        }
        true
    }

    /// 撮影の場面（見本の PDF に、社印と担当印を押した所・これから押す所）。
    pub(crate) fn scene(&mut self, name: &str, cx: &mut Context<Self>) {
        self.stamp = 2;
        self.press((518.0, 178.0), cx);
        self.stamp = 0;
        self.press((507.5, 510.5), cx);
        self.selected = None;
        match name {
            "press" => self.selected = Some(1),
            "press-hover" => (self.stamp, self.hover) = (1, Some((444.0, 511.0))),
            "press-wide" => {
                (self.stamp, self.hover) = (1, Some((444.0, 511.0)));
                self.look(true, None, cx);
            }
            "press-saved" => self.save(cx),
            "press-blank" => (0..2).for_each(|_| self.undo(cx)),
            _ => {}
        }
        cx.notify();
    }

    /// 見る大きさを変える。大きくするときは、at（pt。無ければ、選んだ印・最後に押した印の所）を真ん中に出す。
    fn look(&mut self, wide: bool, at: Option<f64>, cx: &mut Context<Self>) {
        if self.wide == wide {
            return;
        }
        let marks = self.open.as_ref().map_or(&[][..], |o| &o.marks);
        let page = self.open.as_ref().map_or(0, |o| o.page);
        let mark = self.selected.and_then(|i| marks.get(i)).or_else(|| marks.iter().rev().find(|m| m.page == page));
        self.focus = wide.then(|| at.or(mark.map(|m| m.at.1))).flatten();
        self.wide = wide;
        cx.notify();
    }

    // ------------------------------------------------------------ 指

    /// 窓の中の位置 → 紙の上の場所（pt。紙の外なら None）。
    fn spot(&self, p: Point<Pixels>) -> Option<(f64, f64)> {
        let (b, o) = (self.place.get()?, self.open.as_ref()?);
        let k = o.paper.size(o.page).0 / f64::from(f32::from(b.size.width).max(1.0));
        Some((f64::from(f32::from(p.x - b.left())) * k, f64::from(f32::from(p.y - b.top())) * k))
    }

    /// その場所にある印（上に重ねた物から）。
    fn mark_at(&self, at: (f64, f64)) -> Option<usize> {
        let o = self.open.as_ref()?;
        (0..o.marks.len()).rev().find(|i| o.marks[*i].hit(o.page, at))
    }

    fn down(&mut self, ev: &MouseDownEvent, cx: &mut Context<Self>) {
        let Some(at) = self.spot(ev.position) else { return };
        self.free = ev.modifiers.alt;
        match self.mark_at(at) {
            Some(index) => {
                let marks = self.open.as_ref().map(|o| o.marks.clone()).unwrap_or_default();
                let c = marks[index].at;
                self.selected = Some(index);
                self.moving = Some(Move { index, off: (at.0 - c.0, at.1 - c.1), before: marks });
                self.hover = None;
            }
            None => self.press(at, cx),
        }
        cx.notify();
    }

    fn drag(&mut self, ev: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some(at) = self.spot(ev.position) else { return };
        let free = std::mem::replace(&mut self.free, ev.modifiers.alt);
        if let Some(mv) = self.moving.as_ref().filter(|_| ev.pressed_button == Some(MouseButton::Left)) {
            let (i, to) = (mv.index, (at.0 - mv.off.0, at.1 - mv.off.1));
            let Some(m) = self.open.as_ref().and_then(|o| o.marks.get(i)).cloned() else { return };
            let to = self.within(&m, self.aim(m.side(), to).0);
            if let Some(m) = self.open.as_mut().and_then(|o| o.marks.get_mut(i)) {
                m.at = to;
            }
            self.stale = true;
            cx.notify();
            return;
        }
        let (w, h) = self.open.as_ref().map_or((0.0, 0.0), |o| o.paper.size(o.page));
        let on = (0.0..w).contains(&at.0) && (0.0..h).contains(&at.1) && self.mark_at(at).is_none();
        let next = on.then_some(at);
        if next != self.hover || free != self.free {
            self.hover = next;
            cx.notify();
        }
    }

    fn up(&mut self, cx: &mut Context<Self>) {
        let Some(mv) = self.moving.take() else { return };
        if let Some(o) = &mut self.open {
            // 押しただけ（動いていない）なら、元に戻す物に数えない
            if o.marks.get(mv.index).map(|m| m.at) != mv.before.get(mv.index).map(|m| m.at) {
                o.past.push(mv.before);
                o.future.clear();
                o.saved = false;
            }
        }
        cx.notify();
    }

    // ------------------------------------------------------------ 絵

    /// 使わなくなった絵を手放す。
    pub(crate) fn sweep(&mut self, window: &mut Window) {
        for i in self.old.drain(..) {
            let _ = window.drop_image(i);
        }
    }

    /// いまのページを幅 w（px）で描いた絵を用意し（裏の糸）、印を重ねる。
    fn ensure_shown(&mut self, w: u32, cx: &mut Context<Self>) {
        let Some(o) = &self.open else { return };
        let want = (o.page, w);
        let have = self.drawn.as_ref().map(|(p, w, _)| (*p, *w));
        if have != Some(want) && self.asked != Some(want) {
            self.asked = Some(want);
            let paper = o.paper.clone();
            let k = f64::from(w) / paper.size(o.page).0.max(1.0);
            let t = cx.background_executor().spawn({
                let paper = paper.clone();
                async move { paper.draw(want.0, k as f32) }
            });
            cx.spawn(async move |this, cx| {
                let r = t.await;
                this.update(cx, |me, cx| {
                    if me.asked != Some(want) || !me.open.as_ref().is_some_and(|o| Arc::ptr_eq(&o.paper, &paper)) {
                        return;
                    }
                    match r {
                        Ok(pm) => (me.drawn, me.stale) = (Some((want.0, want.1, Arc::new(pm))), true),
                        Err(e) => cx.emit(Event::Say(e, true)),
                    }
                    cx.notify();
                })
                .ok();
            })
            .detach();
        }
        if !self.stale {
            return;
        }
        let Some((page, _, pm)) = self.drawn.as_ref().filter(|d| d.0 == o.page) else {
            self.old.extend(self.shown.take());
            return;
        };
        let k = f64::from(pm.width()) / o.paper.size(*page).0.max(1.0);
        let mut all = pm.as_ref().clone();
        for m in o.marks.iter().filter(|m| m.page == *page) {
            let side = (m.side() * k).round().max(1.0);
            let stamp = ink_of(&mut self.inks, &m.stamp, side as u32);
            let corner = |v: f64| (v * k - side / 2.0).round() as i32;
            pdf::ink(&mut all, &stamp, (corner(m.at.0), corner(m.at.1)));
        }
        let next = imaging::opaque(&all);
        self.old.extend(std::mem::replace(&mut self.shown, next));
        self.stale = false;
        self.ink_leaves();
    }

    /// ページの見本にも、押した印を重ねる（印の変わったページだけ）。
    fn ink_leaves(&mut self) {
        let Some(o) = &mut self.open else { return };
        for (i, leaf) in o.leaves.iter_mut().enumerate() {
            let Some(leaf) = leaf else { continue };
            let marks: Vec<Mark> = o.marks.iter().filter(|m| m.page == i).cloned().collect();
            if marks == leaf.marks {
                continue;
            }
            let k = f64::from(leaf.page.width()) / o.paper.size(i).0.max(1.0);
            let mut all = leaf.page.clone();
            for m in &marks {
                let side = (m.side() * k).round().max(1.0);
                let corner = |v: f64| (v * k - side / 2.0).round() as i32;
                pdf::ink(&mut all, &imaging::stamp_at(&m.stamp, side as u32), (corner(m.at.0), corner(m.at.1)));
            }
            self.old.extend(std::mem::replace(&mut leaf.shown, imaging::opaque(&all)));
            leaf.marks = marks;
        }
    }

    /// 枠を探す絵を用意する（裏の糸）。
    fn ensure_map(&mut self, cx: &mut Context<Self>) {
        let Some(o) = self.open.as_ref().filter(|_| self.map.is_none()) else { return };
        let (page, paper) = (o.page, o.paper.clone());
        let t = cx.background_executor().spawn({
            let paper = paper.clone();
            async move { paper.draw(page, MAP) }
        });
        // 描き終わるまでは空の絵（枠なし）を置き、2 度頼まない
        self.map = Pixmap::new(1, 1).map(|pm| (page, Arc::new(pm)));
        cx.spawn(async move |this, cx| {
            let Ok(pm) = t.await else { return };
            this.update(cx, |me, cx| {
                if me.open.as_ref().is_some_and(|o| o.page == page && Arc::ptr_eq(&o.paper, &paper)) {
                    me.map = Some((page, Arc::new(pm)));
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    /// 押す前の印の見本（紙に重なる物と同じ大きさの画素で描く）。
    fn ghost(&mut self, side: u32) -> Option<Arc<RenderImage>> {
        let s = &self.stamps.get(self.stamp)?.s;
        if !self.ghost.as_ref().is_some_and(|g| g.0 == *s && g.1 == side) {
            let next = imaging::clear(&imaging::stamp_at(s, side))?;
            self.old.extend(self.ghost.replace((s.clone(), side, next)).map(|g| g.2));
        }
        self.ghost.as_ref().map(|g| g.2.clone())
    }

    // ------------------------------------------------------------ 描く

    /// 上の帯: 開く・PDF の名前（左）・元に戻す・見る大きさ・保存（右）。
    fn bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let o = self.open.as_ref();
        let (undo, redo) = (o.is_some_and(|o| !o.past.is_empty()), o.is_some_and(|o| !o.future.is_empty()));
        let n = self.count();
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
        let look = seg().children([(false, "全体"), (true, "幅いっぱい")].map(|(wide, name)| {
            seg_btn(format!("press-look-{name}"), name, self.wide == wide)
                .px(u(9.))
                .h(u(26.))
                .text_size(u(fs::SM))
                .on_click(cx.listener(move |this, _, _, cx| this.look(wide, None, cx)))
        }));
        let kept = o.filter(|o| o.saved && n > 0 && self.busy.is_none()).and_then(|o| o.kept.clone());
        let save = match (self.busy, n) {
            (Some(b), _) => b.to_string(),
            (_, 0) => "保存（印を押すと使えます）".to_string(),
            (_, n) => format!("印を {n} 個押した PDF を保存"),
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
                div()
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap(u(10.))
                    .child(back_button(cx))
                    .child(self.pick_button("別の PDF を開く", cx))
                    .children(o.map(|o| {
                        div()
                            .id("pressName")
                            .min_w_0()
                            .truncate()
                            .font_weight(FontWeight::BOLD)
                            .tooltip(tip(o.path.display().to_string()))
                            .child(o.name.clone())
                    }))
                    .when(kept.is_some(), |d| {
                        d.child(
                            div()
                                .flex()
                                .flex_none()
                                .items_center()
                                .gap(u(4.))
                                .text_size(u(fs::SM))
                                .text_color(rgb(pal::GOOD))
                                .child(icon(Ic::Check, 15.0, pal::GOOD))
                                .child("保存済み"),
                        )
                    }),
            )
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(u(8.))
                    .child(look)
                    .child(
                        step("pressUndo", Ic::Undo2, !undo, "元に戻す（Ctrl+Z）")
                            .on_click(cx.listener(|this, _, _, cx| this.swap(true, cx))),
                    )
                    .child(
                        step("pressRedo", Ic::Redo2, !redo, "やり直す（Ctrl+Y）")
                            .on_click(cx.listener(|this, _, _, cx| this.swap(false, cx))),
                    )
                    .child(
                        match kept.clone() {
                            // 保存の済んだ所には、次にすること（渡す・確かめる）を置く
                            Some(at) => btn("pressShow", "保存した所を開く")
                                .tooltip(tip(at.clone()))
                                .on_click(cx.listener(move |_, _, _, cx| show_in_folder(at.clone(), cx))),
                            None => btn_primary_if(n > 0 && self.busy.is_none(), "pressSave", save)
                                .tooltip(tip("元の PDF の隣に、別の名前（…_印.pdf）で保存（Ctrl+S）。元の PDF は変わりません"))
                                .on_click(cx.listener(|this, _, _, cx| this.save(cx))),
                        }
                        .py(u(6.))
                        .min_w(u(208.)),
                    ),
            )
    }

    fn pick_button(&self, name: &'static str, cx: &mut Context<Self>) -> gpui::Stateful<Div> {
        btn_small("pressPick", div().flex().items_center().gap(u(6.)).child(icon(Ic::FileText, 16.0, pal::ACCENT)).child(name))
            .flex_none()
            .tooltip(tip("PDF を選ぶ（Ctrl+O）。窓の上に PDF を落としても開けます"))
            .on_click(cx.listener(|_, _, _, cx| cx.emit(Event::Pick)))
    }

    /// 左の印の列（選んだ印を、紙を押した所に押す）。
    fn rail(&self, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("pressStamps")
            .flex()
            .flex_col()
            .flex_none()
            .w(u(STAMPS))
            .h_full()
            .overflow_y_scroll()
            .gap(u(8.))
            .p(u(12.))
            .border_r_1()
            .border_color(rgb(pal::LINE))
            .bg(rgb(pal::PANEL))
            .child(hint("押す印"))
            .children((0..self.stamps.len()).map(|i| self.stamp_card(i, cx)))
    }

    fn stamp_card(&self, i: usize, cx: &mut Context<Self>) -> impl IntoElement {
        let (s, on) = (&self.stamps[i], self.stamp == i);
        div()
            .id(format!("press-stamp-{i}"))
            .flex()
            .flex_none()
            .items_center()
            .gap(u(10.))
            .p(u(8.))
            .rounded(u(9.))
            .border_2()
            .border_color(rgb(if on { pal::ACCENT } else { pal::LINE }))
            .bg(rgb(if on { pal::ACCENT_SOFT } else { pal::PANEL }))
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, _, cx| {
                (this.stamp, this.selected) = (i, None);
                cx.notify();
            }))
            .child(
                div()
                    .flex_none()
                    .size(u(44.))
                    .when_some(s.clear.clone(), |d, im| d.child(img(im).size_full().object_fit(ObjectFit::Contain))),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .min_w_0()
                    .child(div().truncate().text_size(u(fs::SM)).when(on, |d| d.font_weight(FontWeight::BOLD)).child(s.name.clone()))
                    .child(hint(format!("{} mm", s.s.size()))),
            )
    }

    /// 使い方（知らせが出ている間は、それと入れ替える）。
    fn guide(&self) -> impl IntoElement {
        let framed = self.framed().is_some();
        let text = match (&self.selected, self.count()) {
            _ if framed => "枠の真ん中に合わせます。Alt を押している間は、合わせません",
            (Some(_), _) => "持って動かす・矢印のキーで 0.5 mm ずつ・Delete で消す",
            (_, 0) => "左で印を選び、紙の押したい所を押す。Ctrl を押しながらホイールで、そこを大きく見られます",
            _ => "続けて押せます。押した印は、持って動かせます",
        };
        div().flex().flex_none().items_center().gap(u(14.)).h(u(46.)).px(u(16.)).child(match self.said.clone() {
            Some(text) => {
                div().flex().flex_1().min_w_0().justify_end().child(toast_box(false).child(div().min_w_0().truncate().child(text)))
            }
            None => div().flex().flex_1().min_w_0().items_center().gap(u(14.)).text_size(u(fs::SM)).text_color(rgb(pal::MUTED)).child(text),
        })
    }

    /// 電子署名のある PDF を開いている間の断り（知らせや使い方と入れ替わらない所に出す）。
    fn signed(&self) -> Option<impl IntoElement> {
        self.open.as_ref().filter(|o| o.paper.signed).map(|_| {
            div()
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .h(u(SIGNED))
                .px(u(16.))
                .border_b_1()
                .border_color(rgb(pal::WARN_LINE))
                .bg(rgb(pal::WARN_SOFT))
                .text_size(u(fs::SM))
                .text_color(rgb(pal::WARN))
                .child("電子署名のある PDF です。印を足すと、見るアプリに「署名の後に変更された」と表示されます")
        })
    }

    /// 印が合っている枠（これから押す印・持って動かしている印）。
    fn framed(&self) -> Option<Frame> {
        let o = self.open.as_ref()?;
        let (side, at) = match (&self.moving, self.hover) {
            (Some(mv), _) => o.marks.get(mv.index).map(|m| (m.side(), m.at))?,
            (_, Some(at)) => (self.stamps.get(self.stamp)?.s.size() * PT_PER_MM, at),
            _ => return None,
        };
        self.aim(side, at).1
    }

    /// 紙（ページの絵と、押す前の印の見本・選んだ印の枠）。room は使える幅と高さ。
    fn sheet(&mut self, room: (f32, f32), window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let o = self.open.as_ref()?;
        let (pw, ph) = o.paper.size(o.page);
        let (zoom, dpr) = (f32::from(u(1.0)), window.scale_factor());
        let by_width = room.0 * zoom / pw as f32;
        let k = if self.wide { by_width.min(3.0) } else { by_width.min(room.1 * zoom / ph as f32) };
        let (w, h) = (px(pw as f32 * k), px(ph as f32 * k));
        if let Some(y) = self.focus.take() {
            let over = (ph as f32 * k - room.1 * zoom).max(0.0);
            self.scroll.set_offset(point(px(0.0), px(-(y as f32 * k - room.1 * zoom / 2.0).clamp(0.0, over))));
        }
        self.ensure_shown((f32::from(w) * dpr).round() as u32, cx);
        self.ensure_map(cx);
        let side = self.stamps.get(self.stamp).map_or(1.0, |s| s.s.size() * PT_PER_MM);
        let ghost = self
            .hover
            .filter(|_| self.moving.is_none())
            .map(|at| (self.aim(side, at).0, self.ghost((side as f32 * k * dpr).round() as u32)));
        let framed = self.framed();
        let o = self.open.as_ref()?;
        let square = |at: (f64, f64), side: f64| {
            let f = |v: f64| px((v - side / 2.0) as f32 * k);
            div().absolute().left(f(at.0)).top(f(at.1)).size(px(side as f32 * k))
        };
        let frame = framed.map(|f| {
            let v = |a: f64| px(a as f32 * k);
            let edge = div().absolute().left(v(f.0)).top(v(f.1)).w(v(f.2 - f.0)).h(v(f.3 - f.1));
            edge.border_2().border_color(rgb(pal::FOCUS)).bg(gpui::rgba(pal::READ))
        });
        let ghost = ghost.map(|(at, pic)| {
            square(at, side).opacity(0.7).when_some(pic, |d, im| d.child(img(im).size_full().object_fit(ObjectFit::Fill)))
        });
        let ring = self.selected.and_then(|i| o.marks.get(i)).filter(|m| m.page == o.page).map(|m| {
            let i = self.selected.unwrap_or(0);
            square(m.at, m.side() + 8.0 / f64::from(k)).border_1().border_dashed().border_color(rgb(pal::FOCUS)).child(
                div()
                    .id("pressRemove")
                    .absolute()
                    .top(u(-25.))
                    .right(u(-25.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(u(24.))
                    .rounded_full()
                    .border_1()
                    .border_color(rgb(pal::CHIP_LINE))
                    .bg(rgb(pal::PANEL))
                    .shadow_sm()
                    .cursor_pointer()
                    .occlude()
                    .tooltip(tip("この印を消す（Delete）"))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |this, _, _, cx| this.remove(i, cx)))
                    .child(icon(Ic::X, 13.0, pal::TEXT)),
            )
        });
        let place = self.place.clone();
        let busy = self.shown.is_none().then(|| {
            div().absolute().size_full().flex().items_center().justify_center().text_color(rgb(pal::MUTED)).child("ページを開いています…")
        });
        let over = self.hover.is_none();
        Some(
            div()
                .id("pressSheet")
                .relative()
                .flex_none()
                .w(w)
                .h(h)
                .bg(rgb(pal::PAPER))
                .shadow_md()
                .cursor(if over { CursorStyle::OpenHand } else { CursorStyle::Crosshair })
                .on_mouse_down(MouseButton::Left, cx.listener(|this, ev: &MouseDownEvent, _, cx| this.down(ev, cx)))
                .on_scroll(cx.listener(|this, ev: &ScrollEvent, _, cx| {
                    // Ctrl を押しながらのホイールで、指の所を大きく見る・全体に戻す
                    if ev.modifiers.control || ev.modifiers.platform {
                        cx.stop_propagation();
                        let up = f32::from(ev.delta.pixel_delta(px(20.0)).y) > 0.0;
                        this.look(up, this.spot(ev.position).map(|s| s.1), cx);
                    }
                }))
                .child(canvas(|_, _, _| {}, move |b, _, _, _| place.set(Some(b))).absolute().size_full())
                .when_some(self.shown.clone(), |d, im| d.child(img(im).absolute().size_full().object_fit(ObjectFit::Fill)))
                .children(busy)
                .children(frame)
                .children(ghost)
                .children(ring)
                .into_any_element(),
        )
    }

    /// 右のページの並び（押した印と、その数つき。押すとそのページを開く）。
    fn pages(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let o = self.open.as_ref()?;
        let tiles = o.leaves.iter().enumerate().map(|(i, leaf)| {
            let (on, n) = (o.page == i, o.marks.iter().filter(|m| m.page == i).count());
            div()
                .id(format!("press-page-{i}"))
                .relative()
                .flex()
                .flex_col()
                .flex_none()
                .items_center()
                .gap(u(3.))
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| this.turn(i, cx)))
                .child(
                    div()
                        .w(u(80.))
                        .h(u(106.))
                        .overflow_hidden()
                        .rounded(u(4.))
                        .border_2()
                        .border_color(rgb(if on { pal::ACCENT } else { pal::CHIP_LINE }))
                        .bg(rgb(pal::PANEL))
                        .when_some(leaf.as_ref().and_then(|l| l.shown.clone()), |d, im| {
                            d.child(img(im).size_full().object_fit(ObjectFit::Contain))
                        }),
                )
                .child(div().text_size(u(fs::XS)).text_color(rgb(if on { pal::ACCENT } else { pal::MUTED })).child((i + 1).to_string()))
                .when(n > 0, |d| d.child(count_badge(n).absolute().top(u(-4.)).right(u(-7.))))
        });
        Some(
            div()
                .flex()
                .flex_col()
                .flex_none()
                .items_center()
                .w(u(PAGES))
                .h_full()
                .gap(u(8.))
                .py(u(12.))
                .border_l_1()
                .border_color(rgb(pal::LINE))
                .bg(rgb(pal::CHIP))
                .child(hint(format!("ページ {} / {}", o.page + 1, o.leaves.len())).flex_none())
                .child(
                    div()
                        .id("pressPages")
                        .flex()
                        .flex_col()
                        .flex_1()
                        .w_full()
                        .min_h_0()
                        .items_center()
                        .gap(u(10.))
                        .pt(u(5.))
                        .overflow_y_scroll()
                        .children(tiles),
                ),
        )
    }

    /// まだ開いていないときの画面。
    fn empty(&self, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .flex_1()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(u(18.))
            .child(div().p(u(18.)).rounded(u(20.)).bg(rgb(pal::ACCENT_SOFT)).child(icon(Ic::FileText, 44.0, pal::ACCENT)))
            .child(div().text_size(u(20.)).font_weight(FontWeight::BOLD).child("PDF を開いて、押したい所に印を押せます"))
            .child(
                btn_primary("pressFirst", self.busy.unwrap_or("PDF を選ぶ…"))
                    .px(u(26.))
                    .py(u(12.))
                    .text_size(u(fs::LG))
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(Event::Pick))),
            )
            .child(hint("この窓の上に PDF を落としても開けます。元の PDF は変えず、別の名前で保存します").text_size(u(fs::SM)))
    }
}

/// 印を作る画面へ戻る口（PDF を開く前も後も、同じ所に）。
fn back_button(cx: &mut Context<PressView>) -> gpui::Stateful<Div> {
    btn_small("pressBack", "← 印を作る").flex_none().on_click(cx.listener(|_, _, _, cx| cx.emit(Event::Back)))
}

/// 保存したファイルを、フォルダの窓で見せる。
fn show_in_folder(at: String, cx: &mut Context<PressView>) {
    ask(
        cx,
        move |b| b.reveal(std::path::Path::new(&at)),
        |_, r: Result<(), String>, cx| {
            if let Err(e) = r {
                cx.emit(Event::Say(e, true))
            }
        },
    );
}

/// 数の丸。
fn count_badge(n: usize) -> Div {
    div()
        .flex()
        .items_center()
        .justify_center()
        .min_w(u(18.))
        .h(u(18.))
        .px(u(4.))
        .rounded_full()
        .bg(rgb(pal::ACCENT))
        .text_color(rgb(pal::ON_FILL))
        .text_size(u(fs::XS))
        .font_weight(FontWeight::BOLD)
        .child(n.to_string())
}

/// 印の絵（同じ印・同じ大きさは描き直さない。動かしている間も軽い）。
fn ink_of(inks: &mut Vec<(Arc<Settings>, u32, Arc<Pixmap>)>, s: &Arc<Settings>, side: u32) -> Arc<Pixmap> {
    if let Some(i) = inks.iter().find(|i| i.1 == side && *i.0 == **s) {
        return i.2.clone();
    }
    if inks.len() >= 16 {
        inks.remove(0);
    }
    let pm = Arc::new(imaging::stamp_at(s, side));
    inks.push((s.clone(), side, pm.clone()));
    pm
}

/// 押した印を、PDF に書き足す物にする（同じ印の絵は 1 度だけ作る）。
fn puts(marks: &[Mark]) -> Vec<Put> {
    let mut made: Vec<(Arc<Settings>, Arc<Pixmap>)> = vec![];
    marks
        .iter()
        .map(|m| {
            let image = made.iter().find(|(s, _)| **s == *m.stamp).map(|(_, i)| i.clone()).unwrap_or_else(|| {
                let i = Arc::new(render(&m.stamp, m.stamp.export_px(), Opts::default(), None));
                made.push((m.stamp.clone(), i.clone()));
                i
            });
            let side = m.side();
            Put { page: m.page, at: (m.at.0 - side / 2.0, m.at.1 - side / 2.0), size: (side, side), image }
        })
        .collect()
}

impl Render for PressView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let root = div().id("press").flex().flex_col().size_full().min_h_0();
        if self.open.is_none() {
            let back = div().flex().flex_none().px(u(16.)).py(u(8.)).border_b_1().border_color(rgb(pal::LINE)).bg(rgb(pal::PANEL));
            let back = back.child(back_button(cx));
            return root.child(back).child(self.empty(cx));
        }
        let zoom = f32::from(u(1.0));
        let vs = window.viewport_size();
        let (w, h) = (f32::from(vs.width) / zoom, f32::from(vs.height) / zoom);
        let paper = self.sheet(
            (
                w - STAMPS - PAGES - 48.0,
                (h - 190.0 - if self.open.as_ref().is_some_and(|o| o.paper.signed) { SIGNED } else { 0.0 }).max(120.0),
            ),
            window,
            cx,
        );
        let room = div().id("pressRoom").track_scroll(&self.scroll).flex_1().min_h_0().overflow_y_scroll().flex().flex_col().items_center();
        let middle = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .children(self.signed())
            .child(self.guide())
            .child(room.child(div().flex_none().my_auto().pb(u(12.)).children(paper)));
        root.on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _, cx| this.drag(ev, cx)))
            .on_mouse_up(MouseButton::Left, cx.listener(|this, _: &MouseUpEvent, _, cx| this.up(cx)))
            .on_mouse_up_out(MouseButton::Left, cx.listener(|this, _: &MouseUpEvent, _, cx| this.up(cx)))
            .child(self.bar(cx))
            .child(div().flex().flex_1().min_h_0().child(self.rail(cx)).child(middle).children(self.pages(cx)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::{MainView, Page};
    use gpui::HeadlessAppContext;

    fn on<R>(cx: &mut HeadlessAppContext, f: impl FnOnce(&mut PressView, &mut Context<PressView>) -> R) -> R {
        let out = cx.update(|cx| crate::on_main(cx, |me: &mut MainView, cx| me.press.clone().update(cx, f))).expect("画面がありません");
        cx.run_until_parked();
        out
    }

    /// いま出ている知らせ。
    fn said(cx: &mut HeadlessAppContext) -> (String, bool) {
        cx.update(|cx| crate::on_main(cx, |me, _| me.toast_text())).flatten().unwrap_or_default()
    }

    /// 見本の PDF を開いた画面。
    fn open(name: &'static str) -> HeadlessAppContext {
        let mut cx = crate::demo::headless(1280., 720.).0;
        cx.update(|cx| {
            crate::on_main(cx, |me, cx| {
                (me.page, me.pressing) = (Page::Stamp, true);
                me.sync_capture(cx);
            })
        });
        on(&mut cx, |v, cx| v.read(name.into(), || Ok(pdf::sample()), cx));
        cx
    }

    fn places(v: &PressView) -> Vec<(usize, (f64, f64))> {
        v.open.as_ref().map_or(vec![], |o| o.marks.iter().map(|m| (m.page, m.at)).collect())
    }

    /// 押す・ページを替えて押す・元に戻す・やり直す・消す。紙からははみ出さない。
    #[test]
    fn stamps_are_pressed_and_undone() {
        let mut cx = open("/書類/見積書.pdf");
        let r = 10.5 * PT_PER_MM / 2.0;
        let all = on(&mut cx, |v, cx| {
            v.press((100.0, 700.0), cx);
            v.press((1.0, 1.0), cx);
            v.turn(1, cx);
            v.press((200.0, 200.0), cx);
            let mut all = vec![places(v)];
            v.undo(cx);
            v.undo(cx);
            all.push(places(v));
            v.swap(false, cx);
            all.push(places(v));
            v.remove(0, cx);
            all.push(places(v));
            all
        });
        let (a, b, c) = ((0, (100.0, 700.0)), (0, (r, r)), (1, (200.0, 200.0)));
        assert_eq!(all, [vec![a, b, c], vec![a], vec![a, b], vec![b]]);
    }

    /// 枠（承認・担当 などの欄）の中を押すと、真ん中に合う。Alt の間と、枠の無い所では、押した所のまま。
    #[test]
    fn stamps_settle_in_the_middle_of_a_frame() {
        let mut cx = open("/書類/見積書.pdf");
        on(&mut cx, |v, cx| v.ensure_map(cx));
        let (framed, free, outside) = on(&mut cx, |v, cx| {
            v.press((430.0, 500.0), cx);
            v.free = true;
            v.press((430.0, 500.0), cx);
            v.free = false;
            v.press((300.0, 700.0), cx);
            let p = places(v);
            (p[0].1, p[1].1, p[2].1)
        });
        assert!((framed.0 - 444.5).abs() < 1.0 && (framed.1 - 510.5).abs() < 1.0, "{framed:?}");
        assert_eq!((free, outside), ((430.0, 500.0), (300.0, 700.0)));
        // 同じ枠をもう 1 度押しても、同じ印は重ならない（それを選ぶ）。別の印なら押せる
        let (same, other) = on(&mut cx, |v, cx| {
            v.press((455.0, 530.0), cx);
            let same = (v.count(), v.selected);
            v.stamp = 1;
            v.press((455.0, 530.0), cx);
            (same, v.count())
        });
        assert_eq!((same, other), ((3, Some(0)), 4));
    }

    /// 保存すると、元の名前に「_印」を付けた物ができる。保存する前に別の PDF を開いても、前の PDF と印に戻せる。
    #[test]
    fn saved_beside_the_original_and_unsaved_work_is_kept() {
        let mut cx = open("/書類/見積書.pdf");
        on(&mut cx, |v, cx| v.save(cx)); // 何も押していなければ、保存しない
        assert_eq!(said(&mut cx).0, "");
        on(&mut cx, |v, cx| {
            v.press((300.0, 300.0), cx);
            v.save(cx)
        });
        assert!(said(&mut cx).0.ends_with("見積書_印.pdf"), "{:?}", said(&mut cx));
        assert!(on(&mut cx, |v, _| v.open.as_ref().unwrap().saved));
        on(&mut cx, |v, cx| {
            v.save(cx);
            assert!(v.busy.is_none(), "変えていなければ、もう 1 つ作らない");
        });

        on(&mut cx, |v, cx| {
            v.press((100.0, 300.0), cx);
            v.read("/書類/請求書.pdf".into(), || Ok(pdf::sample()), cx)
        });
        assert_eq!(on(&mut cx, |v, _| (v.open.as_ref().unwrap().name.clone(), v.count())), ("請求書.pdf".into(), 0));
        on(&mut cx, |v, cx| v.restore(cx));
        assert_eq!(on(&mut cx, |v, _| (v.open.as_ref().unwrap().name.clone(), v.count())), ("見積書.pdf".into(), 2));
    }

    /// 更新で開き直す前に、保存していない印（1 つ前の PDF の物も）を保存する。保存済みの物は、もう 1 度は保存しない。
    #[test]
    fn unsaved_stamps_are_saved_before_restarting() {
        let mut cx = open("/書類/見積書.pdf");
        on(&mut cx, |v, cx| {
            v.press((300.0, 300.0), cx);
            v.read("/書類/請求書.pdf".into(), || Ok(pdf::sample()), cx)
        });
        on(&mut cx, |v, cx| v.press((300.0, 300.0), cx));
        cx.update(|cx| crate::on_main(cx, |me, cx| me.save_unsaved(cx))).unwrap().unwrap();
        let kept = |v: &mut PressView| [v.last.as_deref(), v.open.as_ref()].map(|o| o.and_then(|o| o.kept.clone()));
        let first = on(&mut cx, |v, _| kept(v));
        assert!(
            first[0].as_ref().unwrap().ends_with("見積書_印.pdf") && first[1].as_ref().unwrap().ends_with("請求書_印.pdf"),
            "{first:?}"
        );
        on(&mut cx, |v, _| v.open.as_mut().unwrap().kept = None);
        cx.update(|cx| crate::on_main(cx, |me, cx| me.save_unsaved(cx))).unwrap().unwrap();
        assert_eq!(on(&mut cx, |v, _| kept(v))[1], None);
    }

    /// 開けない物は、いま開いている PDF を閉じずに、わけを言う。
    #[test]
    fn what_cannot_be_read_leaves_the_open_one() {
        let mut cx = open("/書類/見積書.pdf");
        on(&mut cx, |v, cx| v.read("/書類/写真.png".into(), || Ok(b"PNG".to_vec()), cx));
        assert_eq!(on(&mut cx, |v, _| v.open.as_ref().unwrap().name.clone()), "見積書.pdf");
        let (text, err) = said(&mut cx);
        assert!(err && text.contains("PDF"), "{text}");
    }
}
