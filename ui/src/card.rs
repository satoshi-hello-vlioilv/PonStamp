//! 撮り終えた知らせの札（画面の右下。窓を開かずに撮ったとき）。撮った物を見せ、次にすること（書き込む・保存・捨てる）を 1 手で選べる。
//! 撮り損ねは右端のごみ箱で捨てられ、しばらくは「元に戻す」で戻せる。

use crate::icons::{icon, Ic};
use crate::theme::{fs, pal, ui_font};
use crate::widgets::tip;
use gpui::prelude::*;
use gpui::{div, img, px, rgb, App, Context, Div, FontWeight, ObjectFit, RenderImage, SharedString, Stateful, Task, Window};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

/// 札の大きさ（論理 px。札の窓の大きさ）。
pub const CARD: (f32, f32) = (544.0, 132.0);
/// 札を出しておく長さ・消した後に「元に戻す」を出しておく長さ（指を載せている間は、どちらも消えない）。
const STAY: Duration = Duration::from_secs(8);
const STAY_GONE: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CardAct {
    /// 書き込みの画面を開く
    Edit,
    Save,
    /// 手前に留める
    Pin,
    /// 自動で保存した物のフォルダを開く
    Folder,
    /// 撮り損ねを捨てる
    Discard,
    /// 捨てた物を戻す
    Undo,
    Close,
}

type On = Rc<dyn Fn(CardAct, &mut App)>;

pub struct Card {
    thumb: Option<Arc<RenderImage>>,
    size: SharedString,
    /// 自動で保存した（「保存」の代わりに「フォルダ」を出す）
    saved: bool,
    /// 捨てた後（「元に戻す」だけを出す）
    gone: bool,
    /// 時間が来たら札を閉じる
    timer: Option<Task<()>>,
    on: On,
}

impl Card {
    pub fn new(thumb: Option<Arc<RenderImage>>, w: i32, h: i32, saved: bool, on: impl Fn(CardAct, &mut App) + 'static) -> Card {
        Card { thumb, size: format!("{w} × {h}").into(), saved, gone: false, timer: None, on: Rc::new(on) }
    }

    /// 閉じるまでの時間を、はじめから数える。
    pub fn stay(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let time = if self.gone { STAY_GONE } else { STAY };
        self.timer = Some(cx.spawn_in(window, async move |_, cx| {
            cx.background_executor().timer(time).await;
            let _ = cx.update(|window, _| window.remove_window());
        }));
    }

    /// 押したときの動き。捨てる・戻すは札に残り、ほかは札を閉じる。
    pub fn act(&mut self, a: CardAct, window: &mut Window, cx: &mut Context<Self>) {
        (self.on)(a, cx);
        match a {
            CardAct::Discard | CardAct::Undo => {
                self.gone = a == CardAct::Discard;
                self.stay(window, cx);
                cx.notify();
            }
            _ => window.remove_window(),
        }
    }

    fn press(&self, d: Stateful<Div>, a: CardAct, cx: &mut Context<Self>) -> Stateful<Div> {
        d.cursor_pointer().on_click(cx.listener(move |this, _, window, cx| this.act(a, window, cx)))
    }

    /// 絵と字のボタン（main: その場でいちばん押す物）。
    fn button(&self, id: &'static str, name: Ic, text: &'static str, main: bool, a: CardAct, cx: &mut Context<Self>) -> Stateful<Div> {
        let (bg, fg, line) = if main { (pal::ACCENT, pal::ON_FILL, pal::ACCENT) } else { (pal::PANEL, pal::TEXT, pal::CHIP_LINE) };
        let d = div()
            .id(id)
            .flex()
            .flex_none()
            .items_center()
            .gap(px(6.))
            .px(px(14.))
            .h(px(34.))
            .rounded(px(8.))
            .border_1()
            .border_color(rgb(line))
            .bg(rgb(bg))
            .text_color(rgb(fg))
            .font_weight(FontWeight::BOLD)
            .hover(|s| s.opacity(0.88))
            .child(icon(name, 16.0, fg))
            .child(text);
        self.press(d, a, cx)
    }

