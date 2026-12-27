//! 撮った画像を選んで 1 枚にまとめる（手順書・報告）。
//!
//! 下の並びで選び、並べ方を変えると、出来上がりがその場で見える。まとめた物は、撮った物と同じに並びへ入る（書き込み・保存・コピーができる）。
//! 元の画像は残る。

use crate::capture::{CaptureView, Event};
use crate::icons::{icon, Ic};
use crate::imaging;
use crate::theme::{fs, pal, u};
use crate::widgets::{btn_primary_if, btn_small, hint, seg, seg_btn, switch, tip};
use gpui::prelude::*;
use gpui::{div, img, px, rgb, AnyElement, Context, Div, Entity, FontWeight, ObjectFit, RenderImage, Stateful, Window};
use ps_core::shot::sheet::{Lay, Sheet};
use ps_core::shot::{shrink, Area, Doc};
use std::sync::Arc;
use tiny_skia::Pixmap;

/// 出来上がりの見本と、その元（選んだ物・まとめ方・見本の大きさの上限）。
type Made = Result<(Arc<RenderImage>, (u32, u32)), String>;
type Want = (Vec<u64>, Sheet, (u32, u32));

pub(crate) struct Merge {
    /// 選んだ画像の番号（並べる順）
    pub picked: Vec<u64>,
    sheet: Sheet,
    made: Option<Made>,
    /// 作り終えた・作っている見本
    made_for: Option<Want>,
    /// 1 枚にしている途中
    busy: bool,
}

/// つかんでいる札（画像の番号）と、指に付いてくる絵。
struct Held(u64);
struct Ghost(Option<Arc<RenderImage>>);

impl Render for Ghost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .w(u(92.))
            .h(u(50.))
            .rounded(u(6.))
            .overflow_hidden()
            .border_2()
            .border_color(rgb(pal::FOCUS))
            .bg(rgb(pal::PANEL))
            .opacity(0.85)
            .when_some(self.0.clone(), |d, im| d.child(img(im).size_full().object_fit(ObjectFit::Contain)))
    }
}

/// 選んだ画像を並べて 1 枚に（表示倍率は、いちばん大きい物に合わせる）。
fn compose(docs: &[Doc], sheet: Sheet) -> Result<(Pixmap, f32), String> {
    let pics: Vec<Pixmap> = docs.iter().map(Doc::output).collect();
    let scale = docs.iter().map(Doc::scale).fold(1.0, f32::max);
    Ok((sheet.compose(&pics.iter().collect::<Vec<_>>(), scale)?, scale))
}

impl CaptureView {
    /// まとめ始める: すべての画像を、撮った順に選んでおく（要らない物を外すだけで済む）。
    pub(crate) fn merge_start(&mut self, cx: &mut Context<Self>) {
        self.reset(cx);
        let picked = self.shots.iter().rev().map(|s| s.id).collect();
        self.merge = Some(Merge { picked, sheet: Sheet { lay: Lay::Down, numbers: true }, made: None, made_for: None, busy: false });
        cx.notify();
    }

    pub(crate) fn merge_stop(&mut self, cx: &mut Context<Self>) {
        if let Some(Ok((old, _))) = self.merge.take().and_then(|m| m.made) {
            self.old.push(old);
        }
        cx.notify();
    }

    /// 選ぶ・外す（選び直した物は最後に付く）。
    pub(crate) fn merge_toggle(&mut self, id: u64, cx: &mut Context<Self>) {
        if let Some(m) = &mut self.merge {
            match m.picked.iter().position(|p| *p == id) {
                Some(i) => {
                    m.picked.remove(i);
                }
                None => m.picked.push(id),
            }
        }
        cx.notify();
    }

    /// すべて選ぶ（撮った順）・すべて外す。
    pub(crate) fn merge_all(&mut self, on: bool, cx: &mut Context<Self>) {
        let all = self.shots.iter().rev().filter(|_| on).map(|s| s.id).collect();
        if let Some(m) = &mut self.merge {
            m.picked = all;
        }
        cx.notify();
    }

