//! 利用状況: PC ごとの状況（使用の許可・版・更新の指示）と、使用の履歴。

use super::{items, text, when, AdminView, Ask, Card, Tab};
use crate::api::{ask, Order};
use crate::icons::{icon, Ic};
use crate::settings::ver_text;
use crate::table::{self, col, num, Col};
use crate::theme::{fs, mono_font, pal, u};
use crate::widgets::{btn_small, chip, hint, role_chip, seg, seg_btn, switch_in, tip};
use gpui::prelude::*;
use gpui::{div, rgb, AnyElement, Context, Div, FontWeight, SharedString, Window};
use ps_core::access::Role;
use ps_core::fleet::time;
use ps_core::release::parse_version;
use serde_json::Value;
use std::cmp::Ordering;

/// 履歴を 1 度に読む件数。
pub const PAGE: usize = 300;

const COLS: [Col; 9] = [
    col("PC名", 128.0, 2.0),
    col("ログインID", 98.0, 1.0),
    col("権限区分", 122.0, 0.4),
    col("使用の許可", 104.0, 0.4),
    col("最後に使った", 116.0, 0.4),
    col("版", 200.0, 1.0),
    num("起動", 74.0),
    num("時間", 92.0),
    col("", 128.0, 0.0),
];
/// 使った量の列（狭いときは外し、「最後に使った」の説明に出す）。
const AMOUNT: [usize; 2] = [6, 7];
/// 版の列（初めの並べ替え。古い版が上）。
pub const VERSION: usize = 5;

const HISTORY: [Col; 7] = [
    col("日付", 104.0, 0.4),
    col("開いた", 84.0, 0.2),
    col("閉じた", 104.0, 0.2),
    num("時間", 84.0),
    col("PC名／ログインID", 220.0, 2.0),
    col("権限区分", 122.0, 0.4),
    col("版", 190.0, 1.0),
];

/// 使用を止めている PC の呼び名（札・行・確かめの小窓で同じ言葉）。
const BANNED: &str = "使用禁止";

/// 履歴を残す期間（札・日数）。
const KEEPS: [(&str, i64); 4] = [("3 か月", 92), ("半年", 183), ("1 年", 365), ("3 年", 1095)];

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Filter {
    All,
    Online,
    Banned,
    Outdated,
}

impl Filter {
    fn fits(self, x: &Value) -> bool {
        match self {
            Filter::All => true,
            Filter::Online => x["online"] == true,
            Filter::Banned => x["order"]["ban"].is_object(),
            Filter::Outdated => x["outdated"] == true,
        }
    }
}

/// 版のそばに出す 1 言（並びは、手を打てる順）。
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Ver {
    /// 更新させられる
    Go,
    /// 古いが、まだ指示できない（配る版・管理者が決まっていない）
    Old,
    Waiting,
    Banned,
    /// 配る版になっている
    Latest,
    /// 開発者（試しの版を使うので数えない）
    Skip,
}

/// 「3 時間前」
fn ago(iso: &str) -> String {
    let Some(t) = time(&Value::String(iso.into())) else { return "—".into() };
    match (ps_core::fleet::now() - t).num_minutes() {
        m if m < 2 => "いま".into(),
        m if m < 60 => format!("{m} 分前"),
        m if m < 24 * 60 => format!("{} 時間前", m / 60),
        m if m < 7 * 24 * 60 => format!("{} 日前", m / 60 / 24),
        _ => when(iso).chars().take(10).collect(),
    }
}

fn span(sec: i64) -> String {
    if sec >= 3600 {
        format!("{:.1} 時間", sec as f64 / 3600.0)
    } else {
        format!("{} 分", sec / 60)
    }
}

/// 指示の「だれが・いつ・なぜ」。
fn stamp(o: &Value) -> String {
    let why = if text(o, "reason").is_empty() { String::new() } else { format!("・理由: {}", text(o, "reason")) };
    format!("{}（{}）が {} に指示{why}", text(o, "by"), text(o, "byPc"), when(text(o, "at")))
}

