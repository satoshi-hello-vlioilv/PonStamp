//! 印とコピー（印・寸法・地・コピーの行は 1 本の縦の並び）と、その右の「大きさと風合い」の札（スライダーはここだけ）。
//! 版 1.5 で決めた置き方（改良案 B2）そのまま。

use crate::shell::{Dialog, MainView, Metrics};
use crate::theme::{fs, pal, u};
use crate::widgets::{btn, btn_primary, btn_small, hint, tip};
use gpui::prelude::*;
use gpui::{div, img, px, relative, rgb, AnyElement, Context, FontWeight, IntoElement, ObjectFit, Window};
use gpui_component::input::Input;
use gpui_component::slider::Slider;

impl MainView {
    pub(crate) fn stage_area(&mut self, m: &Metrics, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let _ = window;
        let box_w = m.w - m.rail - m.panel - 40.0;
        let side = if box_w < 400.0 {
            172.0
        } else if box_w < 600.0 {
            186.0
        } else if box_w >= 900.0 {
            264.0
        } else {
            224.0
        };
        let tune_w = side - 24.0;
        div()
            .flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .items_center()
            .justify_center()
            .gap(u(24.))
            .p(u(20.))
            .child(self.pstack(m, box_w, cx))
            .child(self.tune(tune_w, box_w < 600.0, cx))
    }

