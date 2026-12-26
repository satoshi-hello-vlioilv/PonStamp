//! 撮る場面（撮影の道具・試験・自己診断が、画面をその状態にする）。

use crate::card::Card;
use crate::overlay::Overlay;
use crate::shell::{Dialog, MainView, Page};
use crate::{demo, imaging};
use gpui::{AnyView, App, AppContext, Context, Entity, Window};
use ps_core::shot::mark::COLORS;
use ps_core::shot::{Shape, Tool};
use ps_core::stamp::Kind;
use std::sync::Arc;

/// 場面の名前（撮る順）。
pub const NAMES: &[&str] = &[
    "home",
    "home-shots",
    "capture-empty",
    "capture",
    "capture-text",
    "capture-crop",
    "capture-stamp",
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
    "hotkey",
    "snipkey-todo",
    "snipkey-on",
    "large-home",
    "large-capture",
];

/// 窓とは別に出す物の場面（撮る所を選ぶ幕・引いている途中・撮り終えた知らせの札）。
pub const SEPARATE: &[&str] = &["overlay", "overlay-drag", "card"];

/// 撮るときの表示倍率（利用者の PC と同じ 125%）。
pub const SCALE: f32 = 1.25;

/// 書き込みの見本（道具ごとに 1 つずつ）を入れた、撮った画像を開く。
fn annotated(me: &mut MainView, cx: &mut Context<MainView>) {
    let (w, h, k) = (1600, 1000, 1.25);
    let screen = demo::screen(w, h, k);
    me.take_shot(screen.cut(screen.windows[0]), k, true, cx);
    me.take_shot(screen.cut(screen.windows[1]), k, true, cx);
    let (red, yellow, blue) = (COLORS[0].0, COLORS[1].0, COLORS[3].0);
    me.capture.update(cx, |v, cx| {
        for (shape, color) in [
            (Shape::Marker(vec![(12.0, 132.0), (300.0, 132.0)]), yellow),
            (Shape::Frame((490.0, 256.0), (672.0, 296.0)), red),
            (Shape::Arrow((600.0, 430.0), (585.0, 304.0)), red),
            (Shape::Text((470.0, 440.0), "合計を確認してください".into()), red),
            (Shape::Mosaic((828.0, 112.0), (985.0, 260.0)), red),
            (Shape::Number((30.0, 400.0), 1), blue),
            (Shape::Number((30.0, 470.0), 2), blue),
            (Shape::Pen(vec![(90.0, 420.0), (130.0, 380.0), (170.0, 430.0), (210.0, 380.0), (250.0, 430.0)]), blue),
            (Shape::Stamp((900.0, 620.0), Box::default()), red),
        ] {
            v.add_mark(shape, color, cx);
        }
    });
}

/// 窓とは別に出す物を、窓の根として作る。
pub fn separate(name: &str, window: &mut Window, cx: &mut App) -> Entity<gpui_component::Root> {
    let k = SCALE;
    let vs = window.viewport_size();
    let screen = demo::screen((f32::from(vs.width) * k) as u32, (f32::from(vs.height) * k) as u32, k);
    let view: AnyView = if name == "card" {
        let a = screen.windows[1];
        let thumb = imaging::shot_thumb(&screen.image, a, 260.0, 160.0);
        cx.new(|_| Card::new(thumb, a.w, a.h, |_, _, _| {})).into()
    } else {
        cx.new(|cx| {
            let mut o = Overlay::new(Arc::new(screen), |_, _, _| {}, window, cx);
            if name == "overlay-drag" {
                o.drag((200, 260), (900, 520));
            }
            o
        })
        .into()
    };
    cx.new(|cx| gpui_component::Root::new(view, window, cx))
}

/// 場面にする（前の場面の状態は持ち越さない。場面ごとに新しい窓で撮る）。
pub fn run(name: &str, window: &mut Window, cx: &mut App) {
    crate::on_main(cx, |me, cx| {
        // 電子印の場面は電子印の画面で撮る
        me.page = match name {
            "home" | "home-shots" | "large-home" => Page::Home,
            n if n.contains("capture") => Page::Capture,
            _ => Page::Stamp,
        };
        match name {
            "home-shots" => {
                annotated(me, cx);
                me.page = Page::Home;
            }
            "capture" => annotated(me, cx),
            "capture-text" | "capture-crop" | "capture-stamp" => {
                annotated(me, cx);
                let tool = match name {
                    "capture-text" => Tool::Text,
                    "capture-crop" => Tool::Crop,
                    _ => Tool::Stamp,
                };
                me.capture.update(cx, |v, cx| v.pick_tool(tool, cx));
            }
            "large-capture" => {
                me.set_zoom(125, window, cx);
                annotated(me, cx);
            }
            "large-home" => me.set_zoom(125, window, cx),
            "hotkey" => {
                me.open_dialog(Dialog::Settings, window, cx);
                me.record_hotkey(Some("hotkeyRegion"), cx);
            }
            "snipkey-todo" | "snipkey-on" => {
                me.st["snipKey"] = serde_json::json!({"can": true, "on": true, "chosen": name == "snipkey-on"});
                me.open_dialog(Dialog::Settings, window, cx);
            }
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
