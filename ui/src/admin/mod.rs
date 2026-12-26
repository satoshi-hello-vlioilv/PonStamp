//! 管理の画面: アプリの配布（release.rs）・利用状況（fleet.rs）・アクセス権限（access.rs）。
//!
//! 左の並びで面を選び、右がその面。置き場（共有・BOX）を読むのは遅いので、どれも裏の糸で読み、前に読んだ物を出しながら確かめ直す。
//! できるか・できないかを決めるのは窓の側（ps_core::access）で、ここは答えに合わせて出し分けるだけ。

mod access;
mod fleet;
mod release;

use crate::api::ask;
use crate::icons::{icon, Ic};
use crate::theme::{fs, pal, u};
use crate::widgets::{btn_primary_small, btn_quiet, btn_small, chip, dismiss, float_below, hint, role_chip};
use gpui::prelude::*;
use gpui::{
    div, rgb, AnyElement, Context, Div, Entity, EventEmitter, Focusable, FontWeight, Stateful, Task, UniformListScrollHandle, Window,
};
use gpui_component::input::{Input, InputEvent, InputState};
use ps_core::access::Row;
use ps_core::fleet::Order;
use serde_json::Value;
use std::time::Duration;

/// 利用状況を開いている間の読み直しの間。
const REFRESH: Duration = Duration::from_secs(10);
/// 「もう一度押すと消す」の待ち。
const ARM: Duration = Duration::from_secs(4);

/// 管理の面。
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Release,
    Fleet,
    Access,
}

/// 画面の枠（shell）への頼み。
pub enum Event {
    /// 右下の知らせ（文・失敗か）
    Say(String, bool),
    /// 設定の窓を開く（更新の置き場を決める）
    Settings,
}

/// 確かめの小窓（押した物のそばに 1 つだけ出す）。
#[derive(Clone, PartialEq)]
pub enum Ask {
    /// 使用を止める（PC の key）
    Ban(String),
    /// 配る版へ更新させる（PC の key の並び。all: まとめて）
    Update(Vec<String>, bool),
    /// 使わなくなった PC の記録を消す
    Forget(String),
    /// 履歴を残す日数を変える（古い記録が消える）
    Keep(i64),
    /// 権限の行を消す
    Row(String),
}

/// 確かめの小窓の中身。
struct Card {
    title: String,
    body: Vec<AnyElement>,
    /// 相手の画面に出す理由を書く欄を出すか
    reason: bool,
    go: String,
    danger: bool,
}

pub struct AdminView {
    pub tab: Tab,
    /// 狭い（画面の文字を大きくした・小さい画面）: 左の並びを細くし、なくても用が足りる列を外す
    narrow: bool,
    // 配布
    release: Option<Value>,
    checking: bool,
    /// 置いている・写している最中の進み具合（していなければ None）
    busy: Option<Value>,
    armed: Option<String>,
    /// 置き場を変える欄（開いていれば、写すか）と、変えられるかの答え
    moving: Option<bool>,
    plan: Option<Result<Value, String>>,
    // 利用状況
    fleet: Option<Value>,
    filter: fleet::Filter,
    sort: (usize, bool),
    /// 使用の履歴を見ているか（絞っていれば PC の key）
    history: Option<Option<String>>,
    sessions: Option<Value>,
    limit: usize,
    // 権限
    access: Option<Value>,
    /// 直している行（id が空なら新しい行）
    edit: Option<Row>,
    /// 読めなかった理由（面ごと: 利用状況・権限）
    problems: [Option<String>; 2],
    ask: Option<Ask>,
    lists: [UniformListScrollHandle; 3],
    query: Entity<InputState>,
    reason: Entity<InputState>,
    login: Entity<InputState>,
    pc: Entity<InputState>,
    note: Entity<InputState>,
    place: Entity<InputState>,
    app_name: Entity<InputState>,
    versions_name: Entity<InputState>,
    poll: Option<Task<()>>,
}

impl EventEmitter<Event> for AdminView {}

/// JSON の字（無ければ空）。
fn text<'a>(v: &'a Value, k: &str) -> &'a str {
    v[k].as_str().unwrap_or("")
}

fn items(v: &Value, k: &str) -> Vec<Value> {
    v[k].as_array().cloned().unwrap_or_default()
}

/// 「2026-10-27T12:34:56」→「2026/10/27 12:34」
fn when(t: &str) -> String {
    t.replace('T', " ").replace('-', "/").chars().take(16).collect()
}

