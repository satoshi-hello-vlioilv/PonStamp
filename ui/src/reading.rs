//! 撮った画像の字を使う: 文字のコピー（道具「文字をコピー」）と、隠した方がよい所の候補（道具「モザイク」）。
//!
//! 読み取りは 1 枚につき 1 回だけ、撮ったままの画像を裏の糸で読む（書き込むたびに読み直さない）。モザイクの下・切り抜いた
//! 外の字は、使う前に除く。だから元に戻せば、候補も自然に戻る。

use crate::api::ask;
use crate::capture::{CaptureView, Event};
use crate::icons::{icon, Ic};
use crate::theme::{fs, pal, u};
use crate::widgets::{btn_found_small, btn_quiet, btn_small, tip};
use gpui::prelude::*;
use gpui::{div, rgb, rgba, AnyElement, Bounds, Context, FontWeight, MouseButton, Pixels};
use ps_core::shot::secret::{self, Found};
use ps_core::shot::text::{paste, spans, Word};
use ps_core::shot::{Area, Mark, Shape, Tool};

/// これより短い引きずりは「押しただけ」（その行）と見る（画素）。
const CLICK: i32 = 6;
/// 字のこれだけがモザイクに掛かっていたら、コピーしない（割合）。
const VEILED: f32 = 0.25;
/// 候補のこれだけがモザイクに掛かっていたら、もう隠したと見る（割合）。
const HIDDEN: f32 = 0.95;

/// 1 枚の画像の、読み取りの様子。
#[derive(Default)]
pub(crate) enum Read {
    #[default]
    Not,
    Busy,
    Done(Text),
    Failed(String),
}

/// 読み取った字と、隠す候補（場所は、撮ったままの画像の座標）。
pub(crate) struct Text {
    words: Vec<Word>,
    found: Vec<Candidate>,
}

pub(crate) struct Candidate {
    f: Found,
    /// 隠すか（枠を押すと外せる）
    on: bool,
}

/// 文字をコピーするための囲み。コピーした後も、選んだ所として残す（どこをコピーしたかが分かり、Ctrl+C でもう 1 度コピーできる）。
pub(crate) struct Lasso {
    from: (f32, f32),
    to: (f32, f32),
    /// 囲み終えた（まだ読んでいる途中なら、読み終えてからコピーする）
    done: bool,
}

impl Lasso {
    fn area(&self) -> Area {
        let i = |p: (f32, f32)| (p.0.round() as i32, p.1.round() as i32);
        Area::between(i(self.from), i(self.to))
    }
}

fn grow(a: Area, by: i32) -> Area {
    Area { x: a.x - by, y: a.y - by, w: a.w + by * 2, h: a.h + by * 2 }
}

impl CaptureView {
    fn read(&self) -> &Read {
        self.shots.get(self.cur).map_or(&Read::Not, |s| &s.text)
    }

    /// いま開いている 1 枚を、まだなら読む（描く前に毎回呼ぶ）。
    pub(crate) fn sync_reading(&mut self, cx: &mut Context<Self>) {
        let Some(s) = self.shots.get_mut(self.cur).filter(|s| matches!(s.text, Read::Not)) else { return };
        s.text = Read::Busy;
        let (id, image) = (s.id, s.doc.base().clone());
        let wide = image.width() as i32;
        ask(
            cx,
            move |b| {
                let words = b.read_text(&image)?;
                let found = secret::find(&spans(words.clone()), wide).into_iter().map(|f| Candidate { f, on: true }).collect();
                Ok(Text { words, found })
            },
            move |me: &mut Self, r, cx| {
                if let Some(s) = me.find(id) {
                    s.text = r.map_or_else(Read::Failed, Read::Done);
                }
                if me.open_id() == Some(id) && me.lasso.as_ref().is_some_and(|l| l.done) {
                    me.copy_lassoed(cx);
                }
                cx.notify();
            },
        );
    }

    /// 読めなかった 1 枚を、もう 1 度読む（道具を選び直したとき。読み取りの言語を入れた後など）。
    pub(crate) fn retry_reading(&mut self) {
        if let Some(s) = self.shots.get_mut(self.cur).filter(|s| matches!(s.text, Read::Failed(_))) {
            s.text = Read::Not;
        }
    }

    /// 見えている語（切り抜いた外・モザイクの下は除く）。
    fn words(&self) -> Vec<Word> {
        let (Read::Done(t), Some(doc)) = (self.read(), self.doc()) else { return vec![] };
        let view = doc.view();
        let seen = |a: Area| view.contains((a.x + a.w / 2, a.y + a.h / 2)) && doc.veiled(a) < VEILED;
        t.words.iter().filter(|w| seen(w.area)).cloned().collect()
    }

    /// 隠すとよい所の数（道具に出す。外した所は数えない）。
    pub(crate) fn to_hide(&self) -> usize {
        self.candidates().iter().filter(|(_, c)| c.on).count()
    }

