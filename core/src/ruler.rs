//! 貼り付けの大きさを確かめる「ものさし」の絵（試しの PNG）。
//!
//! 印と同じ道（コピー・PNG 保存）を通し、Office に貼った幅が MM になるかを見る。
//!   - 幅 MM（50mm）・高さ HEIGHT（16mm）を、解像度 dpi の画素で描く（画素の数 = mm ÷ 25.4 × dpi。印の export_px と同じ式）
//!   - 1mm ごとの短い線・5mm の中くらいの線・10mm の長い線と数（cm）。枠の幅がちょうど MM
//!   - 地は白（透明だと貼り付け先の地に紛れて端が見えない）
//!
//! 精度は下の試験が確かめる（画素の数・目盛りの間隔）。

use crate::pngx;
use crate::stamp::font::{Chain, FontBook, FS};
use tiny_skia::{Color, FillRule, Paint, Pixmap, Rect, Stroke, Transform};

pub const RULER_MM: f32 = 50.0;
const HEIGHT_MM: f32 = 16.0;

/// mm → いまの解像度の画素。
fn ruler_px(dpi: u32, mm: f32) -> u32 {
    (mm / 25.4 * dpi as f32).round() as u32
}

/// 数字の字体の並び（ゴシック系を先に）。
fn gothic(book: &FontBook) -> Chain<'_> {
    book.chain_of(&["Yu Gothic UI", "Meiryo UI", "Yu Gothic", "Meiryo", "IPAPGothic", "IPAGothic", "Noto Sans CJK JP", "DejaVu Sans"])
}

/// 解像度つきの PNG（印の stamp::export_png と同じ形）。
pub fn export_png(dpi: u32) -> Result<Vec<u8>, String> {
    pngx::encode(&draw_ruler(dpi), dpi)
}

/// 解像度 dpi のものさしを描く（白地・不透明）。
pub fn draw_ruler(dpi: u32) -> Pixmap {
    let w = ruler_px(dpi, RULER_MM);
    let h = ruler_px(dpi, HEIGHT_MM);
    let k = w as f32 / RULER_MM; // 1mm の画素
    let mut pm = Pixmap::new(w, h).expect("ものさしの大きさ");
    pm.fill(Color::WHITE);
    let mut ink = Paint::default();
    ink.set_color_rgba8(0x11, 0x11, 0x11, 255);
    ink.anti_alias = false;
    let line = (k * 0.15).round().max(1.0);
    let rect = |pm: &mut Pixmap, x: f32, y: f32, rw: f32, rh: f32| {
        if let Some(r) = Rect::from_xywh(x, y, rw, rh) {
            pm.fill_rect(r, &ink, Transform::identity(), None);
        }
    };
    let (wf, hf) = (w as f32, h as f32);
    // 枠（外の縁がちょうど 0〜MM。線は内側に引く）
    rect(&mut pm, 0.0, 0.0, wf, line);
    rect(&mut pm, 0.0, hf - line, wf, line);
    rect(&mut pm, 0.0, 0.0, line, hf);
    rect(&mut pm, wf - line, 0.0, line, hf);
    // 目盛り: i mm の線の中心を i × k に置く（両端は枠の内側に寄せる）
    for i in 1..RULER_MM as u32 {
        let len = if i % 10 == 0 {
            7.0
        } else if i % 5 == 0 {
            5.0
        } else {
            3.0
        } * k;
        rect(&mut pm, (i as f32 * k - line / 2.0).round(), 0.0, line, len.round());
    }
    // 数（cm）と「枠の幅 50 mm」
    let book = FontBook::system();
    let chain = gothic(book);
    let text = |pm: &mut Pixmap, s: &str, size: f32, cx: f32, base: f32, bold: bool| {
        let (Some(path), adv) = (chain.path_of(s), chain.advance_of(s)) else { return };
        let sc = size / FS;
        let at = Transform::from_translate(cx - adv * sc / 2.0, base).pre_scale(sc, sc);
        let mut p = ink.clone();
        p.anti_alias = true;
        pm.fill_path(&path, &p, FillRule::Winding, at, None);
        if bold {
            pm.stroke_path(&path, &p, &Stroke { width: FS * 0.03, ..Stroke::default() }, at, None);
        }
    };
    for cm in 1..(RULER_MM as u32 / 10) {
        text(&mut pm, &cm.to_string(), 3.2 * k, cm as f32 * 10.0 * k, 10.6 * k, false);
    }
    text(&mut pm, &format!("枠の幅 {} mm", RULER_MM as u32), 2.6 * k, wf / 2.0, 14.4 * k, true);
    pm
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 解像度ごとに正しい画素の数と目盛りの間隔で描ける:
    ///   - 幅の画素 = 50mm ÷ 25.4 × dpi（四捨五入）。PNG に書く解像度（pngx::with_dpi）と合わせて、貼り付け先で 50mm になる
    ///   - 目盛り（1mm ごと 49 本）の位置の誤差: いちばん大きい誤差 ≤ 半画素・平均 ≤ 0.3 画素。幅の誤差 ≤ 半画素
    ///   - 地が白く不透明
    #[test]
    fn the_ruler_is_exact_to_the_pixel() {
        for dpi in [300_u32, 600, 1200] {
            let pm = draw_ruler(dpi);
            let (w, h) = (pm.width() as usize, pm.height() as usize);
            let want = (50.0 / 25.4 * dpi as f64).round() as usize;
            assert_eq!(w, want, "{dpi} dpi の幅");
            assert!((w as f64 - 50.0 / 25.4 * dpi as f64).abs() <= 0.5, "{dpi} dpi の幅の誤差");
            let k = w as f32 / RULER_MM;
            let y = (1.5 * k).round() as usize; // 1mm の線（長さ 3mm）の真ん中の高さ。枠の線より下
            let dark: Vec<bool> = (0..w).map(|x| pm.data()[(y * w + x) * 4] < 128).collect();
            let mut runs: Vec<(usize, usize)> = Vec::new();
            for x in 0..w {
                if dark[x] && (x == 0 || !dark[x - 1]) {
                    runs.push((x, x));
                }
                if dark[x] {
                    runs.last_mut().unwrap().1 = x;
                }
            }
            // 両端の枠を除いた線の中心（画素の中心で数える）→ mm
            let inner: Vec<f64> = runs[1..runs.len() - 1].iter().map(|&(a, b)| ((a + b + 1) as f64 / 2.0) / w as f64 * 50.0).collect();
            assert_eq!(inner.len(), 49, "{dpi} dpi の目盛りの数");
            let px_per_mm = w as f64 / 50.0;
            let errs: Vec<f64> = inner.iter().enumerate().map(|(i, mm)| (mm - (i + 1) as f64).abs() * px_per_mm).collect();
            let mean = errs.iter().sum::<f64>() / errs.len() as f64;
            let max = errs.iter().copied().fold(0.0, f64::max);
            assert!(mean <= 0.3, "{dpi} dpi の位置の誤差 平均 {mean:.2}px");
            assert!(max <= 0.5 + 1e-9, "{dpi} dpi の位置の誤差 最大 {max:.2}px");
            assert!(pm.data().as_chunks::<4>().0.iter().all(|p| p[3] == 255), "{dpi} dpi は不透明");
            assert_eq!(h, (16.0 / 25.4 * dpi as f64).round() as usize);
        }
    }
}
