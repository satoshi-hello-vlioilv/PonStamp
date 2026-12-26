//! アイコン（app/stamp.ico）を図形から描いて書き出す。
//!
//! 絵を手で持たず、ここの決まり（256 の升目の上の形）から、使う大きさごとに描く。小さい大きさ（24px 以下）は、
//! 線を太くして細部を省く（縮めた絵を使い回すと、タスクバーやエクスプローラーでつぶれて見える）。

use ps_core::stamp::font::FontBook;
use std::path::Path as File;
use tiny_skia::{Color, FillRule, LineCap, LineJoin, Paint, Path, PathBuilder, Pixmap, Rect, Stroke, Transform};

/// .ico に入れる大きさ（Windows が使う物。256 はエクスプローラーの特大と、窓の見出しが使う）。
pub const SIDES: [u32; 8] = [16, 20, 24, 32, 40, 48, 64, 256];

/// 印の朱（画面の主の色と同じ）
const RED: u32 = 0xc8323a;
/// 撮る道具の青緑（画面の色より明るい。暗いタスクバーの上でも沈まない）
const TEAL: u32 = 0x178792;
const WHITE: u32 = 0xffffff;

/// 256 の升目の上で描く筆。
struct Pen {
    pm: Pixmap,
    t: Transform,
}

impl Pen {
    fn paint(c: u32) -> Paint<'static> {
        let mut p = Paint { anti_alias: true, ..Default::default() };
        p.set_color(Color::from_rgba8((c >> 16) as u8, (c >> 8) as u8, c as u8, 255));
        p
    }

    fn fill(&mut self, path: &Path, c: u32) {
        self.pm.fill_path(path, &Self::paint(c), FillRule::Winding, self.t, None);
    }

    fn line(&mut self, path: &Path, c: u32, w: f32) {
        let s = Stroke { width: w, line_cap: LineCap::Round, line_join: LineJoin::Round, ..Default::default() };
        self.pm.stroke_path(path, &Self::paint(c), &s, self.t, None);
    }

    fn disc(&mut self, x: f32, y: f32, r: f32, c: u32) {
        self.fill(&PathBuilder::from_circle(x, y, r).expect("丸"), c);
    }

    /// 「印」の字を、(x, y) を中心に高さ h で書く。
    fn seal_char(&mut self, x: f32, y: f32, h: f32, c: u32) {
        let chain = FontBook::system().chain_of(&["Yu Gothic", "Meiryo", "IPAexGothic", "IPAGothic", "IPAPGothic"]);
        if let Some(p) = chain.path_of("印") {
            let b = p.bounds();
            let k = h / b.height();
            let t = Transform::from_translate(x, y).pre_scale(k, k).pre_translate(-b.left() - b.width() / 2.0, -b.top() - b.height() / 2.0);
            if let Some(p) = p.transform(t) {
                self.fill(&p, c);
                self.line(&p, c, h * 0.05); // 太らせる（細い字体でも、小さく見て読める）
            }
        }
    }
}

/// 角の丸い四角。
fn round(x: f32, y: f32, w: f32, h: f32, r: f32) -> Path {
    let k = r * 0.5523;
    let mut p = PathBuilder::new();
    p.move_to(x + r, y);
    p.line_to(x + w - r, y);
    p.cubic_to(x + w - r + k, y, x + w, y + r - k, x + w, y + r);
    p.line_to(x + w, y + h - r);
    p.cubic_to(x + w, y + h - r + k, x + w - r + k, y + h, x + w - r, y + h);
    p.line_to(x + r, y + h);
    p.cubic_to(x + r - k, y + h, x, y + h - r + k, x, y + h - r);
    p.line_to(x, y + r);
    p.cubic_to(x, y + r - k, x + r - k, y, x + r, y);
    p.close();
    p.finish().expect("角の丸い四角")
}

/// 撮る所を表す四隅のかぎ（中心 128・端まで half・腕の長さ arm）。
fn corners(half: f32, arm: f32) -> Path {
    let mut p = PathBuilder::new();
    for (sx, sy) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
        let (x, y) = (128.0 + sx * half, 128.0 + sy * half);
        p.move_to(x - sx * arm, y);
        p.line_to(x, y);
        p.line_to(x, y - sy * arm);
    }
    p.finish().expect("四隅")
}