    /// まだ隠していない候補（番号つき）。
    fn candidates(&self) -> Vec<(usize, &Candidate)> {
        let (Read::Done(t), Some(doc)) = (self.read(), self.doc()) else { return vec![] };
        let left = |a: Area| a.clip(doc.view()).is_some_and(|a| doc.veiled(a) < HIDDEN);
        t.found.iter().enumerate().filter(|(_, c)| left(c.f.area)).collect()
    }

    // ---------- 文字をコピー

    pub(crate) fn lasso_from(&mut self, p: (f32, f32), cx: &mut Context<Self>) {
        self.lasso = Some(Lasso { from: p, to: p, done: false });
        cx.notify();
    }

    /// 囲みを延ばす。→ 囲んでいる途中だったか
    pub(crate) fn lasso_to(&mut self, p: (f32, f32), cx: &mut Context<Self>) -> bool {
        let Some(l) = self.lasso.as_mut().filter(|l| !l.done) else { return false };
        l.to = p;
        cx.notify();
        true
    }

    /// 囲み終えた: 囲んだ所の字（押しただけなら、その行）をコピーする。→ 囲んでいる途中だったか
    pub(crate) fn lasso_end(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(l) = self.lasso.as_mut().filter(|l| !l.done) else { return false };
        l.done = true;
        self.copy_lassoed(cx);
        true
    }

    /// 選んだ所の字をコピーする（読んでいる途中なら、読み終えたときにまた呼ばれる）。
    fn copy_lassoed(&mut self, cx: &mut Context<Self>) {
        match self.read() {
            Read::Not | Read::Busy => {}
            Read::Failed(_) => self.lasso = None, // わけは決め事の行に出ている
            Read::Done(_) => {
                let words = self.lassoed();
                if words.is_empty() {
                    self.lasso = None;
                }
                cx.emit(Event::Text(paste(&spans(words))));
            }
        }
        cx.notify();
    }

    /// 選んだ所の字を（選んでいなければ全部を）コピーする。道具「文字をコピー」の Ctrl+C。→ コピーする物があったか
    pub(crate) fn copy_text(&mut self, cx: &mut Context<Self>) -> bool {
        let chosen = self.lassoed();
        let words = if chosen.is_empty() { self.words() } else { chosen };
        if self.tool != Tool::Read || words.is_empty() {
            return false;
        }
        cx.emit(Event::Text(paste(&spans(words))));
        true
    }

    /// 囲んだ所にある語。
    fn lassoed(&self) -> Vec<Word> {
        let Some(l) = &self.lasso else { return vec![] };
        let (mut area, words) = (l.area(), self.words());
        if area.w < CLICK && area.h < CLICK {
            let at = (area.x, area.y);
            let Some(s) = spans(words.clone()).into_iter().flatten().find(|s| grow(s.area, 4).contains(at)) else { return vec![] };
            area = s.area;
        }
        words.into_iter().filter(|w| area.contains((w.area.x + w.area.w / 2, w.area.y + w.area.h / 2))).collect()
    }

    // ---------- 隠す所の候補

    /// 選んである候補を、モザイクで隠す（元に戻すのは 1 回で済む）。
    pub(crate) fn hide_found(&mut self, cx: &mut Context<Self>) {
        let size = self.px_size();
        let by = (size / 2.0).ceil() as i32;
        let marks = self.candidates().into_iter().filter(|(_, c)| c.on).map(|(_, c)| {
            let a = grow(c.f.area, by);
            let (x, y) = (a.x as f32, a.y as f32);
            Mark { shape: Shape::Mosaic((x, y), (x + a.w as f32, y + a.h as f32)), color: 0, size }
        });
        let marks = marks.collect();
        self.edit(cx, |d| d.add_all(marks));
    }