    /// 並べる順を 1 つ前・後ろへ。
    pub(crate) fn merge_move(&mut self, id: u64, back: bool, cx: &mut Context<Self>) {
        let Some(m) = &mut self.merge else { return };
        let at = m.picked.iter().position(|p| *p == id);
        let to = at.and_then(|i| if back { i.checked_sub(1) } else { Some(i + 1).filter(|k| *k < m.picked.len()) });
        if let (Some(i), Some(k)) = (at, to) {
            m.picked.swap(i, k);
            cx.notify();
        }
    }

    /// 並べる順で、id を to の所へ置く（選んでいなければ選ぶ）。
    pub(crate) fn merge_put(&mut self, id: u64, to: u64, cx: &mut Context<Self>) {
        let Some(m) = self.merge.as_mut().filter(|_| id != to) else { return };
        let Some(k) = m.picked.iter().position(|p| *p == to) else { return };
        m.picked.retain(|p| *p != id);
        m.picked.insert(k.min(m.picked.len()), id);
        cx.notify();
    }

    /// 札を、つかんで並べ替えられるようにする。
    pub(crate) fn movable(&self, view: &Entity<Self>, tile: Stateful<Div>, id: u64) -> Stateful<Div> {
        let (v, thumb) = (view.clone(), self.position(id).and_then(|i| self.shots[i].thumb.clone()));
        // 外した札は順番を持たないので、落とし先にしない（青い枠も付けない）
        let picked = self.merge.as_ref().is_some_and(|m| m.picked.contains(&id));
        tile.on_drag(Held(id), move |_, _, _, cx| {
            let thumb = thumb.clone();
            cx.new(|_| Ghost(thumb))
        })
        .when(picked, |d| {
            d.drag_over::<Held>(|s, _, _, _| s.border_color(rgb(pal::FOCUS)))
                .on_drop(move |held: &Held, _, cx| v.update(cx, |v, cx| v.merge_put(held.0, id, cx)))
        })
    }

    pub(crate) fn merge_set(&mut self, sheet: Sheet, cx: &mut Context<Self>) {
        if let Some(m) = &mut self.merge {
            m.sheet = sheet;
        }
        cx.notify();
    }

    fn picked_docs(&self) -> Vec<Doc> {
        let Some(m) = &self.merge else { return vec![] };
        m.picked.iter().filter_map(|id| Some(self.shots.get(self.position(*id)?)?.doc.clone())).collect()
    }

