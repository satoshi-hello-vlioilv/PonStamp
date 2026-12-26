//! 画面の撮影（窓を出さずに描いて PNG にする）。
//!
//!     cargo run -p ponstamp-ui --example shoot -- <出力フォルダ> [--scenes home,capture] [--sizes 1728x1152,1536x864,1280x720] [--first]
//!
//! 大きさは利用者の PC と同じ（2160×1440・表示倍率 125% → 1728×1152 の論理 px を 1.25 倍で描く）。窓だけが答えること（保存・常駐・
//! ショートカット・更新・配布）は作り物の窓（ps_ui::demo::Demo）が答える。撮った画像は `<場面>-<幅>.png`。
//! 場面ごとに新しい窓で撮る（前の場面の状態を持ち越さない）。場面は ps_ui::scenes::NAMES（窓の中）と SEPARATE（撮る所を選ぶ幕・知らせの札）。

use gpui::{px, size, HeadlessAppContext};
use ps_ui::demo::Demo;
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
    let want: Option<Vec<String>> = arg("--scenes").map(|s| s.split(',').map(str::to_string).collect());
    let first = args.iter().any(|a| a == "--first");
    std::fs::create_dir_all(&out).expect("出力フォルダを作れません");
    let font = ps_ui::theme::ui_font();
    let mut failed = 0;
    use ps_ui::scenes::{NAMES, SEPARATE};
    for name in NAMES.iter().chain(SEPARATE).copied() {
        if want.as_ref().is_some_and(|w| !w.iter().any(|x| x == name)) {
            continue;
        }
        let apart = SEPARATE.contains(&name);
        // 知らせの札は、札の大きさの窓
        let card = [ps_ui::card::CARD];
        for &(w, h) in if name.starts_with("card") { &card[..] } else { &sizes[..] } {
            let ts = Arc::new(gpui_wgpu::CosmicTextSystem::new(&font));
            let mut cx = HeadlessAppContext::with_platform(ts, Arc::new(ps_ui::Assets), gpui_platform::current_headless_renderer);
            let version = env!("CARGO_PKG_VERSION");
            let win = cx
                .open_window(size(px(w), px(h)), move |window, cx| {
                    ps_ui::init(cx);
                    let demo: Arc<dyn ps_ui::api::Backend> =
                        if first { Arc::new(Demo::first(version)) } else { Arc::new(Demo::new(version)) };
                    ps_ui::connect(cx, demo);
                    if apart {
                        ps_ui::scenes::separate(name, window, cx)
                    } else {
                        ps_ui::main_view(window, cx)
                    }
                })
                .expect("窓を作れません");
            cx.simulate_window_scale_factor_change(win.into(), ps_ui::scenes::SCALE);
            cx.run_until_parked();
            cx.advance_clock(Duration::from_millis(400));
            cx.run_until_parked();
            if !apart {
                cx.update_window(win.into(), |_, window, cx| ps_ui::scenes::run(name, window, cx)).expect("場面を動かせません");
            }
            for _ in 0..6 {
                cx.run_until_parked();
                cx.advance_clock(Duration::from_millis(200));
                std::thread::sleep(Duration::from_millis(40));
            }
            cx.run_until_parked();
            match cx.capture_screenshot(win.into()) {
                Ok(img) => {
                    let f = out.join(format!("{name}-{}.png", w as u32));
                    img.save(&f).expect("画像を書けません");
                    println!("{}", f.display());
                }
                Err(e) => {
                    eprintln!("{name}-{w}: 撮れません: {e}");
                    failed += 1;
                }
            }
        }
    }
    if failed > 0 {
        std::process::exit(1);
    }
}
