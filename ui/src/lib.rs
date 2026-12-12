//! PonStamp の画面（GPUI）。版 1.5 までの WebView（app/ の HTML・JS・CSS）を Rust に移していく物。
//!
//! 窓（exe）と撮影の道具（examples/shoot.rs）が同じ画面を使う。
//!   - theme: 色と文字の決まり
//!   - shell: 画面の枠組み

/// 部品の絵の置き場（窓と撮影の道具が、アプリを作るときに渡す。無いと gpui-component の絵が描かれない）。
pub use gpui_kit_assets::Assets;

pub mod api;
pub mod demo;
mod dialogs;
mod imaging;
mod panel;
mod rail;
pub mod scenes;
pub mod settings;
pub mod shell;
mod stage;
pub mod theme;
pub mod widgets;

use gpui::{App, AppContext, Context, Entity, Global, Window};

/// 画面の根の中の `MainView`（場面を動かす・窓から更新を知らせる入口）。
pub struct MainHandle(pub Entity<shell::MainView>);

impl Global for MainHandle {}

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

/// 画面の根（部品集の Root の中に枠組み）。
pub fn main_root(window: &mut Window, cx: &mut Context<gpui_component::Root>) -> gpui_component::Root {
    let v = cx.new(|cx| shell::MainView::new(window, cx));
    cx.set_global(MainHandle(v.clone()));
    gpui_component::Root::new(v, window, cx)
}

/// 画面の根を新しく作る（窓を開くとき・撮影の道具）。
pub fn main_view(window: &mut Window, cx: &mut App) -> Entity<gpui_component::Root> {
    cx.new(|cx| main_root(window, cx))
}
