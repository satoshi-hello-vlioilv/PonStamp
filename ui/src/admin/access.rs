//! アクセス権限: だれが（ログインID・PC名）どの権限区分か。左が表、右が選んだ行を直す欄。

use super::{items, put, text, AdminView, Ask, Card};
use crate::api::{api, ask};
use crate::icons::{icon, Ic};
use crate::table::{self, col, Col};
use crate::theme::{fs, pal, u};
use crate::widgets::{btn_primary_small, btn_small, chip, hint, role_chip, switch_in, tip};
use gpui::prelude::*;
use gpui::{div, rgb, AnyElement, Context, Div, FontWeight, SharedString, Window};
use gpui_component::input::Input;
use gpui_component::scroll::ScrollableElement;
use ps_core::access::{Grant, Role, Row};
use serde_json::{json, Value};

const COLS: [Col; 6] = [
    col("ログインID", 140.0, 1.4),
    col("PC名", 130.0, 1.2),
    col("権限区分", 124.0, 0.4),
    col("有効", 78.0, 0.2),
    col("備考", 150.0, 2.0),
    col("", 40.0, 0.0),
];
/// 新しい行の欄に出す、まだ登録していない人の数。
const KNOWN: usize = 6;

impl AdminView {
    fn rows(&self) -> Vec<Row> {
        self.access.as_ref().map(|a| items(a, "rows")).unwrap_or_default().iter().filter_map(Row::from_value).collect()
    }

    /// 自分の権限（窓の答え）。
    fn my_grant(&self) -> Grant {
        let me = self.access.as_ref().map_or(&Value::Null, |a| &a["me"]);
        Grant {
            role: Role::of(text(me, "role")).unwrap_or(Role::User),
            row: me["row"].as_str().map(str::to_string),
            managed: me["managed"] == true,
        }
    }

    /// 直す欄に行を入れる（id が空なら新しい行）。
    pub(super) fn edit_row(&mut self, row: Row, window: &mut Window, cx: &mut Context<Self>) {
        for (input, v) in [(&self.login, &row.login), (&self.pc, &row.pc), (&self.note, &row.note)] {
            put(input, v, window, cx);
        }
        self.edit = Some(row);
        cx.notify();
    }

    /// 新しい行（決めていない欄は、いちばん多い使い方の一般ユーザー・有効）。
    pub(super) fn new_row() -> Row {
        Row { id: String::new(), rev: 0, login: String::new(), pc: String::new(), role: Role::User, on: true, note: String::new() }
    }

    fn save_row(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(row) = &self.edit else { return };
        let read = |i: &gpui::Entity<gpui_component::input::InputState>| i.read(cx).value().trim().to_string();
        let row = Row { login: read(&self.login), pc: read(&self.pc), note: read(&self.note), ..row.clone() };
        let (backend, new) = (api(cx).0, row.id.is_empty());
        let work = cx.background_executor().spawn(async move { backend.access_change(row.to_value(), false) });
        cx.spawn_in(window, async move |this, cx| {
            let r = work.await;
            this.update_in(cx, |me, window, cx| match r {
                Err(e) => me.say(e, true, cx),
                Ok(v) => match Row::from_value(&v["conflict"]) {
                    Some(now) => {
                        me.edit_row(now, window, cx);
                        me.load_access(cx);
                        me.say("ほかの人が先に直していました。いまの内容に入れ替えたので、確かめてからもう一度保存してください", true, cx);
                    }
                    None => {
                        me.access = Some(v);
                        me.edit = None;
                        me.say(if new { "登録しました" } else { "直しました" }, false, cx);
                        me.load_fleet(cx);
                    }
                },
            })
            .ok();
        })
        .detach();
    }

    /// 自分を最初の管理者にする。
    pub(super) fn register_me(&mut self, cx: &mut Context<Self>) {
        let me = self.access.as_ref().map(|a| text(&a["me"], "login").to_string()).unwrap_or_default();
        let row = Row { login: me, role: Role::Developer, note: "最初の管理者".into(), ..Self::new_row() };
        self.change(row.to_value(), false, "あなたを開発者として登録しました", cx);
    }