    /// 候補を変える（枠を押した・すべて外す／選ぶ）。
    fn change_found(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut Vec<Candidate>)) {
        if let Some(Read::Done(t)) = self.shots.get_mut(self.cur).map(|s| &mut s.text) {
            f(&mut t.found);
        }
        cx.notify();
    }

    /// 候補の 1 つを、外す・戻す。
    pub(crate) fn switch_found(&mut self, i: usize, cx: &mut Context<Self>) {
        self.change_found(cx, |l| l[i].on = !l[i].on);
    }

    // ---------- 描く

    /// 使い方の行（候補があるときは、その扱い方を言う）。
    pub(crate) fn reading_guide(&self) -> Option<&'static str> {
        let any = self.tool == Tool::Mosaic && !self.candidates().is_empty();
        any.then_some("枠を押すと、外す・戻す。ほかの所はドラッグで囲む")
    }

    /// 決め事の行に足す物（読み取りの様子と、まとめてするボタン）。
    pub(crate) fn reading_options(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let warn = |t: String| div().min_w_0().text_size(u(fs::SM)).text_color(rgb(pal::ACCENT)).child(t).into_any_element();
        let quiet = |t: &'static str| div().flex_none().text_size(u(fs::SM)).text_color(rgb(pal::MUTED)).child(t).into_any_element();
        match self.tool {
            // 調べ終えていない・調べられないことを言う（黙っていると「隠す所は無い」と取り違える）
            Tool::Mosaic if matches!(self.read(), Read::Not | Read::Busy) => Some(quiet("隠した方がよい所を調べています…")),
            Tool::Mosaic if matches!(self.read(), Read::Failed(_)) => Some(warn("隠した方がよい所は、調べられませんでした".into())),
            Tool::Mosaic => {
                let list = self.candidates();
                let n = list.iter().filter(|(_, c)| c.on).count();
                let hide = btn_found_small("btnHideFound", format!("{n} か所を隠す"))
                    .tooltip(tip("青い枠の所にモザイクをかける（見落としもあるので、残りは目で確かめてください）"));
                (!list.is_empty()).then(|| {
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .gap(u(8.))
                        .text_size(u(fs::SM))
                        .child(div().font_weight(FontWeight::BOLD).child("隠した方がよさそうな所"))
                        .child(match n {
                            0 => hide.opacity(0.4),
                            _ => hide.on_click(cx.listener(|this, _, _, cx| this.hide_found(cx))),
                        })
                        .child(btn_quiet("btnAllFound", if n > 0 { "すべて外す" } else { "すべて選ぶ" }).on_click(
                            cx.listener(move |this, _, _, cx| this.change_found(cx, |l| l.iter_mut().for_each(|c| c.on = n == 0))),
                        ))
                        .into_any_element()
                })
            }
            Tool::Read => Some(match self.read() {
                Read::Not | Read::Busy => quiet("文字を読み取っています…"),
                Read::Failed(e) => warn(e.clone()),
                Read::Done(_) => {
                    let words = self.words();
                    if words.is_empty() {
                        return Some(quiet("読み取れた文字がありません"));
                    }
                    let label = div().flex().items_center().gap(u(6.)).child(icon(Ic::Copy, 14.0, pal::TEXT)).child("全部の文字をコピー");
                    btn_small("btnTextAll", label)
                        .on_click(cx.listener(|this, _, _, cx| cx.emit(Event::Text(paste(&spans(this.words()))))))
                        .into_any_element()
                }
            }),
            _ => None,
        }
    }

    /// 画像の上に重ねる物: 読めた字の所・囲んだ所・隠す候補（at: 画像の四角 → 画面の四角）。
    pub(crate) fn reading_marks(&self, at: impl Fn(Area) -> Bounds<Pixels>, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(view) = self.doc().map(|d| d.view()) else { return vec![] };
        let place = |a: Area| {
            let r = at(a.clip(view).unwrap_or(a));
            div().absolute().left(r.left()).top(r.top()).w(r.size.width).h(r.size.height)
        };
        let lines = |words: Vec<Word>| spans(words).into_iter().flatten().map(|s| grow(s.area, 3));
        match self.tool {
            Tool::Read => {
                // 下線に白い縁を付ける（濃い地の上でも見える）
                let soft = lines(self.words()).map(|a| {
                    let line = div().size_full().rounded(u(2.)).bg(rgba(pal::READ)).border_b_2().border_color(rgb(pal::FOCUS));
                    place(a).rounded(u(3.)).border_1().border_color(rgb(pal::PANEL)).child(line)
                });
                let hot = lines(self.lassoed()).map(|a| place(a).rounded(u(3.)).bg(rgba(pal::READ_HOT)));
                let lasso = self.lasso.as_ref().filter(|l| !l.done).map(|l| place(l.area()).border_1().border_color(rgb(pal::FOCUS)));
                soft.chain(hot).chain(lasso).map(IntoElement::into_any_element).collect()
            }
            Tool::Mosaic => self
                .candidates()
                .into_iter()
                .map(|(i, c)| {
                    place(grow(c.f.area, 4))
                        .id(format!("found-{i}"))
                        .rounded(u(4.))
                        .border_2()
                        .border_color(rgb(if c.on { pal::FOCUS } else { pal::MUTED }))
                        .when(c.on, |d| d.bg(rgba(pal::READ_HOT)))
                        .when(!c.on, |d| d.border_dashed())
                        .cursor_pointer()
                        .tooltip(tip(format!("{}。押すと{}", c.f.kind.label(), if c.on { "外す" } else { "隠す所に戻す" })))
                        // 囲み始めにしない（下の画像へ渡さない）
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(cx.listener(move |this, _, _, cx| this.switch_found(i, cx)))
                        .into_any_element()
                })
                .collect(),
            _ => vec![],
        }
    }
}