    fn pstack(&mut self, m: &Metrics, box_w: f32, cx: &mut Context<Self>) -> impl IntoElement {
        let wide = box_w >= 760.0;
        // 幅が狭いときは小さいボタンにして、1 段に 2 つ並べる
        let narrow = m.stage < 330.0;
        let small = |d: gpui::Stateful<gpui::Div>| d.px(u(8.)).py(u(5.)).gap(u(2.)).text_size(u(fs::SM));
        let s = self.s.clone();
        let px_side = s.export_px();
        let stage = div()
            .id("stage")
            .flex_none()
            .size(u(m.stage))
            .rounded(u(14.))
            .border_1()
            .border_color(rgb(pal::LINE))
            .overflow_hidden()
            .bg(rgb(pal::CK2))
            .when_some(self.preview.clone(), |d, im| d.child(img(im).size_full().object_fit(ObjectFit::Fill)));
        let bg_pill = |id: &'static str, text: &'static str, v: &'static str, on: bool, cx: &mut Context<Self>| {
            div()
                .id(id)
                .px(u(12.))
                .h(u(26.))
                .flex()
                .items_center()
                .rounded(u(6.))
                .text_size(u(fs::XS))
                .cursor_pointer()
                .when(on, |d| d.bg(rgb(pal::PANEL)).text_color(rgb(pal::TEXT)).font_weight(FontWeight::BOLD).shadow_sm())
                .when(!on, |d| d.text_color(rgb(pal::MUTED)))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.s.bg = v.to_string();
                    this.changed(window, cx);
                }))
                .child(text)
        };
        let kbd = |t: &'static str| div().ml(u(6.)).font_family(crate::theme::mono_font()).text_size(u(fs::SM)).opacity(0.85).child(t);
        div()
            .flex()
            .flex_col()
            .flex_none()
            .items_center()
            .gap(u(12.))
            .w(u(m.stage))
            .child(stage)
            .child(div().text_size(u(fs::XS)).text_color(rgb(pal::MUTED)).text_center().child(if narrow {
                format!("{} {}mm・{}dpi（{px_side}px）", s.kind.label(), s.size(), s.dpi)
            } else {
                format!("{}　{}mm ・ {}dpi → {px_side}×{px_side}px", s.kind.label(), s.size(), s.dpi)
            }))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .w_full()
                    .items_center()
                    .justify_center()
                    .gap(u(8.))
                    .child(div().text_size(u(fs::XS)).text_color(rgb(pal::MUTED)).whitespace_nowrap().child("プレビューの地"))
                    .child(
                        div()
                            .flex()
                            .gap(u(2.))
                            .p(u(3.))
                            .rounded(u(9.))
                            .bg(rgb(pal::CHIP))
                            .child(bg_pill("bgChecker", "透明", "checker", s.bg != "paper", cx))
                            .child(bg_pill("bgPaper", "白紙", "paper", s.bg == "paper", cx)),
                    )
                    .when(wide, |d| d.child(hint("書き出す PNG はいつも透明です"))),
            )
            .child(
                // 幅が足りないときは（画面の文字 125% など）はみ出さず次の行へ折り返す
                div()
                    .flex()
                    .flex_wrap()
                    .w_full()
                    .items_center()
                    .justify_center()
                    .gap(u(8.))
                    .child(
                        btn_primary("btnCopy", div().flex().items_center().child("コピー").when(wide, |d| d.child(kbd("Ctrl+Enter"))))
                            .when(narrow, small)
                            .tooltip(tip("コピー（Ctrl+Enter）"))
                            .on_click(cx.listener(|this, _, _, cx| this.copy_stamp(cx))),
                    )
                    .child(
                        btn("btnSave", div().flex().items_center().child("PNG保存").when(wide, |d| d.child(kbd("Ctrl+S"))))
                            .when(narrow, small)
                            .tooltip(tip("PNG で保存（Ctrl+S）"))
                            .on_click(cx.listener(|this, _, _, cx| this.save_stamp(cx))),
                    )
                    .child(
                        btn("btnFolder", if narrow { "フォルダ" } else { "保存フォルダ" })
                            .when(narrow, small)
                            .on_click(cx.listener(|this, _, _, cx| this.act(cx, |b| b.open_folder(), |_, (), _| {}))),
                    ),
            )
            .child(div().w_full().text_size(u(fs::XS)).text_color(rgb(pal::MUTED)).text_center().child(if wide {
                "Excel・Word などで Ctrl+V で貼り付け。登録した印は Ctrl+1〜9 でもコピー"
            } else {
                "Excel・Word へ Ctrl+V で貼り付け\n登録した印は Ctrl+1〜9 でもコピー"
            }))
            .child(
                div()
                    .id("btnCheck")
                    .w_full()
                    .flex()
                    .flex_wrap()
                    .justify_center()
                    .gap_x(u(4.))
                    .text_size(u(fs::XS))
                    .text_color(rgb(pal::FOCUS))
                    .text_center()
                    .cursor_pointer()
                    .hover(|s| s.underline())
                    .on_click(cx.listener(|this, _, window, cx| this.open_dialog(Dialog::Check, window, cx)))
                    .when(!narrow, |d| d.child(div().whitespace_nowrap().child("貼った大きさが違うときは")))
                    .child(div().whitespace_nowrap().child(if narrow {
                        "大きさが違うとき → 確かめる"
                    } else {
                        "→ 大きさを確かめる"
                    })),
            )
    }

    /// 「大きさと風合い」の札。どれも「名前 ｜ 値」の行と、その下の帯。
    fn tune(&mut self, width: f32, narrow: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let s = self.s.clone();
        let row = |name: &'static str, value: String| {
            div()
                .flex()
                .items_center()
                .justify_between()
                .text_size(u(fs::SM))
                .child(div().whitespace_nowrap().child(name))
                .child(div().font_weight(FontWeight::BOLD).whitespace_nowrap().child(value))
        };
        let slider = |i: usize| -> AnyElement {
            div().w_full().child(Slider::new(&self.sl[i]).horizontal().bg(rgb(pal::ACCENT)).text_color(rgb(pal::PANEL))).into_any_element()
        };
        let (lo, hi) = (self.sl[0].read(cx).min_value(), self.sl[0].read(cx).max_value());
        let size_row = div()
            .flex()
            .flex_col()
            .gap(u(2.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .text_size(u(fs::SM))
                    .child(div().whitespace_nowrap().child(if narrow { "大きさ(mm)" } else { "印の大きさ" }))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(u(4.))
                            .child(div().w(u(if narrow { 50.0 } else { 64.0 })).child(Input::new(&self.in_size)))
                            .when(!narrow, |d| d.child(div().font_weight(FontWeight::BOLD).child("mm"))),
                    ),
            )
            .child(slider(0))
            .when(!narrow, |d| {
                d.child(div().relative().h(u(24.)).mx(u(9.)).children(s.kind.sizes().iter().map(|mm| {
                    let mm = *mm;
                    let frac = if hi > lo { ((mm as f32 - lo) / (hi - lo)).clamp(0.0, 1.0) } else { 0.0 };
                    let on = (s.size() - mm).abs() < 1e-6;
                    div()
                        .id(format!("tick-{mm}"))
                        .absolute()
                        .left(relative(frac))
                        .ml(u(-17.))
                        .w(u(34.))
                        .h(u(22.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(u(5.))
                        .text_size(u(fs::XS))
                        .text_color(rgb(if on { pal::TEXT } else { pal::MUTED }))
                        .when(on, |d| d.font_weight(FontWeight::BOLD))
                        .cursor_pointer()
                        .hover(|s| s.bg(rgb(pal::CHIP)))
                        .tooltip(tip(format!("{mm}mm にする")))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.s.set_size(mm);
                            this.changed(window, cx);
                        }))
                        .child(format!("{mm}"))
                })))
            });
        div()
            .id("tune")
            .flex()
            .flex_col()
            .flex_none()
            .w(u(width))
            .gap(u(8.))
            .px(u(14.))
            .py(u(12.))
            .rounded(u(12.))
            .border_1()
            .border_color(rgb(pal::LINE))
            .bg(rgb(pal::PANEL))
            .child(div().text_size(u(fs::SM)).font_weight(FontWeight::BOLD).child("大きさと風合い"))
            .child(size_row)
            .child(row("字の大きさ", format!("{}%", s.text_size.min(s.kind.text_max()))))
            .child(slider(1))
            .child(row("枠の太さ", format!("{}", s.border)))
            .child(slider(2))
            .child(row("字の太さ", format!("{}", s.bold)))
            .child(slider(3))
            .child(row("かすれ", format!("{}", s.kasure)))
            .child(slider(4))
            .child(row("傾き", format!("{}°", s.tilt)))
            .child(slider(5))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(u(6.))
                    .child(btn_small("btnReseed", "かすれ模様を変える").w_full().on_click(cx.listener(|this, _, window, cx| {
                        let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.subsec_nanos()).unwrap_or(1);
                        this.s.seed = 1 + n % 100_000;
                        if this.s.kasure == 0.0 {
                            this.s.kasure = MainView::kasure_default();
                        }
                        this.changed(window, cx);
                    })))
                    .child(btn_small("btnResetAdv", "すべて初期値に戻す").w_full().on_click(cx.listener(|this, _, window, cx| {
                        this.s.reset_tune();
                        this.changed(window, cx);
                    }))),
            )
            .child(div().h(px(0.)))
    }
}
