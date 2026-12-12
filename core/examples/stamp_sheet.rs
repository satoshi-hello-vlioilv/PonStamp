//! 印影の見本帳（Rust の描き方で、種類 × かすれの強さを 1 枚に並べる）。見た目を目で確かめるための道具。
//!
//!     cargo run -p ps-core --example stamp_sheet -- <出力.png>

use ps_core::stamp::{render, Kind, Opts, Settings};
use tiny_skia::{Color, Pixmap, PixmapPaint, Transform};

fn main() {
    let out = std::env::args().nth(1).unwrap_or_else(|| "stamp-sheet.png".into());
    let cell = 220_u32;
    let ks = [0.0, 10.0, 30.0, 50.0, 100.0];
    let kinds = [Kind::Mitome, Kind::Date, Kind::Square];
    let mut sheet = Pixmap::new(cell * ks.len() as u32, cell * kinds.len() as u32).unwrap();
    sheet.fill(Color::WHITE);
    for (r, kind) in kinds.into_iter().enumerate() {
        for (c, k) in ks.into_iter().enumerate() {
            let mut s = Settings { kind, kasure: k, seed: 3, ..Settings::default() };
            s.name = "山田".into();
            let pm = render(&s, cell - 10, Opts { today: chrono::NaiveDate::from_ymd_opt(2026, 11, 4), ..Opts::default() }, None);
            sheet.draw_pixmap(
                (c as u32 * cell + 5) as i32,
                (r as u32 * cell + 5) as i32,
                pm.as_ref(),
                &PixmapPaint::default(),
                Transform::identity(),
                None,
            );
        }
    }
    sheet.save_png(&out).expect("書けません");
    println!("{out}");
}
