//! 画面の撮影（窓を出さずに描いて PNG にする。版 1.5 までの tools/ui-check.mjs・ui-variants.mjs の代わり）。
//!
//!     cargo run -p ponstamp-ui --example shoot -- <出力フォルダ> [--sizes 1728x1152,1536x864,1280x720]
//!
//! 大きさは利用者の PC と同じ（2160×1440・表示倍率 125% → 1728×1152 の論理 px を 1.25 倍で描く）。撮った画像は `<場面>-<幅>.png`。

use gpui::{px, size, HeadlessAppContext};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

fn parse_size(s: &str) -> Option<(f32, f32)> {
    let (w, h) = s.split_once('x')?;
    Some((w.parse().ok()?, h.parse().ok()?))
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let out = PathBuf::from(args.get(1).cloned().unwrap_or_else(|| "shots".into()));
    let arg = |n: &str| args.iter().position(|a| a == n).and_then(|i| args.get(i + 1)).cloned();
    let sizes: Vec<(f32, f32)> =
        arg("--sizes").unwrap_or_else(|| "1728x1152,1536x864,1280x720".into()).split(',').filter_map(parse_size).collect();
    std::fs::create_dir_all(&out).expect("出力フォルダを作れません");
    let font = std::env::var("PS_UI_FONT").unwrap_or_else(|_| "IPAPGothic".into());
    let mut failed = 0;
    for &(w, h) in &sizes {
        let ts = Arc::new(gpui_wgpu::CosmicTextSystem::new(&font));
        let mut cx = HeadlessAppContext::with_platform(ts, Arc::new(ps_ui::Assets), gpui_platform::current_headless_renderer);
        let win = cx
            .open_window(size(px(w), px(h)), move |window, cx| {
                ps_ui::init(cx);
                ps_ui::main_view(window, cx)
            })
            .expect("窓を作れません");
        cx.simulate_window_scale_factor_change(win.into(), 1.25);
        cx.run_until_parked();
        cx.advance_clock(Duration::from_millis(300));
        cx.run_until_parked();
        match cx.capture_screenshot(win.into()) {
            Ok(img) => {
                let f = out.join(format!("start-{}.png", w as u32));
                img.save(&f).expect("画像を書けません");
                println!("{}", f.display());
            }
            Err(e) => {
                eprintln!("start-{w}: 撮れません: {e}");
                failed += 1;
            }
        }
    }
    if failed > 0 {
        std::process::exit(1);
    }
}
