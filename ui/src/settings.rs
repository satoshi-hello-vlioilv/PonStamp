//! 設定の窓（版 1.5 までの app/js/settings.js）: 保存とコピー・起動・更新・配布（配る人向け）・このアプリについて。
//! 窓（exe）とは `Backend` だけで話す。

use crate::api::run;
use crate::shell::{Dialog, MainView};
use crate::theme::{fs, mono_font, pal, u};
use crate::widgets::{btn_primary_small, btn_small, hint, tip};
use gpui::prelude::*;
use gpui::{div, rgb, AnyElement, Context, FontWeight, IntoElement, PathPromptOptions, Window};
use gpui_component::input::{Input, InputEvent};
use ps_core::stamp::settings::DPIS;
use serde_json::{json, Map, Value};

/// 版の見せ方（どこでも同じ言葉: ver 1.3.0）。版が無ければ —。
pub fn ver_text(v: &str) -> String {
    if v.is_empty() {
        "—".into()
    } else {
        format!("ver {v}")
    }
}

/// 版を数で比べる（1.10.0 は 1.9.0 より新しい）。a が古ければ負。
pub fn compare_versions(a: &str, b: &str) -> i64 {
    let n = |s: &str| -> Vec<i64> { s.split('.').map(|p| p.parse().unwrap_or(0)).collect() };
    let (x, y) = (n(a), n(b));
    for i in 0..3 {
        let (p, q) = (x.get(i).copied().unwrap_or(0), y.get(i).copied().unwrap_or(0));
        if p != q {
            return p - q;
        }
    }
    0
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
            (0x1a7f4b, "✓", u["detail"].as_str().map(str::to_string).unwrap_or_else(|| format!("いまの版 {} が最新です", ver("current"))))
        }
        "checking" | "idle" => (pal::MUTED, "…", "置き場を確かめています…".into()),
        "staging" => (pal::MUTED, "…", format!("新しい版 {} を取り込んでいます…", u["detail"].as_str().unwrap_or(""))),
        "error" => (pal::ACCENT, "!", u["problem"].as_str().unwrap_or("確かめられませんでした").to_string()),
        _ => (pal::MUTED, "–", u["detail"].as_str().unwrap_or("更新は確かめていません").to_string()),
    }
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
        .child(div().flex_none().w(u(110.)).pt(u(6.)).text_size(u(fs::SM)).text_color(rgb(pal::MUTED)).child(name.to_string()))
        .child(div().flex().flex_col().flex_1().min_w_0().gap(u(6.)).children(ctl))
        .into_any_element()
}

fn line(children: Vec<AnyElement>) -> AnyElement {
    div().flex().flex_wrap().items_center().gap(u(8.)).children(children).into_any_element()
}