impl AdminView {
    pub(super) fn latest(&self) -> String {
        self.fleet.as_ref().map(|f| text(f, "latest").to_string()).unwrap_or_default()
    }

    pub(super) fn pcs(&self) -> Vec<Value> {
        self.fleet.as_ref().map(|f| items(f, "items")).unwrap_or_default()
    }

    /// 配る版になっていない台数。
    pub(super) fn outdated(&self) -> usize {
        self.pcs().iter().filter(|x| Filter::Outdated.fits(x)).count()
    }

    /// 数える PC のうち、そろった台数と全部の台数。
    pub(super) fn lined_up(&self) -> (usize, usize) {
        let all = self.pcs();
        let counted = all.iter().filter(|x| x["counted"] == true).count();
        (counted - all.iter().filter(|x| Filter::Outdated.fits(x)).count(), counted)
    }

    fn find_pc(&self, key: &str) -> Value {
        self.pcs().into_iter().find(|x| text(x, "key") == key).unwrap_or(Value::Null)
    }

    pub(super) fn pc_name(&self, key: &str) -> String {
        text(&self.find_pc(key), "pc").to_string()
    }

    fn can_order(&self) -> bool {
        self.managed() && self.can_manage()
    }

    fn ver_of(&self, x: &Value) -> Ver {
        let set = self.fleet.as_ref().is_some_and(|f| f["distributed"] == true);
        if x["counted"] != true {
            Ver::Skip
        } else if x["outdated"] != true {
            Ver::Latest
        } else if x["order"]["ban"].is_object() {
            Ver::Banned
        } else if x["order"]["update"].is_object() {
            Ver::Waiting
        } else if set && self.can_order() {
            Ver::Go
        } else {
            Ver::Old
        }
    }

    /// いま更新させられる PC の key。
    pub(super) fn updatable(&self) -> Vec<String> {
        self.pcs().iter().filter(|x| self.ver_of(x) == Ver::Go).map(|x| text(x, "key").to_string()).collect()
    }

    /// 手を入れる所のボタン（琥珀）。朱の主のボタンは、その画面で次にすること 1 つだけに使う。
    fn warn_btn(id: impl Into<gpui::ElementId>, label: impl IntoElement) -> gpui::Stateful<Div> {
        btn_small(id, label).border_color(rgb(pal::WARN_LINE)).bg(rgb(pal::PANEL)).text_color(rgb(pal::WARN)).font_weight(FontWeight::BOLD)
    }

    /// 「3 台を更新させる…」（更新させられる PC が無ければ出さない）。
    pub(super) fn update_all(&self, right: bool, window: &Window, cx: &mut Context<Self>) -> Option<Div> {
        let keys = self.updatable();
        if keys.is_empty() {
            return None;
        }
        let label = div()
            .flex()
            .items_center()
            .gap(u(5.))
            .child(icon(Ic::RotateCw, 13.0, pal::WARN))
            .child(format!("{} 台を更新させる…", keys.len()));
        let b = Self::warn_btn("updateAll", label).tooltip(tip("相手の画面に知らせてから、配る版で開き直させます"));
        Some(self.asking(Ask::Update(keys, true), b, right, window, cx))
    }

    /// 要更新のうち、いまは指示できない PC（わけと、PC の名前）。
    pub(super) fn left_out(&self) -> Vec<(&'static str, Vec<String>)> {
        let pcs = self.pcs();
        let of = |why, v: Ver| (why, pcs.iter().filter(|x| self.ver_of(x) == v).map(|x| text(x, "pc").to_string()).collect::<Vec<_>>());
        [of("更新待ち", Ver::Waiting), of(BANNED, Ver::Banned)].into_iter().filter(|x| !x.1.is_empty()).collect()
    }

    // ------------------------------------------------------------ 指示

