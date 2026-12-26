//! 撮り終えた知らせの札（画面の右下。窓を開かずに撮ったとき）。撮った物を見せ、次にすること（書き込む・保存）を 1 手で選べる。

use crate::icons::{icon, Ic};
use crate::theme::{fs, pal, ui_font};
use gpui::prelude::*;
use gpui::{div, img, px, rgb, App, Context, FontWeight, ObjectFit, RenderImage, SharedString, Stateful, Window};
use std::rc::Rc;
use std::sync::Arc;

/// 札の大きさ（論理 px。札の窓の大きさ）。
pub const CARD: (f32, f32) = (400.0, 132.0);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CardAct {
    /// 書き込みの画面を開く
    Edit,
    Save,
    Close,
}

type On = Rc<dyn Fn(CardAct, &mut Window, &mut App)>;

pub struct Card {
    thumb: Option<Arc<RenderImage>>,
    size: SharedString,
    on: On,
}

impl Card {
    pub fn new(thumb: Option<Arc<RenderImage>>, w: i32, h: i32, on: impl Fn(CardAct, &mut Window, &mut App) + 'static) -> Card {
        Card { thumb, size: format!("{w} × {h}").into(), on: Rc::new(on) }
    }
}

impl Render for Card {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let act = |d: Stateful<gpui::Div>, a: CardAct| {
            let on = self.on.clone();
            d.cursor_pointer().on_click(move |_, window, cx| on(a, window, cx))
        };
        let button = |id: &'static str, name: Ic, text: &'static str, main: bool| {
            let (bg, fg, line) = if main { (pal::ACCENT, pal::ON_FILL, pal::ACCENT) } else { (pal::PANEL, pal::TEXT, pal::CHIP_LINE) };
            div()
                .id(id)
                .flex()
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
                .child(text)
        };
        div()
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
            .child(
                act(div().id("cardThumb"), CardAct::Edit)
                    .flex_none()
                    .w(px(132.))
                    .h(px(102.))
                    .rounded(px(6.))
                    .border_1()
                    .border_color(rgb(pal::LINE))
                    .bg(rgb(pal::CHIP))
                    .overflow_hidden()
                    .when_some(self.thumb.clone(), |d, im| d.child(img(im).size_full().object_fit(ObjectFit::Contain))),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .items_start()
                            .justify_between()
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(6.))
                                            .font_weight(FontWeight::BOLD)
                                            .child(icon(Ic::Check, 16.0, pal::GOOD))
                                            .child("コピーしました"),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(fs::XS))
                                            .text_color(rgb(pal::MUTED))
                                            .child(format!("Ctrl+V で貼り付け・{}", self.size)),
                                    ),
                            )
                            .child(
                                act(div().id("cardClose"), CardAct::Close)
                                    .p(px(4.))
                                    .rounded(px(6.))
                                    .hover(|s| s.bg(rgb(pal::CHIP)))
                                    .child(icon(Ic::X, 16.0, pal::MUTED)),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .gap(px(8.))
                            .child(act(button("cardEdit", Ic::Pencil, "書き込む", true), CardAct::Edit))
                            .child(act(button("cardSave", Ic::Save, "保存", false), CardAct::Save)),
                    ),
            )
    }
}
