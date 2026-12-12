//! 重ねて出す窓（更新履歴・貼り付けの大きさの確かめ・登録名）と、それを載せる幕。設定の窓の中身は settings.rs。

use crate::shell::{Dialog, MainView};
use crate::theme::{fs, pal, u};
use crate::widgets::{btn, btn_primary, btn_primary_small, btn_small, close_x, dialog_frame, hint, label};
use gpui::prelude::*;
use gpui::{div, img, rgb, rgba, AnyElement, Context, FontWeight, IntoElement, ObjectFit, Window};
use gpui_component::input::Input;
use gpui_component::scroll::ScrollableElement;
use ps_core::pngx;
use ps_core::ruler::RULER_MM;

impl MainView {
    /// 暗い幕と、その真ん中の窓（Esc か × で閉じる）。
    pub(crate) fn dialog_overlay(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let m = self.metrics(window);
        let (title, width, body): (String, f32, AnyElement) = match self.dialog {
            Dialog::None => return None,
            Dialog::History => ("更新履歴".into(), 640.0, self.history_body()),
            Dialog::Check => ("貼り付けの大きさを確かめる".into(), 640.0, self.check_body(cx)),
            Dialog::Name => (if self.renaming.is_some() { "名前を変える" } else { "登録名" }.into(), 420.0, self.name_body(cx)),
            Dialog::Settings => ("設定".into(), 780.0, self.settings_body(window, cx)),
        };
        let close = close_x("dlgClose").on_click(cx.listener(|this, _, window, cx| this.close_top(window, cx)));
        Some(
            div()
                .id("backdrop")
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .bg(rgba(0x1d233066))
                .occlude()
                .child(div().id("dlg").w(u(width.min(m.w - 40.0))).max_h(u(m.h - 60.0)).flex().flex_col().occlude().child(dialog_frame(
                    title,
                    close,
                    div().id("dlgBody").flex().flex_col().max_h(u(m.h - 130.0)).overflow_y_scrollbar().child(body),
                ))),
        )
    }

    fn history_body(&self) -> AnyElement {
        let now = self.st["info"]["version"].as_str().unwrap_or("").to_string();
        div()
            .flex()
            .flex_col()
            .gap(u(14.))
            .p(u(18.))
            .children(self.changelog.iter().map(|e| {
                let v = e["version"].as_str().unwrap_or("");
                div()
                    .flex()
                    .flex_col()
                    .gap(u(4.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(u(8.))
                            .child(div().text_size(u(fs::LG)).font_weight(FontWeight::BOLD).child(format!("ver {v}")))
                            .child(hint(e["date"].as_str().unwrap_or("").to_string()))
                            .when(v == now, |d| {
                                d.child(
                                    div()
                                        .px(u(8.))
                                        .rounded_full()
                                        .border_1()
                                        .border_color(rgb(pal::ACCENT))
                                        .text_color(rgb(pal::ACCENT))
                                        .text_size(u(fs::XS))
                                        .font_weight(FontWeight::BOLD)
                                        .child("いまの版"),
                                )
                            }),
                    )
                    .children(e["notes"].as_array().into_iter().flatten().map(|n| {
                        div()
                            .flex()
                            .gap(u(8.))
                            .text_size(u(fs::SM))
                            .child(div().flex_none().text_color(rgb(pal::MUTED)).child("・"))
                            .child(div().flex_1().min_w_0().child(n.as_str().unwrap_or("").to_string()))
                    }))
            }))
            .into_any_element()
    }

    fn check_body(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let dpi = self.s.dpi;
        let ruler = self.ruler.clone();
        let step = |n: u32, text: String| {
            div()
                .flex()
                .gap(u(8.))
                .text_size(u(fs::SM))
                .child(div().flex_none().text_color(rgb(pal::MUTED)).child(format!("{n}.")))
                .child(div().flex_1().child(text))
        };
        div()
            .flex()
            .flex_col()
            .gap(u(12.))
            .p(u(18.))
            .child(div().w_full().h(u(190.)).rounded(u(4.)).border_1().border_color(rgb(pal::LINE)).overflow_hidden().when_some(ruler, |d, im| {
                d.child(img(im).size_full().object_fit(ObjectFit::Contain))
            }))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(u(4.))
                    .child(step(1, "「ものさしをコピー」を押す".into()))
                    .child(step(2, "Word・Excel・PowerPoint に Ctrl+V で貼る".into()))
                    .child(step(3, format!("貼った図を選び、「図の形式」→「サイズ」の幅が {RULER_MM:.0} mm か見る"))),
            )
            .child(
                div()
                    .flex()
                    .gap(u(8.))
                    .child(btn_primary_small("btnRulerCopy", "ものさしをコピー").on_click(cx.listener(|this, _, _, cx| this.copy_ruler(cx))))
                    .child(btn_small("btnRulerSave", "PNG で保存").on_click(cx.listener(|this, _, _, cx| this.save_ruler(cx)))),
            )
            .child(hint(format!(
                "いまの解像度（{dpi} dpi）で、印と同じ道（コピー・保存）を通します。{RULER_MM:.0} mm でなければ、PNG で保存してファイルから挿入してください。"
            )))
            .into_any_element()
    }

    /// ものさしの PNG（いまの解像度）。
    fn ruler_png(&self) -> Result<Vec<u8>, String> {
        let png = ps_core::ruler::draw_ruler(self.s.dpi).encode_png().map_err(|e| e.to_string())?;
        pngx::with_dpi(&png, self.s.dpi)
    }

    fn copy_ruler(&mut self, cx: &mut Context<Self>) {
        let dpi = self.s.dpi;
        let png = match self.ruler_png() {
            Ok(p) => p,
            Err(e) => return self.say(format!("コピーできませんでした：{e}"), true, cx),
        };
        cx.spawn(async move |this, cx| {
            let r = this.update(cx, |_, cx| Self::put_clipboard(png, dpi, cx)).map_err(|e| e.to_string());
            let r = match r {
                Ok(t) => t.await,
                Err(e) => Err(e),
            };
            this.update(cx, |me, cx| match r {
                Ok(()) => me.say(format!("ものさしをコピーしました。貼った図の幅が {RULER_MM:.0} mm か見てください"), false, cx),
                Err(e) => me.say(format!("コピーできませんでした：{e}"), true, cx),
            })
            .ok();
        })
        .detach();
    }

    fn save_ruler(&mut self, cx: &mut Context<Self>) {
        let dpi = self.s.dpi;
        let png = match self.ruler_png() {
            Ok(p) => p,
            Err(e) => return self.say(format!("保存できませんでした：{e}"), true, cx),
        };
        let name = format!("ものさし_{RULER_MM:.0}mm_{dpi}dpi");
        self.act(cx, move |b| b.save_png(png, &name, dpi), |me, path, cx| me.say(format!("保存しました：{path}"), false, cx));
    }

    fn name_body(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let rename = self.renaming.is_some();
        div()
            .flex()
            .flex_col()
            .gap(u(12.))
            .p(u(18.))
            .child(label(if rename { "新しい名前" } else { "登録名" }))
            .child(Input::new(&self.in_pname))
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap(u(8.))
                    .child(btn("btnNameCancel", "キャンセル").on_click(cx.listener(|this, _, window, cx| this.close_top(window, cx))))
                    .child(
                        btn_primary("btnPresetOk", if rename { "名前を変える" } else { "登録" })
                            .on_click(cx.listener(|this, _, window, cx| this.confirm_name(window, cx))),
                    ),
            )
            .into_any_element()
    }
}