    pub(super) fn order(&mut self, order: Order, keys: Vec<String>, reason: String, said: String, cx: &mut Context<Self>) {
        ask(
            cx,
            move |b| b.fleet_order(order, &keys, &reason),
            move |me, r, cx| {
                match r {
                    Err(e) => me.say(e, true, cx),
                    Ok(v) => match items(&v, "skipped").first() {
                        None => me.say(said, false, cx),
                        Some(s) => me.say(format!("{} 台は見送りました（{}）", items(&v, "skipped").len(), text(s, "why")), true, cx),
                    },
                }
                me.load_fleet(cx);
            },
        );
    }

    pub(super) fn forget(&mut self, key: String, cx: &mut Context<Self>) {
        let said = format!("{} の記録を消しました", self.pc_name(&key));
        ask(
            cx,
            move |b| b.fleet_forget(&key),
            move |me, r, cx| {
                me.say(r.as_ref().map_or_else(Clone::clone, |()| said), r.is_err(), cx);
                me.load_fleet(cx);
            },
        );
    }

    pub(super) fn keep(&mut self, days: i64, cx: &mut Context<Self>) {
        ask(
            cx,
            move |b| b.fleet_keep(days),
            |me, r, cx| {
                me.say(
                    r.as_ref().map_or_else(Clone::clone, |n| format!("残す期間を変えました（古い記録 {n} 件を消しました）")),
                    r.is_err(),
                    cx,
                );
                me.load_sessions(cx);
            },
        );
    }

    pub(super) fn load_sessions(&mut self, cx: &mut Context<Self>) {
        let (key, limit) = (self.history.clone().flatten(), self.limit);
        ask(
            cx,
            move |b| b.fleet_sessions(key.as_deref(), limit),
            |me, r, cx| {
                match r {
                    Ok(v) => me.sessions = Some(v),
                    Err(e) => me.problems[0] = Some(e),
                }
                cx.notify();
            },
        );
    }

    /// 使用の履歴を開く（key: その PC だけ）・閉じる（None）。
    pub(super) fn open_history(&mut self, history: Option<Option<String>>, cx: &mut Context<Self>) {
        (self.history, self.sessions, self.limit) = (history, None, PAGE);
        if self.history.is_some() {
            self.load_sessions(cx);
        }
        cx.notify();
    }

    // ------------------------------------------------------------ 確かめの小窓の中身

    pub(super) fn ban_card(&self, key: &str) -> Card {
        let x = self.find_pc(key);
        Card {
            title: format!("{}／{} を使用禁止にしますか", text(&x, "pc"), text(&x, "login")),
            body: vec![div()
                .child("許可に戻すまで、この PC とログインID の組では PonStamp を使えません。登録した印・保存した画像は消えません。相手の画面には、あなたの名前と理由が出ます。")
                .into_any_element()],
            reason: true,
            go: "使用禁止にする".into(),
            danger: true,
        }
    }