    pub(super) fn remove_row(&mut self, id: &str, cx: &mut Context<Self>) {
        if let Some(row) = self.rows().into_iter().find(|r| r.id == id) {
            self.edit = None;
            self.change(row.to_value(), true, "消しました", cx);
        }
    }

    fn change(&mut self, row: Value, remove: bool, said: &'static str, cx: &mut Context<Self>) {
        ask(
            cx,
            move |b| b.access_change(row, remove),
            move |me, r, cx| {
                match r {
                    Err(e) => me.say(e, true, cx),
                    Ok(v) if v["conflict"].is_object() => me.say("ほかの人が先に直していました。表を読み直しました", true, cx),
                    Ok(_) => me.say(said, false, cx),
                }
                me.load_access(cx);
                me.load_fleet(cx);
            },
        );
    }

    pub(super) fn row_card(&self, id: &str) -> Card {
        let row = self.rows().into_iter().find(|r| r.id == id).unwrap_or_else(Self::new_row);
        let who = [row.login.as_str(), row.pc.as_str()].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join("／");
        Card {
            title: format!("「{who}」の行を消しますか"),
            body: vec![div()
                .child("消すと、この人は一般ユーザーになります。しばらく使わないだけなら、「有効」を切っても同じです。")
                .into_any_element()],
            reason: false,
            go: "消す".into(),
            danger: true,
        }
    }

