//! アプリの配布: ① 版を置く → ② 配る版を選ぶ → ③ 各 PC がそろう。上に置き場、中に流れ、下に置いた版の表。

use super::{items, panel, put, text, when, AdminView, Event};
use crate::api::{ask, strings};
use crate::icons::{icon, Ic};
use crate::settings::{bytes, first_path, pick_one, ver_text};
use crate::table::{self, col, num, Col};
use crate::theme::{fs, mono_font, pal, u};
use crate::widgets::{bar, btn_primary_small, btn_small, chip, hint, seg_btn, tip};
use gpui::prelude::*;
use gpui::{div, rgb, AnyElement, Context, Div, FontWeight, SharedString, Window};
use gpui_component::input::Input;
use ps_core::release::newer;
use serde_json::{json, Map, Value};
use std::path::PathBuf;
use std::time::Duration;

const COLS: [Col; 6] = [
    col("版", 90.0, 0.4),
    col("状態", 190.0, 1.0),
    col("置いた日時・人", 236.0, 1.6),
    col("使っている PC", 236.0, 1.6),
    num("大きさ", 84.0),
    col("", 236.0, 0.0),
];

/// 版を置くボタンの言葉。朱の主のボタンにするのは、まだ 1 つも置いていないときだけ（置いた後の主は、②の「この版を配る」）。
const PLACE: &str = "ZIP から版を置く…";

/// 流れの 1 段の様子で変わる色（上の線・地）。
const DONE: (u32, u32) = (pal::GOOD, pal::PANEL);
const TODO: (u32, u32) = (pal::WARN_LINE, pal::WARN_SOFT);
const WAIT: (u32, u32) = (pal::CHIP_LINE, pal::PANEL);

impl AdminView {
    /// 置き場を読む（quick: 前に確かめた答えがあれば先に出し、裏で確かめ直す）。
    pub(super) fn load_release(&mut self, quick: bool, cx: &mut Context<Self>) {
        self.checking = true;
        ask(
            cx,
            move |b| b.release_view(quick),
            |me, r, cx| {
                let again = r.as_ref().is_ok_and(|v| v["cached"] == true);
                match r {
                    Ok(v) => me.release = Some(v),
                    Err(e) => me.say(e, true, cx),
                }
                me.checking = again;
                if again {
                    me.load_release(false, cx);
                }
                cx.notify();
            },
        );
        cx.notify();
    }

