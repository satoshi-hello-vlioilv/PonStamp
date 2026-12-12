//! 画面の枠組み（見出しの帯・左の帯・作業の面）。いまは土台だけ。

use crate::theme::{fs, pal, u};
use gpui::prelude::*;
use gpui::{div, rgb, Context, FontWeight, IntoElement, Window};

pub struct MainView;

impl MainView {
    pub fn new() -> Self {
        MainView
    }
}

impl Default for MainView {
    fn default() -> Self {
        Self::new()
    }
}

impl Render for MainView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(pal::BG))
            .text_color(rgb(pal::TEXT))
            .text_size(u(fs::MD))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(u(8.))
                    .px(u(16.))
                    .py(u(10.))
                    .bg(rgb(pal::PANEL))
                    .border_b_1()
                    .border_color(rgb(pal::LINE))
                    .child(div().font_weight(FontWeight::BOLD).text_color(rgb(pal::ACCENT)).child("印"))
                    .child(div().font_weight(FontWeight::BOLD).child("電子印メーカー")),
            )
            .child(div().flex_1().p(u(20.)).child("GPUI の土台です"))
    }
}
