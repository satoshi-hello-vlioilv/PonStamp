//! 共通の部品（同じ物は同じ形・同じ色: ボタン・切り替え・札・窓の枠・重ねて出す物）。
//!
//! どれも `Stateful<Div>`・`Div` を返すので、呼ぶ側が `.on_click(…)`・`.tooltip(…)` などを足す。

use crate::icons::{icon, Ic};
use crate::theme::{fs, pal, u};
use gpui::prelude::*;
use gpui::{
    anchored, deferred, div, px, rgb, rgba, AnyElement, App, Div, ElementId, FontWeight, MouseButton, MouseDownEvent, SharedString,
    Stateful, Window,
};
use ps_core::access::Role;

/// 字の説明（指を乗せると出る）。`.tooltip(tip("…"))`
pub fn tip(text: impl Into<SharedString>) -> impl Fn(&mut Window, &mut App) -> gpui::AnyView + 'static {
    let t: SharedString = text.into();
    move |w, cx| gpui_component::tooltip::Tooltip::new(t.clone()).build(w, cx)
}

fn btn_base(id: impl Into<ElementId>, label: impl IntoElement) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .gap(u(6.))
        .px(u(16.))
        .py(u(9.))
        .border_1()
        .border_color(rgb(pal::LINE))
        .rounded(u(9.))
        .bg(rgb(pal::PANEL))
        .text_color(rgb(pal::TEXT))
        .text_size(u(fs::MD))
        .whitespace_nowrap()
        .cursor_pointer()
        .child(label)
}

/// ふつうのボタン（白地・灰の線）。
pub fn btn(id: impl Into<ElementId>, label: impl IntoElement) -> Stateful<Div> {
    btn_base(id, label).hover(|s| s.border_color(rgb(pal::MUTED)))
}

/// ボタンを小さい寸法にする。
fn small(b: Stateful<Div>) -> Stateful<Div> {
    b.px(u(12.)).py(u(5.)).text_size(u(fs::SM))
}

/// 小さいボタン。
pub fn btn_small(id: impl Into<ElementId>, label: impl IntoElement) -> Stateful<Div> {
    small(btn(id, label))
}

/// 主のボタン（朱地・白字。その場でいちばん押す物に 1 つだけ）。
pub fn btn_primary(id: impl Into<ElementId>, label: impl IntoElement) -> Stateful<Div> {
    btn_base(id, label)
        .bg(rgb(pal::ACCENT))
        .border_color(rgb(pal::ACCENT))
        .text_color(rgb(pal::ON_FILL))
        .font_weight(FontWeight::BOLD)
        .hover(|s| s.bg(rgb(pal::ACCENT_HOVER)))
}

/// 主のボタン。まだ押せないとき（ready = false）は、灰の地に読める字で、何が要るかを言う場所にする（薄めると、その言葉が読めない）。
pub fn btn_primary_if(ready: bool, id: impl Into<ElementId>, label: impl IntoElement) -> Stateful<Div> {
    if ready {
        return btn_primary(id, label);
    }
    btn_base(id, label)
        .bg(rgb(pal::CHIP))
        .border_color(rgb(pal::CHIP_LINE))
        .text_color(rgb(pal::MUTED))
        .font_weight(FontWeight::BOLD)
        .cursor_default()
}

/// 主の小さいボタン。
pub fn btn_primary_small(id: impl Into<ElementId>, label: impl IntoElement) -> Stateful<Div> {
    small(btn_primary(id, label))
}

/// アプリが見つけた物を扱う小さいボタン（青地。画像の上の青い枠・道具の青い数と同じ色でつなぐ。朱の主のボタンと競わせない）。
pub fn btn_found_small(id: impl Into<ElementId>, label: impl IntoElement) -> Stateful<Div> {
    small(btn_base(id, label))
        .bg(rgb(pal::FOCUS))
        .border_color(rgb(pal::FOCUS))
        .text_color(rgb(pal::ON_FILL))
        .font_weight(FontWeight::BOLD)
        .hover(|s| s.opacity(0.9))
}

/// 目立たない小さいボタン（枠なし）。
pub fn btn_quiet(id: impl Into<ElementId>, label: impl IntoElement) -> Stateful<Div> {
    // hover は 1 つの部品に 1 回しか付けられない（2 回目は GPUI が panic する）ので、btn_small を土台にせず btn_base から作る
    small(btn_base(id, label)).border_color(gpui::transparent_black()).text_color(rgb(pal::MUTED)).hover(|s| s.bg(rgb(pal::CHIP)))
}

