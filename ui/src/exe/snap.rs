//! 画面を撮る流れ: 写す → 選ぶ幕を出す → 切り取る → 画面（書き込み）へ渡してコピー → 知らせる。
//!
//! 始まりは 3 つ: どこでも効くキー（hotkeys.rs）・通知領域のメニュー・この窓のボタン。
//!   - この窓のボタンから撮ったときは、窓を隠して写し、撮り終えたら書き込みの画面で戻る
//!   - キーとメニューから撮ったときは窓を出さず、右下の札（コピー済み・書き込む・保存・捨てる）だけを出す（使っているアプリの邪魔をしない）

use crate::{locate::log, screen, send, toast, winctl, Cmd};
use gpui::{prelude::*, AnyWindowHandle, App, Bounds, WeakEntity, WindowBounds, WindowKind, WindowOptions};
use ps_core::shot::{Area, Screen};
use ps_ui::api::{Folder, Take};
use ps_ui::card::{Card, CardAct, CARD};
use ps_ui::on_main;
use ps_ui::overlay::{Overlay, Turn};
use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

/// 窓・メニューが画面から消えるのを待つ長さ。
const FADE: Duration = Duration::from_millis(300);

/// 撮っている途中か（途中でもう 1 度キーが押されても、重ねて始めない）。
static BUSY: AtomicBool = AtomicBool::new(false);

thread_local! {
    /// 前に撮った所（机の上の座標）
    static LAST: RefCell<Option<Area>> = const { RefCell::new(None) };
    /// 出している幕と、覆う所（モニターごと。机の上の座標）
    static VEILS: RefCell<Vec<(AnyWindowHandle, Area)>> = const { RefCell::new(Vec::new()) };
    /// 出している札（次を撮ったら片付ける）
    static SHOWN: RefCell<Option<(AnyWindowHandle, WeakEntity<Card>)>> = const { RefCell::new(None) };
}

/// 管理者に使用を止められているか（止められていれば、窓を出して理由を見せる）。
fn stopped() -> bool {
    let stopped = crate::fleet::banned();
    if stopped {
        send(Cmd::Show);
    }
    stopped
}

/// 撮っている途中か。
pub fn busy() -> bool {
    BUSY.load(Ordering::SeqCst)
}

/// 撮り始める（画面のボタン・メニューから。どの糸からでも）。wait 秒と、窓・メニューの消える間を待ってから写す。inside: この窓のボタンから。
pub fn begin(take: Take, wait: u64, inside: bool) {
    if stopped() {
        return;
    }
    if BUSY.swap(true, Ordering::SeqCst) {
        return;
    }
    if inside {
        send(Cmd::Away);
    }
    std::thread::spawn(move || {
        std::thread::sleep(FADE + Duration::from_secs(wait));
        send(Cmd::Grabbed { take, inside, screens: screen::grab() });
    });
}

/// いますぐ写して、窓の糸へ渡す（どこでも効くキー・Windows のキーから。開いているメニューや知らせも写る）。
pub fn grab_now(take: Take) {
    if !stopped() && !BUSY.swap(true, Ordering::SeqCst) {
        send(Cmd::Grabbed { take, inside: false, screens: screen::grab() });
    }
}

/// 写し終えた（窓の糸）。範囲を選ぶなら幕を出し、選ばないならそのまま切り取る。
pub fn grabbed(win: AnyWindowHandle, take: Take, inside: bool, screens: Result<Vec<Screen>, String>, cx: &mut App) {
    let screens = match screens {
        Ok(s) => s,
        Err(e) => {
            log(&format!("SHOT {e}"));
            return end(win, inside, Some(&format!("撮れませんでした：{e}")), cx);
        }
    };
    let again = LAST.with(|l| *l.borrow()).filter(|_| take == Take::Repeat);
    // 前と同じ範囲: その範囲のある画面から切り取る（モニターを外した・まだ撮っていないなら、選んでもらう）
    let found = again.and_then(|a| screens.iter().find_map(|s| Some((s, a.moved(-s.x, -s.y).clip(s.area())?))));
    match (take, found) {
        (Take::Full, _) => take_area(win, inside, &screens[0], screens[0].area(), cx),
        (_, Some((s, a))) => take_area(win, inside, s, a, cx),
        _ => veil(win, inside, screens, cx),
    }
}

