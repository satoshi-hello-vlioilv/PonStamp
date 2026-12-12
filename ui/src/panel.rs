//! 入力の列（版 1.5 までの index.html の .panel）: いまの印の行・種類・印の文字（日付の書式まで）・印の見た目（色・書体）。

use crate::shell::MainView;
use crate::theme::{fs, pal, u};
use crate::widgets::{btn_small, dismiss, float_below, group, hint, label, menu_item, menu_list, seg, seg_btn, tip};
use gpui::prelude::*;
use gpui::Focusable;
use gpui::{div, rgb, AnyElement, Context, FontWeight, IntoElement, Window};
use gpui_component::color_picker::ColorPicker;
use gpui_component::input::Input;
use ps_core::stamp::settings::COLORS;
use ps_core::stamp::{format_date, Kind, DATE_PRESETS, DATE_TOKENS};

impl MainView {
    pub(crate) fn panel(&mut self, m: &crate::shell::Metrics, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let kind = self.s.kind;
        div()
            .id("panel")
            .flex()
            .flex_col()
            .flex_none()
            .w(u(m.panel))
            .h_full()
            .overflow_y_scroll()
            .gap(u(10.))
            .p(u(16.))
            .bg(rgb(pal::PANEL))
            .border_r_1()
            .border_color(rgb(pal::LINE))
            .child(self.nowline(cx))
            .child(
                seg().children(Kind::ALL.map(|k| {
                    seg_btn(format!("tab-{}", k.key()), k.label(), kind == k).on_click(cx.listener(move |this, _, window, cx| {
                        this.s.kind = k;
                        this.changed(window, cx);
                    }))
                })),
            )
            .child(group("印の文字"))
            .when(kind == Kind::Date, |d| d.child(self.field("上段（部署・会社名）", Input::new(&self.in_dept).into_any_element())))
            .when(matches!(kind, Kind::Mitome | Kind::Date), |d| {
                d.child(self.field("氏名", Input::new(&self.in_name).into_any_element()))
                    .when(kind == Kind::Mitome, |d| d.child(hint("4文字以上は2列（右列から）で配置します")))
            })
            .when(kind == Kind::Date, |d| d.child(self.date_field(window, cx)))
            .when(kind == Kind::Square, |d| {
                d.child(self.field("印面の文字", Input::new(&self.in_square).into_any_element())).child(self.columns_field(cx))
            })
            .child(group("印の見た目"))
            .child(self.color_row(cx))
            .child(self.font_row(window, cx))
    }

    fn field(&self, name: &str, input: AnyElement) -> impl IntoElement {
        div().flex().flex_col().gap(u(4.)).child(label(name.to_string())).child(input)
    }

    // ------------------------------------------------------------ いまの印の行

    fn nowline(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let cur = self.loaded.and_then(|i| self.presets.get(i)).map(|p| p.name.clone());
        let dirty = self.is_changed();
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap(u(8.))
            .min_h(u(34.))
            .pl(u(10.))
            .border_l_4()
            .border_color(rgb(if cur.is_some() { pal::ACCENT } else { pal::LINE }))
            .text_size(u(fs::SM))
            .text_color(rgb(if cur.is_some() { pal::TEXT } else { pal::MUTED }))
            .child(match &cur {
                None => div().child("いまの印: 新しい印"),
                Some(n) => div()
                    .flex()
                    .items_center()
                    .gap(u(4.))
                    .child("いまの印: ")
                    .child(div().font_weight(FontWeight::BOLD).child(n.clone()))
                    .child(if dirty {
                        div().ml(u(4.)).text_color(rgb(pal::ACCENT)).font_weight(FontWeight::BOLD).child("● 変更あり")
                    } else {
                        div().child("（登録したまま）")
                    }),
            })
            .when(dirty && cur.is_some(), |d| {
                let name = cur.clone().unwrap_or_default();
                d.child(
                    btn_small("btnOverwrite", format!("「{name}」に上書き"))
                        .border_color(rgb(pal::ACCENT))
                        .text_color(rgb(pal::ACCENT))
                        .font_weight(FontWeight::BOLD)
                        .on_click(cx.listener(|this, _, _, cx| this.overwrite_loaded(cx))),
                )
            })
    }

    // ------------------------------------------------------------ 日付

