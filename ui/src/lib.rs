//! PonStamp の画面（GPUI）。
//!
//! 窓（exe）と撮影の道具（examples/shoot.rs）が同じ画面を使う。
//!   - theme: 色と文字の決まり
//!   - shell: 画面の枠組みと状態（home＝はじめの画面・電子印〈panel・stage・rail〉・capture＝画面キャプチャ・dialogs・settings）
//!   - press: PDF に印を押す画面
//!   - admin: 管理の画面（配布・利用状況・アクセス権限。table＝表の共通の部品）と、orders: 管理者の指示を受ける側（覆い・帯・自分の札）
//!   - overlay・card: 窓とは別に出す物（撮る所を選ぶ幕・撮り終えた知らせの札）
//!   - api: 窓への問い合わせの口（本物は exe、作り物は demo）

/// 部品の絵の置き場（窓と撮影の道具が、アプリを作るときに渡す。無いと絵が描かれない）。
pub use icons::Assets;

pub mod admin;
pub mod api;
pub mod capture;
pub mod card;
pub mod demo;
mod dialogs;
mod home;
pub mod icons;
pub mod imaging;
mod merge;
pub mod ocr;
mod orders;
pub mod overlay;
mod panel;
pub mod pin;
pub mod popup;
pub mod press;
mod rail;
mod reading;
pub mod scenes;
pub mod settings;
pub mod shell;
mod stage;
mod table;
pub mod theme;
pub mod widgets;

use gpui::{App, AppContext, Context, Entity, Global, Window};
use shell::MainView;

/// 画面の根の中の `MainView`（場面を動かす・窓から更新を知らせる入口）。
struct MainHandle(Entity<MainView>);

impl Global for MainHandle {}

/// 画面があれば動かす（まだ無ければ None）。
pub fn on_main<T>(cx: &mut App, f: impl FnOnce(&mut MainView, &mut Context<MainView>) -> T) -> Option<T> {
    let v = cx.try_global::<MainHandle>()?.0.clone();
    Some(v.update(cx, f))
}

/// 部品集・色の準備。窓を開く前に 1 度。
pub fn init(cx: &mut App) {
    gpui_component::init(cx);
    theme::apply(cx);
    // 送れる所（設定・更新履歴の窓）は、送れることがいつも見えるよう、棒を常に出す（探させない）
    gpui_component::theme::Theme::set_scrollbar_mode(gpui_component::scroll::ScrollbarMode::Always, cx);
}

/// 窓への問い合わせの係を渡す（画面を作る前に）。
pub fn connect(cx: &mut App, backend: std::sync::Arc<dyn api::Backend>) {
    cx.set_global(api::Api(backend));
}

/// 画面の根（部品集の Root の中に枠組み）を新しく作る（窓を開くとき・撮影の道具）。
pub fn main_view(window: &mut Window, cx: &mut App) -> Entity<gpui_component::Root> {
    cx.new(|cx| {
        let v = cx.new(|cx| MainView::new(window, cx));
        cx.set_global(MainHandle(v.clone()));
        gpui_component::Root::new(v, window, cx)
    })
}