    pub(super) fn update_card(&self, keys: &[String], all: bool) -> Card {
        let list: Vec<Value> = keys.iter().map(|k| self.find_pc(k)).collect();
        let (on, off): (Vec<&Value>, Vec<&Value>) = list.iter().partition(|x| x["online"] == true);
        let names = |l: &[&Value]| l.iter().map(|x| text(x, "pc").to_string()).collect::<Vec<_>>().join("・");
        let part = |t: String, who: String, note: &'static str| {
            div()
                .flex()
                .gap(u(10.))
                .child(div().flex_none().w(u(112.)).font_weight(FontWeight::BOLD).child(t))
                .child(div().flex().flex_col().flex_1().min_w_0().child(who).when(!note.is_empty(), |d| d.child(hint(note))))
                .into_any_element()
        };
        let mut body = vec![];
        if !on.is_empty() {
            body.push(part(
                format!("起動中 {} 台", on.len()),
                names(&on),
                "相手の画面に知らせ、5 分後に開き直します（相手は 1 回だけ 5 分延ばせます）。保存していない撮った画像は、開き直す前に保存します。",
            ));
        }
        if !off.is_empty() {
            body.push(part(format!("閉じている {} 台", off.len()), names(&off), "次に開いたときに更新します。"));
        }
        if all {
            for (why, names) in self.left_out() {
                let note = if why == BANNED {
                    "許可に戻すまで、更新させられません。"
                } else {
                    "もう指示してあります。"
                };
                body.push(part(format!("{why} {} 台", names.len()), names.join("・"), note));
            }
        }
        if let Some(v) = self.pending() {
            body.push(part("未配布".into(), ver_text(&v), "先にこの版を配ると、更新は 1 回で済みます。"));
        }
        let what = if keys.len() == 1 {
            list.first().map(|x| format!("{} ", text(x, "pc"))).unwrap_or_default()
        } else {
            format!("{} 台", keys.len())
        };
        Card {
            title: format!("{what}を {} へ更新させますか", ver_text(&self.latest())),
            body,
            reason: true,
            go: format!("{what}を更新させる"),
            danger: false,
        }
    }

    pub(super) fn forget_card(&self, key: &str) -> Card {
        let x = self.find_pc(key);
        Card {
            title: format!("{} の記録を消しますか", text(&x, "pc")),
            body: vec![div()
                .child(format!(
                    "使わなくなった PC を一覧から外します。使用の履歴（起動 {} 回）も消え、元に戻せません。この PC でまた開くと、新しく記録が始まります。",
                    x["sessions"].as_i64().unwrap_or(0)
                ))
                .into_any_element()],
            reason: false,
            go: "記録を消す".into(),
            danger: true,
        }
    }

    pub(super) fn keep_card(&self, days: i64) -> Card {
        let name = KEEPS.iter().find(|k| k.1 == days).map_or("", |k| k.0);
        Card {
            title: format!("履歴を残す期間を {name} にしますか"),
            body: vec![div().child(format!("{name}より前の使用の履歴を、いま消します。消した記録は元に戻せません。")).into_any_element()],
            reason: false,
            go: "変えて、古い記録を消す".into(),
            danger: true,
        }
    }

    // ------------------------------------------------------------ PC ごとの状況

    pub(super) fn fleet_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if self.fleet.is_none() {
            let p = self.problems[0].clone();
            return self.blank(p.as_ref(), cx);
        }
        let view = |id: &'static str, name: &'static str, ic: Ic, on: bool| {
            let tone = if on { pal::ACCENT } else { pal::MUTED };
            seg_btn(id, div().flex().items_center().gap(u(6.)).child(icon(ic, 14.0, tone)).child(name), on)
        };
        let hist = self.history.is_some();
        let views = div().flex().flex_none().child(
            seg()
                .child(
                    view("viewPcs", "PC ごとの状況", Ic::Monitor, !hist)
                        .on_click(cx.listener(|this, _, _, cx| this.open_history(None, cx))),
                )
                .child(
                    view("viewHistory", "使用の履歴", Ic::Clock, hist)
                        .on_click(cx.listener(|this, _, _, cx| this.open_history(Some(None), cx))),
                ),
        );
        let body = if hist { self.history_view(window, cx) } else { self.pcs_view(window, cx) };
        div().flex().flex_col().flex_1().min_h_0().gap(u(12.)).child(views).child(body).into_any_element()
    }

    /// 数の札（押すと、その PC だけにする）。
    fn count_card(&self, f: Filter, name: &'static str, extra: Option<AnyElement>, cx: &mut Context<Self>) -> Div {
        let n = self.pcs().iter().filter(|x| f.fits(x)).count();
        let on = self.filter == f;
        let warn = f == Filter::Outdated && n > 0;
        let (line, ground) = match (on, warn) {
            (true, _) => (pal::FOCUS, pal::FOCUS_SOFT),
            (_, true) => (pal::WARN_LINE, pal::WARN_SOFT),
            _ => (pal::LINE, pal::PANEL),
        };
        let press = div()
            .id(name)
            .flex()
            .flex_col()
            .flex_1()
            .px(u(14.))
            .py(u(8.))
            .cursor_pointer()
            .tooltip(tip(if f == Filter::All { "すべての PC を出す".into() } else { format!("「{name}」の PC だけを出す") }))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.filter = if this.filter == f { Filter::All } else { f };
                cx.notify();
            }))
            .child(hint(name))
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .gap(u(3.))
                    .child(
                        div()
                            .text_size(u(22.))
                            .font_weight(FontWeight::BOLD)
                            .when(warn, |d| d.text_color(rgb(pal::WARN)))
                            .child(n.to_string()),
                    )
                    .child(hint("台")),
            );
        div()
            .flex()
            .items_center()
            .min_w(u(112.))
            .rounded(u(9.))
            .border_1()
            .border_color(rgb(line))
            .bg(rgb(ground))
            .child(press)
            .children(extra.map(|e| div().pr(u(14.)).child(e)))
    }

    fn compare(&self, col: usize, a: &Value, b: &Value) -> Ordering {
        let s = |k: &str| text(a, k).cmp(text(b, k));
        let n = |k: &str| a[k].as_i64().unwrap_or(0).cmp(&b[k].as_i64().unwrap_or(0));
        let role = |x: &Value| Role::of(text(x, "role"));
        match col {
            0 => s("pc"),
            1 => s("login"),
            2 => role(b).cmp(&role(a)),
            3 => b["order"]["ban"].is_object().cmp(&a["order"]["ban"].is_object()),
            4 => (a["online"] == true).cmp(&(b["online"] == true)).then(s("lastAt")),
            // 同じ版の中は、手を打てる順（更新させられる → 待っている → 禁止）
            VERSION => parse_version(text(a, "version")).cmp(&parse_version(text(b, "version"))).then(self.ver_of(a).cmp(&self.ver_of(b))),
            6 => n("sessions"),
            _ => n("totalSec"),
        }
    }

    fn pcs_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let (c, up) = self.sort;
        let mut list: Vec<Value> = self.pcs().into_iter().filter(|x| self.filter.fits(x)).collect();
        list.sort_by(|a, b| {
            let o = self.compare(c, a, b);
            let by_name = || (b["online"] == true).cmp(&(a["online"] == true)).then(self.compare(0, a, b)).then(self.compare(1, a, b));
            if up { o } else { o.reverse() }.then_with(by_name)
        });
        let fleet = self.fleet.as_ref().expect("読み終えている");
        let set = fleet["distributed"] == true;
        let update_all = self.update_all(false, window, cx).map(|b| {
            // 要更新の台数と、押して更新させる台数の差を、その場で言う
            let rest = self.left_out().iter().map(|(why, names)| format!("{why} {}", names.len())).collect::<Vec<_>>().join("・");
            div()
                .flex()
                .items_center()
                .gap(u(10.))
                .child(b)
                .when(!rest.is_empty() && !self.narrow, |d| d.child(hint(format!("ほかは {rest}"))))
                .into_any_element()
        });
        let cards = div()
            .flex()
            .flex_none()
            .gap(u(10.))
            .child(self.count_card(Filter::All, "すべて", None, cx))
            .child(self.count_card(Filter::Online, "起動中", None, cx))
            .child(self.count_card(Filter::Banned, BANNED, None, cx))
            .child(self.count_card(Filter::Outdated, "要更新", update_all, cx))
            .child(div().flex_1())
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_end()
                    .justify_center()
                    .child(hint(if set { "配っている版" } else { "いちばん新しい版（配る版は未決定）" }))
                    .child(div().text_size(u(22.)).font_weight(FontWeight::BOLD).child(self.latest())),
            );
        let last = COLS.len() - 1;
        let narrow = self.narrow;
        let head = COLS
            .iter()
            .enumerate()
            .map(|(i, col)| {
                if i == last {
                    return col.cell().into_any_element();
                }
                col.sortable((c == i).then_some(up))
                    .when(narrow && AMOUNT.contains(&i), |d| d.hidden())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        // 使った日・回数・時間は、多い方・新しい方から
                        this.sort = if this.sort.0 == i { (i, !this.sort.1) } else { (i, !matches!(i, 4 | 6 | 7)) };
                        cx.notify();
                    }))
                    .into_any_element()
            })
            .collect();
        let empty = if self.filter == Filter::All {
            "まだ記録がありません（各 PC が新しい版になると、ここに出ます）"
        } else {
            "当てはまる PC はありません"
        };
        let n = list.len();
        let scroll = self.lists[0].clone();
        let rows = table::rows("pcs", n, empty.into(), &scroll, cx, move |this, i, window, cx| this.pc_row(&list[i], window, cx));
        div().flex().flex_col().flex_1().min_h_0().gap(u(12.)).child(cards).child(table::frame(table::head(head), rows)).into_any_element()
    }

    fn pc_row(&self, x: &Value, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let key = text(x, "key").to_string();
        let mine = self.fleet.as_ref().is_some_and(|f| text(f, "key") == key);
        let banned = x["order"]["ban"].is_object();
        let online = x["online"] == true;
        let c = |i: usize| COLS[i].cell_if(!self.narrow || !AMOUNT.contains(&i));
        let (runs, spent) = (format!("{} 回", x["sessions"].as_i64().unwrap_or(0)), span(x["totalSec"].as_i64().unwrap_or(0)));
        let k = key.clone();
        let hist = Self::link(SharedString::from(format!("hist-{key}")), "履歴")
            .tooltip(tip("この PC の使用の履歴を見る"))
            .on_click(cx.listener(move |this, _, _, cx| this.open_history(Some(Some(k.clone())), cx)));
        let gone = (!online && !banned && !mine && self.can_manage()).then(|| {
            let b = Self::link(SharedString::from(format!("forget-{key}")), "記録を消す").text_color(rgb(pal::MUTED));
            self.asking(Ask::Forget(key.clone()), b, true, window, cx)
        });
        let tone = if banned {
            pal::ACCENT_SOFT
        } else if mine {
            pal::FOCUS_SOFT
        } else {
            pal::PANEL
        };
        table::row(SharedString::from(format!("pc-{key}")), tone)
            .child(
                c(0).font_weight(FontWeight::BOLD)
                    .child(text(x, "pc").to_string())
                    .when(mine, |d| d.child(chip("あなた", (pal::FOCUS, pal::PANEL)))),
            )
            .child(c(1).child(text(x, "login").to_string()))
            .child(c(2).child(role_chip(text(x, "role"))))
            .child(c(3).child(self.allow_cell(x, mine, window, cx)))
            .child(c(4).child(div().id(SharedString::from(format!("last-{key}"))).tooltip(tip(format!("起動 {runs}・合計 {spent}"))).map(
                |d| {
                    if online {
                        d.child(chip("● 起動中", (pal::GOOD, pal::GOOD_SOFT)))
                    } else {
                        d.child(ago(text(x, "lastAt")))
                    }
                },
            )))
            .child(
                c(VERSION)
                    .child(div().flex_none().w(u(46.)).font_weight(FontWeight::BOLD).child(text(x, "version").to_string()))
                    .child(self.ver_cell(x, window, cx)),
            )
            .child(c(6).child(runs))
            .child(c(7).child(spent))
            .child(c(8).gap(u(0.)).child(hist).children(gone))
            .into_any_element()
    }

    /// 使用の許可のつまみ（許可 → 確かめの小窓・禁止 → すぐ許可に戻す）。
    fn allow_cell(&self, x: &Value, mine: bool, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let dev = x["counted"] != true;
        if mine || dev {
            let why = if mine {
                "自分の PC は使用禁止にできません"
            } else {
                "開発者は使用禁止にできません（全員が締め出されるのを防ぐため）"
            };
            return div().id("always").text_color(rgb(pal::MUTED)).tooltip(tip(why)).child("いつも許可").into_any_element();
        }
        let (key, can) = (text(x, "key").to_string(), self.can_order());
        let ban = &x["order"]["ban"];
        let id = SharedString::from(format!("allow-{key}"));
        let knob = switch_in(id, !ban.is_object(), can, (pal::GOOD, pal::ACCENT));
        let word = |t: &'static str, tone| div().font_weight(FontWeight::BOLD).text_color(rgb(tone)).child(t);
        if ban.is_object() {
            let said = format!("{} の使用を許可に戻しました", text(x, "pc"));
            let knob = knob.tooltip(tip(format!("{}。押すと許可に戻します", stamp(ban)))).when(can, |d| {
                d.on_click(cx.listener(move |this, _, _, cx| this.order(Order::Allow, vec![key.clone()], String::new(), said.clone(), cx)))
            });
            return div().flex().items_center().gap(u(6.)).child(knob).child(word("禁止", pal::ACCENT)).into_any_element();
        }
        let knob = if can {
            self.asking(Ask::Ban(key), knob.tooltip(tip("押すと、この PC を使用禁止にする確かめが出ます")), false, window, cx)
        } else {
            div().child(knob.tooltip(tip("使用禁止にできるのは、管理者だけです")))
        };
        div().flex().items_center().gap(u(6.)).child(knob).child(word("許可", pal::MUTED)).into_any_element()
    }

    fn ver_cell(&self, x: &Value, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let key = text(x, "key").to_string();
        let word = |t: &'static str, tone: u32, why: String| {
            let id = SharedString::from(format!("ver-{key}"));
            div().id(id).font_weight(FontWeight::BOLD).text_color(rgb(tone)).tooltip(tip(why)).child(t).into_any_element()
        };
        match self.ver_of(x) {
            Ver::Latest => word("✓ 最新", pal::MUTED, "いま配っている版です".into()),
            Ver::Skip => word("対象外", pal::MUTED, "開発者は試しの版を使うので、数えません".into()),
            Ver::Banned => word(BANNED, pal::MUTED, "許可に戻してから、更新させられます".into()),
            Ver::Old => word("要更新", pal::WARN, "配る版と管理者が決まると、ここから更新させられます".into()),
            Ver::Waiting => {
                let said = format!("{} の更新の指示を取り消しました", text(x, "pc"));
                let k = key.clone();
                let undo = Self::link(SharedString::from(format!("cancel-{key}")), "取り消す").on_click(
                    cx.listener(move |this, _, _, cx| this.order(Order::Cancel, vec![k.clone()], String::new(), said.clone(), cx)),
                );
                let id = SharedString::from(format!("wait-{key}"));
                let wait = chip("更新待ち", (pal::FOCUS, pal::FOCUS_SOFT)).id(id).tooltip(tip(stamp(&x["order"]["update"])));
                div().flex().items_center().child(wait).child(undo).into_any_element()
            }
            Ver::Go => {
                let label = div().flex().items_center().gap(u(4.)).child(icon(Ic::RotateCw, 12.0, pal::WARN)).child("更新させる");
                let b = Self::warn_btn(SharedString::from(format!("update-{key}")), label).px(u(8.)).py(u(3.)).text_size(u(fs::XS));
                self.asking(Ask::Update(vec![key], false), b, false, window, cx).into_any_element()
            }
        }
    }

    // ------------------------------------------------------------ 使用の履歴

    fn history_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let only = self.history.clone().flatten();
        let Some(s) = &self.sessions else { return self.blank(self.problems[0].as_ref(), cx) };
        let (list, more, days) = (items(s, "items"), s["more"] == true, s["historyDays"].as_i64().unwrap_or(0));
        let top = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(u(10.))
            .h(u(32.))
            .text_size(u(fs::SM))
            .child(match &only {
                Some(k) => {
                    let x = self.find_pc(k);
                    div()
                        .flex()
                        .items_center()
                        .gap(u(8.))
                        .child(div().font_weight(FontWeight::BOLD).child(format!("{}／{} の履歴", text(&x, "pc"), text(&x, "login"))))
                        .child(
                            btn_small("histAll", "すべての PC に戻す")
                                .on_click(cx.listener(|this, _, _, cx| this.open_history(Some(None), cx))),
                        )
                }
                None => div().child(hint("起動ごとの記録です。新しい順に並びます。")),
            })
            .child(div().flex_1())
            .child(hint("記録を残す期間"))
            .child(seg().children(KEEPS.map(|(name, d)| {
                let b = seg_btn(name, name, d == days).h(u(26.)).text_size(u(fs::SM));
                if d == days || !self.can_manage() {
                    b.into_any_element()
                } else {
                    self.asking(Ask::Keep(d), b, true, window, cx).into_any_element()
                }
            })));
        let n = list.len() + usize::from(more);
        let scroll = self.lists[1].clone();
        let rows = table::rows("sessions", n, "使用の履歴はまだありません".into(), &scroll, cx, move |_, i, _, cx| {
            let Some(s) = list.get(i) else {
                return table::row("more", pal::PANEL)
                    .justify_center()
                    .child(Self::link("moreHistory", "もっと前を見る").on_click(cx.listener(|this, _, _, cx| {
                        this.limit += PAGE;
                        this.load_sessions(cx);
                    })))
                    .into_any_element();
            };
            let (start, end) = (when(text(s, "start")), when(text(s, "end")));
            let day = |t: &str| t.chars().take(10).collect::<String>();
            let clock = |t: &str| t.chars().skip(11).collect::<String>();
            let same = i > 0 && day(&when(text(&list[i - 1], "start"))) == day(&start);
            let (live, from) = (s["live"] == true, text(s, "from").to_string());
            let c = |i: usize| HISTORY[i].cell();
            table::row(SharedString::from(format!("s-{i}")), pal::PANEL)
                .child(
                    c(0).when(same, |d| d.text_color(rgb(pal::MUTED))).when(!same, |d| d.font_weight(FontWeight::BOLD)).child(day(&start)),
                )
                .child(c(1).child(clock(&start)))
                .child(c(2).child(if live {
                    chip("● 起動中", (pal::GOOD, pal::GOOD_SOFT)).into_any_element()
                } else {
                    clock(&end).into_any_element()
                }))
                .child(c(3).child(span(s["sec"].as_i64().unwrap_or(0))))
                .child(c(4).child(div().font_weight(FontWeight::BOLD).child(text(s, "pc").to_string())).child(text(s, "login").to_string()))
                .child(c(5).child(role_chip(text(s, "role"))))
                .child(
                    c(6).child(div().font_weight(FontWeight::BOLD).child(text(s, "version").to_string()))
                        .when(!from.is_empty(), |d| d.child(chip(format!("{from} から更新"), (pal::FOCUS, pal::FOCUS_SOFT)))),
                )
                .into_any_element()
        });
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .gap(u(12.))
            .child(top)
            .child(table::frame(table::plain_head(&HISTORY), rows))
            .into_any_element()
    }

    /// この版を使っている PC。
    pub(super) fn using(&self, ver: &str) -> Vec<Value> {
        self.pcs().into_iter().filter(|x| text(x, "version") == ver).collect()
    }

    /// 記録の置き場（どこに書いているかを、だれでも確かめられるように）。
    pub(super) fn where_line(path: &str) -> Div {
        div()
            .flex()
            .flex_none()
            .gap(u(6.))
            .child(hint("記録の置き場"))
            .child(div().font_family(mono_font()).text_size(u(fs::XS)).text_color(rgb(pal::MUTED)).child(path.to_string()))
    }

    /// 要更新の PC だけの一覧を開く（配布の面から）。
    pub(super) fn show_outdated(&mut self, cx: &mut Context<Self>) {
        (self.filter, self.history) = (Filter::Outdated, None);
        self.show(Tab::Fleet, cx);
    }

    /// 場面（撮影の道具）: 確かめの小窓（all: まとめて更新・でなければ使用の禁止）。
    pub fn scene_ask(&mut self, all: bool, window: &mut Window, cx: &mut Context<Self>) {
        let keys = self.updatable();
        let one = keys.first().cloned().unwrap_or_default();
        self.open_ask(if all { Ask::Update(keys, true) } else { Ask::Ban(one) }, window, cx);
    }

    /// 場面: 使用の履歴。
    pub fn scene_history(&mut self, cx: &mut Context<Self>) {
        self.open_history(Some(None), cx);
    }
}
