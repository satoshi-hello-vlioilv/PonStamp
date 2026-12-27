//! はじめの画面: 2 つの道具（画面キャプチャ・電子印）の入口と、いちばん使うことを 1 手で。

use crate::api::Take;
use crate::capture::take_icon;
use crate::icons::{icon, Ic};
use crate::shell::{MainView, Page};
use crate::theme::{fs, pal, u};
use crate::widgets::{btn_primary, btn_small, hint, keycap, tip};
use gpui::prelude::*;
use gpui::{div, img, rgb, Context, Div, FontWeight, IntoElement, ObjectFit, Stateful, Window};

/// 面（白い地・細い線・丸い角）。
fn panel() -> Div {
    div().flex().flex_col().p(u(22.)).rounded(u(14.)).border_1().border_color(rgb(pal::LINE)).bg(rgb(pal::PANEL)).shadow_sm()
}

/// まとまりの見出し（絵・名前・ひとこと）。
fn head(name: &'static str, what: &'static str, ic: Ic, tone: u32, soft: u32) -> Div {
    div()
        .flex()
        .items_center()
        .gap(u(14.))
        .child(div().flex_none().p(u(11.)).rounded(u(12.)).bg(rgb(soft)).child(icon(ic, 26.0, tone)))
        .child(
            div()
                .flex()
                .flex_col()
                .min_w_0()
                .child(div().text_size(u(20.)).font_weight(FontWeight::BOLD).child(name))
                .child(div().text_size(u(fs::SM)).text_color(rgb(pal::MUTED)).child(what)),
        )
}

/// 札の中の 1 行（押せる）。
fn action_row(id: String, left: impl IntoElement, right: impl IntoElement) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .items_center()
        .justify_between()
        .gap(u(10.))
        .px(u(12.))
        .h(u(44.))
        .rounded(u(9.))
        .border_1()
        .border_color(rgb(pal::LINE))
        .cursor_pointer()
        .hover(|s| s.border_color(rgb(pal::MUTED)))
        .child(left)
        .child(right)
}

impl MainView {
    pub(crate) fn home(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // 広い画面（2160×1440・125% など）では、幅と見本を大きくして空きを使う
        let (w, h) = self.view_size(window);
        let (room, tile, shot) = if w >= 1600.0 && h >= 1000.0 { (1480., 154., (260., 160.)) } else { (1320., 128., (224., 138.)) };
        let any_key = self.hotkey_texts().iter().any(|k| !k.is_empty());
        let capture = panel()
            .flex_1()
            .min_w_0()
            .gap(u(12.))
            .child(self.capture_head())
            .child(self.take_main(cx).mt(u(4.)))
            .child(self.take_row(Take::Full, cx))
            .child(self.take_row(Take::Repeat, cx))
            .when(any_key, |d| d.child(hint("ほかのアプリを使っている間も、このキーで撮れます").text_size(u(fs::SM))));
        let stamps = self.stamp_tiles(4, tile, cx);
        let stamp = panel()
            .flex_1()
            .min_w_0()
            .gap(u(16.))
            .child(self.stamp_head())
            .child(div().flex_1().child(stamps))
            .child(self.stamp_row(cx))
            .child(self.press_row(cx));
        let recent = self.recent(w.min(room) - 102.0, shot, cx); // 外と面の余白・線を除いた幅
        div().id("home").flex_1().min_h_0().overflow_y_scroll().flex().flex_col().items_center().child(
            // 上下は中央（下の余白を厚くして、目が先に行く上寄りに置く）
            div()
                .flex()
                .flex_col()
                .flex_none()
                .my_auto()
                .w_full()
                .max_w(u(room))
                .gap(u(20.))
                .px(u(28.))
                .pt(u(24.))
                .pb(u(56.))
                .child(div().flex().items_stretch().gap(u(20.)).child(capture).child(stamp))
                .child(panel().child(recent)),
        )
    }

    /// 画面キャプチャの見出し。
    fn capture_head(&self) -> Div {
        head("画面キャプチャ", "撮って、枠・矢印・文字を書き込み、貼り付ける", Ic::Camera, pal::CAPTURE, pal::CAPTURE_SOFT)
    }

    /// 電子印の見出し。
    fn stamp_head(&self) -> Div {
        head("電子印", "認印・日付印・角印を作り、書類に貼り付ける", Ic::Stamp, pal::ACCENT, pal::ACCENT_SOFT)
    }

    /// いちばん使う撮り方（大きなボタン。キーの置き場は下の行と同じ右端）。
    fn take_main(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let key = &self.hotkey_texts()[Take::Region as usize];
        btn_primary(
            "homeTake",
            div()
                .flex()
                .flex_1()
                .items_center()
                .justify_between()
                .child(div().flex().items_center().gap(u(12.)).child(icon(Ic::Scan, 22.0, pal::ON_FILL)).child(Take::Region.action().label))
                .when(!key.is_empty(), |d| d.child(keycap(key))),
        )
        .h(u(60.))
        .px(u(14.))
        .text_size(u(18.))
        .on_click(cx.listener(|this, _, _, cx| this.take(Take::Region, 0, cx)))
    }

