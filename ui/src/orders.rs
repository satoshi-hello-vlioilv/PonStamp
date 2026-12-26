//! 管理者から受ける側の画面: 自分の権限の札・使用を止められたときの覆い・更新の指示の帯。中身は窓の答え（st["me"]）。

use crate::icons::{icon, Ic};
use crate::settings::ver_text;
use crate::shell::MainView;
use crate::theme::{fs, pal, u};
use crate::widgets::btn;
use crate::widgets::{btn_primary, btn_primary_small, btn_small, dismiss, float_below, hint, role_chip, tip};
use gpui::prelude::*;
use gpui::{div, rgb, AnyElement, Context, Div, FontWeight, Window};
use ps_core::access::Role;
use serde_json::Value;
use std::time::{Duration, Instant};

impl MainView {
    /// 自分の権限・受けている指示が変わった。
    pub fn set_me(&mut self, me: Value, cx: &mut Context<Self>) {
        self.st["me"] = me;
        self.sync_order(cx);
        if !self.can_admin() {
            self.leave_admin(cx);
        }
        cx.notify();
    }

    /// 更新の指示の残りの時間を、1 秒ごとに描き直す（指示を受けている間だけ）。
    pub(crate) fn sync_order(&mut self, cx: &mut Context<Self>) {
        let left = self.st["me"]["update"]["left"].as_u64();
        self.order_due = left.map(|s| Instant::now() + Duration::from_secs(s));
        self.order_task = self.order_due.map(|_| {
            cx.spawn(async move |this, cx| loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    return;
                }
            })
        });
    }

    /// 管理の画面を開けるか（見出しに出すのは管理する人だけ。ほかの人は設定の「配布」から見る）。
    pub(crate) fn can_admin(&self) -> bool {
        self.st["me"]["canView"] == true
    }

    pub(crate) fn admin_tab(&self) -> bool {
        self.st["me"]["managed"] == true && self.st["me"]["canManage"] == true
    }

    /// 自分の権限の札（管理者が決まっている置き場だけ。押すと、だれとして見えているか）。
    pub(crate) fn me_chip(&self, window: &Window, cx: &mut Context<Self>) -> Option<Div> {
        let me = &self.st["me"];
        if me["managed"] != true {
            return None;
        }
        let get = |k: &str| me[k].as_str().unwrap_or("").to_string();
        let (role, who) = (get("role"), format!("{}／{}", get("pc"), get("login")));
        let about = Role::of(&role).map_or("", Role::about);
        let card = self.me_open.then(|| {
            div()
                .id("meCard")
                .occlude()
                .mt(u(4.))
                .w(u(300.))
                .flex()
                .flex_col()
                .items_start()
                .gap(u(8.))
                .p(u(14.))
                .bg(rgb(pal::PANEL))
                .border_1()
                .border_color(rgb(pal::CHIP_LINE))
                .rounded(u(10.))
                .shadow_lg()
                .text_size(u(fs::SM))
                .child(div().flex().gap(u(8.)).items_center().child(hint("あなたの権限")).child(role_chip(&role)))
                .child(about)
                .child(div().font_weight(FontWeight::BOLD).child(who.clone()))
                .child(
                    btn_small("meCopy", "PC名とログインIDをコピー")
                        .tooltip(tip("権限を変えてほしいとき、管理者にこれを渡します"))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.write_to_clipboard(gpui::ClipboardItem::new_string(who.clone()));
                            this.me_open = false;
                            this.say("コピーしました。管理者に渡してください", false, cx);
                        })),
                )
        });
        Some(
            div()
                .relative()
                .child(div().id("meChip").cursor_pointer().tooltip(tip("あなたの権限区分")).child(role_chip(&role)).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.me_open = !this.me_open;
                        cx.notify();
                    },
                )))
                .when_some(card, |d, card| {
                    d.child(dismiss(
                        window,
                        cx.listener(|this, _, _, cx| {
                            this.me_open = false;
                            cx.notify();
                        }),
                    ))
                    .child(float_below(true, card))
                }),
        )
    }

    /// 更新の指示の帯（あと何分で開き直すか・今すぐ・1 回だけ延ばす）。
    pub(crate) fn order_notice(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let o = &self.st["me"]["update"];
        let v = o["version"].as_str()?;
        let get = |k: &str| o[k].as_str().unwrap_or("");
        let ready = self.st["update"]["ready"] == v;
        let left = self.order_due.map_or(0, |t| t.saturating_duration_since(Instant::now()).as_secs());
        let clock = if left > 0 {
            format!("あと {}:{:02} で開き直します", left / 60, left % 60)
        } else {
            "まもなく開き直します".into()
        };
        let why = if get("reason").is_empty() { String::new() } else { format!("理由: {}　", get("reason")) };
        let more = if ready {
            "撮った画像は、開き直す前に保存します。作っている印はそのまま覚えています。"
        } else {
            "新しい版を取り込んでいます。取り込み終えてから開き直します。"
        };
        Some(
            div()
                .flex()
                .items_center()
                .gap(u(12.))
                .px(u(14.))
                .py(u(9.))
                .rounded(u(9.))
                .border_1()
                .border_color(rgb(pal::WARN_LINE))
                .bg(rgb(pal::WARN_SOFT))
                .text_size(u(fs::SM))
                .child(icon(Ic::RotateCw, 18.0, pal::WARN))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .child(div().font_weight(FontWeight::BOLD).child(format!(
                            "{} さんから、{} への更新の指示です。{clock}",
                            get("by"),
                            ver_text(v)
                        )))
                        .child(hint(format!("{why}{more}"))),
                )
                .when(o["delayed"] != true, |d| {
                    d.child(
                        btn_small("orderDelay", "5 分延ばす")
                            .tooltip(tip("延ばせるのは 1 回だけです"))
                            .on_click(cx.listener(|this, _, _, cx| this.act(cx, |b| b.order_delay(), |me, v, cx| me.set_me(v, cx)))),
                    )
                })
                .when(ready, |d| {
                    d.child(btn_primary_small("orderNow", "いま更新する").on_click(cx.listener(|this, _, _, cx| {
                        this.save_unsaved(cx);
                        this.update_apply(cx)
                    })))
                })
                .into_any_element(),
        )
    }

    /// 使用を止められている間の覆い（だれが・いつ・なぜ、次に何をすればよいか）。
    pub(crate) fn ban_veil(&self, cx: &mut Context<Self>) -> Option<Div> {
        let me = &self.st["me"];
        let b = me["ban"].as_object()?;
        let get = |k: &str| b.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        let at: String = get("at").replace('T', " ").replace('-', "/").chars().take(16).collect();
        let line = |k: &'static str, v: String| {
            div()
                .flex()
                .gap(u(12.))
                .child(div().flex_none().w(u(84.)).text_color(rgb(pal::MUTED)).child(k))
                .child(div().flex_1().min_w_0().font_weight(FontWeight::BOLD).child(v))
        };
        let who = format!("{}／{}", me["pc"].as_str().unwrap_or(""), me["login"].as_str().unwrap_or(""));
        Some(
            div().absolute().top_0().left_0().size_full().occlude().flex().items_center().justify_center().bg(rgb(pal::BG)).child(
                div()
                    .w(u(520.))
                    .flex()
                    .flex_col()
                    .gap(u(18.))
                    .p(u(28.))
                    .bg(rgb(pal::PANEL))
                    .border_1()
                    .border_color(rgb(pal::LINE))
                    .rounded(u(12.))
                    .shadow_lg()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(u(12.))
                            .child(icon(Ic::Ban, 28.0, pal::ACCENT))
                            .child(div().text_size(u(20.)).font_weight(FontWeight::BOLD).child("この PC は使用禁止になっています")),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(u(8.))
                            .child(line("禁止した人", format!("{}（{}）", get("by"), get("byPc"))))
                            .child(line("日時", at))
                            .child(line("理由", if get("reason").is_empty() { "書かれていません".into() } else { get("reason") }))
                            .child(line("この PC", who)),
                    )
                    .child(hint("使うには、禁止した人に連絡して許可に戻してもらってください。戻ると、この画面は自動で消えます。登録した印・保存した画像はそのまま残っています。"))
                    .child(
                        div()
                            .flex()
                            .justify_end()
                            .gap(u(10.))
                            .child(btn("banQuit", "アプリを閉じる").on_click(cx.listener(|_, _, _, cx| crate::api::api(cx).0.quit())))
                            .child(btn_primary("banAgain", "いま確かめ直す").on_click(cx.listener(|this, _, _, cx| {
                                this.act(cx, |b| b.order_recheck(), |me, (), cx| me.say("確かめています。許可に戻っていれば、この画面は消えます", false, cx))
                            }))),
                    ),
            ),
        )
    }
}
