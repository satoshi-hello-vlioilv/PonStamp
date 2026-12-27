//! 撮る場面（撮影の道具・試験・自己診断が、画面をその状態にする）。

use crate::admin::Tab;
use crate::card::{Card, CardAct};
use crate::overlay::Overlay;
use crate::reading::Read;
use crate::shell::{Dialog, MainView, Page};
use crate::{demo, imaging};
use gpui::{AnyView, App, AppContext, Context, Entity, Window};
use ps_core::shot::mark::COLORS;
use ps_core::shot::sheet::{Lay, Sheet};
use ps_core::shot::{Area, Shape, Tool};
use ps_core::stamp::Kind;
use serde_json::json;
use std::sync::Arc;

/// 場面の名前（撮る順）。
pub const NAMES: &[&str] = &[
    "home",
    "home-shots",
    "home-many",
    "large-many",
    "home-removed",
    "large-capture-many",
    "large-capture-removed",
    "large-capture-saved",
    "capture-read",
    "capture-read-drag",
    "capture-read-copied",
    "capture-hide",
    "capture-hide-off",
    "capture-hide-done",
    "capture-hide-failed",
    "capture-found",
    "capture-merge",
    "capture-merge-across",
    "capture-merge-grid",
    "capture-merge-many",
    "capture-merge-none",
    "capture-merge-done",
    "large-capture-merge",
    "large-capture-read",
    "large-capture-hide",
    "settings-auto",
    "large-settings",
    "capture-empty",
    "capture",
    "capture-text",
    "capture-crop",
    "capture-stamp",
    "capture-many",
    "capture-removed",
    "capture-removed-all",
    "press-first",
    "press",
    "press-hover",
    "press-wide",
    "press-saved",
    "press-blank",
    "press-signed",
    "large-press",
    "mitome",
    "date",
    "square",
    "datecustom",
    "edited",
    "menu",
    "name",
    "check",
    "settings",
    "admin-release",
    "admin-place",
    "admin-busy",
    "admin-fleet",
    "admin-ban",
    "admin-update",
    "admin-history",
    "admin-access",
    "admin-access-edit",
    "admin-access-new",
    "admin-first",
    "ordered",
    "banned",
    "urged",
    "me",
    "history",
    "large",
    "dark-paper",
    "hotkey",
    "snipkey-todo",
    "snipkey-on",
    "large-home",
    "large-capture",
    "large-admin",
];

/// 窓とは別に出す物の場面（撮る所を選ぶ幕・引いている途中・撮り終えた知らせの札）。
pub const SEPARATE: &[&str] = &[
    "overlay",
    "overlay-drag",
    "overlay-held",
    "overlay-held-area",
    "overlay-held-corner",
    "overlay-held-all",
    "card",
    "card-auto",
    "card-gone",
    "card-auto-gone",
    "pin",
    "pin-small",
];

/// 決まった大きさの窓で撮る場面の、窓の大きさ（無ければ、撮る大きさのまま）。
pub fn fixed(name: &str) -> Option<(f32, f32)> {
    match name {
        n if n.starts_with("card") => Some(crate::card::CARD),
        n if n.starts_with("pin") => Some(pinned(n).1),
        _ => None,
    }
}

/// 手前に留める見本（会話の窓。pin-small は、その 1 行だけ）と、その窓の大きさ。
fn pinned(name: &str) -> (Arc<tiny_skia::Pixmap>, (f32, f32)) {
    let s = demo::screen(1600, 1000, SCALE);
    let a = s.windows[1];
    let a = if name == "pin-small" { Area { h: 44, w: 260, ..a } } else { a };
    let image = Arc::new(s.cut(a));
    let size = crate::pin::size_at(&image, 1.0, SCALE);
    (image, size)
}

/// 撮るときの表示倍率（利用者の PC と同じ 125%）。
pub const SCALE: f32 = 1.25;

/// 書き込みの見本（道具ごとに 1 つずつ）を入れた、撮った画像を開く。
fn annotated(me: &mut MainView, cx: &mut Context<MainView>) {
    take_two(me, true, cx);
    mark_up(me, cx);
}