/// 切り替えの札（押せる・押している）。押した形は白地・太字・薄い影。
pub fn seg_btn(id: impl Into<ElementId>, label: impl IntoElement, on: bool) -> Stateful<Div> {
    let d = div()
        .id(id)
        .flex()
        .flex_1()
        .items_center()
        .justify_center()
        .gap(u(4.))
        .px(u(12.))
        .h(u(30.))
        .rounded(u(6.))
        .text_size(u(fs::MD))
        .whitespace_nowrap()
        .cursor_pointer()
        .child(label);
    if on {
        d.bg(rgb(pal::PANEL)).text_color(rgb(pal::TEXT)).font_weight(FontWeight::BOLD).shadow_sm()
    } else {
        d.text_color(rgb(pal::MUTED)).hover(|s| s.bg(rgba(pal::SEG_HOVER)))
    }
}

/// 切り替えの札の入れ物（chip 色の地の帯）。
pub fn seg() -> Div {
    div().flex().items_center().gap(u(2.)).p(u(3.)).rounded(u(9.)).bg(rgb(pal::CHIP))
}

/// 見出し（「印の文字」など。右へ細い線）。
pub fn group(title: impl Into<SharedString>) -> Div {
    div()
        .flex()
        .items_center()
        .gap(u(10.))
        .mt(u(4.))
        .text_size(u(fs::SM))
        .font_weight(FontWeight::BOLD)
        .child(title.into())
        .child(div().flex_1().h(px(1.)).bg(rgb(pal::LINE)))
}

/// 入れる・切るのつまみ（押したときの動きは呼ぶ側が足す。can でなければ薄く出す）。
pub fn switch(id: impl Into<ElementId>, on: bool, can: bool) -> Stateful<Div> {
    switch_in(id, on, can, (pal::ACCENT, pal::CHIP_LINE))
}

/// 入・切の色を決めるつまみ（色: 入・切）。
pub fn switch_in(id: impl Into<ElementId>, on: bool, can: bool, tones: (u32, u32)) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .w(u(38.))
        .h(u(22.))
        .p(u(2.))
        .rounded_full()
        .bg(rgb(if on { tones.0 } else { tones.1 }))
        .when(on, |d| d.justify_end())
        .when(!can, |d| d.opacity(0.4))
        .when(can, |d| d.cursor_pointer())
        .child(div().size(u(18.)).rounded_full().bg(rgb(pal::ON_FILL)))
}

/// 入れる・外すを、いくつでも選べる札（四角いチェックつき）。
pub fn tick(id: impl Into<ElementId>, text: &'static str, on: bool) -> Stateful<Div> {
    let line = rgb(if on { pal::ACCENT } else { pal::CHIP_LINE });
    let mark = div().flex().flex_none().items_center().justify_center().size(u(16.)).rounded(u(4.)).border_1().border_color(line);
    div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .gap(u(6.))
        .px(u(12.))
        .h(u(28.))
        .rounded(u(7.))
        .border_1()
        .border_color(rgb(if on { pal::ACCENT } else { pal::LINE }))
        .text_size(u(fs::SM))
        .cursor_pointer()
        .child(mark.when(on, |d| d.bg(rgb(pal::ACCENT)).child(icon(Ic::Check, 12.0, pal::ON_FILL))))
        .child(div().when(on, |d| d.font_weight(FontWeight::BOLD)).child(text))
}

/// 状態の札（丸い小さな札。色は字・地の組）。
pub fn chip(text: impl Into<SharedString>, (fg, bg): (u32, u32)) -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .px(u(8.))
        .h(u(22.))
        .rounded_full()
        .bg(rgb(bg))
        .text_color(rgb(fg))
        .text_size(u(fs::XS))
        .font_weight(FontWeight::BOLD)
        .whitespace_nowrap()
        .child(text.into())
}

/// 権限区分の札（どこでも同じ色）。
pub fn role_chip(label: &str) -> Div {
    let tone = match Role::of(label) {
        Some(Role::Developer) => pal::DEVELOPER,
        Some(Role::Maintainer) => pal::MAINTAINER,
        Some(Role::Operator) => pal::OPERATOR,
        _ => pal::USER,
    };
    chip(label.to_string(), tone)
}

/// 進み具合の棒（0〜1）。
pub fn bar(part: f32, tone: u32) -> Div {
    div()
        .w_full()
        .h(u(6.))
        .rounded_full()
        .bg(rgb(pal::LINE))
        .overflow_hidden()
        .child(div().h_full().rounded_full().bg(rgb(tone)).w(gpui::relative(part.clamp(0.0, 1.0))))
}

/// 欄の名前（小さな灰色の字）。
pub fn label(text: impl Into<SharedString>) -> Div {
    hint(text)
}

/// 説明の字（薄い灰色）。
pub fn hint(text: impl Into<SharedString>) -> Div {
    div().text_size(u(fs::XS)).text_color(rgb(pal::MUTED)).child(text.into())
}

