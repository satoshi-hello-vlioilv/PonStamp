//! 設定の窓: 画面キャプチャ（ショートカットキー・保存先）・電子印（保存先・解像度）・起動・更新・管理の画面の入口・このアプリについて。
//! 窓（exe）とは `Backend` だけで話す。

use crate::api::Folder;
use crate::shell::{Dialog, MainView};
use crate::theme::{fs, mono_font, pal, u};
use crate::widgets::{btn_primary_small, btn_quiet, btn_small, hint, keycap, switch, tick, tip};
use gpui::prelude::*;
use gpui::{div, rgb, AnyElement, Context, Entity, FontWeight, IntoElement, KeyDownEvent, PathPromptOptions, Window};
use gpui_component::input::{Input, InputEvent, InputState};
use ps_core::hotkey::{Action, Hotkey, ACTIONS};
use ps_core::naming::{Part, Rule};
use ps_core::stamp::settings::DPIS;
use serde_json::{json, Value};
use std::path::PathBuf;

/// 版の見せ方（どこでも同じ言葉: ver 1.3.0）。版が無ければ —。
pub fn ver_text(v: &str) -> String {
    if v.is_empty() {
        "—".into()
    } else {
        format!("ver {v}")
    }
}

/// バイト数を読みやすく（1.2 MB）。
pub(crate) fn bytes(n: f64) -> String {
    if n <= 0.0 {
        return String::new();
    }
    let (mut n, mut i) = (n, 0);
    let units = ["B", "KB", "MB", "GB"];
    while n >= 1024.0 && i < units.len() - 1 {
        n /= 1024.0;
        i += 1;
    }
    if i == 0 {
        format!("{n:.0} {}", units[i])
    } else {
        format!("{n:.1} {}", units[i])
    }
}

/// 更新の状態 → (色, 印, 言葉)。色だけでなく言葉と印でも分かるように。
fn update_line(u: &Value) -> (u32, &'static str, String) {
    let st = u["state"].as_str().unwrap_or("off");
    let ver = |k: &str| ver_text(u[k].as_str().unwrap_or(""));
    match st {
        "ready" => (pal::FOCUS, "↑", format!("{} を取り込みました。開き直すと新しい版になります", ver("ready"))),
        "latest" => {
            (pal::GOOD, "✓", u["detail"].as_str().map(str::to_string).unwrap_or_else(|| format!("いまの版 {} が最新です", ver("current"))))
        }
        "checking" | "idle" => (pal::MUTED, "…", "置き場を確かめています…".into()),
        "staging" => (pal::MUTED, "…", format!("新しい版 {} を取り込んでいます…", u["detail"].as_str().unwrap_or(""))),
        "error" => (pal::ACCENT, "!", u["problem"].as_str().unwrap_or("確かめられませんでした").to_string()),
        _ => (pal::MUTED, "–", u["detail"].as_str().unwrap_or("更新は確かめていません").to_string()),
    }
}

/// 選ぶ窓（ファイルかフォルダを 1 つ）の決まり。
pub(crate) fn pick_one(directories: bool, prompt: &'static str) -> PathPromptOptions {
    PathPromptOptions { files: !directories, directories, multiple: false, prompt: Some(prompt.into()) }
}

fn sec(title: &str, rows: Vec<AnyElement>) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap(u(10.))
        .child(div().text_size(u(fs::LG)).font_weight(FontWeight::BOLD).child(title.to_string()))
        .children(rows)
        .into_any_element()
}

fn row(name: &str, ctl: Vec<AnyElement>) -> AnyElement {
    div()
        .flex()
        .items_start()
        .gap(u(12.))
        .child(div().flex_none().w(u(150.)).pt(u(6.)).text_size(u(fs::SM)).text_color(rgb(pal::MUTED)).child(name.to_string()))
        .child(div().flex().flex_col().flex_1().min_w_0().gap(u(6.)).children(ctl))
        .into_any_element()
}

fn line(children: Vec<AnyElement>) -> AnyElement {
    div().flex().flex_wrap().items_center().min_h(u(32.)).gap(u(8.)).children(children).into_any_element()
}