/// 撮った画面（青緑の地に、白い窓と撮る枠）に、朱の印を押した絵。
fn design(p: &mut Pen, small: bool) {
    p.fill(&round(8., 8., 240., 240., 56.), TEAL);
    let (half, arm, w) = if small { (72., 40., 26.) } else { (74., 40., 16.) };
    p.line(&corners(half, arm), WHITE, w);
    let (x, y, r) = if small { (156., 156., 74.) } else { (158., 158., 72.) };
    p.disc(x, y, r + 14., TEAL);
    p.disc(x, y, r, WHITE);
    p.disc(x, y, r - 8., RED);
    if small {
        p.disc(x, y, 28., WHITE);
    } else {
        p.seal_char(x, y, 80., WHITE);
    }
}

fn draw(side: u32) -> Pixmap {
    let k = side as f32 / 256.0;
    let mut p = Pen { pm: Pixmap::new(side, side).expect("大きさ"), t: Transform::from_scale(k, k) };
    design(&mut p, side <= 24);
    p.pm
}

/// .ico の中身（目次と、大きさごとの PNG）。
fn ico(sides: &[u32]) -> Result<Vec<u8>, String> {
    let bodies: Vec<Vec<u8>> = sides.iter().map(|s| draw(*s).encode_png().map_err(|e| e.to_string())).collect::<Result<_, _>>()?;
    let mut out = [0u16, 1, sides.len() as u16].map(u16::to_le_bytes).concat();
    let mut off = 6 + 16 * sides.len();
    for (s, b) in sides.iter().zip(&bodies) {
        let side = if *s >= 256 { 0 } else { *s as u8 };
        out.extend([side, side, 0, 0, 1, 0, 32, 0]);
        out.extend((b.len() as u32).to_le_bytes());
        out.extend((off as u32).to_le_bytes());
        off += b.len();
    }
    out.extend(bodies.concat());
    Ok(out)
}

/// 書き出す。sheet があれば、明るい地と暗い地に大きさを並べた見本（PNG）も書く。
pub fn write(to: &File, sheet: Option<&File>) -> Result<(), String> {
    std::fs::write(to, ico(&SIDES)?).map_err(|e| format!("{}: {e}", to.display()))?;
    let Some(sheet) = sheet else { return Ok(()) };
    let wide = SIDES.iter().sum::<u32>() + 24 * (SIDES.len() as u32 + 1);
    let mut pm = Pixmap::new(wide, 2 * 304).ok_or("見本の大きさ")?;
    for (i, ground) in [0xf3f3f3, 0x202020].into_iter().enumerate() {
        let y = 304 * i as i32;
        pm.fill_rect(Rect::from_xywh(0.0, y as f32, wide as f32, 304.0).ok_or("見本")?, &Pen::paint(ground), Transform::identity(), None);
        let mut x = 24;
        for s in SIDES {
            let at = y + (304 - s as i32) / 2;
            pm.draw_pixmap(x, at, draw(s).as_ref(), &Default::default(), Transform::identity(), None);
            x += s as i32 + 24;
        }
    }
    let png = pm.encode_png().map_err(|e| e.to_string())?;
    std::fs::write(sheet, png).map_err(|e| format!("{}: {e}", sheet.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_size_is_in_the_file_and_draws_something() {
        let b = ico(&SIDES).unwrap();
        assert_eq!(u16::from_le_bytes([b[4], b[5]]) as usize, SIDES.len());
        for (i, s) in SIDES.iter().enumerate() {
            let e = &b[6 + 16 * i..22 + 16 * i];
            assert_eq!(e[0] as u32, s % 256);
            let (n, at) = (u32::from_le_bytes(e[8..12].try_into().unwrap()), u32::from_le_bytes(e[12..16].try_into().unwrap()));
            let png = ps_core::pngx::decode(&b[at as usize..(at + n) as usize]).unwrap();
            assert_eq!((png.width, png.height), (*s, *s));
        }
    }
}
