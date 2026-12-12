//! 印影（印の設定・日付の書式・字体・描き方・かすれ）。窓にも画面にも依らない。
//!
//! 描く道は Rust の 1 つだけ:
//! 画面のプレビューも、コピー・保存する PNG も、評価の試験も `render` を通る。

pub mod datefmt;
pub mod draw;
pub mod font;
pub mod kasure;
pub mod settings;

pub use datefmt::{format_date, legacy_tpl, DATE_PRESETS, DATE_TOKENS};
pub use draw::{render, Note, Opts, Parts, MAX_DISTORT};
pub use font::FontBook;
pub use settings::{Kind, Settings};

/// 書き出す PNG（透明な地に印。解像度つき）。画面のプレビューと同じ描き方。
pub fn export_png(s: &Settings) -> Result<Vec<u8>, String> {
    let pm = render(s, s.export_px(), Opts::default(), None);
    let png = pm.encode_png().map_err(|e| format!("画像を作れません: {e}"))?;
    crate::pngx::with_dpi(&png, s.dpi)
}
