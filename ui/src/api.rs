//! 窓への問い合わせ（画面は JSON の答えをそのまま読む）。
//!
//! 窓（exe）は本物の保存・クリップボード・更新・配布で、撮影の道具と試験は作り物の答えで、同じ画面を動かす。
//! どれも裏の糸から呼ぶ（共有・BOX に触る物は遅い。画面の糸を止めない）。失敗は利用者に見せる日本語の文で返す。

use gpui::{App, Context, Global, Task};
pub use ps_core::fleet::Order;
use ps_core::shot::text::Word;
use serde_json::{Map, Value};
use std::path::Path;
use std::sync::Arc;
use tiny_skia::Pixmap;

pub type Res<T> = Result<T, String>;

/// 画面の撮り方（番号は `ps_core::hotkey::ACTIONS` の並びと同じ）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Take {
    /// 引いて範囲を選ぶ・押して窓を選ぶ
    Region,
    /// 指のある画面の全体（選ばない）
    Full,
    /// 前に撮った範囲と同じ所
    Repeat,
}

impl Take {
    pub const ALL: [Take; 3] = [Take::Region, Take::Full, Take::Repeat];

    /// 言葉と、設定のキー。
    pub fn action(self) -> &'static ps_core::hotkey::Action {
        &ps_core::hotkey::ACTIONS[self as usize]
    }

    /// 呼び出しの名前（通知領域のメニューの行）。
    pub fn key(self) -> &'static str {
        ["region", "full", "repeat"][self as usize]
    }

    pub fn of_key(key: &str) -> Option<Take> {
        Take::ALL.into_iter().find(|t| t.key() == key)
    }
}

/// 保存先（電子印と画面キャプチャで分ける）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Folder {
    Stamp,
    Capture,
}

impl Folder {
    /// 設定のキー。
    pub fn key(self) -> &'static str {
        match self {
            Folder::Stamp => "outputDir",
            Folder::Capture => "captureDir",
        }
    }
}