    fn fact<'a>(&'a self, k: &str) -> &'a str {
        self.release.as_ref().map_or("", |r| text(&r["distributed"], k))
    }

    /// 長い仕事（置く・写す）を頼み、終わるまで進み具合を読み続ける。
    fn long<T: Send + 'static>(
        &mut self,
        what: String,
        cx: &mut Context<Self>,
        work: impl FnOnce(&dyn crate::api::Backend) -> Result<T, String> + Send + 'static,
        done: impl FnOnce(&mut Self, Result<T, String>, &mut Context<Self>) + 'static,
    ) {
        if self.busy.is_some() {
            return;
        }
        self.busy = Some(json!({"what": what, "stage": "始めています"}));
        cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(Duration::from_millis(300)).await;
            let on = this.update(cx, |me, cx| {
                let p = crate::api::api(cx).0.release_progress();
                let Some(b) = &mut me.busy else { return false };
                if let Some(p) = p.as_object() {
                    b.as_object_mut().expect("object").extend(p.clone());
                    cx.notify();
                }
                true
            });
            if !on.unwrap_or(false) {
                return;
            }
        })
        .detach();
        ask(cx, work, move |me, r, cx| {
            me.busy = None;
            done(me, r, cx);
            me.load_release(false, cx);
        });
        cx.notify();
    }

    fn place_zip(&mut self, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(pick_one(false, "版の ZIP を選ぶ"));
        cx.spawn(async move |this, cx| {
            let Some(path) = first_path(rx.await) else { return };
            this.update(cx, |me, cx| me.place_file(path, cx)).ok();
        })
        .detach();
    }

    fn place_file(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        let what = format!("{name} を置いています");
        self.long(
            what,
            cx,
            move |b| {
                let zip = std::fs::read(&path).map_err(|e| format!("{} を読めません: {e}", path.display()))?;
                b.release_place(&name, zip)
            },
            |me, r, cx| match r {
                Ok(x) => me.say(format!("版 {} を置きました。試してから「この版を配る」を押してください", text(&x, "version")), false, cx),
                Err(e) => me.say(e, true, cx),
            },
        );
    }

    /// 置き場を変える短い仕事（終わったら読み直す）。
    fn edit_place(
        &mut self,
        cx: &mut Context<Self>,
        work: impl FnOnce(&dyn crate::api::Backend) -> Result<Value, String> + Send + 'static,
        said: impl FnOnce(&Value) -> String + 'static,
    ) {
        ask(cx, work, move |me, r, cx| {
            match r {
                Ok(v) => {
                    let notes = strings(&v["notes"]);
                    me.say(if notes.is_empty() { said(&v) } else { notes.join(" ") }, !notes.is_empty(), cx);
                }
                Err(e) => me.say(e, true, cx),
            }
            me.load_release(false, cx);
            me.load_fleet(cx);
        });
    }

    /// 置いてあるのに、まだ配っていない新しい版（いちばん新しい物）。
    pub(super) fn pending(&self) -> Option<String> {
        let cur = self.fact("version");
        let all = items(self.release.as_ref()?, "versions");
        let new = all.iter().map(|v| text(v, "version")).filter(|v| cur.is_empty() || newer(v, cur));
        new.max_by_key(|v| ps_core::release::parse_version(v)).map(str::to_string)
    }

    pub(super) fn distribute(&mut self, v: String, cx: &mut Context<Self>) {
        let old = self.fact("version").to_string();
        self.edit_place(
            cx,
            move |b| b.release_distribute(&v),
            move |x| {
                let back = if old.is_empty() { String::new() } else { format!("。戻すときは {old} の「この版に戻す」") };
                format!("配る版を {} にしました{back}", text(x, "version"))
            },
        );
    }

    fn remove(&mut self, v: String, cx: &mut Context<Self>) {
        if self.arm(v.clone(), cx) {
            self.edit_place(cx, move |b| b.release_remove(&v), |x| format!("版 {} を置き場から消しました", text(x, "version")));
        }
    }

    // ------------------------------------------------------------ 画面

    pub(super) fn release_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(r) = self.release.clone() else {
            let p = self.problems[0].clone();
            return self.blank(p.as_ref(), cx);
        };
        let reachable = r["reachable"] == true;
        let moving = self.moving.map(|copy| self.move_panel(&r, copy, cx));
        let page = div().flex().flex_col().flex_1().min_h_0().gap(u(12.)).child(self.place_line(&r, cx)).children(moving);
        if !reachable {
            let why = text(&r, "why").to_string();
            return page
                .child(
                    panel()
                        .items_start()
                        .gap(u(8.))
                        .p(u(16.))
                        .border_color(rgb(pal::ACCENT))
                        .text_size(u(fs::SM))
                        .child(div().font_weight(FontWeight::BOLD).child("更新の置き場に届きません"))
                        .child(why)
                        .child(hint("届かない間も、各 PC はいまの版のまま使えます。フォルダの場所や名前を変えたときは「置き場を変える…」で新しい場所を選んでください。"))
                        .child(btn_small("relSettings", "設定で、更新の置き場を見る").on_click(cx.listener(|_, _, _, cx| cx.emit(Event::Settings)))),
                )
                .into_any_element();
        }
        let problems = strings(&r["problems"]);
        // 狭いときに置き場を変えている間は、流れをたたむ（下の表が潰れないように）
        let flow = (!self.narrow || self.moving.is_none()).then(|| self.flow(&r, window, cx));
        page.children(flow)
            .child(self.versions_table(&r, cx))
            .children(self.new_pc(&r, cx))
            .when(!problems.is_empty(), |d| {
                d.child(
                    div()
                        .flex_none()
                        .text_size(u(fs::XS))
                        .text_color(rgb(pal::ACCENT))
                        .child(format!("読めない物: {}", problems.join("・"))),
                )
            })
            .into_any_element()
    }

    /// 置き場の 1 行（場所・届いているか・いつの物か・変える）。
    fn place_line(&self, r: &Value, cx: &mut Context<Self>) -> Div {
        let ok = r["reachable"] == true;
        let at: String = text(r, "checkedAt").chars().skip(11).take(5).collect();
        let fresh = if self.checking {
            chip("最新か確かめています…", (pal::MUTED, pal::CHIP))
        } else if ok {
            chip(format!("✓ {at} に確かめました"), (pal::GOOD, pal::GOOD_SOFT))
        } else {
            chip("! 届きません", (pal::ACCENT, pal::ACCENT_SOFT))
        };
        let path = if ok { text(r, "found") } else { text(r, "folder") }.to_string();
        let open = self.moving.is_some();
        panel()
            .flex_row()
            .flex_none()
            .items_center()
            .gap(u(10.))
            .px(u(14.))
            .h(u(46.))
            .text_size(u(fs::SM))
            .child(icon(Ic::FolderOpen, 16.0, pal::MUTED))
            .child(div().flex_none().font_weight(FontWeight::BOLD).child("更新の置き場"))
            .child(div().min_w_0().truncate().font_family(mono_font()).child(path))
            .child(fresh)
            .when(r["adjusted"] == true, |d| d.child(hint("（この PC での見え方で探しました）")))
            .child(div().flex_1())
            .when(self.can_manage(), |d| {
                d.child(
                    btn_small("movePlace", if open { "閉じる" } else { "置き場を変える…" })
                        .on_click(cx.listener(|this, _, window, cx| this.toggle_move(window, cx))),
                )
            })
    }

    /// 流れの 3 段。
    fn flow(&self, r: &Value, window: &Window, cx: &mut Context<Self>) -> Div {
        let cur = self.fact("version").to_string();
        let n = items(r, "versions").len();
        let (ok, all) = self.lined_up();
        let step = |no: &'static str, name: &'static str, (line, ground): (u32, u32), body: Vec<AnyElement>| {
            panel()
                .flex_1()
                .min_w_0()
                .gap(u(6.))
                .px(u(14.))
                .py(u(10.))
                .border_t_3()
                .border_color(rgb(line))
                .bg(rgb(ground))
                .text_size(u(fs::SM))
                .child(
                    div()
                        .flex()
                        .gap(u(6.))
                        .text_size(u(fs::MD))
                        .font_weight(FontWeight::BOLD)
                        .child(no)
                        .child(name)
                        .when(line == DONE.0, |d| d.child(div().text_color(rgb(pal::GOOD)).child("✓"))),
                )
                .children(body)
        };
        let arrow = || div().flex_none().flex().items_center().child(icon(Ic::ChevronRight, 18.0, pal::MUTED));
        let can = self.can_manage();
        let one = match &self.busy {
            Some(b) => {
                let (done, total) = (b["done"].as_f64().unwrap_or(0.0), b["total"].as_f64().unwrap_or(0.0));
                let part = if total > 0.0 { done / total } else { 0.0 };
                let size = if total > 0.0 { format!("（{} / {}）", bytes(done), bytes(total)) } else { String::new() };
                vec![
                    div().truncate().child(text(b, "what").to_string()).into_any_element(),
                    bar(part as f32, pal::FOCUS).into_any_element(),
                    hint(format!("{}{size}", text(b, "stage"))).into_any_element(),
                ]
            }
            None => vec![
                div()
                    .child(if n == 0 {
                        "まだ置いていません".to_string()
                    } else {
                        format!("{n} つの版を置いてあります")
                    })
                    .into_any_element(),
                if can {
                    div()
                        .flex()
                        .child(
                            if n == 0 { btn_primary_small("btnPlace", PLACE) } else { btn_small("btnPlace", PLACE) }
                                .tooltip(tip("GitHub の Releases の PonStamp-<版>-windows.zip を選びます。置いただけでは配りません"))
                                .on_click(cx.listener(|this, _, _, cx| this.place_zip(cx))),
                        )
                        .into_any_element()
                } else {
                    hint("版を置けるのは、管理者だけです").into_any_element()
                },
            ],
        };
        let set = when(self.fact("setAt"));
        // 次にすることは 1 つだけ目立たせる: 置いて配っていない版があれば ②、無ければ、そろっていない ③
        let pending = self.pending();
        let two = if let Some(v) = &pending {
            let now = if cur.is_empty() {
                "いまは、配る版が決まっていません".into()
            } else {
                format!("いまは {} を配っています", ver_text(&cur))
            };
            // 上に先にすること（管理者を決める・置き場を変える）が出ている間は控えめに。置いている・写している間は出さない
            let first = !self.managed() || self.moving.is_some();
            let go = (can && self.busy.is_none()).then(|| {
                let v = v.clone();
                let name = "この版を配る";
                if first { btn_small("flowDist", name) } else { btn_primary_small("flowDist", name) }
                    .tooltip(tip("各 PC は、次に開いたときにこの版になります。前の版へも戻せます"))
                    .on_click(cx.listener(move |this, _, _, cx| this.distribute(v.clone(), cx)))
            });
            vec![
                div().child(format!("{} をまだ配っていません", ver_text(v))).into_any_element(),
                hint(now).into_any_element(),
                div().flex().children(go).into_any_element(),
            ]
        } else if cur.is_empty() {
            vec![div().child("まだ決めていません").into_any_element(), hint("①で版を置くと、ここで選べます").into_any_element()]
        } else {
            vec![
                div()
                    .flex()
                    .items_center()
                    .gap(u(8.))
                    .child(div().text_size(u(20.)).font_weight(FontWeight::BOLD).child(ver_text(&cur)))
                    .when(self.recommended(), |d| d.child(chip("おすすめ中", (pal::FOCUS, pal::FOCUS_SOFT))))
                    .into_any_element(),
                hint(format!("{set}・{}", self.fact("setBy"))).into_any_element(),
            ]
        };
        let left = all - ok;
        let mut three = vec![];
        if all == 0 {
            three.push(div().child("まだ記録がありません").into_any_element());
            three.push(hint("起動したとき・30 分ごとに確かめ、開き直したときに新しい版になります").into_any_element());
        } else {
            let state = if left == 0 {
                "すべての PC がそろいました".to_string()
            } else {
                format!("{}{all} 台のうち {ok} 台がそろいました", if self.narrow { "" } else { "開発者を除く " })
            };
            three.push(div().child(state).into_any_element());
            three.push(
                bar(ok as f32 / all as f32, if left == 0 || pending.is_some() { pal::GOOD } else { pal::WARN_LINE }).into_any_element(),
            );
            let see = Self::link("seeOld", if left == 0 { "利用状況を見る".to_string() } else { format!("残り {left} 台を見る") })
                .on_click(cx.listener(|this, _, _, cx| this.show_outdated(cx)));
            // 配っていない版があるうちは、先に ②（いま更新させると、すぐ後にもう 1 度更新することになる）
            let all_ = if pending.is_none() { self.update_all(true, window, cx) } else { None };
            let first = pending.is_some().then(|| hint("先に②を済ませてください"));
            three.push(div().flex().items_center().justify_between().child(see).children(all_).children(first).into_any_element());
        }
        div()
            .flex()
            .flex_none()
            .gap(u(8.))
            .child(step("①", "版を置く", if n == 0 || self.busy.is_some() { TODO } else { DONE }, one))
            .child(arrow())
            .child(step(
                "②",
                "配る版を選ぶ",
                if self.busy.is_some() {
                    WAIT
                } else if pending.is_some() {
                    TODO
                } else if cur.is_empty() {
                    WAIT
                } else {
                    DONE
                },
                two,
            ))
            .child(arrow())
            .child(step(
                "③",
                "各 PC がそろう",
                if pending.is_some() || all == 0 {
                    WAIT
                } else if left > 0 {
                    TODO
                } else {
                    DONE
                },
                three,
            ))
    }

    fn recommended(&self) -> bool {
        self.release.as_ref().is_some_and(|r| r["distributed"]["recommended"].is_object())
    }

    fn versions_table(&self, r: &Value, cx: &mut Context<Self>) -> Div {
        let list = items(r, "versions");
        let n = list.len();
        let scroll = self.lists[2].clone();
        let rows = table::rows(
            "versions",
            n,
            "まだ版がありません。①の「ZIP から版を置く…」で置いてください".into(),
            &scroll,
            cx,
            move |this, i, _, cx| this.version_row(&list[i], cx),
        );
        table::frame(table::plain_head(&COLS), rows)
    }

    fn version_row(&self, v: &Value, cx: &mut Context<Self>) -> AnyElement {
        let ver = text(v, "version").to_string();
        let cur = self.fact("version");
        let on = ver == cur;
        let id = |k: &str| SharedString::from(format!("{k}-{ver}"));
        let c = |i: usize| COLS[i].cell();
        let who = text(v, "placedBy").to_string();
        let users = self.using(&ver);
        let mut acts: Vec<AnyElement> = vec![];
        if self.can_manage() && self.busy.is_none() {
            if on {
                let rec = self.recommended();
                let name = if rec { "おすすめをやめる" } else { "おすすめとして知らせる" };
                let v = ver.clone();
                acts.push(
                    btn_small(id("rec"), name)
                        .tooltip(tip(if rec {
                            "各 PC への知らせを止めます（配る版はそのまま）"
                        } else {
                            "まだこの版でない PC に、更新をすすめる知らせを出します"
                        }))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let v = v.clone();
                            this.edit_place(
                                cx,
                                move |b| b.release_recommend(&v, !rec),
                                move |_| {
                                    if rec {
                                        "おすすめをやめました"
                                    } else {
                                        "まだこの版でない PC に、おすすめの知らせを出しました"
                                    }
                                    .into()
                                },
                            );
                        }))
                        .into_any_element(),
                );
            } else {
                let back = !cur.is_empty() && newer(cur, &ver);
                let (v1, v2) = (ver.clone(), ver.clone());
                let b = btn_small(id("dist"), if back { "この版に戻す" } else { "この版を配る" });
                acts.push(b.on_click(cx.listener(move |this, _, _, cx| this.distribute(v1.clone(), cx))).into_any_element());
                let armed = self.armed.as_ref() == Some(&ver);
                let why = match users.len() {
                    0 => "この版を使っている PC はありません".to_string(),
                    n => format!("まだ {n} 台が使っています（消しても、その PC ではそのまま動きます。この版へは戻せなくなります）"),
                };
                acts.push(
                    btn_small(id("rm"), if armed { "もう一度押すと消す" } else { "消す" })
                        .tooltip(tip(why))
                        .text_color(rgb(pal::ACCENT))
                        .on_click(cx.listener(move |this, _, _, cx| this.remove(v2.clone(), cx)))
                        .into_any_element(),
                );
            }
        }
        table::row(id("v"), if on { pal::GOOD_SOFT } else { pal::PANEL })
            .child(
                c(0).text_size(u(fs::MD))
                    .font_weight(FontWeight::BOLD)
                    .child(div().id(id("zip")).tooltip(tip(format!("元の ZIP: {}", text(v, "source")))).child(ver.clone())),
            )
            .child(
                c(1).when(on, |d| d.child(chip("配っている", (pal::ON_FILL, pal::GOOD))))
                    .when(on && self.recommended(), |d| d.child(chip("おすすめ中", (pal::FOCUS, pal::PANEL))))
                    .when(ver == self.fact("previous"), |d| d.child(chip("前に配った", (pal::MUTED, pal::CHIP))))
                    .when(cur.is_empty() || newer(&ver, cur), |d| d.child(chip("未配布", pal::NOTICE)))
                    .when(v["inVersions"] == false, |d| d.child(hint("前の形（1.1 まで）"))),
            )
            .child(
                c(2).child(when(text(v, "placedAt")))
                    .child(hint(who).id(id("who")).tooltip(tip(format!("{} で置きました", text(v, "placedPc"))))),
            )
            .child(c(3).child(self.using_cell(&ver, on, users)))
            .child(c(4).child(bytes(v["bytes"].as_f64().unwrap_or(0.0))))
            .child(c(5).justify_end().children(acts))
            .into_any_element()
    }

    /// この版を使っている PC の数（棒の色: 配っている版=緑・これから更新する古い版=黄・試している新しい版=灰）。
    fn using_cell(&self, ver: &str, on: bool, users: Vec<Value>) -> AnyElement {
        let all = self.pcs().len();
        let devs = users.iter().filter(|x| x["counted"] != true).count();
        let tone = if on {
            pal::GOOD
        } else if newer(self.fact("version"), ver) {
            pal::WARN_LINE
        } else {
            pal::MUTED
        };
        let names = users.iter().map(|x| text(x, "pc")).collect::<Vec<_>>().join("・");
        div()
            .id(SharedString::from(format!("using-{ver}")))
            .flex()
            .items_center()
            .gap(u(8.))
            .child(div().flex_none().w(u(if self.narrow { 48. } else { 96. })).child(bar(users.len() as f32 / all.max(1) as f32, tone)))
            .child(div().font_weight(FontWeight::BOLD).child(format!("{} 台", users.len())))
            .when(devs > 0, |d| d.child(hint(format!("うち開発者 {devs}"))))
            .when(!names.is_empty(), |d| d.tooltip(tip(names)))
            .into_any_element()
    }

    /// 新しい PC に渡すアドレス。
    fn new_pc(&self, r: &Value, cx: &mut Context<Self>) -> Option<Div> {
        let path = r["entry"]["path"].as_str()?.to_string();
        let copy = path.clone();
        Some(
            panel()
                .flex_row()
                .flex_none()
                .items_center()
                .gap(u(10.))
                .px(u(14.))
                .py(u(8.))
                .text_size(u(fs::SM))
                .child(icon(Ic::Plus, 16.0, pal::MUTED))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .flex()
                                .gap(u(10.))
                                .child(div().flex_none().font_weight(FontWeight::BOLD).child("新しい PC へ"))
                                .child(div().min_w_0().truncate().font_family(mono_font()).child(path)),
                        )
                        .child(hint("このアドレスを渡し、ダブルクリックしてもらうだけで、その PC に入ります。")),
                )
                .child(btn_small("btnCopyEntry", "アドレスをコピー").on_click(cx.listener(move |this, _, _, cx| {
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(copy.clone()));
                    this.say("アドレスをコピーしました", false, cx);
                }))),
        )
    }

    // ------------------------------------------------------------ 置き場を変える

    pub(super) fn toggle_move(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.plan = None;
        self.moving = if self.moving.is_some() { None } else { Some(true) };
        if let Some(r) = self.release.clone() {
            put(&self.place, "", window, cx);
            // 初めの名前のままなら空（欄の薄い字が初めの名前）
            put(&self.app_name, if r["names"]["appSet"] == true { text(&r["names"], "app") } else { "" }, window, cx);
            let v = text(&r["names"], "versions");
            put(&self.versions_name, if v == "versions" { "" } else { v }, window, cx);
        }
        cx.notify();
    }

    fn pick_place(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(pick_one(true, "新しい置き場のフォルダを選ぶ"));
        cx.spawn_in(window, async move |this, cx| {
            let Some(dir) = first_path(rx.await) else { return };
            this.update_in(cx, |me, window, cx| {
                put(&me.place, &dir.display().to_string(), window, cx);
                me.check_plan(cx);
            })
            .ok();
        })
        .detach();
    }

    /// 打った置き場に変えられるかを確かめる。
    pub(super) fn check_plan(&mut self, cx: &mut Context<Self>) {
        let (to, Some(copy)) = (self.place.read(cx).value().trim().to_string(), self.moving) else { return };
        if to.is_empty() {
            self.plan = None;
            return cx.notify();
        }
        ask(
            cx,
            move |b| b.place_plan(&to, copy),
            |me, r, cx| {
                me.plan = Some(r);
                cx.notify();
            },
        );
    }

    fn do_move(&mut self, cx: &mut Context<Self>) {
        let (to, Some(copy)) = (self.place.read(cx).value().trim().to_string(), self.moving) else { return };
        self.long(
            "置き場を変えています".into(),
            cx,
            move |b| b.place_move(&to, copy),
            |me, r, cx| match r {
                Ok(notes) => {
                    me.moving = None;
                    let notes = strings(&notes);
                    me.say(
                        if notes.is_empty() {
                            "置き場を変えました。ほかの PC も、次に確かめたときに移ります".into()
                        } else {
                            notes.join(" ")
                        },
                        !notes.is_empty(),
                        cx,
                    );
                    me.load_fleet(cx);
                    me.load_access(cx);
                }
                Err(e) => me.say(e, true, cx),
            },
        );
    }

    fn save_names(&mut self, cx: &mut Context<Self>) {
        let read = |i: &gpui::Entity<gpui_component::input::InputState>| json!(i.read(cx).value().trim());
        let values = Map::from_iter([
            ("releaseFolder".to_string(), read(&self.app_name)),
            ("versionsFolder".to_string(), read(&self.versions_name)),
        ]);
        ask(
            cx,
            move |b| b.set_settings(values),
            |me, r, cx| {
                me.say(
                    r.as_ref()
                        .map_or_else(Clone::clone, |_| "フォルダの名前を変えました。次に置く・配るときから、この名前で作ります".into()),
                    r.is_err(),
                    cx,
                );
                me.load_release(false, cx);
            },
        );
    }

    /// 置き場を変える欄（場所・フォルダの名前）。
    fn move_panel(&self, r: &Value, copy: bool, cx: &mut Context<Self>) -> Div {
        let way = |id: &'static str, name: &'static str, on: bool, v: bool, cx: &mut Context<Self>| {
            seg_btn(id, name, on).on_click(cx.listener(move |this, _, _, cx| {
                this.moving = Some(v);
                this.check_plan(cx);
                cx.notify();
            }))
        };
        let (tone, said) = match &self.plan {
            None => (pal::MUTED, "新しいフォルダを選ぶと、ここで変えられるかを確かめます。".to_string()),
            Some(Err(e)) => (pal::ACCENT, format!("! {e}")),
            Some(Ok(p)) => (
                pal::GOOD,
                match text(p, "mode") {
                    "copy" => format!("✓ {} 個のファイル（{}）を写します", p["files"], bytes(p["bytes"].as_f64().unwrap_or(0.0))),
                    "switch" => "✓ 新しい置き場に、もう版があります。写さずに切り替えます。".into(),
                    _ => "✓ 空の置き場から始めます。版は①から置き直します。".into(),
                },
            ),
        };
        let ready = matches!(self.plan, Some(Ok(_))) && self.busy.is_none();
        let field = |name: &'static str, i| div().flex().flex_col().gap(u(4.)).w(u(190.)).child(hint(name)).child(Input::new(i));
        let head = |t: &'static str| div().font_weight(FontWeight::BOLD).child(t);
        panel()
            .flex_row()
            .flex_none()
            .gap(u(24.))
            .p(u(14.))
            .border_color(rgb(pal::FOCUS))
            .text_size(u(fs::SM))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .gap(u(8.))
                    .child(head("場所を変える"))
                    .child(
                        div().flex().items_center().gap(u(8.)).child(div().flex_1().min_w_0().child(Input::new(&self.place))).child(
                            btn_small("pickPlace", "参照…").on_click(cx.listener(|this, _, window, cx| this.pick_place(window, cx))),
                        ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(u(10.))
                            .child(
                                crate::widgets::seg()
                                    .flex_none()
                                    .child(way("moveCopy", "版・権限・記録を写す", copy, true, cx))
                                    .child(way("moveSwitch", "写さない", !copy, false, cx)),
                            )
                            .child(div().flex_1().min_w(u(230.)).text_size(u(fs::XS)).text_color(rgb(tone)).child(said)),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(u(10.))
                            .child(
                                btn_primary_small("doMove", "この置き場に変える")
                                    .when(!ready, |d| d.opacity(0.4))
                                    .when(ready, |d| d.on_click(cx.listener(|this, _, _, cx| this.do_move(cx)))),
                            )
                            .child(hint("前の置き場は残ります。ほかの PC は、そこから行き先を読んで自動で移ります。").flex_1().min_w_0()),
                    ),
            )
            .child(div().w(gpui::px(1.)).bg(rgb(pal::LINE)))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(u(8.))
                    .child(head("フォルダの名前を変える"))
                    .child(
                        div()
                            .flex()
                            .gap(u(10.))
                            .child(field("アプリのフォルダ", &self.app_name))
                            .child(field("版を置くフォルダ", &self.versions_name)),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(u(10.))
                            .child(btn_small("btnNames", "名前を保存").on_click(cx.listener(|this, _, _, cx| this.save_names(cx))))
                            .child(hint("空なら初めの名前。前に置いた版はそのまま使えます。")),
                    )
                    .child(Self::where_line(text(r, "appFolder"))),
            )
    }

    /// 場面（撮影の道具）: 置き場を変える欄に、選んだ置き場を入れる。
    pub fn scene_move(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.toggle_move(window, cx);
        put(&self.place, "\\\\fs02\\共有\\Releases", window, cx);
        self.check_plan(cx);
    }

    /// 場面: 版を置いている途中。
    pub fn scene_busy(&mut self, cx: &mut Context<Self>) {
        self.busy = Some(
            json!({"what": "PonStamp-2.2.0-windows.zip を置いています", "stage": "置き場へ写しています", "done": 5_900_000, "total": 9_437_184}),
        );
        cx.notify();
    }
}
