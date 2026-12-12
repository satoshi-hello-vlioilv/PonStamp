//! 左の帯（登録した印）。札: 見本と名前を押すと呼び出す・「コピー」で登録した形のままコピー（Ctrl+1〜9）・「直す ▾」で名前・並べ替え・削除。

use crate::shell::{MainView, Metrics};
use crate::theme::{fs, pal, u};
use crate::widgets::{btn_small, dismiss, float_below, menu_item, menu_list, tip};
use gpui::prelude::*;
use gpui::{div, img, rgb, AnyElement, Context, FontWeight, IntoElement, ObjectFit, Window};
use ps_core::presets;

impl MainView {
    pub(crate) fn rail(&mut self, m: &Metrics, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let wide = m.wide_rail;
        let dirty = self.is_changed();
        let loaded = self.loaded;
        let card_w = (m.rail - 20.0 - 8.0) / 2.0;
        let list: Vec<Option<AnyElement>> = (0..self.presets.len())
            .map(|i| {
                let p = self.presets[i].clone();
                let thumb = self.thumb(&p);
                let on = loaded == Some(i);
                let n = if i < presets::SHORTCUT_COUNT { i + 1 } else { 0 };
                let load = div()
                    .id(format!("load-{i}"))
                    .flex()
                    .when(wide, |d| d.flex_col().w_full())
                    .items_center()
                    .gap(u(if wide { 4.0 } else { 10.0 }))
                    .min_w_0()
                    .cursor_pointer()
                    .tooltip(tip(format!("「{}」を呼び出す", p.name)))
                    .on_click(cx.listener(move |this, _, window, cx| this.load_preset(i, window, cx)))
                    .child(
                        div()
                            .flex_none()
                            .size(u(if wide { 72.0 } else { 36.0 }))
                            .when_some(thumb, |d, im| d.child(img(im).size_full().object_fit(ObjectFit::Contain))),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .min_w_0()
                            .when(wide, |d| d.items_center())
                            .child(div().overflow_hidden().whitespace_nowrap().child(p.name.clone()))
                            .when(on && dirty, |d| d.child(div().text_size(u(fs::XS)).text_color(rgb(pal::MUTED)).child("登録した形"))),
                    );
                let copy = btn_small(format!("cp-{i}"), "コピー")
                    .px(u(8.))
                    .py(u(3.))
                    .font_weight(FontWeight::BOLD)
                    .text_size(u(fs::XS))
                    .tooltip(tip(if n > 0 {
                        format!("登録した形でコピー（Ctrl+{n}）")
                    } else {
                        "登録した形でコピー".to_string()
                    }))
                    .on_click(cx.listener(move |this, _, _, cx| this.copy_preset(i, cx)));
                let open = self.menu == Some(i);
                let items = self.menu_items(i, cx);
                let more = div()
                    .relative()
                    .flex_none()
                    .child(
                        btn_small(format!("more-{i}"), "直す ▾")
                            .px(u(8.))
                            .py(u(3.))
                            .font_weight(FontWeight::BOLD)
                            .text_size(u(fs::XS))
                            .tooltip(tip("名前・並べ替え・削除"))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.menu = if this.menu == Some(i) { None } else { Some(i) };
                                cx.notify();
                            })),
                    )
                    .when(open, |d| {
                        d.child(dismiss(window, {
                            let me = cx.entity();
                            move |_, cx| {
                                me.update(cx, |this, cx| {
                                    this.menu = None;
                                    cx.notify();
                                })
                            }
                        }))
                        .child(float_below(true, menu_list("presetMenu", items)))
                    });
                let card = div()
                    .flex()
                    .rounded(u(10.))
                    .border_1()
                    .border_color(rgb(if on { pal::ACCENT } else { pal::CHIP_LINE }))
                    .bg(rgb(pal::PANEL));
                Some(
                    if wide {
                        card.w(u(card_w))
                            .flex_col()
                            .gap(u(6.))
                            .p(u(8.))
                            .child(div().flex().items_start().justify_between().child(
                                div().text_size(u(fs::XS)).text_color(rgb(pal::MUTED)).child(if n > 0 {
                                    n.to_string()
                                } else {
                                    String::new()
                                }),
                            ))
                            .child(load)
                            .child(div().flex().items_center().justify_between().gap(u(6.)).child(copy).child(more))
                    } else {
                        card.w_full()
                            .items_center()
                            .justify_between()
                            .gap(u(8.))
                            .px(u(8.))
                            .py(u(6.))
                            .child(load)
                            .child(div().flex().items_center().gap(u(6.)).child(copy).child(more))
                    }
                    .into_any_element(),
                )
            })
            .collect();
        div()
            .id("rail")
            .flex()
            .flex_col()
            .flex_none()
            .w(u(m.rail))
            .h_full()
            .overflow_y_scroll()
            .gap(u(6.))
            .px(u(10.))
            .py(u(14.))
            .bg(rgb(pal::CHIP))
            .border_r_1()
            .border_color(rgb(pal::LINE))
            .child(div().px(u(6.)).text_size(u(fs::SM)).font_weight(FontWeight::BOLD).text_color(rgb(pal::MUTED)).child("登録した印"))
            .child(div().flex().flex_wrap().gap(u(8.)).children(list.into_iter().flatten()))
            .child(
                btn_small("btnAddPreset", "＋ いまの印を登録")
                    .w_full()
                    .tooltip(tip("いま作っている印を登録します"))
                    .on_click(cx.listener(|this, _, window, cx| this.open_name_dialog(None, window, cx))),
            )
            .child(
                div()
                    .mt(u(8.))
                    .p(u(10.))
                    .rounded(u(9.))
                    .border_1()
                    .border_color(rgb(pal::LINE))
                    .bg(rgb(pal::PANEL))
                    .text_size(u(fs::XS))
                    .text_color(rgb(pal::MUTED))
                    .child(div().font_weight(FontWeight::BOLD).text_color(rgb(pal::TEXT)).child("右クリックからもコピーできます"))
                    .child("右下の印のアイコン、またはデスクトップ・フォルダの何も無い所を右クリックして（Windows 11 は「その他のオプションを確認」の中）、登録した印を押します。"),
            )
    }

    /// 「直す ▾」のメニュー: 名前を変える・前へ・後ろへ・削除（削除はすぐ消し、知らせから元に戻せる）。
    fn menu_items(&self, i: usize, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let last = i + 1 >= self.presets.len();
        let name = self.presets.get(i).map(|p| p.name.clone()).unwrap_or_default();
        let sep = || div().h(gpui::px(1.)).my(u(4.)).bg(rgb(pal::LINE)).into_any_element();
        vec![
            menu_item(format!("pm-name-{i}"), "名前を変える…", false, false)
                .on_click(cx.listener(move |this, _, window, cx| this.open_name_dialog(Some(i), window, cx)))
                .into_any_element(),
            sep(),
            menu_item(format!("pm-prev-{i}"), "前へ", i == 0, false)
                .when(i > 0, |d| {
                    d.on_click(cx.listener(move |this, _, _, cx| {
                        this.menu = None;
                        let next = presets::move_by(&this.presets, i, -1);
                        this.change_list(next, None, false, cx);
                    }))
                })
                .into_any_element(),
            menu_item(format!("pm-next-{i}"), "後ろへ", last, false)
                .when(!last, |d| {
                    d.on_click(cx.listener(move |this, _, _, cx| {
                        this.menu = None;
                        let next = presets::move_by(&this.presets, i, 1);
                        this.change_list(next, None, false, cx);
                    }))
                })
                .into_any_element(),
            sep(),
            menu_item(format!("pm-del-{i}"), "削除", false, true)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.menu = None;
                    let next = presets::remove(&this.presets, i);
                    this.change_list(next, Some(format!("「{name}」を消しました")), true, cx);
                }))
                .into_any_element(),
        ]
    }
}
