//! 画面の右下に出す、字だけの知らせ（窓が隠れていても見える。決めた時間で消える）。

use gpui::prelude::*;
use gpui::{div, px, rgb, App, Context, SharedString, Window};
use ps_ui::popup;
use ps_ui::theme::{pal, ui_font};
use std::time::Duration;

struct Toast {
    text: SharedString,
}

impl Render for Toast {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .items_center()
            .px(px(16.))
            .bg(rgb(pal::TOAST))
            .text_color(rgb(pal::ON_FILL))
            .text_size(px(14.))
            .font_family(ui_font())
            .child(self.text.clone())
    }
}

/// 知らせを出す（前の知らせは、出たままでも重ねて出す。短い間に消える）。
pub fn show(cx: &mut App, text: &str) {
    let text: SharedString = text.to_string().into();
    let size = (380.0, 64.0);
    popup::open(cx, popup::corner(size, cx), size, false, move |window, cx| {
        cx.spawn_in(window, async move |_, cx| {
            cx.background_executor().timer(Duration::from_millis(2200)).await;
            let _ = cx.update(|window, _| window.remove_window());
        })
        .detach();
        Toast { text }
    });
}