impl MainView {
    /// 設定の窓を開くとき、入力欄に窓の答えを入れる。
    pub(crate) fn sync_settings_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let get = |k: &str| self.st[k].as_str().unwrap_or("").to_string();
        for (input, v) in [
            (self.in_out.clone(), get("outputDir")),
            (self.in_source.clone(), get("updateSource")),
            (self.in_relf.clone(), get("releaseFolder")),
            (self.in_verf.clone(), get("versionsFolder")),
        ] {
            if input.read(cx).value().as_ref() != v {
                input.update(cx, |st, cx| st.set_value(v, window, cx));
            }
        }
    }

    /// 保存先の入力が確定したとき。
    pub(crate) fn commit_out(&mut self, cx: &mut Context<Self>) {
        let v = self.in_out.read(cx).value().to_string();
        if v == self.st["outputDir"].as_str().unwrap_or("") {
            return;
        }
        let patch = Map::from_iter([("outputDir".to_string(), json!(v))]);
        self.act(
            cx,
            move |b| b.set_settings(patch),
            |me, r, cx| {
                me.st["outputDir"] = r["outputDir"].clone();
                me.say("保存先を変えました", false, cx);
            },
        );
    }

    pub(crate) fn bind_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.subscribe_in(&self.in_out, window, |this, _, ev: &InputEvent, _, cx| {
            if matches!(ev, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                this.commit_out(cx);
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

    /// フォルダを選ぶ窓（選んだら done に渡す）。
    fn pick_folder(&mut self, done: impl FnOnce(&mut Self, String, &mut Context<Self>) + 'static, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("保存先のフォルダを選ぶ".into()),
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = rx.await {
                if let Some(p) = paths.first() {
                    let p = p.display().to_string();
                    this.update(cx, |me, cx| done(me, p, cx)).ok();
                }
            }
        })
        .detach();
    }

    pub(crate) fn settings_body(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        div()
            .flex()
            .flex_col()
            .gap(u(22.))
            .p(u(18.))
            .child(self.set_output(cx))
            .child(self.set_startup(cx))
            .child(self.set_update_sec(cx))
            .child(self.set_distribution(cx))
            .child(self.set_about(cx))
            .into_any_element()
    }

    // ---------- 保存とコピー
    fn set_output(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let dpi = self.s.dpi;
        let pick = btn_small("btnPick", "参照…").on_click(cx.listener(|this, _, _, cx| {
            this.pick_folder(
                |me, dir, cx| {
                    me.in_out.update(cx, |_, _| {});
                    let patch = Map::from_iter([("outputDir".to_string(), json!(dir))]);
                    me.act(
                        cx,
                        move |b| b.set_settings(patch),
                        |me, r, cx| {
                            me.st["outputDir"] = r["outputDir"].clone();
                            me.say("保存先を変えました", false, cx);
                        },
                    );
                },
                cx,
            )
        }));
        let open = btn_small("btnOpen", "開く").on_click(cx.listener(|this, _, _, cx| this.act(cx, |b| b.open_folder(), |_, (), _| {})));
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
            "保存とコピー",
            vec![
                row("PNG の保存先", vec![line(vec![div().flex_1().min_w(u(240.)).child(Input::new(&self.in_out)).into_any_element(), pick.into_any_element(), open.into_any_element()])]),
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
        let knob = div()
            .id("setAutostart")
            .flex()
            .items_center()
            .w(u(38.))
            .h(u(22.))
            .p(u(2.))
            .rounded_full()
            .bg(rgb(if on { pal::ACCENT } else { pal::CHIP_LINE }))
            .when(on, |d| d.justify_end())
            .when(!can, |d| d.opacity(0.4))
            .when(can, |d| {
                d.cursor_pointer().on_click(cx.listener(move |this, _, _, cx| {
                    this.act(
                        cx,
                        move |b| b.set_autostart(!on),
                        move |me, r, cx| {
                            me.st["autostart"] = r;
                            me.say(if on { "常駐をやめました" } else { "Windows 起動時に常駐します" }, false, cx);
                        },
                    )
                }))
            })
            .child(div().size(u(18.)).rounded_full().bg(rgb(0xffffff)));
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
                            .text_color(rgb(if links > 0 { 0x1a7f4b } else { pal::MUTED }))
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
                                Some((true, _)) => 0x1a7f4b,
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
        let patch = Map::from_iter([("updateSource".to_string(), json!(v))]);
        self.act(
            cx,
            move |b| b.set_settings(patch),
            |me, r, cx| {
                me.st["updateSource"] = r["updateSource"].clone();
                me.say("更新の置き場を変えました。いま確かめています", false, cx);
            },
        );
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
            .when(r["problems"].as_array().is_some_and(|a| !a.is_empty()), |d| {
                let list: Vec<String> = r["problems"].as_array().into_iter().flatten().filter_map(|v| v.as_str().map(str::to_string)).collect();
                d.child(div().text_size(u(fs::XS)).text_color(rgb(pal::ACCENT)).child(format!("読めない物: {}", list.join("・"))))
            })
            .into_any_element()
    }

    fn save_names(&mut self, cx: &mut Context<Self>) {
        let (a, v) = (self.in_relf.read(cx).value().to_string(), self.in_verf.read(cx).value().to_string());
        let patch = Map::from_iter([("releaseFolder".to_string(), json!(a)), ("versionsFolder".to_string(), json!(v))]);
        self.act(
            cx,
            move |b| b.set_settings(patch),
            |me, r, cx| {
                me.st["releaseFolder"] = r["releaseFolder"].clone();
                me.st["versionsFolder"] = r["versionsFolder"].clone();
                me.say("フォルダの名前を変えました。次に置く・配るときから、この名前で作ります", false, cx);
                me.load_release(cx);
            },
        );
    }

    fn place_zip(&mut self, cx: &mut Context<Self>) {
        if self.release_busy {
            return;
        }
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("版の ZIP を選ぶ".into()),
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = rx.await else { return };
            let Some(path) = paths.into_iter().next() else { return };
            let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            this.update(cx, |me, cx| {
                me.release_busy = true;
                cx.notify();
            })
            .ok();
            let t = this.update(cx, |_, cx| {
                run(cx, move |b| {
                    let zip = std::fs::read(&path).map_err(|e| format!("{} を読めません: {e}", path.display()))?;
                    b.release_place(&name, zip)
                })
            });
            let r = match t {
                Ok(t) => t.await,
                Err(_) => return,
            };
            this.update(cx, |me, cx| {
                me.release_busy = false;
                match r {
                    Ok(x) => {
                        me.say(format!("版 {} を置きました（まだ配っていません）", x["version"].as_str().unwrap_or("")), false, cx);
                        me.load_release(cx);
                    }
                    Err(e) => me.say(e, true, cx),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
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
                        div().px(u(6.)).rounded_full().bg(rgb(pal::ACCENT)).text_color(rgb(0xffffff)).text_size(u(fs::XS)).child("配布中"),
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
                let back = !dist.is_empty() && compare_versions(&ver, dist) < 0;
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
                                            let notes: Vec<String> = x["notes"]
                                                .as_array()
                                                .into_iter()
                                                .flatten()
                                                .filter_map(|n| n.as_str().map(str::to_string))
                                                .collect();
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
                        .child(
                            btn_small(format!("rm-{ver}"), if armed { "もう一度押すと消す" } else { "消す" })
                                .on_click(cx.listener(move |this, _, _, cx| {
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
                                }))
                                .into_any_element(),
                        ),
                )
                .map(|d| d.into_any_element())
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