/// 知らせの札（中身は呼ぶ側が入れる）。
pub fn toast_box(err: bool) -> Div {
    div()
        .flex()
        .items_center()
        .gap(u(12.))
        .max_w(u(520.))
        .px(u(16.))
        .py(u(10.))
        .rounded(u(10.))
        .bg(rgb(if err { pal::TOAST_ERR } else { pal::TOAST }))
        .text_color(rgb(pal::ON_FILL))
        .text_size(u(fs::SM))
        .shadow_lg()
}

/// 窓を閉じる ×。
pub fn close_x(id: impl Into<ElementId>) -> Stateful<Div> {
    div()
        .id(id)
        .flex_none()
        .size(u(30.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(u(6.))
        .text_size(u(18.))
        .text_color(rgb(pal::MUTED))
        .cursor_pointer()
        .hover(|s| s.bg(rgb(pal::CHIP)).text_color(rgb(pal::TEXT)))
        .tooltip(tip("閉じる（Esc）"))
        .child("×")
}

/// 重ねて出す窓の枠: 見出し（名前・右の操作・×）と中身。外の暗い幕は shell が敷く。
pub fn dialog_frame(title: impl Into<SharedString>, close: Stateful<Div>, body: impl IntoElement) -> Div {
    div()
        .flex()
        .flex_col()
        .bg(rgb(pal::PANEL))
        .rounded(u(12.))
        .border_1()
        .border_color(rgb(pal::LINE))
        .shadow_lg()
        .overflow_hidden()
        .child(
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap(u(10.))
                .px(u(18.))
                .py(u(10.))
                .border_b_1()
                .border_color(rgb(pal::LINE))
                .child(div().flex_1().text_size(u(fs::LG)).font_weight(FontWeight::BOLD).child(title.into()))
                .child(close),
        )
        .child(div().flex().flex_col().flex_1().min_h_0().child(body))
}

/// 何も無い所を押すと閉じる幕（小窓・ポップアップの後ろ。押した所の物は動かさない）。
pub fn dismiss(window: &Window, on: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static) -> impl IntoElement {
    let vs = window.viewport_size();
    deferred(
        anchored()
            .position(gpui::point(px(0.), px(0.)))
            .child(div().id("dismiss").w(vs.width).h(vs.height).occlude().on_mouse_down(MouseButton::Left, on)),
    )
    .with_priority(1)
}

/// 押した物の下に重ねて出す（窓の端で折り返す）。right: 右の端をそろえる。親は relative にする。
pub fn float_below(right: bool, child: impl IntoElement) -> impl IntoElement {
    let anchor = if right { gpui::Anchor::TopRight } else { gpui::Anchor::TopLeft };
    let spot = div().absolute().top_full().size_0();
    let spot = if right { spot.right_0() } else { spot.left_0() };
    spot.child(deferred(anchored().anchor(anchor).snap_to_window_with_margin(px(8.)).child(child)).with_priority(2))
}

/// ポップアップのメニュー（札の下に出す並び）。
pub fn menu_list(id: impl Into<ElementId>, items: Vec<AnyElement>) -> Stateful<Div> {
    div()
        .id(id)
        .occlude()
        .mt(px(2.))
        .min_w(u(180.))
        .flex()
        .flex_col()
        .p(u(6.))
        .bg(rgb(pal::PANEL))
        .border_1()
        .border_color(rgb(pal::LINE))
        .rounded(u(10.))
        .shadow_lg()
        .text_color(rgb(pal::TEXT))
        .children(items)
}

/// メニューの 1 行（押せない行は薄く）。
pub fn menu_item(id: impl Into<ElementId>, text: impl Into<SharedString>, off: bool, danger: bool) -> Stateful<Div> {
    let d = div().id(id).px(u(10.)).py(u(7.)).rounded(u(6.)).text_size(u(fs::SM)).child(text.into());
    if off {
        d.text_color(rgb(pal::MUTED)).opacity(0.55)
    } else {
        let d = d.cursor_pointer().hover(|s| s.bg(rgb(pal::CHIP)));
        if danger {
            d.text_color(rgb(pal::ACCENT))
        } else {
            d
        }
    }
}

/// キーの組み合わせ（「Ctrl+Alt+S」をキーの形の札に分けて並べる）。
pub fn keycap(keys: &str) -> Div {
    div().flex().flex_none().items_center().gap(u(3.)).children(keys.split('+').map(|k| {
        div()
            .px(u(7.))
            .py(u(1.))
            .rounded(u(5.))
            .border_1()
            .border_color(rgb(pal::CHIP_LINE))
            .bg(rgb(pal::PANEL))
            .text_size(u(fs::XS))
            .text_color(rgb(pal::TEXT))
            .whitespace_nowrap()
            .child(k.to_string())
    }))
}