    /// 絵だけの静かなボタン（× と、撮った画像の並びと同じごみ箱）。
    fn quiet(&self, id: &'static str, name: Ic, h: f32, a: CardAct, cx: &mut Context<Self>) -> Stateful<Div> {
        let d = div()
            .id(id)
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .w(px(34.))
            .h(px(h))
            .rounded(px(8.))
            .hover(|s| s.bg(rgb(if a == CardAct::Discard { pal::ACCENT_SOFT } else { pal::CHIP })))
            .child(icon(name, 16.0, pal::MUTED));
        self.press(d, a, cx)
    }

    /// 何が起きたか（1 行目）と、次にできること・大きさ（2 行目）。
    fn said(&self) -> Div {
        let (ic, tone, title, more): (Ic, u32, &'static str, SharedString) = match (self.gone, self.saved) {
            (true, false) => (Ic::Trash, pal::MUTED, "消しました", "コピーした画像も一緒に消しました".into()),
            (true, true) => (Ic::Trash, pal::MUTED, "消しました", "コピー・保存した画像も一緒に消しました".into()),
            (false, saved) => {
                let title = if saved { "コピー・保存しました" } else { "コピーしました" };
                (Ic::Check, pal::GOOD, title, format!("Ctrl+V で貼り付け・{}", self.size).into())
            }
        };
        div()
            .flex()
            .flex_col()
            .gap(px(2.))
            .child(div().flex().items_center().gap(px(6.)).font_weight(FontWeight::BOLD).child(icon(ic, 16.0, tone)).child(title))
            .child(div().text_size(px(fs::XS)).text_color(rgb(pal::MUTED)).child(more))
    }
}

impl Render for Card {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let gone = self.gone;
        let thumb = div()
            .id("cardThumb")
            .flex_none()
            .w(px(132.))
            .h(px(102.))
            .rounded(px(6.))
            .border_1()
            .border_color(rgb(pal::LINE))
            .bg(rgb(pal::CHIP))
            .overflow_hidden()
            .when(gone, |d| d.opacity(0.4))
            .when_some(self.thumb.clone(), |d, im| d.child(img(im).size_full().rounded(px(5.)).object_fit(ObjectFit::Contain)));
        let thumb = if gone { thumb } else { self.press(thumb, CardAct::Edit, cx) };
        let foot = if gone {
            // いま押したごみ箱の所に置く（指を動かさずに戻せる）
            let back = self.button("cardUndo", Ic::Undo2, "元に戻す", false, CardAct::Undo, cx);
            vec![div().flex_1().into_any_element(), back.into_any_element()]
        } else {
            let keep = if self.saved {
                self.button("cardFolder", Ic::FolderOpen, "フォルダ", false, CardAct::Folder, cx).tooltip(tip("保存したフォルダを開く"))
            } else {
                self.button("cardSave", Ic::Save, "保存", false, CardAct::Save, cx)
            };
            let what = if self.saved {
                "この画像を消す（コピー・保存した物も）"
            } else {
                "この画像を消す（コピーした物も）"
            };
            vec![
                self.button("cardEdit", Ic::Pencil, "書き込む", true, CardAct::Edit, cx).into_any_element(),
                keep.into_any_element(),
                self.button("cardPin", Ic::Pin, "留める", false, CardAct::Pin, cx)
                    .tooltip(tip("手前に留める（見ながら入力できる）"))
                    .into_any_element(),
                // 進むボタンから離して右端に置く（押し間違えない）
                div().flex_1().into_any_element(),
                self.quiet("cardDiscard", Ic::Trash, 34.0, CardAct::Discard, cx).tooltip(tip(what)).into_any_element(),
            ]
        };
        div()
            .id("card")
            .on_hover(cx.listener(|this, over: &bool, window, cx| {
                // 指を載せている間は閉じない
                if *over {
                    this.timer = None;
                } else {
                    this.stay(window, cx);
                }
            }))
            .size_full()
            .flex()
            .items_center()
            .gap(px(14.))
            .p(px(14.))
            .bg(rgb(pal::PANEL))
            .border_1()
            .border_color(rgb(pal::CHIP_LINE))
            .text_color(rgb(pal::TEXT))
            .text_size(px(fs::MD))
            .font_family(ui_font())
            .child(thumb)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .justify_between()
                    .child(div().flex().items_start().justify_between().child(self.said()).child(self.quiet(
                        "cardClose",
                        Ic::X,
                        24.0,
                        CardAct::Close,
                        cx,
                    )))
                    .child(div().flex().items_center().gap(px(8.)).children(foot)),
            )
    }
}
