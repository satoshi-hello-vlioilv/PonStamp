//! 色と文字の決まり（同じ物は同じ色）。
//!
//! 画面のどこでも `rgb(pal::ACCENT)` のように名前で使う（色の値を画面のコードに直書きしない）。
//! 字の大きさは `fs::MD`（14px）が本文。11px 未満は使わない（CLAUDE.md の減点）。

use gpui::{px, App, Hsla, Pixels, SharedString};
use std::sync::atomic::{AtomicU32, Ordering};

/// 色（0xRRGGBB。透けた色だけ 0xRRGGBBAA で `rgba` に渡す）。明るい画面の値。
pub mod pal {
    // 地と面
    pub const BG: u32 = 0xf5f6f8;
    pub const PANEL: u32 = 0xffffff;
    pub const CHIP: u32 = 0xeff1f4;
    pub const LINE: u32 = 0xe2e5ea;
    pub const CHIP_LINE: u32 = 0xc9ced6;
    // 字
    pub const TEXT: u32 = 0x1d2330;
    pub const MUTED: u32 = 0x5c667a;
    // 主の色（印の朱）と、押せる所・つまみ・入力の枠（青）
    pub const ACCENT: u32 = 0xc8323a;
    pub const ACCENT_HOVER: u32 = 0xb02a32;
    // 選んでいる札の薄い地（朱）
    pub const ACCENT_SOFT: u32 = 0xfbecec;
    // 道具の色（画面キャプチャ。電子印は朱）と薄い地
    pub const CAPTURE: u32 = 0x0f6f78;
    pub const CAPTURE_SOFT: u32 = 0xe3f1f2;
    pub const FOCUS: u32 = 0x2f6feb;
    // うまくいっている印（緑）
    pub const GOOD: u32 = 0x1a7f4b;
    // 塗った地の上の字・つまみの玉
    pub const ON_FILL: u32 = 0xffffff;
    // 右下の知らせ（地・失敗の地・ボタンの線）
    pub const TOAST: u32 = 0x1d2330;
    pub const TOAST_ERR: u32 = 0x8a1c22;
    pub const TOAST_LINE: u32 = 0xaab1bf;
    // 透けた色（重ねて出す窓の後ろの幕・切り替えの札に指を乗せた地）
    pub const VEIL: u32 = 0x1d233066;
    pub const SEG_HOVER: u32 = 0xffffff88;
    // 撮る所を選ぶ幕（選んでいない所の暗がり・選んだ所の枠）
    pub const SHADE: u32 = 0x0b0f1799;
    pub const PICK: u32 = 0x3fd0dc;
    // 印の地（白紙と、透明を示す市松）
    pub const PAPER: u32 = 0xffffff;
    pub const CK1: u32 = 0xe9ecf0;
    pub const CK2: u32 = 0xffffff;
}

/// 字の大きさ（px）。
pub mod fs {
    pub const XS: f32 = 12.0;
    pub const SM: f32 = 13.0;
    pub const MD: f32 = 14.0;
    pub const LG: f32 = 16.0;
}

/// 角の丸み。
const RADIUS: f32 = 9.0;

/// 画面の字体（Windows は Yu Gothic UI。ほかの OS は入っている日本語の字体）。
pub fn ui_font() -> SharedString {
    if cfg!(windows) {
        "Yu Gothic UI".into()
    } else {
        std::env::var("PS_UI_FONT").map_or("IPAPGothic".into(), Into::into)
    }
}

/// 数の字体（等幅。Windows は Consolas）。
pub fn mono_font() -> SharedString {
    if cfg!(windows) {
        "Consolas".into()
    } else {
        "DejaVu Sans Mono".into()
    }
}

/// 部品集（gpui-component）の色と字を、PonStamp の決まりに合わせる。
pub fn apply(cx: &mut App) {
    use gpui_component::theme::Theme;
    let t = Theme::global_mut(cx);
    let c = |v: u32| -> Hsla { gpui::rgb(v).into() };
    t.font_family = ui_font();
    t.font_size = u(fs::MD);
    t.mono_font_family = mono_font();
    t.mono_font_size = u(fs::SM);
    t.radius = px(7.0);
    t.radius_lg = px(RADIUS);
    t.shadow = false;
    t.colors.background = c(pal::PANEL);
    t.colors.foreground = c(pal::TEXT);
    t.colors.border = c(pal::LINE);
    t.colors.input = c(pal::LINE);
    t.colors.primary = c(pal::ACCENT);
    t.colors.primary_foreground = c(pal::PANEL);
    t.colors.ring = c(pal::FOCUS);
    t.colors.muted = c(pal::CHIP);
    t.colors.muted_foreground = c(pal::MUTED);
    t.colors.slider_bar = c(pal::ACCENT);
    t.colors.slider_thumb = c(pal::PANEL);
    t.colors.popover = c(pal::PANEL);
    t.colors.popover_foreground = c(pal::TEXT);
    t.colors.secondary = c(pal::PANEL);
    t.colors.secondary_foreground = c(pal::TEXT);
}

/// 画面の文字の大きさ（%。窓の右上の − 100% ＋）。画面全体の大きさがこの倍率で変わる（`u` を通す物はすべて）。
static ZOOM: AtomicU32 = AtomicU32::new(100);

/// 画面の倍率を決める（%）。
pub fn set_zoom(percent: u32) {
    ZOOM.store(percent.clamp(50, 300), Ordering::Relaxed);
}

fn zoom() -> u32 {
    ZOOM.load(Ordering::Relaxed)
}

/// px の短い書き方（画面のコードで `u(8.)`）。画面の倍率をかける。
pub fn u(v: f32) -> Pixels {
    px(v * zoom() as f32 / 100.0)
}