/// 選ぶ幕を、モニターごとに出す。
fn veil(win: AnyWindowHandle, inside: bool, screens: Vec<Screen>, cx: &mut App) {
    let displays = cx.displays();
    let mut opened = 0;
    let turn = Turn::default();
    // 指のある画面（先頭）を最後に開き、キー（Esc・F）を受けさせる
    for s in screens.into_iter().rev() {
        let k = s.scale;
        let at = Bounds {
            origin: gpui::point(gpui::px(s.x as f32 / k), gpui::px(s.y as f32 / k)),
            size: gpui::size(gpui::px(s.image.width() as f32 / k), gpui::px(s.image.height() as f32 / k)),
        };
        let place = s.area().moved(s.x, s.y);
        let display_id = displays.iter().find(|d| d.bounds().contains(&at.center())).map(|d| d.id());
        let (screen, turn) = (Arc::new(s), turn.clone());
        let opts = WindowOptions {
            titlebar: None,
            window_bounds: Some(WindowBounds::Windowed(at)),
            kind: WindowKind::PopUp,
            display_id,
            is_movable: false,
            is_resizable: false,
            is_minimizable: false,
            ..Default::default()
        };
        let made = cx.open_window(opts, move |window, cx| {
            winctl::cover(window, place);
            let s = screen.clone();
            cx.new(|cx| {
                let done = move |a: Option<Area>, _: &mut gpui::Window, cx: &mut App| {
                    let s = s.clone();
                    // 幕の描画の途中で幕を閉じないよう、手が空いてから動かす
                    cx.defer(move |cx| match a {
                        Some(a) => take_area(win, inside, &s, a, cx),
                        None => end(win, inside, None, cx),
                    });
                };
                Overlay::new(screen, turn, done, window, cx)
            })
        });
        opened += 1;
        cx.spawn(async move |cx| match made.await {
            Ok(h) => {
                VEILS.with(|v| v.borrow_mut().push((h.into(), place)));
                // 開き終える前に撮り終えた（やめた）なら、出したままにしない
                if !BUSY.load(Ordering::SeqCst) {
                    cx.update(drop_veils);
                }
            }
            Err(e) => {
                log(&format!("SHOT 選ぶ幕を出せません: {e}"));
                cx.update(|cx| end(win, inside, Some("撮る所を選ぶ画面を出せませんでした"), cx));
            }
        })
        .detach();
    }
    log(&format!("SHOT 選ぶ幕（{opened} 画面）"));
}

fn drop_veils(cx: &mut App) {
    for (h, _) in VEILS.with(|v| std::mem::take(&mut *v.borrow_mut())) {
        let _ = cx.update_window(h, |_, window, _| window.remove_window());
    }
}

/// 自己診断: 出ている幕の中身の大きさ（画素）と、覆うはずの大きさ。
pub fn veil_sizes(cx: &mut App) -> Vec<((i32, i32), (i32, i32))> {
    let list = VEILS.with(|v| v.borrow().clone());
    let sizes = list.into_iter().filter_map(|(h, a)| {
        let real = cx.update_window(h, |_, w, _| {
            let (s, k) = (w.viewport_size(), w.scale_factor());
            ((f32::from(s.width) * k).round() as i32, (f32::from(s.height) * k).round() as i32)
        });
        Some((real.ok()?, (a.w, a.h)))
    });
    sizes.collect()
}

