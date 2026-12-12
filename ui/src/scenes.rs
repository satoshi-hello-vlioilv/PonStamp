//! 撮る場面（撮影の道具・試験・自己診断が、画面をその状態にする）。

use crate::shell::{Dialog, MainView};
use gpui::{App, Window};
use ps_core::stamp::Kind;

/// 場面の名前（撮る順）。
pub const NAMES: &[&str] = &[
    "mitome",
    "date",
    "square",
    "datecustom",
    "edited",
    "menu",
    "name",
    "check",
    "settings",
    "distribution",
    "history",
    "large",
    "dark-paper",
];

/// 画面の根の中の `MainView`（場面を動かすための入口）。
pub fn main_view_of(cx: &App) -> gpui::Entity<MainView> {
    cx.global::<crate::MainHandle>().0.clone()
}

/// 画面の根の中の `MainView`（まだ画面が無ければ None）。
pub fn try_main_view(cx: &App) -> Option<gpui::Entity<MainView>> {
    cx.try_global::<crate::MainHandle>().map(|h| h.0.clone())
}

/// 場面にする（前の場面の状態は持ち越さない。場面ごとに新しい窓で撮る）。
pub fn run(name: &str, window: &mut Window, cx: &mut App) {
    let v = main_view_of(cx);
    v.update(cx, |me, cx| {
        match name {
            "date" => {
                me.s.kind = Kind::Date;
                me.changed(window, cx);
            }
            "square" => {
                me.s.kind = Kind::Square;
                me.changed(window, cx);
            }
            "datecustom" => {
                me.s.kind = Kind::Date;
                me.own_date = true;
                me.s.date_tpl = "ggge年m月d日(aaa)".into();
                me.changed(window, cx);
            }
            "edited" => {
                me.load_preset(0, window, cx);
                me.s.name = "山田太郎".into();
                me.changed(window, cx);
            }
            "menu" => me.menu = Some(1),
            "name" => me.open_name_dialog(None, window, cx),
            "check" => me.open_dialog(Dialog::Check, window, cx),
            "settings" => me.open_dialog(Dialog::Settings, window, cx),
            "distribution" => {
                me.open_dialog(Dialog::Settings, window, cx);
                me.dist_open = true;
                me.load_release(cx);
            }
            "history" => me.open_dialog(Dialog::History, window, cx),
            "large" => me.set_zoom(125, window, cx),
            "dark-paper" => {
                me.s.bg = "paper".into();
                me.s.kind = Kind::Square;
                me.changed(window, cx);
            }
            _ => {}
        }
        cx.notify();
    });
}
