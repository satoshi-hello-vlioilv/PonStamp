//! 枠の無い小さな窓（いつも手前。いま使っているアプリから手を奪わない）: 字だけの知らせ・撮り終えた札・手前に留めた画像。
//! 閉じるのは、中の物がする。

use gpui::prelude::*;
use gpui::{point, px, size, App, Bounds, Context, Pixels, Point, Window, WindowBounds, WindowKind, WindowOptions};

/// 画面の右下に出すときの、右・下の空き（下は通知領域の上）。
const EDGE: (f32, f32) = (16.0, 64.0);

/// 主の画面の右下の、w×h の窓の左上。
pub fn corner((w, h): (f32, f32), cx: &App) -> Point<Pixels> {
    cx.primary_display()
        .map(|d| {
            let b = d.bounds();
            point(b.right() - px(w + EDGE.0), b.bottom() - px(h + EDGE.1))
        })
        .unwrap_or_else(|| point(px(100.), px(100.)))
}

/// 小さな窓を出す（movable: 中の「持って動かす所」で動かせる）。
pub fn open<V: Render>(
    cx: &mut App,
    origin: Point<Pixels>,
    (w, h): (f32, f32),
    movable: bool,
    view: impl FnOnce(&mut Window, &mut Context<V>) -> V + 'static,
) {
    // 開けなくても、撮った物は並びとクリップボードにある
    let opened = cx.open_window(
        WindowOptions {
            titlebar: None,
            window_bounds: Some(WindowBounds::Windowed(Bounds { origin, size: size(px(w), px(h)) })),
            kind: WindowKind::PopUp,
            focus: false,
            is_movable: movable,
            is_resizable: false,
            is_minimizable: false,
            ..Default::default()
        },
        move |window, cx| cx.new(|cx| view(window, cx)),
    );
    // 開き終えるまで待つ（待たないと、開くのをやめてしまう）
    cx.spawn(async move |_| opened.await.is_ok()).detach();
}