/// 2 つの窓を撮る（aloud: コピーの知らせを出す）。
fn take_two(me: &mut MainView, aloud: bool, cx: &mut Context<MainView>) {
    let (w, h, k) = (1600, 1000, 1.25);
    let screen = demo::screen(w, h, k);
    for a in screen.windows.iter().take(2) {
        me.take_shot(screen.cut(*a), k, aloud, cx);
    }
}

/// 手順の画像を撮り、まとめ始める（many: 並べきれないほど撮って、2 枚を外す）。
fn merging(name: &str, me: &mut MainView, cx: &mut Context<MainView>) {
    let (k, many) = (SCALE, name.ends_with("many"));
    let screen = demo::screen(1600, 1000, k);
    let w = screen.windows[1];
    let steps = [Area { h: 300, w: 700, ..w }, screen.windows[0], Area { y: w.y + 90, h: 260, w: 520, ..w }];
    for a in steps.into_iter().cycle().take(if many { 7 } else { 3 }) {
        me.take_shot(screen.cut(a), k, false, cx);
    }
    me.capture.update(cx, |v, cx| {
        v.merge_start(cx);
        let ids: Vec<u64> = v.shots.iter().map(|s| s.id).collect();
        let off = if name.ends_with("none") { 3 } else { usize::from(many) * 2 };
        ids[..off].iter().for_each(|id| v.merge_toggle(*id, cx));
        let lay = match name {
            n if n.ends_with("across") => Lay::Across,
            n if n.ends_with("grid") || many => Lay::Grid,
            _ => Lay::Down,
        };
        v.merge_set(Sheet { lay, numbers: true }, cx);
        if name.ends_with("done") {
            v.merge_done(cx);
        }
    });
}