/// 選ぶ窓の答えから、選んだ物（やめた・開けなかったなら None）。
pub(crate) fn first_path<E1, E2>(answer: Result<Result<Option<Vec<PathBuf>>, E1>, E2>) -> Option<PathBuf> {
    answer.ok()?.ok()??.into_iter().next()
}

impl MainView {
    /// 設定の窓を開くとき、入力欄に窓の答えを入れる。
    pub(crate) fn sync_settings_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let get = |k: &str| self.st[k].as_str().unwrap_or("").to_string();
        for (input, v) in [
            (self.in_out.clone(), get("outputDir")),
            (self.in_capture.clone(), get("captureDir")),
            (self.in_source.clone(), get("updateSource")),
            (self.in_head.clone(), self.shot_rule().head),
        ] {
            if input.read(cx).value().as_ref() != v {
                input.update(cx, |st, cx| st.set_value(v, window, cx));
            }
        }
    }

    /// 保存先の入力欄。
    fn folder_input(&self, which: Folder) -> Entity<InputState> {
        match which {
            Folder::Stamp => self.in_out.clone(),
            Folder::Capture => self.in_capture.clone(),
        }
    }

    /// 保存先の入力が確定したとき。
    fn commit_folder(&mut self, which: Folder, cx: &mut Context<Self>) {
        let v = self.folder_input(which).read(cx).value().to_string();
        if v == self.st[which.key()].as_str().unwrap_or("") {
            return;
        }
        self.put_settings([(which.key(), v)], Some("保存先を変えました"), |me, cx| me.read_next_name(cx), cx);
    }

    // ---------- ショートカットキー

    /// 新しい組み合わせを打ち始める・やめる。打つ間は、いまのキーを休ませる。
    pub(crate) fn record_hotkey(&mut self, which: Option<&'static str>, cx: &mut Context<Self>) {
        self.recording = which;
        let on = which.is_some();
        self.act(cx, move |b| b.pause_hotkeys(on), |_, (), _| {});
        cx.notify();
    }

    /// 打たれたキーを、その事のショートカットキーにする（Esc でやめる。使えない組み合わせなら理由を言って、打ち直しを待つ）。
    pub(crate) fn record_key(&mut self, which: &'static str, ev: &KeyDownEvent, cx: &mut Context<Self>) {
        let m = ev.keystroke.modifiers;
        if ev.keystroke.key == "escape" {
            return self.record_hotkey(None, cx);
        }
        match Hotkey::new(m.control, m.alt, m.shift, m.platform, &ev.keystroke.key) {
            Ok(k) => {
                self.record_hotkey(None, cx);
                self.set_hotkey(which, k.to_string(), cx);
            }
            Err(e) => self.say(e, true, cx),
        }
    }

    fn set_hotkey(&mut self, which: &'static str, v: String, cx: &mut Context<Self>) {
        self.put_settings([(which, v)], Some("ショートカットキーを変えました"), |me, cx| me.sync_capture(cx), cx);
    }

    /// 設定を書き、窓が覚えた値を画面の控えに写して知らせる（said が無ければ、変わったことが見て分かる物なので何も言わない）。
    fn put_settings<const N: usize>(
        &mut self,
        values: [(&'static str, String); N],
        said: Option<&'static str>,
        then: fn(&mut Self, &mut Context<Self>),
        cx: &mut Context<Self>,
    ) {
        let keys = values.each_ref().map(|(k, _)| *k);
        self.act(
            cx,
            move |b| b.set_settings(values.into_iter().map(|(k, v)| (k.to_string(), json!(v))).collect()),
            move |me, r, cx| {
                for k in keys.into_iter().chain(["hotkeyProblems"]) {
                    me.st[k] = r[k].clone();
                }
                if let Some(t) = said {
                    me.say(t, false, cx);
                }
                then(me, cx);
                cx.notify();
            },
        );
    }

    pub(crate) fn bind_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for which in [Folder::Stamp, Folder::Capture] {
            cx.subscribe_in(&self.folder_input(which), window, move |this, _, ev: &InputEvent, _, cx| {
                if matches!(ev, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                    this.commit_folder(which, cx);
                }
            })
            .detach();
        }
        cx.subscribe_in(&self.in_head, window, |this, _, ev: &InputEvent, _, cx| {
            if matches!(ev, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                this.commit_head(cx);
            }
        })
        .detach();
        cx.subscribe_in(&self.in_pname, window, |this, _, ev: &InputEvent, window, cx| {
            if matches!(ev, InputEvent::PressEnter { .. }) && this.dialog == Dialog::Name {
                this.confirm_name(window, cx);
            }
        })
        .detach();
    }

    /// 「参照…」: 選んだフォルダを保存先の欄に入れ、打ち込んだときと同じ道で保存する。
    fn pick_folder(&mut self, which: Folder, window: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(pick_one(true, "保存先のフォルダを選ぶ"));
        cx.spawn_in(window, async move |this, cx| {
            let Some(dir) = first_path(rx.await) else { return };
            this.update_in(cx, |me, window, cx| {
                me.folder_input(which).update(cx, |st, cx| st.set_value(dir.display().to_string(), window, cx));
                me.commit_folder(which, cx);
            })
            .ok();
        })
        .detach();
    }

    pub(crate) fn settings_body(&mut self, cx: &mut Context<Self>) -> AnyElement {
        div()
            .flex()
            .flex_col()
            .gap(u(22.))
            .p(u(18.))
            .child(self.set_capture(cx))
            .child(self.set_keep(cx))
            .child(self.set_output(cx))
            .child(self.set_startup(cx))
            .child(self.set_update_sec(cx))
            .children(self.set_distribution(cx))
            .child(self.set_about(cx))
            .into_any_element()
    }

    /// 保存先の行（打ち込む・選ぶ・開く）。
    fn folder_row(&self, name: &str, which: Folder, cx: &mut Context<Self>) -> AnyElement {
        let pick = btn_small(format!("btnPick-{}", which.key()), "参照…")
            .on_click(cx.listener(move |this, _, window, cx| this.pick_folder(which, window, cx)));
        let open =
            btn_small(format!("btnOpen-{}", which.key()), "開く").on_click(cx.listener(move |this, _, _, cx| this.open_folder(which, cx)));
        let input = div().flex_1().min_w(u(240.)).child(Input::new(&self.folder_input(which)));
        row(name, vec![line(vec![input.into_any_element(), pick.into_any_element(), open.into_any_element()])])
    }

    // ---------- 画面キャプチャ
    fn set_capture(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let mut rows: Vec<AnyElement> = ACTIONS.iter().map(|a| self.hotkey_row(a, cx)).collect();
        rows.push(row(
            "",
            vec![hint("ほかのアプリを使っている間も効きます（通知領域に常駐している間）。押して、使いたいキーを打つと変わります。")
                .into_any_element()],
        ));
        rows.extend(self.snip_key_row(cx));
        sec("画面キャプチャ", rows)
    }

    /// ショートカットキーの 1 行: 押すと打ち込みを待つ札・キーを外す・初めに戻す。
    fn hotkey_row(&self, a: &'static Action, cx: &mut Context<Self>) -> AnyElement {
        let now = self.st[a.key].as_str().unwrap_or("").to_string();
        let rec = self.recording == Some(a.key);
        let (id, off, changed) = (a.key, now.is_empty(), now != a.default);
        let field = div()
            .id(format!("{id}-field"))
            .flex()
            .items_center()
            .w(u(256.))
            .h(u(32.))
            .px(u(10.))
            .rounded(u(7.))
            .border_1()
            .border_color(rgb(if rec { pal::FOCUS } else { pal::LINE }))
            .text_size(u(fs::SM))
            .cursor_pointer()
            .hover(|s| s.border_color(rgb(pal::MUTED)))
            .tooltip(tip("押して、使いたいキーを打つ"))
            .on_click(cx.listener(move |this, _, window, cx| {
                window.focus(&this.focus.clone(), cx);
                this.record_hotkey(if rec { None } else { Some(a.key) }, cx);
            }))
            .child(match (rec, off) {
                (true, _) => div().text_color(rgb(pal::FOCUS)).child("キーを打ってください（Esc でやめる）"),
                (_, true) => div().text_color(rgb(pal::MUTED)).child("なし（押してキーを決める）"),
                _ => keycap(&now),
            });
        let mut ctl = vec![field.into_any_element()];
        if !off {
            let b = btn_small(format!("{id}-off"), "キーを外す")
                .on_click(cx.listener(move |this, _, _, cx| this.set_hotkey(a.key, String::new(), cx)));
            ctl.push(b.into_any_element());
        }
        if changed {
            let b = btn_quiet(format!("{id}-reset"), format!("初めに戻す（{}）", a.default));
            ctl.push(b.on_click(cx.listener(move |this, _, _, cx| this.set_hotkey(a.key, a.default.into(), cx))).into_any_element());
        }
        let mut lines = vec![line(ctl)];
        if let Some(e) = self.st["hotkeyProblems"][a.key].as_str() {
            lines.push(div().text_size(u(fs::XS)).text_color(rgb(pal::ACCENT)).child(format!("! {e}")).into_any_element());
        }
        row(a.label, lines)
    }

    /// Windows の画面キャプチャのキーで、このアプリを開くか（Windows だけ）。
    fn snip_key_row(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let k = &self.st["snipKey"];
        let (can, on, chosen) = (k["can"] == true, k["on"] == true, k["chosen"] == true);
        if !can {
            return None;
        }
        let knob = switch("setSnipKey", on, true).on_click(cx.listener(move |this, _, _, cx| this.set_snip_key(!on, cx)));
        let below = match (on, chosen) {
            (false, _) => hint("いまは Snipping Tool が開きます。入れると PonStamp が開きます（1 回だけ、Windows の設定で選びます）。")
                .into_any_element(),
            (true, false) => self.snip_key_todo(cx),
            (true, true) => line(vec![
                div().text_size(u(fs::SM)).text_color(rgb(pal::GOOD)).child("✓ PonStamp が開きます").into_any_element(),
                hint("切ると、Snipping Tool に戻ります。").into_any_element(),
            ]),
        };
        let what = div().text_size(u(fs::SM)).child("でも、範囲・窓を選んで撮る");
        Some(row(
            "Windows のキー",
            vec![line(vec![knob.into_any_element(), keycap("Shift+Windows+S").into_any_element(), what.into_any_element()]), below],
        ))
    }

    /// 入れたが、Windows がまだこのアプリを開かないとき: あとすること。
    fn snip_key_todo(&self, cx: &mut Context<Self>) -> AnyElement {
        div()
            .flex()
            .items_center()
            .gap(u(10.))
            .px(u(12.))
            .py(u(8.))
            .rounded(u(8.))
            .border_1()
            .border_color(rgb(pal::FOCUS))
            .text_size(u(fs::SM))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .gap(u(2.))
                    .child("あと 1 つ: 一覧の「MS-SCREENCLIP」で PonStamp を選ぶ")
                    .child(hint("それまでは Snipping Tool が開きます")),
            )
            .child(btn_small("btnSnipChoose", "Windows の設定を開く").on_click(cx.listener(|this, _, _, cx| this.set_snip_key(true, cx))))
            .into_any_element()
    }

    fn set_snip_key(&mut self, on: bool, cx: &mut Context<Self>) {
        self.act(
            cx,
            move |b| b.set_snip_key(on),
            move |me, r, cx| {
                me.st["snipKey"] = r;
                me.say(
                    if on {
                        "Windows の設定を開きました。続きはそちらで"
                    } else {
                        "外しました。次に押してどれで開くか尋ねられたら、Snipping Tool を選んでください"
                    },
                    false,
                    cx,
                );
            },
        );
    }

    /// Windows の設定で選んで戻ってきたら、様子を読み直す。
    pub(crate) fn recheck_snip_key(&mut self, cx: &mut Context<Self>) {
        if self.st["snipKey"]["on"] == true {
            self.act(
                cx,
                |b| b.snip_key(),
                |me, r, cx| {
                    me.st["snipKey"] = r;
                    cx.notify();
                },
            );
        }
    }

    // ---------- 撮った画像の保存
    fn set_keep(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let on = self.auto_save();
        let knob = switch("setAutoSave", on, true).on_click(cx.listener(move |this, _, _, cx| this.set_auto_save(!on, cx)));
        let rule = self.shot_rule();
        let mut name = vec![
            div().w(u(180.)).child(Input::new(&self.in_head)).into_any_element(),
            div().text_size(u(fs::SM)).text_color(rgb(pal::MUTED)).child("＋").into_any_element(),
        ];
        name.extend(Part::ALL.map(|p| {
            let mut next = rule.clone();
            let can = next.toggle(p);
            tick(format!("name-{}", p.label()), p.label(), rule.has(p))
                .tooltip(tip(match (can, p) {
                    (false, _) => "どれか 1 つは付けます（同じ名前にならないように）",
                    (_, Part::Count) => "001 から、保存先にある番号の続きを付ける（日付も付けると、日ごとに 001 から）",
                    _ => "撮った物を保存する日付・時刻を付ける",
                }))
                .when(can, |d| d.on_click(cx.listener(move |this, _, _, cx| this.set_shot_name(next.to_string(), cx))))
                .into_any_element()
        }));
        let sample =
            div().flex().items_baseline().gap(u(8.)).min_w_0().child(hint("次の名前").flex_none()).child(
                div().min_w_0().truncate().text_size(u(fs::SM)).font_weight(FontWeight::BOLD).child(format!("{}.png", self.next_name)),
            );
        sec(
            "撮った画像の保存",
            vec![
                row(
                    "自動で保存",
                    vec![
                        line(vec![
                            knob.into_any_element(),
                            div().text_size(u(fs::SM)).child("撮ったら、コピーと一緒に保存する").into_any_element(),
                        ]),
                        hint(if on {
                            "撮り損ねは、撮った直後に右下に出るお知らせのごみ箱で、ファイルごと消せます。"
                        } else {
                            "いまはコピーだけです。残す物は「保存」を押すと、下の名前と保存先で保存します。"
                        })
                        .into_any_element(),
                    ],
                ),
                row("名前", vec![line(name), sample.into_any_element()]),
                self.folder_row("保存先", Folder::Capture, cx),
            ],
        )
    }

    fn shot_rule(&self) -> Rule {
        Rule::of(self.st["captureName"].as_str().unwrap_or(""))
    }

    pub fn set_auto_save(&mut self, on: bool, cx: &mut Context<Self>) {
        self.put_settings([("autoSave", if on { "on" } else { "" }.into())], None, |_, _| {}, cx);
    }

    pub fn set_shot_name(&mut self, rule: String, cx: &mut Context<Self>) {
        self.put_settings([("captureName", rule)], None, |me, cx| me.read_next_name(cx), cx);
    }

    /// 先頭の字の入力が確定したとき。
    fn commit_head(&mut self, cx: &mut Context<Self>) {
        let mut rule = self.shot_rule();
        let head = self.in_head.read(cx).value().trim().to_string();
        if head != rule.head {
            rule.head = head;
            self.set_shot_name(rule.to_string(), cx);
        }
    }

    /// 次に保存する名前を、窓に尋ねる（連番は保存先にある物で決まる）。
    pub(crate) fn read_next_name(&mut self, cx: &mut Context<Self>) {
        self.act(
            cx,
            |b| b.next_name(),
            |me, name, cx| {
                me.next_name = name;
                cx.notify();
            },
        );
    }

    // ---------- 電子印
    fn set_output(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let dpi = self.s.dpi;
        let dpis = div().flex().gap(u(4.)).children(DPIS.iter().map(|(v, note)| {
            let v = *v;
            let on = dpi == v;
            div()
                .id(format!("dpi-{v}"))
                .flex()
                .items_center()
                .gap(u(4.))
                .px(u(12.))
                .h(u(30.))
                .rounded(u(7.))
                .border_1()
                .border_color(rgb(if on { pal::ACCENT } else { pal::LINE }))
                .when(on, |d| d.text_color(rgb(pal::ACCENT)).font_weight(FontWeight::BOLD))
                .text_size(u(fs::SM))
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.s.dpi = v;
                    this.changed(window, cx);
                }))
                .child(format!("{v} dpi"))
                .child(div().text_size(u(fs::XS)).text_color(rgb(pal::MUTED)).child(*note))
        }));
        sec(
            "電子印",
            vec![
                self.folder_row("保存先", Folder::Stamp, cx),
                row(
                    "解像度",
                    vec![
                        dpis.into_any_element(),
                        hint("どれを選んでも、貼る大きさ（mm）は同じです。高いほど拡大してもきれいで、ファイルは大きくなります。")
                            .into_any_element(),
                    ],
                ),
            ],
        )
    }

    // ---------- 起動
    fn set_startup(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let a = &self.st["autostart"];
        let (on, can) = (a["on"] == true, a["can"] == true);
        let links = self.st["shortcut"]["links"].as_array().map_or(0, Vec::len);
        let installed = self.st["info"]["installed"] == true;
        let knob = switch("setAutostart", on, can).when(can, |d| {
            d.on_click(cx.listener(move |this, _, _, cx| {
                this.act(
                    cx,
                    move |b| b.set_autostart(!on),
                    move |me, r, cx| {
                        me.st["autostart"] = r;
                        me.say(if on { "常駐をやめました" } else { "Windows 起動時に常駐します" }, false, cx);
                    },
                )
            }))
        });
        sec(
            "起動",
            vec![
                row(
                    "常駐",
                    vec![
                        line(vec![
                            knob.into_any_element(),
                            div().text_size(u(fs::SM)).child("Windows 起動時に、通知領域（右下）に常駐する").into_any_element(),
                        ]),
                        hint(if can {
                            "窓を閉じても通知領域に残ります。終了は通知領域のアイコンを右クリック。"
                        } else {
                            "この PC へ写したアプリで開くと設定できます（配られた exe から一度開いてください）。"
                        })
                        .into_any_element(),
                    ],
                ),
                row(
                    "ショートカット",
                    vec![line(vec![
                        div()
                            .text_size(u(fs::SM))
                            .text_color(rgb(if links > 0 { pal::GOOD } else { pal::MUTED }))
                            .child(if links > 0 {
                                format!("✓ {links} か所にあります")
                            } else {
                                "– まだありません".into()
                            })
                            .into_any_element(),
                        if installed {
                            btn_small("btnShortcut", if links > 0 { "作り直す" } else { "デスクトップとスタートに作る" })
                                .on_click(cx.listener(|this, _, _, cx| this.shortcut_make(cx)))
                                .into_any_element()
                        } else {
                            div().into_any_element()
                        },
                    ])],
                ),
            ],
        )
    }

    // ---------- 更新
    fn set_update_sec(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let u_ = &self.st["update"];
        let (tone, mark, text) = update_line(u_);
        let ready = u_["state"] == "ready";
        let installed = self.st["info"]["installed"] == true;
        let checked = u_["checkedAt"].as_str().map(|t| format!("確かめた時刻 {t}"));
        let probe = self.probe_msg.clone();
        sec(
            "更新",
            vec![
                div()
                    .flex()
                    .items_center()
                    .gap(u(8.))
                    .px(u(12.))
                    .py(u(8.))
                    .rounded(u(8.))
                    .border_1()
                    .border_color(rgb(tone))
                    .text_size(u(fs::SM))
                    .child(div().font_weight(FontWeight::BOLD).text_color(rgb(tone)).child(mark))
                    .child(div().flex_1().child(text))
                    .when(ready, |d| d.child(btn_primary_small("btnApply", "開き直して更新する").on_click(cx.listener(|this, _, _, cx| this.update_apply(cx)))))
                    .into_any_element(),
                row(
                    "いまの版",
                    vec![line(vec![
                        div().text_size(u(fs::SM)).child(ver_text(self.st["info"]["version"].as_str().unwrap_or(""))).into_any_element(),
                        hint(checked.unwrap_or_default()).into_any_element(),
                        if installed {
                            btn_small("btnCheckNow", "今すぐ確かめる")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.act(cx, |b| b.update_check(), |me, (), cx| me.say("確かめています", false, cx))
                                }))
                                .into_any_element()
                        } else {
                            div().into_any_element()
                        },
                    ])],
                ),
                row(
                    "更新の置き場",
                    vec![
                        line(vec![
                            div().flex_1().min_w(u(240.)).child(Input::new(&self.in_source)).into_any_element(),
                            btn_small("btnProbe", "確かめる").on_click(cx.listener(|this, _, _, cx| this.probe(cx))).into_any_element(),
                            btn_small("btnSaveSource", "保存").on_click(cx.listener(|this, _, _, cx| this.save_source(cx))).into_any_element(),
                        ]),
                        div()
                            .text_size(u(fs::XS))
                            .text_color(rgb(match &probe {
                                Some((true, _)) => pal::GOOD,
                                Some((false, _)) => pal::ACCENT,
                                None => pal::MUTED,
                            }))
                            .child(probe.map(|(_, m)| m).unwrap_or_default())
                            .into_any_element(),
                        hint("共有フォルダや BOX の、版を置くフォルダ。起動したとき・30 分ごとに確かめ、新しい版を裏で取り込みます。「;」で区切って候補を複数書けます。空なら、配る入口から入れたときの場所を使います。")
                            .into_any_element(),
                    ],
                ),
            ],
        )
    }

    fn probe(&mut self, cx: &mut Context<Self>) {
        let v = self.in_source.read(cx).value().to_string();
        let v = if v.is_empty() { self.st["updateSourceUsed"].as_str().unwrap_or("").to_string() } else { v };
        self.probe_msg = Some((true, "確かめています…".into()));
        cx.notify();
        self.act(
            cx,
            move |b| b.probe_source(&v),
            |me, r, cx| {
                let ok = r["ok"] == true;
                me.probe_msg = Some((ok, format!("{} {}", if ok { "✓" } else { "!" }, r["message"].as_str().unwrap_or(""))));
                cx.notify();
            },
        );
    }

    fn save_source(&mut self, cx: &mut Context<Self>) {
        let v = self.in_source.read(cx).value().to_string();
        self.put_settings([("updateSource", v)], Some("更新の置き場を変えました。いま確かめています"), |_, _| {}, cx);
    }

    // ---------- 配布
    /// 配布・利用状況・権限は管理の画面にある（見られない区分の人には出さない）。
    fn set_distribution(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.can_admin() {
            return None;
        }
        let open = btn_small("btnAdmin", "管理の画面を開く")
            .on_click(cx.listener(|this, _, window, cx| this.open_admin(Some(crate::admin::Tab::Release), window, cx)));
        let what = hint("版を置いて配る・どの PC がどの版かを見る・だれが何をできるかを決める");
        Some(sec(
            "管理（配る人向け）",
            vec![row("配布・利用状況・権限", vec![line(vec![open.into_any_element(), what.into_any_element()])])],
        ))
    }

    // ---------- このアプリについて
    fn set_about(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let i = &self.st["info"];
        let installed = i["installed"] == true;
        let mut rows = vec![row(
            "版",
            vec![line(vec![
                div().text_size(u(fs::SM)).child(ver_text(i["version"].as_str().unwrap_or(""))).into_any_element(),
                btn_small("btnHistory", "更新履歴")
                    .on_click(cx.listener(|this, _, window, cx| this.open_dialog(Dialog::History, window, cx)))
                    .into_any_element(),
            ])],
        )];
        rows.push(if installed {
            row(
                "作業場所",
                vec![div()
                    .font_family(mono_font())
                    .text_size(u(fs::SM))
                    .child(i["root"].as_str().unwrap_or("").to_string())
                    .into_any_element()],
            )
        } else {
            row("動き方", vec![hint("この PC へ写さずに動いています").into_any_element()])
        });
        sec("このアプリについて", rows)
    }
}
