//! 画面の右下に出す小さな窓（窓が隠れていても見える。決めた時間で消える）: 字だけの知らせと、撮り終えた札（snap.rs）。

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
    let text: SharedString = text.to_string().into();
    popup(cx, (380.0, 64.0), move |window, cx| {
        cx.spawn_in(window, async move |_, cx| {
            cx.background_executor().timer(Duration::from_millis(2200)).await;
            let _ = cx.update(|window, _| window.remove_window());
        })
        .detach();
        Toast { text }
    });
}

/// 右下に、枠の無い小さな窓を出す（いま使っているアプリから手を奪わない。閉じるのは、中の物がする）。
pub fn popup<V: Render>(cx: &mut App, (w, h): (f32, f32), view: impl FnOnce(&mut Window, &mut Context<V>) -> V + 'static) {
    let origin = cx
        .primary_display()
        .map(|d| {
            let b = d.bounds();
            point(b.origin.x + b.size.width - px(w + 16.0), b.origin.y + b.size.height - px(h + 64.0))
        })
        .unwrap_or_else(|| point(px(100.), px(100.)));
    // 開けなくても、撮った物は並びとクリップボードにある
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
        move |window, cx| cx.new(|cx| view(window, cx)),
    );
    // 開き終えるまで待つ（待たないと、開くのをやめてしまう）
    cx.spawn(async move |_| opened.await.is_ok()).detach();
}
