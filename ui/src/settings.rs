//! 設定の窓: 画面キャプチャ（ショートカットキー・保存先）・電子印（保存先・解像度）・起動・更新・配布（配る人向け）・このアプリについて。
//! 窓（exe）とは `Backend` だけで話す。

use crate::api::{strings, Folder};
use crate::shell::{Dialog, MainView};
use crate::theme::{fs, mono_font, pal, u};
use crate::widgets::{btn_primary_small, btn_quiet, btn_small, hint, keycap, switch, tip};
use gpui::prelude::*;
use gpui::{div, rgb, AnyElement, Context, Entity, FontWeight, IntoElement, KeyDownEvent, PathPromptOptions, Window};
use gpui_component::input::{Input, InputEvent, InputState};
use ps_core::hotkey::{Action, Hotkey, ACTIONS};
use ps_core::release::newer;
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
fn bytes(n: f64) -> String {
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

/// 「2026-10-27T12:34:56」→「2026/10/27 12:34」
fn when(t: &str) -> String {
    t.replace('T', " ").replace('-', "/").chars().take(16).collect()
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
fn pick_one(directories: bool, prompt: &'static str) -> PathPromptOptions {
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
    div().flex().flex_wrap().items_center().gap(u(8.)).children(children).into_any_element()
}

/// 選ぶ窓の答えから、選んだ物（やめた・開けなかったなら None）。
fn first_path<E1, E2>(answer: Result<Result<Option<Vec<PathBuf>>, E1>, E2>) -> Option<PathBuf> {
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
            (self.in_relf.clone(), get("releaseFolder")),
            (self.in_verf.clone(), get("versionsFolder")),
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
        self.put_settings([(which.key(), v)], "保存先を変えました", |_, _| {}, cx);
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
        self.put_settings([(which, v)], "ショートカットキーを変えました", |me, cx| me.sync_capture(cx), cx);
    }

    /// 設定を書き、窓が覚えた値を画面の控えに写して知らせる。
    fn put_settings<const N: usize>(
        &mut self,
        values: [(&'static str, String); N],
        said: &'static str,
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
                me.say(said, false, cx);
                then(me, cx);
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
            .child(self.set_output(cx))
            .child(self.set_startup(cx))
            .child(self.set_update_sec(cx))
            .child(self.set_distribution(cx))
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
        rows.push(self.folder_row("保存先", Folder::Capture, cx));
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
                    vec![dpis.into_any_element(), hint("貼り付け先では、どの解像度でも決めた大きさ（mm）で貼られます。高いほど拡大してもきれいで、ファイルは大きくなります。").into_any_element()],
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
        self.put_settings([("updateSource", v)], "更新の置き場を変えました。いま確かめています", |_, _| {}, cx);
    }

    // ---------- 配布（配る人向け）
    fn set_distribution(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let open = self.dist_open;
        let head = div()
            .id("setDistribution")
            .flex()
            .items_center()
            .gap(u(6.))
            .text_size(u(fs::SM))
            .font_weight(FontWeight::BOLD)
            .cursor_pointer()
            .on_click(cx.listener(|this, _, _, cx| {
                this.dist_open = !this.dist_open;
                if this.dist_open && this.release.is_none() {
                    this.load_release(cx);
                }
                cx.notify();
            }))
            .child(if open { "▼" } else { "▶" })
            .child("版を置く・配る版を選ぶ（配る人向け）");
        let body = if open { Some(self.release_body(cx)) } else { None };
        sec("配布", vec![head.into_any_element(), body.unwrap_or_else(|| div().into_any_element())])
    }

    pub(crate) fn load_release(&mut self, cx: &mut Context<Self>) {
        self.act(
            cx,
            |b| b.release_view(),
            |me, r, cx| {
                me.release = Some(r);
                cx.notify();
            },
        );
    }

    fn release_body(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let Some(r) = self.release.clone() else {
            return hint("置き場をたどっています…").into_any_element();
        };
        if r["reachable"] != true {
            return div()
                .flex()
                .flex_col()
                .gap(u(6.))
                .child(
                    div()
                        .text_size(u(fs::SM))
                        .text_color(rgb(pal::ACCENT))
                        .child(format!("! {}", r["why"].as_str().unwrap_or("置き場に届きません"))),
                )
                .child(hint("先に「更新」の「更新の置き場」を決めてください。"))
                .into_any_element();
        }
        let problems = strings(&r["problems"]);
        let dist = r["distributed"]["version"].as_str().unwrap_or("").to_string();
        let busy = self.release_busy;
        let versions_name = r["names"]["versions"].as_str().unwrap_or("versions").to_string();
        let entry = r["entry"]["path"].as_str().map(str::to_string);
        let place = btn_primary_small("btnPlace", if busy { "置いています…" } else { "ZIP から版を置く…" })
            .on_click(cx.listener(|this, _, _, cx| this.place_zip(cx)));
        let names = div()
            .flex()
            .flex_wrap()
            .items_end()
            .gap(u(8.))
            .child(
                div().flex().flex_col().gap(u(2.)).child(hint("アプリのフォルダ")).child(div().w(u(180.)).child(Input::new(&self.in_relf))),
            )
            .child(
                div().flex().flex_col().gap(u(2.)).child(hint("版を置くフォルダ")).child(div().w(u(180.)).child(Input::new(&self.in_verf))),
            )
            .child(btn_small("btnNames", "保存").on_click(cx.listener(|this, _, _, cx| this.save_names(cx))));
        div()
            .flex()
            .flex_col()
            .gap(u(10.))
            .child(names)
            .child(hint("空なら既定（アプリの名前・versions）。名前を変えても、前に置いた版はそのまま見つけて使えます。"))
            .child(line(vec![
                place.into_any_element(),
                hint(format!("GitHub の Releases の PonStamp-<版>-windows.zip を選びます。{versions_name} の下に版のフォルダを作ります。置いただけでは配りません。")).into_any_element(),
            ]))
            .child(self.folder_tree(&r, &dist, cx))
            .when_some(entry, |d, path| {
                let p2 = path.clone();
                d.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(u(6.))
                        .child(div().font_weight(FontWeight::BOLD).text_size(u(fs::SM)).child("新しい PC へ"))
                        .child(line(vec![
                            div().font_family(mono_font()).text_size(u(fs::SM)).child(path).into_any_element(),
                            btn_small("btnCopyEntry", "アドレスをコピー")
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(p2.clone()));
                                    this.say("アドレスをコピーしました", false, cx);
                                }))
                                .into_any_element(),
                        ]))
                        .child(hint("このアドレスを渡し、ダブルクリックしてもらうだけで、その PC に入ります。")),
                )
            })
            .when(!problems.is_empty(), |d| {
                d.child(div().text_size(u(fs::XS)).text_color(rgb(pal::ACCENT)).child(format!("読めない物: {}", problems.join("・"))))
            })
            .into_any_element()
    }

    fn save_names(&mut self, cx: &mut Context<Self>) {
        let (a, v) = (self.in_relf.read(cx).value().to_string(), self.in_verf.read(cx).value().to_string());
        self.put_settings(
            [("releaseFolder", a), ("versionsFolder", v)],
            "フォルダの名前を変えました。次に置く・配るときから、この名前で作ります",
            Self::load_release,
            cx,
        );
    }

    fn place_zip(&mut self, cx: &mut Context<Self>) {
        if self.release_busy {
            return;
        }
        let rx = cx.prompt_for_paths(pick_one(false, "版の ZIP を選ぶ"));
        cx.spawn(async move |this, cx| {
            let Some(path) = first_path(rx.await) else { return };
            this.update(cx, |me, cx| me.place_file(path, cx)).ok();
        })
        .detach();
    }

    fn place_file(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.release_busy = true;
        cx.notify();
        let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        self.ask(
            cx,
            move |b| {
                let zip = std::fs::read(&path).map_err(|e| format!("{} を読めません: {e}", path.display()))?;
                b.release_place(&name, zip)
            },
            |me, r, cx| {
                me.release_busy = false;
                match r {
                    Ok(x) => {
                        me.say(format!("版 {} を置きました（まだ配っていません）", x["version"].as_str().unwrap_or("")), false, cx);
                        me.load_release(cx);
                    }
                    Err(e) => me.say(e, true, cx),
                }
            },
        );
    }

    /// 置き場のフォルダの形を、いまのアドレスと名前で図にする（どこに何が作られ、版がどう並ぶか）。
    fn folder_tree(&mut self, r: &Value, dist: &str, cx: &mut Context<Self>) -> AnyElement {
        let found = r["found"].as_str().unwrap_or("");
        let sep = if found.contains('/') && !found.contains('\\') { "/" } else { "\\" };
        let tail = |p: &Value| p.as_str().unwrap_or("").split(['\\', '/']).rfind(|s| !s.is_empty()).unwrap_or("").to_string();
        let item = |depth: usize, name: String, what: String, missing: bool, on: bool, acts: Option<AnyElement>| {
            div()
                .flex()
                .items_center()
                .gap(u(8.))
                .pl(u(depth as f32 * 18.0))
                .text_size(u(fs::SM))
                .when(missing, |d| d.text_color(rgb(pal::MUTED)))
                .child(div().font_family(mono_font()).child(name))
                .when(on, |d| {
                    d.child(
                        div()
                            .px(u(6.))
                            .rounded_full()
                            .bg(rgb(pal::ACCENT))
                            .text_color(rgb(pal::ON_FILL))
                            .text_size(u(fs::XS))
                            .child("配布中"),
                    )
                })
                .child(div().text_size(u(fs::XS)).text_color(rgb(pal::MUTED)).child(what))
                .children(acts)
                .into_any_element()
        };
        let versions: Vec<Value> = r["versions"].as_array().cloned().unwrap_or_default();
        let (ins, old): (Vec<Value>, Vec<Value>) = versions.into_iter().partition(|v| v["inVersions"] != false);
        let mut rows: Vec<AnyElement> = vec![
            item(
                0,
                format!("{found}{sep}"),
                if r["adjusted"] == true {
                    "更新の置き場（この PC での見え方で探した）".into()
                } else {
                    "更新の置き場（「更新」で決める）".into()
                },
                false,
                false,
                None,
            ),
            item(
                1,
                format!("{}{sep}", Some(tail(&r["appFolder"])).filter(|t| !t.is_empty()).unwrap_or_else(|| "PonStamp".into())),
                "アプリのフォルダ".into(),
                false,
                false,
                None,
            ),
            item(
                2,
                format!("{}・app.json", r["distributed"]["entry"].as_str().unwrap_or("PonStamp.exe")),
                "配る入口（新しい PC へ渡す）".into(),
                r["entry"]["exists"] != true,
                false,
                None,
            ),
            item(
                2,
                "distribute.json".into(),
                if dist.is_empty() {
                    "配る版の覚え（配ると作る）".into()
                } else {
                    format!("配る版の覚え（{}）", ver_text(dist))
                },
                dist.is_empty(),
                false,
                None,
            ),
            item(
                2,
                format!("{}{sep}", Some(tail(&r["versionsFolder"])).filter(|t| !t.is_empty()).unwrap_or_else(|| "versions".into())),
                "版を置くフォルダ".into(),
                ins.is_empty(),
                false,
                None,
            ),
        ];
        let verrow = |me: &mut Self, depth: usize, v: &Value, note: &str, cx: &mut Context<Self>| -> AnyElement {
            let ver = v["version"].as_str().unwrap_or("").to_string();
            let what: Vec<String> = [
                note.to_string(),
                when(v["placedAt"].as_str().unwrap_or("")),
                bytes(v["bytes"].as_f64().unwrap_or(0.0)),
                [v["placedBy"].as_str().unwrap_or(""), v["placedPc"].as_str().unwrap_or("")]
                    .iter()
                    .filter(|s| !s.is_empty())
                    .copied()
                    .collect::<Vec<_>>()
                    .join("・"),
            ]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect();
            let is_dist = ver == dist;
            let acts = if is_dist {
                None
            } else {
                let back = !dist.is_empty() && newer(dist, &ver);
                let (v1, v2) = (ver.clone(), ver.clone());
                let armed = me.armed_remove.as_deref() == Some(ver.as_str());
                Some(
                    div()
                        .flex()
                        .gap(u(6.))
                        .child(
                            btn_small(format!("dist-{ver}"), if back { "この版に戻す" } else { "この版を配る" })
                                .tooltip(tip("配る版にする"))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    let v = v1.clone();
                                    this.act(
                                        cx,
                                        move |b| b.release_distribute(&v),
                                        |me, x, cx| {
                                            let notes = strings(&x["notes"]);
                                            me.say(
                                                if notes.is_empty() {
                                                    format!("版 {} を配りました", x["version"].as_str().unwrap_or(""))
                                                } else {
                                                    notes.join(" ")
                                                },
                                                false,
                                                cx,
                                            );
                                            me.load_release(cx);
                                        },
                                    );
                                })),
                        )
                        .child(btn_small(format!("rm-{ver}"), if armed { "もう一度押すと消す" } else { "消す" }).on_click(cx.listener(
                            move |this, _, _, cx| {
                                if this.armed_remove.as_deref() != Some(v2.as_str()) {
                                    this.armed_remove = Some(v2.clone());
                                    let who = v2.clone();
                                    cx.spawn(async move |this, cx| {
                                        cx.background_executor().timer(std::time::Duration::from_secs(4)).await;
                                        this.update(cx, |me, cx| {
                                            if me.armed_remove.as_deref() == Some(who.as_str()) {
                                                me.armed_remove = None;
                                                cx.notify();
                                            }
                                        })
                                        .ok();
                                    })
                                    .detach();
                                    cx.notify();
                                    return;
                                }
                                this.armed_remove = None;
                                let v = v2.clone();
                                this.act(
                                    cx,
                                    move |b| b.release_remove(&v),
                                    |me, x, cx| {
                                        me.say(format!("版 {} を消しました", x["version"].as_str().unwrap_or("")), false, cx);
                                        me.load_release(cx);
                                    },
                                );
                            },
                        )))
                        .into_any_element(),
                )
            };
            item(depth, format!("{ver}{sep}"), what.join("・"), false, is_dist, acts)
        };
        if ins.is_empty() {
            rows.push(item(3, format!("<版>{sep}"), "まだ無い（最初に版を置くと作る）".into(), true, false, None));
        }
        for v in &ins {
            let row = verrow(self, 3, v, "", cx);
            rows.push(row);
        }
        for v in &old {
            let row = verrow(self, 2, v, "前の形（1.1 まで）", cx);
            rows.push(row);
        }
        div()
            .flex()
            .flex_col()
            .gap(u(4.))
            .p(u(10.))
            .rounded(u(8.))
            .border_1()
            .border_color(rgb(pal::LINE))
            .child(hint("置き場のフォルダの形（いまのアドレスで。版の行で配る・消す）"))
            .children(rows)
            .into_any_element()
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