    fn date_field(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let today = chrono::Local::now().date_naive();
        let day = self.s.stamp_date(today);
        let ex = move |tpl: &str| format_date(tpl, day);
        let cur = self.s.date_tpl.clone();
        let known = DATE_PRESETS.iter().find(|p| p.v == cur);
        let own = self.own_date || known.is_none();
        let auto = self.s.date_auto;
        let on = |sel: bool, d: gpui::Stateful<gpui::Div>| {
            if sel {
                d.border_color(rgb(pal::ACCENT)).text_color(rgb(pal::ACCENT)).font_weight(FontWeight::BOLD)
            } else {
                d
            }
        };
        let chip = |id: String, text: String, sel: bool| {
            on(
                sel,
                div()
                    .id(id)
                    .flex_none()
                    .h(u(28.))
                    .px(u(10.))
                    .flex()
                    .items_center()
                    .rounded(u(7.))
                    .border_1()
                    .border_color(rgb(pal::LINE))
                    .bg(rgb(pal::PANEL))
                    .text_size(u(fs::SM))
                    .whitespace_nowrap()
                    .cursor_pointer()
                    .hover(|s| s.border_color(rgb(pal::MUTED)))
                    .child(text),
            )
        };
        let quick = DATE_PRESETS.iter().filter(|p| p.quick).map(|p| {
            let v = p.v;
            chip(format!("dq-{v}"), ex(v), !own && cur == v).tooltip(tip(format!("書式 {v}"))).on_click(cx.listener(move |this, _, window, cx| {
                this.own_date = false;
                this.s.date_tpl = v.to_string();
                this.changed(window, cx);
            }))
        });
        // 「ほかの形」: 残りの形と「自分で書く…」の一覧
        let more_sel = own || known.is_some_and(|p| !p.quick);
        let more_text = if own {
            "自分で書く…".to_string()
        } else if let Some(p) = known.filter(|p| !p.quick) {
            ex(p.v)
        } else {
            "ほかの形 ▾".to_string()
        };
        let more_open = self.more_open;
        let mut items: Vec<AnyElement> = DATE_PRESETS
            .iter()
            .filter(|p| !p.quick)
            .map(|p| {
                let v = p.v;
                menu_item(format!("dm-{v}"), ex(v), false, false)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.own_date = false;
                        this.more_open = false;
                        this.s.date_tpl = v.to_string();
                        this.changed(window, cx);
                    }))
                    .into_any_element()
            })
            .collect();
        items.push(
            menu_item("dm-own", "自分で書く…", false, false)
                .on_click(cx.listener(|this, _, window, cx| {
                    this.own_date = true;
                    this.more_open = false;
                    let f = this.in_tpl.read(cx).focus_handle(cx);
                    window.focus(&f, cx);
                    cx.notify();
                }))
                .into_any_element(),
        );
        let more = div()
            .relative()
            .flex_none()
            .child(
                chip("dm".into(), more_text, more_sel).on_click(cx.listener(|this, _, _, cx| {
                    this.more_open = !this.more_open;
                    cx.notify();
                })),
            )
            .when(more_open, |d| {
                d.child(dismiss(window, cx.listener_fn_close_more())).child(float_below(false, menu_list("dateMore", items)))
            });
        let tokens = DATE_TOKENS.iter().map(|(t, note)| {
            let t = *t;
            div()
                .id(format!("tok-{t}"))
                .flex()
                .items_baseline()
                .gap(u(4.))
                .h(u(26.))
                .px(u(8.))
                .rounded(u(6.))
                .border_1()
                .border_color(rgb(pal::LINE))
                .bg(rgb(pal::PANEL))
                .text_size(u(fs::XS))
                .cursor_pointer()
                .hover(|s| s.border_color(rgb(pal::MUTED)))
                .tooltip(tip(format!("{note}を入れる")))
                .on_click(cx.listener(move |this, _, window, cx| {
                    let v = format!("{}{t}", this.in_tpl.read(cx).value());
                    this.in_tpl.update(cx, |st, cx| st.set_value(v, window, cx));
                }))
                .child(div().font_weight(FontWeight::BOLD).child(t.to_string()))
                .child(div().text_color(rgb(pal::MUTED)).child(ex(t)))
        });
        div()
            .flex()
            .flex_col()
            .gap(u(6.))
            .child(label("日付"))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(u(10.))
                    .child(
                        div()
                            .id("dateAuto")
                            .flex()
                            .items_center()
                            .gap(u(6.))
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.s.date_auto = !this.s.date_auto;
                                if !this.s.date_auto && this.s.date.is_empty() {
                                    this.s.date = chrono::Local::now().format("%Y-%m-%d").to_string();
                                }
                                this.changed(window, cx);
                            }))
                            .child(
                                div()
                                    .size(u(16.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded(u(3.))
                                    .border_1()
                                    .border_color(rgb(if auto { pal::FOCUS } else { pal::CHIP_LINE }))
                                    .when(auto, |d| d.bg(rgb(pal::FOCUS)).text_color(rgb(0xffffff)).text_size(u(fs::XS)).child("✓")),
                            )
                            .child("常に今日"),
                    )
                    .child(div().flex_1().child(Input::new(&self.in_date).disabled(auto))),
            )
            .child(div().flex().flex_wrap().gap(u(4.)).children(quick).child(more))
            .when(own, |d| d.child(Input::new(&self.in_tpl)).child(div().flex().flex_wrap().gap(u(4.)).children(tokens)))
    }

    // ------------------------------------------------------------ 角印の列数

    fn columns_field(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let cur = self.s.sq_cols.clone();
        div().flex().flex_col().gap(u(4.)).child(label("列数")).child(
            seg().children(["auto", "1", "2", "3", "4", "5"].into_iter().map(|v| {
                seg_btn(format!("cols-{v}"), if v == "auto" { "自動".to_string() } else { format!("{v}列") }, cur == v).on_click(cx.listener(
                    move |this, _, window, cx| {
                        this.s.sq_cols = v.to_string();
                        this.changed(window, cx);
                    },
                ))
            })),
        )
    }

    // ------------------------------------------------------------ 色・書体

    fn color_row(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let cur = self.s.color.to_lowercase();
        let known = COLORS.iter().any(|(_, v)| *v == cur);
        div()
            .flex()
            .items_center()
            .gap(u(8.))
            .child(div().w(u(64.)).text_size(u(fs::SM)).child("色"))
            .child(div().flex().items_center().gap(u(6.)).children(COLORS.iter().map(|(name, v)| {
                let on = cur == *v;
                let hex = u32::from_str_radix(v.trim_start_matches('#'), 16).unwrap_or(0);
                div()
                    .id(format!("color-{v}"))
                    .size(u(30.))
                    .rounded_full()
                    .bg(rgb(hex))
                    .border_2()
                    .border_color(rgb(if on { pal::TEXT } else { 0xffffff }))
                    .cursor_pointer()
                    .tooltip(tip(*name))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.s.color = (*v).to_string();
                        this.changed(window, cx);
                    }))
            })))
            .child(self.other_color(known, cx))
    }

    /// 決まった色に無い色（名前の付いた札。色だけの四角にしない）。
    fn other_color(&self, known: bool, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("otherColor")
            .flex()
            .items_center()
            .gap(u(4.))
            .h(u(34.))
            .pl(u(4.))
            .pr(u(10.))
            .rounded_full()
            .border_1()
            .border_color(rgb(if known { pal::LINE } else { pal::TEXT }))
            .when(!known, |d| d.font_weight(FontWeight::BOLD))
            .text_size(u(fs::SM))
            .tooltip(tip("決まった色に無い色を選ぶ"))
            .child(ColorPicker::new(&self.in_color))
            .child("その他の色")
    }

    fn font_row(&self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let cur = self.fonts.iter().find(|(f, _)| *f == self.s.font).map(|(_, l)| l.clone()).unwrap_or_default();
        let open = self.font_open;
        let items: Vec<AnyElement> = self
            .fonts
            .iter()
            .enumerate()
            .map(|(i, (f, l))| {
                let f = f.clone();
                menu_item(format!("font-{i}"), l.clone(), false, false)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.s.font = f.clone();
                        this.font_open = false;
                        this.changed(window, cx);
                    }))
                    .into_any_element()
            })
            .collect();
        div()
            .flex()
            .items_center()
            .gap(u(8.))
            .child(div().w(u(64.)).text_size(u(fs::SM)).child("書体"))
            .child(
                div()
                    .relative()
                    .flex_1()
                    .child(
                        div()
                            .id("fontSel")
                            .flex()
                            .items_center()
                            .justify_between()
                            .h(u(34.))
                            .px(u(10.))
                            .rounded(u(7.))
                            .border_1()
                            .border_color(rgb(pal::LINE))
                            .bg(rgb(pal::PANEL))
                            .cursor_pointer()
                            .hover(|s| s.border_color(rgb(pal::MUTED)))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.font_open = !this.font_open;
                                cx.notify();
                            }))
                            .child(cur)
                            .child(div().text_color(rgb(pal::MUTED)).child("▾")),
                    )
                    .when(open, |d| d.child(dismiss(window, cx.listener_fn_close_font())).child(float_below(false, menu_list("fontList", items)))),
            )
    }
}

/// 「何も無い所を押すと閉じる」幕に渡す物（一覧を閉じる）。
trait CloseFns {
    fn listener_fn_close_more(&self) -> Box<dyn Fn(&mut Window, &mut gpui::App) + 'static>;
    fn listener_fn_close_font(&self) -> Box<dyn Fn(&mut Window, &mut gpui::App) + 'static>;
}

impl CloseFns for Context<'_, MainView> {
    fn listener_fn_close_more(&self) -> Box<dyn Fn(&mut Window, &mut gpui::App) + 'static> {
        let me = self.entity();
        Box::new(move |_, cx| {
            me.update(cx, |this, cx| {
                this.more_open = false;
                cx.notify();
            })
        })
    }
    fn listener_fn_close_font(&self) -> Box<dyn Fn(&mut Window, &mut gpui::App) + 'static> {
        let me = self.entity();
        Box::new(move |_, cx| {
            me.update(cx, |this, cx| {
                this.font_open = false;
                cx.notify();
            })
        })
    }
}