pub trait Backend: Send + Sync + 'static {
    /// 起動のときに画面が読む物（設定・登録した印・アプリの様子）。
    fn load(&self) -> Value;
    fn save_last(&self, value: Value) -> Res<()>;
    fn save_presets(&self, value: Value) -> Res<()>;
    fn set_settings(&self, patch: Map<String, Value>) -> Res<Value>;
    /// PNG で保存する（PNG は解像度つき）。name が無ければ、設定の「名前の決まり」で付ける。→ 保存したファイルの場所
    fn save_png(&self, png: Vec<u8>, name: Option<&str>, dpi: u32, to: Folder) -> Res<String>;
    /// 撮った画像を次に保存するときの名前（いまの決まりと、保存先にある物から）。
    fn next_name(&self) -> Res<String>;
    /// 画像をクリップボードへ。→ 窓が置いたなら、その中身の番号（None なら画面が自分の仕組みで置く）
    fn copy_png(&self, png: Vec<u8>, dpi: u32) -> Res<Option<u32>>;
    /// 画像に写っている字を読む（この PC の中だけで。Windows に入っている読み取り）。
    fn read_text(&self, image: &Pixmap) -> Res<Vec<Word>>;
    /// 撮ったときに自動で置いた物を片付ける: クリップボード（copied の番号のままなら空にする。ほかの物をコピーしていれば触らない）と、
    /// 自動で保存したファイル。
    fn discard(&self, copied: Option<u32>, file: Option<&str>) -> Res<()>;
    fn open_folder(&self, which: Folder) -> Res<()>;
    /// 印を押した PDF を、元の PDF（from）の隣に別の名前で保存する（隣に置けなければ、電子印の保存先に）。→ 保存したファイルの場所
    fn save_pdf(&self, from: &Path, body: Vec<u8>) -> Res<String>;
    /// 保存したファイルの場所を、OS のフォルダの窓で見せる（Windows では、そのファイルを選んだ形で）。
    fn reveal(&self, file: &Path) -> Res<()>;
    /// 画面を撮る（この窓を隠し、delay 秒待ってから写す）。撮れた物は窓が `MainView::take_shot` へ渡す。
    fn capture(&self, take: Take, delay: u64) -> Res<()>;
    /// ショートカットキーを休ませる（設定で新しい組み合わせを打つ間、押したキーが撮影に取られないように）。
    fn pause_hotkeys(&self, pause: bool) -> Res<()>;
    /// Windows の画面キャプチャのキー（Shift+Windows+S）の様子: {can, on: 入れたか, chosen: Windows がこのアプリを開くか}。
    fn snip_key(&self) -> Res<Value>;
    /// そのキーで開く候補に入れる・外す（入れると、Windows の「既定のアプリ」も開く。入れてあるときに入れると、開くだけ）。→ 様子
    fn set_snip_key(&self, on: bool) -> Res<Value>;
    fn set_autostart(&self, on: bool) -> Res<Value>;
    fn update_check(&self) -> Res<()>;
    fn update_apply(&self) -> Res<()>;
    fn probe_source(&self, value: &str) -> Res<Value>;
    fn shortcut_make(&self) -> Res<Value>;
    fn shortcut_decline(&self) -> Res<()>;
    /// 配布の画面。cached なら、覚えている答えがあればそれをすぐ返す（checkedAt に確かめた時刻）。
    fn release_view(&self, cached: bool) -> Res<Value>;
    /// 置いている・写している最中の進み具合（{stage, done, total}。していなければ null）。
    fn release_progress(&self) -> Value;
    fn release_place(&self, name: &str, zip: Vec<u8>) -> Res<Value>;
    fn release_distribute(&self, version: &str) -> Res<Value>;
    fn release_remove(&self, version: &str) -> Res<Value>;
    /// 配っている版に推奨の札を付ける・外す（この版でない PC に、更新を促す知らせを出す）。
    fn release_recommend(&self, version: &str, on: bool) -> Res<Value>;
    /// 置き場を to に変えられるか → {mode: copy/switch/empty, app, files, bytes}。
    fn place_plan(&self, to: &str, copy: bool) -> Res<Value>;
    /// 置き場を変える（写して、前の置き場に引っ越し先を残し、この PC の設定も変える）→ 知らせの並び。
    fn place_move(&self, to: &str, copy: bool) -> Res<Value>;
    /// 権限の表 → {rows, me, place}。
    fn access_view(&self) -> Res<Value>;
    /// 権限の行を足す（id が空）・直す・消す（remove）→ {rows, me, id} か、ほかの人が先に直していれば {conflict: いまの行}。
    fn access_change(&self, row: Value, remove: bool) -> Res<Value>;
    /// 利用状況 → {items, latest, distributed, me, place}。
    fn fleet_view(&self) -> Res<Value>;
    /// 使用の履歴（新しい順。key があればその PC だけ）→ {items, more, historyDays}。
    fn fleet_sessions(&self, key: Option<&str>, limit: usize) -> Res<Value>;
    /// 指示を出す → {done, skipped: [{key, why}]}。
    fn fleet_order(&self, order: Order, keys: &[String], reason: &str) -> Res<Value>;
    /// 使わなくなった PC の記録を消す。
    fn fleet_forget(&self, key: &str) -> Res<()>;
    /// 履歴を残す日数を変え、古い記録を消す → 消した起動の数。
    fn fleet_keep(&self, days: i64) -> Res<usize>;
    /// 管理者の指示を、いま確かめ直す。
    fn order_recheck(&self) -> Res<()>;
    /// 更新の指示を 1 回だけ 5 分延ばす → いまの自分の様子。
    fn order_delay(&self) -> Res<Value>;
    /// 窓を前に出す（手前に留めた画像の「書き込む」）。
    fn show(&self);
    /// アプリを終える。
    fn quit(&self);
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

/// 裏の糸で窓に頼み、答え（失敗も）を、頼んだ画面が受ける。
pub fn ask<V: 'static, T: Send + 'static>(
    cx: &mut Context<V>,
    work: impl FnOnce(&dyn Backend) -> Res<T> + Send + 'static,
    done: impl FnOnce(&mut V, Res<T>, &mut Context<V>) + 'static,
) {
    let t = run(cx, work);
    cx.spawn(async move |this, cx| {
        let r = t.await;
        this.update(cx, |me, cx| done(me, r, cx)).ok();
    })
    .detach();
}

/// 窓の答えの、文の並び（文でない物は飛ばす。無ければ空）。
pub fn strings(v: &Value) -> Vec<String> {
    v.as_array().into_iter().flatten().filter_map(|x| x.as_str().map(str::to_string)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takes_match_the_hotkey_actions() {
        assert_eq!(Take::ALL.len(), ps_core::hotkey::ACTIONS.len());
        assert_eq!(Take::ALL.map(|t| t.action().key), ["hotkeyRegion", "hotkeyFull", "hotkeyRepeat"]);
        for t in Take::ALL {
            assert_eq!(Take::of_key(t.key()), Some(t));
        }
    }
}