    /// 1 枚にする: 出来上がりを窓の枠組みへ渡す（撮った物と同じ道を通って、並びに入りコピーされる）。
    pub(crate) fn merge_done(&mut self, cx: &mut Context<Self>) {
        let docs = self.picked_docs();
        let Some(m) = self.merge.as_mut().filter(|m| !m.busy && docs.len() > 1) else { return };
        m.busy = true;
        let sheet = m.sheet;
        let work = cx.background_spawn(async move { compose(&docs, sheet) });
        cx.spawn(async move |me, cx| {
            let made = work.await;
            me.update(cx, |me, cx| match made {
                Ok((image, scale)) => {
                    me.merge_stop(cx);
                    cx.emit(Event::Merged(Arc::new(image), scale));
                }
                Err(e) => {
                    if let Some(m) = &mut me.merge {
                        (m.busy, m.made) = (false, Some(Err(e)));
                    }
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    /// 見本を、選んだ物・まとめ方・画面の大きさに合わせて作り直す（同じなら何もしない。できるまでは前の見本を出しておく）。
    fn sync_merge(&mut self, room: (u32, u32), cx: &mut Context<Self>) {
        let docs = self.picked_docs();
        let Some(m) = &mut self.merge else { return };
        // 消した画像は、選んだ物からも外す
        m.picked.retain(|id| self.shots.iter().any(|s| s.id == *id));
        let want: Want = (m.picked.clone(), m.sheet, room);
        if m.made_for.as_ref() == Some(&want) || docs.is_empty() {
            return;
        }
        m.made_for = Some(want.clone());
        let sheet = m.sheet;
        let work = cx.background_spawn(async move {
            let (pm, _) = compose(&docs, sheet)?;
            let k = (room.0 as f32 / pm.width() as f32).min(room.1 as f32 / pm.height() as f32).min(1.0);
            let to = |v: u32| ((v as f32 * k).round() as u32).max(1);
            let small = shrink(&pm, Area::of(&pm), to(pm.width()), to(pm.height()));
            Ok((imaging::opaque(&small).ok_or("見本を作れません")?, (pm.width(), pm.height())))
        });
        cx.spawn(async move |me, cx| {
            let made: Made = work.await;
            me.update(cx, |me, cx| {
                let Some(m) = me.merge.as_mut().filter(|m| m.made_for.as_ref() == Some(&want)) else { return };
                if let Some(Ok((old, _))) = m.made.replace(made) {
                    me.old.push(old);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// まとめている間の上の帯: 何をしているか・並べ方・番号と、やめる・1 枚にする。
    pub(crate) fn merge_bar(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let m = self.merge.as_ref()?;
        let (n, sheet) = (m.picked.len(), m.sheet);
        let ready = n > 1 && !m.busy && !matches!(m.made, Some(Err(_)));
        let lays = seg().children(Lay::ALL.map(|l| {
            let (on, name) = (sheet.lay == l, l.label());
            let picture = match l {
                Lay::Down => Ic::Rows3,
                Lay::Across => Ic::Columns3,
                Lay::Grid => Ic::LayoutGrid,
            };
            let face =
                div().flex().items_center().gap(u(6.)).child(icon(picture, 15.0, if on { pal::ACCENT } else { pal::MUTED })).child(name);
            seg_btn(format!("lay-{name}"), face, on)
                .px(u(12.))
                .h(u(26.))
                .text_size(u(fs::SM))
                .on_click(cx.listener(move |this, _, _, cx| this.merge_set(Sheet { lay: l, ..sheet }, cx)))
        }));
        let numbers = div()
            .id("mergeNumbers")
            .flex()
            .items_center()
            .gap(u(8.))
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, _, cx| this.merge_set(Sheet { numbers: !sheet.numbers, ..sheet }, cx)))
            .child(switch("mergeNumbersSwitch", sheet.numbers, true))
            .child("番号を振る");
        let done = btn_primary_if(
            ready,
            "btnMergeDone",
            match n {
                _ if m.busy => "まとめています…".to_string(),
                0 | 1 => "2 枚以上選んでください".to_string(),
                _ => format!("{n} 枚を 1 枚にしてコピー"),
            },
        )
        .px(u(12.))
        .py(u(5.))
        .text_size(u(fs::SM))
        .tooltip(tip("元の画像は、そのまま残ります"));
        Some(
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap(u(18.))
                .px(u(16.))
                .py(u(8.))
                .border_b_1()
                .border_color(rgb(pal::LINE))
                .bg(rgb(pal::PANEL))
                .child(div().font_weight(FontWeight::BOLD).child("画像をまとめる"))
                .child(div().flex().items_center().gap(u(8.)).child(hint("並べ方")).child(lays))
                .child(numbers)
                .child(div().flex_1())
                .child(btn_small("btnMergeStop", "やめる").on_click(cx.listener(|this, _, _, cx| this.merge_stop(cx))))
                .child(if ready { done.on_click(cx.listener(|this, _, _, cx| this.merge_done(cx))) } else { done })
                .into_any_element(),
        )
    }

    /// 出来上がりの見本（room: 使える広さ。論理 px）。
    pub(crate) fn merge_paper(&mut self, (w, h): (f32, f32), window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let k = f32::from(u(1.0)) * window.scale_factor();
        self.sync_merge(((w * k).max(1.0) as u32, (h * k).max(1.0) as u32), cx);
        let m = self.merge.as_ref()?;
        let say = |t: String| Some(div().text_color(rgb(pal::MUTED)).child(t).into_any_element());
        if m.picked.is_empty() {
            return say("下の「撮った画像」を押して、まとめる物を選んでください".into());
        }
        match m.made.as_ref() {
            None => say("並べています…".into()),
            Some(Err(e)) => Some(div().text_color(rgb(pal::ACCENT)).child(e.clone()).into_any_element()),
            Some(Ok((im, full))) => {
                let s = im.size(0);
                let shown = |v: i32| px(v as f32 / window.scale_factor());
                Some(
                    div()
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap(u(6.))
                        .child(img(im.clone()).w(shown(s.width.0)).h(shown(s.height.0)).object_fit(ObjectFit::Fill).shadow_md())
                        .child(hint(format!("出来上がり {} × {}", full.0, full.1)))
                        .into_any_element(),
                )
            }
        }
    }

    /// 札に出す、並べる順（まとめている間だけ。選んでいなければ 0）。
    pub(crate) fn merge_order(&self, id: u64) -> Option<usize> {
        self.merge.as_ref().map(|m| m.picked.iter().position(|p| *p == id).map_or(0, |i| i + 1))
    }

    /// 下の並びに出す順（まとめている間は並べる順。選んでいない物は後ろ）。
    pub(crate) fn strip_order(&self) -> Vec<usize> {
        let mut order: Vec<usize> = (0..self.shots.len()).collect();
        if let Some(m) = &self.merge {
            order.sort_by_key(|i| m.picked.iter().position(|p| *p == self.shots[*i].id).unwrap_or(usize::MAX));
        }
        order
    }

    /// 札の足の「前へ・後ろへ」（端では薄くして、押せないことを見せる）。
    pub(crate) fn tile_arrows(&self, view: &Entity<Self>, id: u64) -> impl IntoElement {
        let (at, n) = (self.merge_order(id).unwrap_or(0), self.merge.as_ref().map_or(0, |m| m.picked.len()));
        let arrow = |back: bool, ic: Ic, can: bool| {
            let v = view.clone();
            let d = div()
                .id(format!("shot-move-{id}-{back}"))
                .flex()
                .items_center()
                .justify_center()
                .w(u(34.))
                .h_full()
                .tooltip(tip(if back { "並べる順を前へ" } else { "並べる順を後ろへ" }))
                .child(icon(ic, 14.0, if can { pal::TEXT } else { pal::CHIP_LINE }))
                // 端で押しても、選ぶ・外す（札）までは届かせない
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    v.update(cx, |v, cx| v.merge_move(id, back, cx))
                });
            if can {
                d.hover(|s| s.bg(rgb(pal::CHIP)))
            } else {
                d.cursor_default()
            }
        };
        div().flex().w_full().h_full().justify_between().child(arrow(true, Ic::ArrowLeft, at > 1)).child(arrow(
            false,
            Ic::ArrowRight,
            at < n,
        ))
    }

    /// 下の帯の右端（まとめている間）: 使い方と、すべて選ぶ・外す。
    pub(crate) fn merge_about(&self, view: &Entity<Self>) -> Option<(AnyElement, AnyElement)> {
        let m = self.merge.as_ref()?;
        let (v, on) = (view.clone(), m.picked.is_empty());
        let all = btn_small("btnMergeAll", if on { "すべて選ぶ" } else { "すべて外す" })
            .on_click(move |_, _, cx| v.update(cx, |v, cx| v.merge_all(on, cx)));
        Some((hint("押して選ぶ・外す").child("← → かドラッグで順番").into_any_element(), all.into_any_element()))
    }

    /// まとめ始めるボタン（2 枚から）。
    pub(crate) fn merge_button(&self, view: &Entity<Self>) -> Option<impl IntoElement> {
        let view = view.clone();
        (self.shots.len() > 1).then(|| {
            btn_small("btnMerge", div().flex().items_center().gap(u(5.)).child(icon(Ic::Images, 14.0, pal::MUTED)).child("まとめる"))
                .flex_none()
                .tooltip(tip("撮った画像を並べて 1 枚にする（手順書・報告に）"))
                .on_click(move |_, _, cx| view.update(cx, |v, cx| v.merge_start(cx)))
        })
    }
}