/// いま開いている 1 枚に、いろいろ書き込む。
fn mark_up(me: &mut MainView, cx: &mut Context<MainView>) {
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

/// PDF に印を押している状態。
fn pressing(name: &'static str, me: &mut MainView, window: &mut Window, cx: &mut Context<MainView>) {
    me.pressing = true;
    me.sync_capture(cx);
    if name == "press-first" {
        return;
    }
    let view = me.press.clone();
    view.update(cx, |v, cx| {
        // 電子署名のある PDF の断りを見る場面（署名の印だけを足した見本）
        let mark: &[u8] = if name == "press-signed" { b"\n%/ByteRange\n" } else { b"" };
        v.read("C:\\Users\\yamada\\Documents\\見積書_見本商事.pdf".into(), move || Ok([&ps_core::pdf::sample(), mark].concat()), cx)
    });
    cx.spawn_in(window, async move |_, cx| {
        cx.background_executor().timer(std::time::Duration::from_millis(100)).await;
        view.update_in(cx, |v, _, cx| v.scene(name.trim_start_matches("large-"), cx)).ok();
    })
    .detach();
}

/// 何枚も撮った状態（覚えておける 8 枚。2 枚は保存済み）。
fn several(me: &mut MainView, cx: &mut Context<MainView>) {
    let (w, h, k) = (1600, 1000, 1.25);
    let screen = demo::screen(w, h, k);
    let full = ps_core::shot::Area { x: 0, y: 0, w: w as i32, h: h as i32 };
    for a in [full, screen.windows[1], screen.windows[0], full, screen.windows[1], screen.windows[0]] {
        me.take_shot(screen.cut(a), k, false, cx);
    }
    take_two(me, false, cx);
    mark_up(me, cx);
    me.capture.update(cx, |v, cx| {
        for (i, at) in ["15:42", "15:41", "14:08", "13:30", "11:15", "10:20", "9:02", "9:01"].into_iter().enumerate() {
            v.shots[i].at = at.into();
        }
        for i in [2, 4] {
            v.mark_saved(v.shots[i].id, cx);
        }
        v.open(1, cx);
    });
}

/// 窓とは別に出す物を、窓の根として作る。
pub fn separate(name: &str, window: &mut Window, cx: &mut App) -> Entity<gpui_component::Root> {
    let k = SCALE;
    let vs = window.viewport_size();
    let screen = demo::screen((f32::from(vs.width) * k) as u32, (f32::from(vs.height) * k) as u32, k);
    let view: AnyView = if name.starts_with("pin") {
        cx.new(|cx| crate::pin::Pin::new(pinned(name).0, 1.0, k, |_, _| {}, cx)).into()
    } else if name.starts_with("card") {
        let screen = demo::screen(1600, 1000, k);
        let a = screen.windows[1];
        let thumb = imaging::shot_thumb(&screen.image, a, 260.0, 160.0);
        cx.new(|cx| {
            let mut c = Card::new(thumb, a.w, a.h, name.starts_with("card-auto"), |_, _| {});
            if name.ends_with("gone") {
                c.act(CardAct::Discard, window, cx);
            }
            c
        })
        .into()
    } else {
        let (w, h) = (screen.image.width() as i32, screen.image.height() as i32);
        cx.new(|cx| {
            let mut o = Overlay::new(Arc::new(screen), Default::default(), |_, _, _| {}, window, cx);
            match name {
                "overlay-drag" => o.drag((200, 260), (900, 520)),
                "overlay-held" => o.hold((w * 3 / 4, h / 2), (w * 3 / 4, h / 2)),
                "overlay-held-area" => o.hold((200, 260), (900, 520)),
                "overlay-held-corner" => o.hold((w - 320, h - 170), (w - 12, h - 12)),
                "overlay-held-all" => o.hold((w - 4, h - 4), (w - 4, h - 4)),
                _ => {}
            }
            o
        })
        .into()
    };
    cx.new(|cx| gpui_component::Root::new(view, window, cx))
}

/// 管理の画面の場面（置き場の答えが届いてから、開く物を開く）。
fn admin(name: &'static str, large: bool, me: &mut MainView, window: &mut Window, cx: &mut Context<MainView>) {
    if large {
        me.set_zoom(125, window, cx);
    }
    let tab = match name {
        "release" | "place" | "busy" | "first" => Tab::Release,
        n if n.starts_with("access") => Tab::Access,
        _ => Tab::Fleet,
    };
    if name == "first" {
        let mut free = ps_core::access::Grant::free().to_value();
        for k in ["login", "pc", "key", "linked"] {
            free[k] = me.st["me"][k].clone();
        }
        me.set_me(free, cx);
    }
    me.open_admin(Some(tab), window, cx);
    let view = me.admin.clone();
    cx.spawn_in(window, async move |_, cx| {
        cx.background_executor().timer(std::time::Duration::from_millis(100)).await;
        view.update_in(cx, |v, window, cx| match name {
            "place" => v.scene_move(window, cx),
            "busy" => v.scene_busy(cx),
            "ban" => v.scene_ask(false, window, cx),
            "update" => v.scene_ask(true, window, cx),
            "history" => v.scene_history(cx),
            "access-edit" => v.scene_edit(Some(1), window, cx),
            "access-new" => v.scene_edit(None, window, cx),
            "first" => v.scene_unmanaged(cx),
            _ => {}
        })
        .ok();
    })
    .detach();
}

/// 場面にする（前の場面の状態は持ち越さない。場面ごとに新しい窓で撮る）。
pub fn run(name: &'static str, window: &mut Window, cx: &mut App) {
    crate::on_main(cx, |me, cx| {
        // 電子印の場面は電子印の画面で撮る
        me.page = match name {
            "home" | "home-shots" | "home-many" | "home-removed" | "large-many" | "large-home" => Page::Home,
            n if n.contains("capture") => Page::Capture,
            _ => Page::Stamp,
        };
        if let Some(n) = name.strip_prefix("admin-").or(name.strip_prefix("large-admin").map(|_| "fleet")) {
            return admin(n, name.starts_with("large"), me, window, cx);
        }
        match name {
            "home-many" => {
                several(me, cx);
                me.page = Page::Home;
            }
            "capture-many" => several(me, cx),
            n if n.contains("press") => {
                if n.starts_with("large") {
                    me.set_zoom(125, window, cx);
                }
                pressing(n, me, window, cx);
            }
            n if n.contains("-merge") => {
                if n.starts_with("large") {
                    me.set_zoom(125, window, cx);
                }
                merging(n, me, cx);
            }
            "large-capture-many" => {
                me.set_zoom(125, window, cx);
                several(me, cx);
            }
            "capture-removed" | "capture-removed-all" | "home-removed" | "large-capture-removed" | "large-capture-saved" => {
                several(me, cx);
                if name.starts_with("home") {
                    me.page = Page::Home;
                }
                if name.starts_with("large") {
                    me.set_zoom(125, window, cx);
                }
                me.capture.update(cx, |v, cx| {
                    if name.ends_with("all") {
                        v.remove_all(cx)
                    } else {
                        let ids = [v.shots[1].id, v.shots[3].id];
                        v.remove(&ids, cx)
                    }
                });
                if name.ends_with("saved") {
                    // 消した知らせが出ている間に保存した（知らせが 2 つ・長い字）
                    me.say(crate::shell::saved_text(r"C:\Users\yamada\Pictures\画面キャプチャ\画面_20261226_154230.png"), false, cx);
                }
            }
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
            // 書き込みの無い表（字を読む）と、電話番号・メールのあるチャット（隠す候補）
            "capture-read" | "capture-read-drag" | "capture-read-copied" | "large-capture-read" => {
                if name.starts_with("large") {
                    me.set_zoom(125, window, cx);
                }
                take_two(me, false, cx);
                me.capture.update(cx, |v, cx| {
                    v.pick_tool(Tool::Read, cx);
                    v.sync_reading(cx);
                    if name == "capture-read-drag" {
                        v.lasso_from((8.0, 60.0), cx);
                        v.lasso_to((560.0, 215.0), cx);
                    }
                });
                if name == "capture-read-copied" {
                    me.say(crate::shell::copied_text(38), false, cx);
                }
            }
            "capture-hide" | "capture-hide-off" | "capture-hide-done" | "capture-hide-failed" | "capture-found" | "large-capture-hide" => {
                if name.starts_with("large") {
                    me.set_zoom(125, window, cx);
                }
                take_two(me, false, cx);
                me.capture.update(cx, |v, cx| {
                    v.open(1, cx);
                    if name != "capture-found" {
                        v.pick_tool(Tool::Mosaic, cx);
                    }
                    v.sync_reading(cx);
                });
                // 読み終えてから: 1 つ外した・隠した・読めなかった
                cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(std::time::Duration::from_millis(1)).await;
                    let act = |me: &mut MainView, cx: &mut Context<MainView>| {
                        me.capture.update(cx, |v, cx| match name {
                            "capture-hide-off" => v.switch_found(0, cx),
                            "capture-hide-done" => v.hide_found(cx),
                            "capture-hide-failed" => {
                                v.shots[1].text = Read::Failed(String::new());
                                cx.notify();
                            }
                            _ => {}
                        })
                    };
                    this.update(cx, act).ok();
                })
                .detach();
            }
            "large-many" => {
                me.set_zoom(125, window, cx);
                several(me, cx);
                me.page = Page::Home;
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
            "settings-auto" | "large-settings" => {
                if name.starts_with("large") {
                    me.set_zoom(125, window, cx);
                }
                let name = "手順書_{日付}_{連番}";
                me.st["captureName"] = json!(name);
                me.open_dialog(Dialog::Settings, window, cx);
                me.set_auto_save(true, cx);
                me.set_shot_name(name.into(), cx);
            }
            "ordered" => {
                me.st["update"] = json!({"state": "ready", "ready": demo::NEXT, "distributed": {"version": demo::NEXT}});
                let order = json!({"version": demo::NEXT, "by": "suzuki", "byPc": "SOUMU-02", "at": "2026-12-01T10:20:00", "reason": "日付印の不具合を直しました", "left": 278, "delayed": false});
                let mut me_ = me.st["me"].clone();
                (me_["role"], me_["canManage"], me_["update"]) = (json!("一般ユーザー"), json!(false), order);
                me.set_me(me_, cx);
                me.page = Page::Home;
            }
            "banned" => {
                let mut me_ = me.st["me"].clone();
                (me_["role"], me_["canManage"]) = (json!("一般ユーザー"), json!(false));
                me_["ban"] = json!({"by": "suzuki", "byPc": "SOUMU-02", "at": "2026-12-01T10:20:00", "reason": "PC の入れ替えのため"});
                me.set_me(me_, cx);
            }
            "urged" => {
                me.st["update"] = json!({"state": "ready", "ready": demo::NEXT, "distributed": {"version": demo::NEXT, "recommended": {"setBy": "suzuki"}}});
                me.page = Page::Home;
            }
            "me" => {
                me.me_open = true;
                me.page = Page::Home;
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
