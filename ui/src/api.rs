//! 窓への問い合わせ（画面は JSON の答えをそのまま読む）。
//!
//! 窓（exe）は本物の保存・クリップボード・更新・配布で、撮影の道具と試験は作り物の答えで、同じ画面を動かす。
//! どれも裏の糸から呼ぶ（共有・BOX に触る物は遅い。画面の糸を止めない）。失敗は利用者に見せる日本語の文で返す。

use gpui::{App, Global, Task};
use serde_json::{Map, Value};
use std::sync::Arc;

pub type Res<T> = Result<T, String>;

pub trait Backend: Send + Sync + 'static {
    /// 起動のときに画面が読む物（設定・登録した印・アプリの様子）。
    fn load(&self) -> Value;
    fn save_last(&self, value: Value) -> Res<()>;
    fn save_presets(&self, value: Value) -> Res<()>;
    fn set_settings(&self, patch: Map<String, Value>) -> Res<Value>;
    /// 印を PNG で保存する（PNG は解像度つき）。→ 保存したファイルの場所
    fn save_png(&self, png: Vec<u8>, name: &str, dpi: u32) -> Res<String>;
    /// 印をクリップボードへ。→ 窓が置いたか（false なら画面が自分の仕組みで置く）
    fn copy_png(&self, png: Vec<u8>, dpi: u32) -> Res<bool>;
    fn open_folder(&self) -> Res<()>;
    fn set_autostart(&self, on: bool) -> Res<Value>;
    fn update_check(&self) -> Res<()>;
    fn update_apply(&self) -> Res<()>;
    fn probe_source(&self, value: &str) -> Res<Value>;
    fn shortcut_make(&self) -> Res<Value>;
    fn shortcut_decline(&self) -> Res<()>;
    fn release_view(&self) -> Res<Value>;
    fn release_place(&self, name: &str, zip: Vec<u8>) -> Res<Value>;
    fn release_distribute(&self, version: &str) -> Res<Value>;
    fn release_remove(&self, version: &str) -> Res<Value>;
    /// 画面の右下に小さな知らせを出す（窓が隠れていても見える）。
    fn notify(&self, text: &str);
}

/// 問い合わせの口（画面のどこからでも `api(cx)` で取る）。
#[derive(Clone)]
pub struct Api(pub Arc<dyn Backend>);

impl Global for Api {}

pub fn api(cx: &App) -> Api {
    cx.global::<Api>().clone()
}

/// 裏の糸で動かす（共有・BOX に触る物）。
pub fn run<T: Send + 'static>(cx: &App, f: impl FnOnce(&dyn Backend) -> T + Send + 'static) -> Task<T> {
    let b = api(cx).0;
    cx.background_executor().spawn(async move { f(b.as_ref()) })
}

/// 窓の答えの、文の並び（文でない物は飛ばす。無ければ空）。
pub fn strings(v: &Value) -> Vec<String> {
    v.as_array().into_iter().flatten().filter_map(|x| x.as_str().map(str::to_string)).collect()
}