    /// ほかの撮り方の 1 行。
    fn take_row(&self, t: Take, cx: &mut Context<Self>) -> Stateful<Div> {
        action_row(
            format!("home-{}", t.key()),
            div().flex().items_center().gap(u(10.)).child(icon(take_icon(t), 18.0, pal::CAPTURE)).child(t.action().label),
            keycap(&self.hotkey_texts()[t as usize]),
        )
        .on_click(cx.listener(move |this, _, _, cx| this.take(t, 0, cx)))
    }

    /// 登録した印の札（押すとそのままコピー）。n 個まで・幅 w。まだ無ければ、することを言う。
    fn stamp_tiles(&mut self, n: usize, w: f32, cx: &mut Context<Self>) -> Div {
        if self.presets.is_empty() {
            return hint("まだ登録した印がありません。作って登録すると、ここから 1 回押すだけでコピーできます。").text_size(u(fs::SM));
        }
        let tiles: Vec<_> = (0..self.presets.len().min(n))
            .map(|i| {
                let p = self.presets[i].clone();
                let thumb = self.thumb(&p);
                div()
                    .id(format!("home-stamp-{i}"))
                    .flex()
                    .flex_col()
                    .w(u(w))
                    .items_center()
                    .gap(u(6.))
                    .p(u(10.))
                    .rounded(u(9.))
                    .border_1()
                    .border_color(rgb(pal::LINE))
                    .bg(rgb(pal::PANEL))
                    .cursor_pointer()
                    .hover(|s| s.border_color(rgb(pal::MUTED)))
                    .tooltip(tip(format!("押すとコピー（Ctrl+{}）", i + 1)))
                    .on_click(cx.listener(move |this, _, _, cx| this.copy_preset(i, false, cx)))
                    .child(div().size(u(w * 0.55)).when_some(thumb, |d, im| d.child(img(im).size_full().object_fit(ObjectFit::Contain))))
                    .child(div().w_full().text_center().text_size(u(fs::SM)).truncate().child(p.name))
            })
            .collect();
        div()
            .flex()
            .flex_col()
            .gap(u(8.))
            .child(hint("登録した印（押すとコピー）"))
            .child(div().flex().flex_wrap().gap(u(10.)).children(tiles))
    }

    /// 印を作る画面への入口。
    fn stamp_row(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        action_row(
            "homeStamp".into(),
            div().flex().items_center().gap(u(10.)).child(icon(Ic::Pencil, 18.0, pal::ACCENT)).child("印を作る・直す"),
            div().text_color(rgb(pal::MUTED)).child("›"),
        )
        .on_click(cx.listener(|this, _, window, cx| {
            this.pressing = false;
            this.go(Page::Stamp, window, cx)
        }))
    }

    /// PDF に印を押す画面への入口。
    fn press_row(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        action_row(
            "homePress".into(),
            div().flex().items_center().gap(u(10.)).child(icon(Ic::FileText, 18.0, pal::ACCENT)).child("PDF に印を押す"),
            div().text_color(rgb(pal::MUTED)).child("›"),
        )
        .on_click(cx.listener(|this, _, window, cx| this.go_press(window, cx)))
    }

    /// 撮った画像（押すと書き込みの画面で開く）。width に入る分だけ並べ、残りの枚数を言う。まだ無ければ、ここに並ぶことを言う。
    fn recent(&mut self, width: f32, (w, h): (f32, f32), cx: &mut Context<Self>) -> Div {
        const GAP: f32 = 12.0;
        let said = self.shot_toast(cx);
        let view = self.capture.read(cx);
        let all = view.shots.len();
        let n = all.min(((width + GAP) / (w + GAP)) as usize).clamp(all.min(1), 5);
        let tiles: Vec<_> = (0..n).map(|i| view.thumb_tile(&self.capture, i, (w, h), false)).collect();
        let clear = view.clear_button(&self.capture);
        let title =
            if all == 0 { "撮った画像".into() } else { format!("撮った画像 {all} 枚（押すと続きを書き込む）") };
        let more = (all > n).then(|| {
            btn_small("homeMore", format!("ほか {} 枚を見る", all - n))
                .on_click(cx.listener(|this, _, window, cx| this.go(Page::Capture, window, cx)))
        });
        // 高さを決めておく（知らせが出入りしても、下の札が動いて押し間違えないように）
        let head = div()
            .flex()
            .items_center()
            .gap(u(8.))
            .h(u(40.))
            .mt(u(-10.))
            .child(hint(title).flex_1())
            .children(said)
            .children(more)
            .children(clear);
        let row = if all == 0 {
            div()
                .flex()
                .items_center()
                .justify_center()
                .h(u(56.))
                .rounded(u(9.))
                .border_1()
                .border_dashed()
                .border_color(rgb(pal::CHIP_LINE))
                .text_size(u(fs::SM))
                .text_color(rgb(pal::MUTED))
                .child("撮るとここに並びます")
        } else {
            div().flex().gap(u(GAP)).children(
                tiles
                    .into_iter()
                    .enumerate()
                    .map(|(i, t)| t.on_click(cx.listener(move |this, _, window, cx| this.open_shot(i, window, cx)))),
            )
        };
        div().flex().flex_col().gap(u(6.)).child(head).child(row)
    }
}
