//! 画面の右下に出す、字だけの知らせ（窓が隠れていても見える。決めた時間で消える）。

use gpui::prelude::*;
use gpui::{div, px, rgb, App, Context, SharedString, Window};
use ps_ui::popup;
use ps_ui::theme::{pal, ui_font};
use std::time::Duration;

/// 窓の幅・字の大きさ・行の高さ（px）。
const WIDTH: f32 = 380.0;
const TEXT: f32 = 14.0;
const LINE: f32 = 21.0;

/// 字の長さに合わせた、窓の高さと出しておく時間（長いわけも、収まって読み切れるように）。
fn fit(text: &str) -> (f32, Duration) {
    let em: f32 = text.chars().map(|c| if c.is_ascii() { 0.6 } else { 1.0 }).sum();
    let lines = (em * TEXT / (WIDTH - 40.0)).ceil().clamp(1.0, 8.0);
    let read = 2200 + (em - 30.0).max(0.0) as u64 * 120; // 読む速さは 1 秒に 8 字ほど
    ((lines * LINE + 22.0).max(64.0), Duration::from_millis(read.min(12_000)))
}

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
            .text_size(px(TEXT))
            .font_family(ui_font())
            .child(div().min_w_0().line_height(px(LINE)).child(self.text.clone()))
    }
}

/// 知らせを出す（前の知らせは、出たままでも重ねて出す。短い間に消える）。
pub fn show(cx: &mut App, text: &str) {
    let text: SharedString = text.to_string().into();
    let (height, time) = fit(&text);
    let size = (WIDTH, height);
    popup::open(cx, popup::corner(size, cx), size, false, move |window, cx| {
        cx.spawn_in(window, async move |_, cx| {
            cx.background_executor().timer(time).await;
            let _ = cx.update(|window, _| window.remove_window());
        })
        .detach();
        Toast { text }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 短い知らせは今までどおり。長いわけ（場所の名前つき）は、窓が高くなり、長く出る。
    #[test]
    fn long_reasons_can_be_read() {
        assert_eq!(fit("コピーしました"), (64.0, Duration::from_millis(2200)));
        let (height, time) = fit("保存できない物があるので、開き直していません：書き込めません（\\\\server\\share\\2026年度\\見積書\\見積書_見本商事_印.pdf）: アクセスが拒否されました");
        assert!(height > 100.0 && time > Duration::from_secs(6), "{height} {time:?}");
        assert!(fit(&"長".repeat(900)).0 < 200.0);
    }
}