fn put(input: &Entity<InputState>, v: &str, window: &mut Window, cx: &mut Context<AdminView>) {
    let v = v.to_string();
    input.update(cx, |st, cx| st.set_value(v, window, cx));
}

/// 同じ役の物のまとまり（白い板）。
fn panel() -> Div {
    div().flex().flex_col().rounded(u(9.)).border_1().border_color(rgb(pal::LINE)).bg(rgb(pal::PANEL))
}

impl AdminView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut input = |hint: &str| cx.new(|cx| InputState::new(window, cx).placeholder(hint.to_string()));
        let me = AdminView {
            query: input("ログインID・PC名・区分・備考で探す"),
            reason: input("理由（書かなくてもよい・相手の画面に出ます）"),
            login: input("だれでも"),
            pc: input("どの PC でも"),
            note: input("例：4 月から担当"),
            place: input("例: \\\\server\\共有\\Releases"),
            app_name: input("PonStamp"),
            versions_name: input("versions"),
            narrow: false,
            tab: Tab::Release,
            release: None,
            checking: false,
            busy: None,
            armed: None,
            moving: None,
            plan: None,
            fleet: None,
            filter: fleet::Filter::All,
            sort: (fleet::VERSION, true),
            history: None,
            sessions: None,
            limit: fleet::PAGE,
            access: None,
            edit: None,
            problems: [None, None],
            ask: None,
            lists: Default::default(),
            poll: None,
        };
        for (i, input) in [&me.query, &me.reason, &me.place].into_iter().enumerate() {
            cx.subscribe_in(input, window, move |this, _, ev: &InputEvent, window, cx| match ev {
                InputEvent::Change if i == 0 => cx.notify(),
                InputEvent::PressEnter { .. } if i == 1 => this.go(window, cx),
                InputEvent::PressEnter { .. } | InputEvent::Blur if i == 2 => this.check_plan(cx),
                _ => {}
            })
            .detach();
        }
        me
    }

    fn say(&self, text: impl Into<String>, err: bool, cx: &mut Context<Self>) {
        cx.emit(Event::Say(text.into(), err));
    }

    /// 画面を開いた・面を選んだ: その面を読み、開いている間だけ読み直す。
    pub fn show(&mut self, tab: Tab, cx: &mut Context<Self>) {
        (self.tab, self.ask) = (tab, None);
        self.reload(cx);
        self.poll = Some(cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(REFRESH).await;
            let gone = this.update(cx, |me, cx| {
                // 確かめの小窓を開いている間は、行を動かさない
                if me.tab == Tab::Fleet && me.ask.is_none() {
                    me.load_fleet(cx);
                }
            });
            if gone.is_err() {
                return;
            }
        }));
        cx.notify();
    }

    /// 画面を離れた。
    pub fn hide(&mut self) {
        (self.poll, self.ask) = (None, None);
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        self.load_fleet(cx);
        self.load_access(cx);
        // 配布の面でなくても 1 度は読む（置いて配っていない版の印を、どの面でも左に出す）
        if self.tab == Tab::Release || self.release.is_none() {
            self.load_release(self.release.is_none(), cx);
        }
    }

    /// Esc: 開いている小窓・欄を閉じる。→ 閉じた物があったか
    pub fn escape(&mut self, cx: &mut Context<Self>) -> bool {
        let closed = self.ask.take().is_some() || self.moving.take().is_some() || self.edit.take().is_some();
        cx.notify();
        closed
    }

    /// 配る・止める・権限を決める、ができるか。
    fn can_manage(&self) -> bool {
        [&self.access, &self.fleet].into_iter().flatten().any(|v| v["me"]["canManage"] == true)
    }

    fn managed(&self) -> bool {
        [&self.access, &self.fleet].into_iter().flatten().any(|v| v["me"]["managed"] == true)
    }

    // ------------------------------------------------------------ 確かめの小窓

    fn open_ask(&mut self, a: Ask, window: &mut Window, cx: &mut Context<Self>) {
        put(&self.reason, "", window, cx);
        self.ask = Some(a);
        let f = self.reason.read(cx).focus_handle(cx);
        window.focus(&f, cx);
        cx.notify();
    }

    /// 押すと確かめの小窓を開くボタン。小窓は、そのボタンの下に出る。
    fn asking(&self, a: Ask, button: Stateful<Div>, right: bool, window: &Window, cx: &mut Context<Self>) -> Div {
        let open = self.ask.as_ref() == Some(&a);
        let card = open.then(|| self.ask_card(&a, cx));
        div()
            .relative()
            .flex_none()
            .child(button.on_click(cx.listener(move |this, _, window, cx| this.open_ask(a.clone(), window, cx))))
            .when_some(card, |d, card| {
                d.child(dismiss(
                    window,
                    cx.listener(|this, _, _, cx| {
                        this.ask = None;
                        cx.notify();
                    }),
                ))
                .child(float_below(right, card))
            })
    }

    fn ask_card(&self, a: &Ask, cx: &mut Context<Self>) -> AnyElement {
        let c = match a {
            Ask::Ban(key) => self.ban_card(key),
            Ask::Update(keys, all) => self.update_card(keys, *all),
            Ask::Forget(key) => self.forget_card(key),
            Ask::Keep(days) => self.keep_card(*days),
            Ask::Row(id) => self.row_card(id),
        };
        let go = if c.danger {
            btn_small("askGo", c.go)
                .bg(rgb(pal::ACCENT))
                .text_color(rgb(pal::ON_FILL))
                .border_color(rgb(pal::ACCENT))
                .font_weight(FontWeight::BOLD)
        } else {
            btn_primary_small("askGo", c.go)
        };
        div()
            .id("askCard")
            .occlude()
            .mt(u(4.))
            .w(u(460.))
            .flex()
            .flex_col()
            .gap(u(10.))
            .p(u(16.))
            .bg(rgb(pal::PANEL))
            .border_1()
            .border_color(rgb(pal::CHIP_LINE))
            .rounded(u(10.))
            .shadow_lg()
            .whitespace_normal()
            .text_color(rgb(pal::TEXT))
            .text_size(u(fs::SM))
            .font_weight(FontWeight::NORMAL)
            .child(div().text_size(u(fs::LG)).font_weight(FontWeight::BOLD).child(c.title))
            .children(c.body)
            .when(c.reason, |d| d.child(Input::new(&self.reason)))
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap(u(8.))
                    .child(btn_small("askNo", "やめる").on_click(cx.listener(|this, _, _, cx| {
                        this.ask = None;
                        cx.notify();
                    })))
                    .child(go.on_click(cx.listener(|this, _, window, cx| this.go(window, cx)))),
            )
            .into_any_element()
    }

    /// 確かめの小窓で「する」を押した。
    fn go(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        let Some(a) = self.ask.take() else { return };
        let reason = self.reason.read(cx).value().trim().to_string();
        match a {
            Ask::Ban(key) => {
                let said = format!("{} を使用禁止にしました", self.pc_name(&key));
                self.order(Order::Ban, vec![key], reason, said, cx)
            }
            Ask::Update(keys, _) => {
                let to = self.latest();
                let said = format!("{} 台に、版 {to} への更新を指示しました", keys.len());
                self.order(Order::Update(to), keys, reason, said, cx)
            }
            Ask::Forget(key) => self.forget(key, cx),
            Ask::Keep(days) => self.keep(days, cx),
            Ask::Row(id) => self.remove_row(&id, cx),
        }
        cx.notify();
    }

    // ------------------------------------------------------------ 画面

    /// 左の並び（面の名前と、いまの様子の数）。
    fn nav(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let old = self.outdated();
        let rows = self.access.as_ref().map_or(0, |a| a["rows"].as_array().map_or(0, Vec::len));
        // 配っている版は、どの面でも読んでいる利用状況の答えから（配布の面を開くまで札が抜けないように）
        let dist = self.fleet.as_ref().filter(|f| f["distributed"] == true).map(|_| self.latest()).unwrap_or_default();
        let release = match self.pending() {
            Some(_) => Some(chip("未配布", pal::NOTICE)),
            None => (!dist.is_empty()).then(|| chip(dist, pal::USER)),
        };
        let entry = |tab: Tab, name: &'static str, ic: Ic, badge: Option<Div>, cx: &mut Context<Self>| {
            let on = self.tab == tab;
            let pic = icon(ic, 16.0, if on { pal::ACCENT } else { pal::MUTED });
            let label = div().whitespace_nowrap().child(name);
            div()
                .id(name)
                .flex()
                .items_center()
                .rounded(u(8.))
                .cursor_pointer()
                .when(on, |d| d.bg(rgb(pal::PANEL)).font_weight(FontWeight::BOLD).shadow_sm())
                .when(!on, |d| d.hover(|s| s.bg(rgb(pal::LINE))))
                .on_click(cx.listener(move |this, _, _, cx| this.show(tab, cx)))
                .map(|d| {
                    if self.narrow {
                        // 絵と札を上、名前を下に（名前は隠さない）
                        let top = div().flex().items_center().gap(u(6.)).h(u(22.)).child(pic).children(badge);
                        d.flex_col().gap(u(2.)).py(u(6.)).text_size(u(fs::SM)).child(top).child(label)
                    } else {
                        d.gap(u(8.)).h(u(40.)).px(u(10.)).child(pic).child(label.flex_1()).children(badge)
                    }
                })
        };
        let count = |n: usize, tone| (n > 0).then(|| chip(n.to_string(), tone));
        div()
            .flex()
            .flex_col()
            .flex_none()
            .w(u(if self.narrow { 108. } else { 208. }))
            .h_full()
            .gap(u(4.))
            .p(u(if self.narrow { 8. } else { 12. }))
            .bg(rgb(pal::CHIP))
            .border_r_1()
            .border_color(rgb(pal::LINE))
            .child(entry(Tab::Release, "アプリの配布", Ic::PackageOpen, release, cx))
            .child(entry(Tab::Fleet, "利用状況", Ic::MonitorCheck, count(old, pal::NOTICE), cx))
            .child(entry(Tab::Access, "アクセス権限", Ic::ShieldCheck, count(rows, pal::USER), cx))
            .child(div().flex_1())
            // 狭いときは、見出しの札（押すと PC 名・ログインID）に任せる
            .children(self.access.as_ref().filter(|_| !self.narrow).map(|a| {
                let me = &a["me"];
                div()
                    .flex()
                    .flex_col()
                    .items_start()
                    .gap(u(4.))
                    .px(u(10.))
                    .child(hint("あなた"))
                    .child(role_chip(text(me, "role")))
                    .child(hint(format!("{}／{}", text(me, "pc"), text(me, "login"))))
            }))
    }

    /// 読めなかった・まだ読んでいる最中の面。
    fn blank(&self, problem: Option<&String>, cx: &mut Context<Self>) -> AnyElement {
        let area = div().flex().flex_col().flex_1().items_center().justify_center().gap(u(12.)).text_size(u(fs::SM));
        match problem {
            None => area.text_color(rgb(pal::MUTED)).child("更新の置き場を読んでいます…").into_any_element(),
            Some(e) => area
                .child(div().font_weight(FontWeight::BOLD).child("更新の置き場を読めませんでした"))
                .child(div().text_color(rgb(pal::MUTED)).child(e.clone()))
                .child(
                    div()
                        .flex()
                        .gap(u(8.))
                        .child(
                            btn_primary_small("goSettings", "設定で、更新の置き場を決める")
                                .on_click(cx.listener(|_, _, _, cx| cx.emit(Event::Settings))),
                        )
                        .child(btn_small("goAgain", "もう一度読む").on_click(cx.listener(|this, _, _, cx| this.reload(cx)))),
                )
                .into_any_element(),
        }
    }

    /// 管理者がまだ居ないときの帯（最初の 1 人を、押すだけで決められるように）。
    fn first_manager(&self, cx: &mut Context<Self>) -> Option<Div> {
        let me = &self.access.as_ref()?["me"];
        if me["managed"] == true {
            return None;
        }
        let login = text(me, "login").to_string();
        Some(
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap(u(12.))
                .px(u(14.))
                .py(u(10.))
                .rounded(u(9.))
                .border_1()
                .border_color(rgb(pal::WARN_LINE))
                .bg(rgb(pal::WARN_SOFT))
                .text_size(u(fs::SM))
                .child(icon(Ic::ShieldCheck, 18.0, pal::WARN))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .child(div().font_weight(FontWeight::BOLD).child("管理者がまだ決まっていません"))
                        .child(hint("いまは、だれでも版を配り、権限を決められます。使用禁止と更新の指示は、管理者を決めると使えます。")),
                )
                .child(
                    btn_primary_small("firstManager", format!("自分（{login}）を開発者として登録"))
                        .on_click(cx.listener(|this, _, _, cx| this.register_me(cx))),
                ),
        )
    }

    /// 2 回押しの「消す」（1 回目でボタンの字が変わり、少しすると戻る）。
    fn arm(&mut self, what: String, cx: &mut Context<Self>) -> bool {
        if self.armed.as_ref() == Some(&what) {
            self.armed = None;
            return true;
        }
        self.armed = Some(what.clone());
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(ARM).await;
            this.update(cx, |me, cx| {
                if me.armed.as_ref() == Some(&what) {
                    me.armed = None;
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
        cx.notify();
        false
    }

    /// 開くリンクのような小さいボタン（青い字）。
    fn link(id: impl Into<gpui::ElementId>, label: impl IntoElement) -> Stateful<Div> {
        btn_quiet(id, label).px(u(6.)).bg(gpui::transparent_black()).text_color(rgb(pal::FOCUS))
    }

    fn load_fleet(&mut self, cx: &mut Context<Self>) {
        ask(
            cx,
            |b| b.fleet_view(),
            |me, r, cx| {
                match r {
                    Ok(v) => (me.fleet, me.problems[0]) = (Some(v), None),
                    Err(e) => me.problems[0] = Some(e),
                }
                cx.notify();
            },
        );
        if self.history.is_some() {
            self.load_sessions(cx);
        }
    }

    fn load_access(&mut self, cx: &mut Context<Self>) {
        ask(
            cx,
            |b| b.access_view(),
            |me, r, cx| {
                match r {
                    Ok(v) => (me.access, me.problems[1]) = (Some(v), None),
                    Err(e) => me.problems[1] = Some(e),
                }
                cx.notify();
            },
        );
    }
}

impl Render for AdminView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.narrow = f32::from(window.viewport_size().width) / f32::from(u(1.)) < 1180.0;
        let body = match self.tab {
            Tab::Release => self.release_page(window, cx),
            Tab::Fleet => self.fleet_page(window, cx),
            Tab::Access => self.access_page(window, cx),
        };
        div()
            .flex()
            .size_full()
            .min_w_0()
            .child(self.nav(cx))
            .child(div().flex().flex_col().flex_1().min_w_0().min_h_0().gap(u(12.)).p(u(16.)).children(self.first_manager(cx)).child(body))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demo::Demo;
    use gpui::{px, size, HeadlessAppContext};
    use std::sync::Arc;
    use std::time::Duration;

    /// 作り物の窓（描かずに動かす）で、管理の画面を開く。
    fn open() -> (HeadlessAppContext, Entity<AdminView>) {
        let ts = Arc::new(gpui_wgpu::CosmicTextSystem::new(&crate::theme::ui_font()));
        let mut cx = HeadlessAppContext::with_platform(ts, Arc::new(crate::Assets), || Ok(None));
        let win = cx
            .open_window(size(px(1728.), px(1152.)), |window, cx| {
                crate::init(cx);
                crate::connect(cx, Arc::new(Demo::new("2.1.0")));
                crate::main_view(window, cx)
            })
            .expect("窓を作れません");
        cx.run_until_parked();
        let view = cx
            .update_window(win.into(), |_, window, cx| {
                let mut view = None;
                crate::on_main(cx, |me, cx| {
                    me.open_admin(Some(Tab::Fleet), window, cx);
                    view = Some(me.admin.clone());
                });
                view.expect("画面がありません")
            })
            .expect("窓がありません");
        settle(&mut cx);
        (cx, view)
    }

    fn settle(cx: &mut HeadlessAppContext) {
        for _ in 0..3 {
            cx.run_until_parked();
            cx.advance_clock(Duration::from_millis(400));
        }
        cx.run_until_parked();
    }

    /// 次にすること（配っていない版・更新させられる PC）が、配った後・指示した後の本当の状態についてくる。
    #[test]
    fn the_next_step_follows_what_was_done() {
        let (mut cx, view) = open();
        let state = |cx: &mut HeadlessAppContext| {
            cx.update(|cx| {
                let v = view.read(cx);
                let out = v.left_out().into_iter().map(|(why, names)| (why, names.len())).collect::<Vec<_>>();
                (v.pending(), v.updatable().len(), out)
            })
        };
        assert_eq!(state(&mut cx), (Some("2.2.0".into()), 3, vec![("更新待ち", 1), ("使用禁止", 1)]), "はじめ");

        // 配る → 配っていない版が無くなり、開発者のほかの全員が要更新になる
        cx.update(|cx| view.update(cx, |v, cx| v.distribute("2.2.0".into(), cx)));
        settle(&mut cx);
        assert_eq!(state(&mut cx), (None, 11, vec![("更新待ち", 1), ("使用禁止", 1)]), "配った後");

        // 前の版へ戻す → 新しい方が、また「配っていない版」になる
        cx.update(|cx| view.update(cx, |v, cx| v.distribute("2.1.0".into(), cx)));
        settle(&mut cx);
        assert_eq!(state(&mut cx).0, Some("2.2.0".into()), "戻した後");
    }
}