/// 自己診断: いちばん手前の幕の真ん中を、マウスで押して離す。
pub fn click_on_veil(cx: &mut App) {
    use gpui::{Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, PlatformInput};
    let Some((h, _)) = VEILS.with(|v| v.borrow().last().copied()) else { return };
    let (button, modifiers, click_count) = (MouseButton::Left, Modifiers::default(), 1);
    let _ = cx.update_window(h, |_, w, cx| {
        let position = gpui::Point::from(w.viewport_size()).map(|v| v / 2.);
        w.dispatch_event(PlatformInput::MouseDown(MouseDownEvent { button, position, modifiers, click_count, first_mouse: false }), cx);
        w.dispatch_event(PlatformInput::MouseUp(MouseUpEvent { button, position, modifiers, click_count }), cx);
    });
}

/// 自己診断: いちばん手前の幕で、選んで「撮る」を待っている所。
pub fn held_on_veil(cx: &App) -> Option<Area> {
    let (h, _) = VEILS.with(|v| v.borrow().last().copied())?;
    h.downcast::<Overlay>()?.read(cx).ok()?.held()
}

/// 自己診断: いちばん手前の幕で、キーを打つ。
pub fn type_on_veil(key: &'static str, cx: &mut App) {
    let Some((h, _)) = VEILS.with(|v| v.borrow().last().copied()) else { return };
    let Ok(key) = gpui::Keystroke::parse(key) else { return };
    let _ = cx.update_window(h, |_, w, cx| w.dispatch_keystroke(key, cx));
}

/// 自己診断: 出ている札のボタンを押す。→ 札が出ていたか
pub fn press_card(act: CardAct, cx: &mut App) -> bool {
    let Some((h, card)) = SHOWN.with(|s| s.borrow().clone()) else { return false };
    cx.update_window(h, |_, window, cx| card.update(cx, |c, cx| c.act(act, window, cx)).is_ok()).unwrap_or(false)
}

/// 終わり: 幕を片付け、この窓から始めたなら窓を戻す。
fn end(win: AnyWindowHandle, inside: bool, said: Option<&str>, cx: &mut App) {
    BUSY.store(false, Ordering::SeqCst);
    drop_veils(cx);
    if inside {
        let _ = cx.update_window(win, |_, window, _| winctl::show(window));
    }
    if let Some(t) = said {
        toast::show(cx, t);
    }
}

/// 切り取って画面へ渡し（コピーは画面がする）、キー・メニューから撮ったなら右下に札を出す。
fn take_area(win: AnyWindowHandle, inside: bool, s: &Screen, a: Area, cx: &mut App) {
    if !BUSY.load(Ordering::SeqCst) {
        return; // もう終わっている（ほかの画面の幕で撮った・やめた）
    }
    LAST.with(|l| *l.borrow_mut() = Some(a.moved(s.x, s.y)));
    log(&format!("SHOT {}×{}", a.w, a.h));
    let (image, scale) = (s.cut(a), s.scale);
    let taken = on_main(cx, |me, cx| me.take_shot(image, scale, inside, cx)).flatten();
    end(win, inside, None, cx);
    if let Some(taken) = taken.filter(|_| !inside) {
        let id = taken.id;
        let card = Card::new(taken.thumb, a.w, a.h, taken.saving, move |act, cx| match act {
            CardAct::Edit => send(Cmd::Show),
            CardAct::Close => {}
            _ => {
                on_main(cx, |me, cx| match act {
                    CardAct::Save => me.save_shot_aloud(id, cx),
                    CardAct::Pin => me.pin_shot(id, cx),
                    CardAct::Folder => me.open_folder(Folder::Capture, cx),
                    CardAct::Discard => me.discard_shot(id, cx),
                    _ => me.undiscard_shot(id, cx),
                });
            }
        });
        if let Some((before, _)) = SHOWN.take() {
            let _ = cx.update_window(before, |_, window, _| window.remove_window());
        }
        ps_ui::popup::open(cx, ps_ui::popup::corner(CARD, cx), CARD, false, move |window, cx| {
            SHOWN.set(Some((window.window_handle(), cx.weak_entity())));
            let mut card = card;
            card.stay(window, cx);
            card
        });
    }
}