    pub(super) fn access_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if self.access.is_none() {
            let p = self.problems[1].clone();
            return self.blank(p.as_ref(), cx);
        }
        let q = self.query.read(cx).value().trim().to_lowercase();
        let all = self.rows();
        let total = all.len();
        let list: Vec<Row> = all
            .into_iter()
            .filter(|r| [&r.login, &r.pc, &r.note].iter().any(|v| v.to_lowercase().contains(&q)) || r.role.label().contains(&q))
            .collect();
        let can = self.can_manage();
        let top = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(u(10.))
            .child(div().w(u(320.)).child(Input::new(&self.query).cleanable(true)))
            .child(hint(if q.is_empty() { format!("{total} 件") } else { format!("{total} 件のうち {} 件", list.len()) }))
            .child(hint("登録の無い人は、一般ユーザーです"))
            .child(div().flex_1())
            .when(can, |d| {
                d.child(
                    btn_primary_small("newRow", "＋ 人・PC を登録")
                        .on_click(cx.listener(|this, _, window, cx| this.edit_row(Self::new_row(), window, cx))),
                )
            });
        let n = list.len();
        let scroll = self.lists[2].clone();
        let empty = if total == 0 { "まだ登録がありません" } else { "当てはまる行はありません" };
        let rows = table::rows("access", n, empty.into(), &scroll, cx, move |this, i, _, cx| this.access_row(&list[i], cx));
        let head = table::head(COLS.iter().enumerate().map(|(i, c)| c.cell_if(self.shows(i)).child(c.title).into_any_element()).collect());
        let side = self.edit.clone().map(|row| self.edit_panel(&row, window, cx));
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .gap(u(12.))
            .child(top)
            .child(div().flex().flex_1().min_h_0().gap(u(12.)).child(table::frame(head, rows).min_w_0()).children(side))
            .into_any_element()
    }

    /// 列を出すか（狭くて直す欄を開いているときは、欄で見られる「有効」「備考」を外す）。
    fn shows(&self, i: usize) -> bool {
        !(self.narrow && self.edit.is_some() && matches!(i, 3 | 4))
    }

    fn access_row(&self, r: &Row, cx: &mut Context<Self>) -> AnyElement {
        let on = self.edit.as_ref().is_some_and(|e| e.id == r.id);
        let mine = self.my_grant().row.as_ref() == Some(&r.id);
        let c = |i: usize| COLS[i].cell_if(self.shows(i));
        let any = |v: &str, none: &'static str| {
            if v.is_empty() {
                div().text_color(rgb(pal::MUTED)).child(none)
            } else {
                div().font_weight(FontWeight::BOLD).child(v.to_string())
            }
        };
        let row = r.clone();
        table::row(SharedString::from(format!("row-{}", r.id)), if on { pal::FOCUS_SOFT } else { pal::PANEL })
            .cursor_pointer()
            .hover(|s| s.bg(rgb(pal::FOCUS_SOFT)))
            .on_click(cx.listener(move |this, _, window, cx| this.edit_row(row.clone(), window, cx)))
            .child(c(0).child(any(&r.login, "（だれでも）")).when(mine, |d| d.child(chip("あなた", (pal::FOCUS, pal::FOCUS_SOFT)))))
            .child(c(1).child(any(&r.pc, "（どの PC でも）")))
            .child(c(2).child(role_chip(r.role.label())))
            .child(c(3).child(if r.on { chip("有効", (pal::GOOD, pal::GOOD_SOFT)) } else { chip("無効", (pal::MUTED, pal::CHIP)) }))
            .child(c(4).child(div().truncate().child(r.note.clone())))
            .child(c(5).justify_end().child(icon(Ic::ChevronRight, 16.0, if on { pal::FOCUS } else { pal::MUTED })))
            .into_any_element()
    }

    /// まだ登録していない人（利用状況から）。押すと欄に入る。
    fn unknown_people(&self) -> Vec<(String, String)> {
        let rows = self.rows();
        let known = |v: &str, of: fn(&Row) -> &str| rows.iter().any(|r| of(r).eq_ignore_ascii_case(v));
        self.fleet
            .as_ref()
            .map(|f| items(f, "items"))
            .unwrap_or_default()
            .iter()
            .map(|x| (text(x, "login").to_string(), text(x, "pc").to_string()))
            .filter(|(l, p)| !l.is_empty() && !known(l, |r| &r.login) && !known(p, |r| &r.pc))
            .take(KNOWN)
            .collect()
    }

    /// 選んだ行を直す欄。
    fn edit_panel(&self, row: &Row, window: &Window, cx: &mut Context<Self>) -> Div {
        let (me, new) = (self.my_grant(), row.id.is_empty());
        let before = self.rows().into_iter().find(|r| r.id == row.id).map(|r| r.role);
        let mine = me.row.is_some() && me.row.as_ref() == Some(&row.id);
        let above = before.is_some_and(|b| me.managed && !me.may_grant(b) && !mine);
        let can = me.can_manage() && !above;
        let field = |name: &'static str, body: AnyElement| div().flex().flex_col().gap(u(4.)).child(hint(name)).child(body);
        let input = |i: &gpui::Entity<gpui_component::input::InputState>| Input::new(i).disabled(!can).into_any_element();
        let roles = Role::ALL.map(|r| {
            // 自分の区分は自分では変えられない。人に与えられるのは、自分より下だけ
            let ok = can && if mine { r == row.role } else { me.may_grant(r) };
            let on = row.role == r;
            div()
                .id(r.label())
                .flex()
                .items_center()
                .gap(u(8.))
                .px(u(10.))
                .py(u(7.))
                .rounded(u(8.))
                .border_1()
                .border_color(rgb(if on { pal::FOCUS } else { pal::LINE }))
                .when(on, |d| d.bg(rgb(pal::FOCUS_SOFT)))
                .when(!ok && !on, |d| d.opacity(0.45))
                .when(ok, |d| {
                    d.cursor_pointer().on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(e) = &mut this.edit {
                            e.role = r;
                        }
                        cx.notify();
                    }))
                })
                .child(div().flex().flex_none().w(u(104.)).child(role_chip(r.label())))
                .child(div().flex_1().min_w_0().text_size(u(fs::XS)).child(r.about()))
        });
        let people = if new { self.unknown_people() } else { vec![] };
        let picks = (!people.is_empty()).then(|| {
            div().flex().flex_col().gap(u(4.)).child(hint("使っている人から選ぶ")).child(div().flex().flex_wrap().gap(u(6.)).children(
                people.into_iter().map(|(login, pc)| {
                    btn_small(SharedString::from(format!("who-{pc}-{login}")), login.clone())
                        .tooltip(tip(format!("{pc} で使っている人")))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            put(&this.login, &login, window, cx);
                            cx.notify();
                        }))
                }),
            ))
        });
        let on = row.on;
        let knob = switch_in("rowOn", on, can && !mine, (pal::GOOD, pal::CHIP_LINE)).when(can && !mine, |d| {
            d.on_click(cx.listener(|this, _, _, cx| {
                if let Some(e) = &mut this.edit {
                    e.on = !e.on;
                }
                cx.notify();
            }))
        });
        let title = if new {
            "人・PC を登録".to_string()
        } else {
            format!("「{}」を直す", if row.login.is_empty() { &row.pc } else { &row.login })
        };
        let rule = if mine {
            Some("自分の権限区分は、自分では変えられません。ほかの管理者に頼んでください。")
        } else if above {
            Some("自分と同じか上の区分の行は、直せません。")
        } else {
            None
        };
        let remove = (!new && can && !mine).then(|| {
            let b = btn_small("rowRemove", "消す").text_color(rgb(pal::ACCENT));
            self.asking(Ask::Row(row.id.clone()), b, false, window, cx)
        });
        super::panel()
            .w(u(372.))
            .flex_none()
            .min_h_0()
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .px(u(16.))
                    .h(u(44.))
                    .border_b_1()
                    .border_color(rgb(pal::LINE))
                    .font_weight(FontWeight::BOLD)
                    .child(div().flex_1().truncate().child(title))
                    .child(crate::widgets::close_x("rowClose").on_click(cx.listener(|this, _, _, cx| {
                        this.edit = None;
                        cx.notify();
                    }))),
            )
            .child(
                div().flex_1().min_h_0().flex().flex_col().child(
                    div()
                        .id("rowForm")
                        .flex()
                        .flex_col()
                        .size_full()
                        .gap(u(12.))
                        .p(u(16.))
                        .overflow_y_scrollbar()
                        .children(rule.map(|t| {
                            div()
                                .flex()
                                .gap(u(6.))
                                .text_size(u(fs::XS))
                                .text_color(rgb(pal::WARN))
                                .child(icon(Ic::Info, 14.0, pal::WARN))
                                .child(div().flex_1().child(t))
                        }))
                        .children(picks)
                        .child(
                            div()
                                .flex()
                                .gap(u(10.))
                                .child(field("ログインID（空＝だれでも）", input(&self.login)).flex_1().min_w_0())
                                .child(field("PC名（空＝どの PC でも）", input(&self.pc)).flex_1().min_w_0()),
                        )
                        .child(field("権限区分", div().flex().flex_col().gap(u(6.)).children(roles).into_any_element()))
                        .child(div().flex().items_center().gap(u(8.)).text_size(u(fs::SM)).child(knob).child(if on {
                            "有効"
                        } else {
                            "無効（この行を当てない＝一般ユーザー）"
                        }))
                        .child(field("備考", input(&self.note))),
                ),
            )
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_between()
                    .px(u(16.))
                    .py(u(10.))
                    .border_t_1()
                    .border_color(rgb(pal::LINE))
                    .child(div().children(remove))
                    .when(can, |d| {
                        d.child(
                            btn_primary_small("rowSave", if new { "登録する" } else { "保存" })
                                .on_click(cx.listener(|this, _, window, cx| this.save_row(window, cx))),
                        )
                    }),
            )
    }

    /// 場面（撮影の道具）: n 番目の行・新しい行を直す欄に出す。
    pub fn scene_edit(&mut self, n: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
        let row = n.and_then(|n| self.rows().into_iter().nth(n)).unwrap_or_else(Self::new_row);
        self.edit_row(row, window, cx);
    }

    /// 場面: 管理者がまだ居ない形。
    pub fn scene_unmanaged(&mut self, cx: &mut Context<Self>) {
        for v in [&mut self.access, &mut self.fleet].into_iter().flatten() {
            v["me"]["managed"] = json!(false);
            v["me"]["role"] = json!(Role::User.label());
        }
        if let Some(a) = &mut self.access {
            a["rows"] = json!([]);
        }
        cx.notify();
    }
}
