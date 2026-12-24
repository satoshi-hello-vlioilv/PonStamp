//! 画面の右下に出す小さな知らせ（窓が隠れていても見える。2.2 秒で消える）。窓とは別の、枠の無い小さな窓。

use gpui::prelude::*;
use gpui::{div, point, px, rgb, size, App, Bounds, Context, SharedString, Window, WindowBounds, WindowKind, WindowOptions};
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
    let (w, h) = (380.0_f32, 64.0_f32);
    let origin = cx
        .primary_display()
        .map(|d| {
            let b = d.bounds();
            point(b.origin.x + b.size.width - px(w + 16.0), b.origin.y + b.size.height - px(h + 64.0))
        })
        .unwrap_or_else(|| point(px(100.), px(100.)));
    let text: SharedString = text.to_string().into();
    let opened = cx.open_window(
        WindowOptions {
            titlebar: None,
            window_bounds: Some(WindowBounds::Windowed(Bounds { origin, size: size(px(w), px(h)) })),
            kind: WindowKind::PopUp,
            focus: false,
            is_movable: false,
            is_resizable: false,
            is_minimizable: false,
            ..Default::default()
        },
        move |_, cx| cx.new(|_| Toast { text }),
    );
    cx.spawn(async move |cx| {
        if let Ok(win) = opened.await {
            cx.background_executor().timer(Duration::from_millis(2200)).await;
            let _ = cx.update_window(win.into(), |_, window, _| window.remove_window());
        }
    })
    .detach();
}
