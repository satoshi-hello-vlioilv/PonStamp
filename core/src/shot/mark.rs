//! 撮った画像への書き込み（ペン・マーカー・矢印・枠・文字・番号・モザイク・印）。
//!
//! 描く道は `draw` の 1 つだけ: 引いている途中の見え方（`patch`）も、書き出す画像（`doc::Doc::output`）も同じ絵になる。

use super::{blit, crop, Area};
use crate::stamp::font::FS;
use crate::stamp::{render, FontBook, Opts, Settings};
use tiny_skia::{BlendMode, FillRule, LineCap, LineJoin, Paint, PathBuilder, Pixmap, PixmapPaint, Rect, Stroke, Transform};

pub type Pt = (f32, f32);

/// 文字の字体（先頭ほど優先。後ろに、この PC の日本語の字体が続く）。
const TEXT_FONTS: [&str; 4] = ["Yu Gothic", "Meiryo", "IPAexGothic", "IPAPGothic"];

/// 太さ・大きさの段（細い・ふつう・太い。表示倍率 100% での基準の画素）。
pub const SIZES: [f32; 3] = [2.0, 4.0, 7.0];
/// 書き込みの色（名前つき。先頭が初めの色）。
pub const COLORS: [(u32, &str); 6] =
    [(0xd6343a, "赤"), (0xf2b705, "黄"), (0x1a7f4b, "緑"), (0x2f6feb, "青"), (0x1d2330, "黒"), (0xffffff, "白")];

/// 書き込みの道具。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    /// 書いた物を選んで動かす・消す
    Select,
    Crop,
    Pen,
    Marker,
    Arrow,
    Frame,
    Text,
    Number,
    Mosaic,
    Stamp,
    /// 書き込まずに、写っている字を読む
    Read,
}

impl Tool {
    /// 画面に並べる順（働きごとの組: 画像そのもの・書き込む・写っている字を扱う）。
    pub const GROUPS: [&[Tool]; 3] = [
        &[Tool::Select, Tool::Crop],
        &[Tool::Frame, Tool::Arrow, Tool::Text, Tool::Number, Tool::Marker, Tool::Pen, Tool::Stamp],
        &[Tool::Mosaic, Tool::Read],
    ];

    pub fn label(self) -> &'static str {
        match self {
            Tool::Select => "選ぶ",
            Tool::Crop => "切り抜き",
            Tool::Pen => "ペン",
            Tool::Marker => "マーカー",
            Tool::Arrow => "矢印",
            Tool::Frame => "枠",
            Tool::Text => "文字",
            Tool::Number => "番号",
            Tool::Mosaic => "モザイク",
            Tool::Stamp => "印",
            Tool::Read => "文字をコピー",
        }
    }

    /// 使い方（その道具を選んでいる間、出しておく）。
    pub fn guide(self) -> &'static str {
        match self {
            Tool::Select => "書いた物をクリックで選ぶ。ドラッグで動かす・Delete で消す",
            Tool::Crop => "残す所をドラッグで囲む",
            Tool::Pen => "ドラッグで線を書く",
            Tool::Marker => "目立たせたい字をドラッグでなぞる",
            Tool::Arrow => "指したい所へ向けてドラッグ",
            Tool::Frame => "囲みたい所をドラッグ",
            Tool::Text => "入れたい所をクリックして、字を打つ",
            Tool::Number => "クリックするたびに ①②③ と順に置く",
            Tool::Mosaic => "隠したい所をドラッグで囲む",
            Tool::Stamp => "印を選び、押したい所をクリック",
            Tool::Read => "コピーしたい文字をドラッグで囲む・クリックでその行",
        }
    }

    /// 色が効く道具か。
    pub fn has_color(self) -> bool {
        !matches!(self, Tool::Select | Tool::Crop | Tool::Mosaic | Tool::Stamp | Tool::Read)
    }

    /// 太さ・大きさが効く道具か。
    pub fn has_size(self) -> bool {
        !matches!(self, Tool::Select | Tool::Crop | Tool::Read)
    }
}

/// 書き込みの形。
#[derive(Debug, Clone, PartialEq)]
pub enum Shape {
    Pen(Vec<Pt>),
    Marker(Vec<Pt>),
    Arrow(Pt, Pt),
    Frame(Pt, Pt),
    Mosaic(Pt, Pt),
    /// 左上の点と字
    Text(Pt, String),
    /// 中心の点と番号
    Number(Pt, u32),
    /// 中心の点と印
    Stamp(Pt, Box<Settings>),
}

/// 書き込み 1 つ。size は基準の画素（段 × 表示倍率）。
#[derive(Debug, Clone, PartialEq)]
pub struct Mark {
    pub shape: Shape,
    pub color: u32,
    pub size: f32,
}

fn paint(color: u32) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color_rgba8((color >> 16) as u8, (color >> 8) as u8, color as u8, 255);
    p.anti_alias = true;
    p
}

fn stroke(width: f32) -> Stroke {
    Stroke { width, line_cap: LineCap::Round, line_join: LineJoin::Round, ..Default::default() }
}

/// 上に載せる字・線の色（地が明るければ黒、暗ければ白）。
fn on(color: u32) -> u32 {
    let [r, g, b] = [(color >> 16) & 255, (color >> 8) & 255, color & 255];
    if r * 299 + g * 587 + b * 114 > 150_000 {
        0x1d2330
    } else {
        0xffffff
    }
}

fn corners(a: Pt, b: Pt) -> (f32, f32, f32, f32) {
    (a.0.min(b.0), a.1.min(b.1), a.0.max(b.0), a.1.max(b.1))
}

fn around(pts: &[Pt], pad: f32) -> (f32, f32, f32, f32) {
    let f = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    let r = pts.iter().fold(f, |r, p| (r.0.min(p.0), r.1.min(p.1), r.2.max(p.0), r.3.max(p.1)));
    (r.0 - pad, r.1 - pad, r.2 + pad, r.3 + pad)
}

impl Mark {
    /// 形の線の太さ。
    fn line(&self) -> f32 {
        match self.shape {
            Shape::Marker(_) => self.size * 5.0,
            _ => self.size,
        }
    }

    /// 字の高さ（文字）。
    pub fn text_px(&self) -> f32 {
        self.size * 4.0 + 10.0 * (self.size / 4.0).min(1.5)
    }

    fn number_radius(&self) -> f32 {
        self.size * 3.0 + 6.0
    }

    fn stamp_side(&self) -> f32 {
        self.size * 20.0
    }

    /// モザイクの 1 ますの辺。
    fn cell(&self) -> i32 {
        (self.size * 3.0).round().max(8.0) as i32
    }

    /// 矢じりの長さ。
    fn head(&self) -> f32 {
        self.size * 4.5 + 4.0
    }

    /// 墨の外枠（線の太さ・字の縁を含む）。
    fn bounds(&self) -> (f32, f32, f32, f32) {
        match &self.shape {
            Shape::Pen(p) | Shape::Marker(p) => around(p, self.line() / 2.0 + 1.0),
            Shape::Arrow(a, b) => around(&[*a, *b], self.head() + self.line()),
            Shape::Frame(a, b) => around(&[*a, *b], self.line() / 2.0 + 1.0),
            Shape::Mosaic(a, b) => corners(*a, *b),
            Shape::Text(p, t) => {
                let h = self.text_px();
                let w = FontBook::system().chain_of(&TEXT_FONTS).advance_of(t) * h / FS;
                (p.0 - h * 0.2, p.1 - h * 0.2, p.0 + w + h * 0.2, p.1 + h * 1.4)
            }
            Shape::Number(p, _) => around(&[*p], self.number_radius() + 2.0),
            Shape::Stamp(p, _) => around(&[*p], self.stamp_side() / 2.0),
        }
    }

    /// 書き換わる画素の四角（画像の外は切る。まったく外・空なら None）。
    pub fn area(&self, whole: Area) -> Option<Area> {
        let (l, t, r, b) = self.bounds();
        if !(l.is_finite() && t.is_finite() && r.is_finite() && b.is_finite()) || r < l || b < t {
            return None;
        }
        let (x, y) = (l.floor() as i32, t.floor() as i32);
        Area { x, y, w: (r.ceil() as i32 - x).max(1), h: (b.ceil() as i32 - y).max(1) }.clip(whole)
    }

    /// 書いたと見なせる大きさか（押しただけの線・空の字は捨てる）。
    pub fn is_real(&self) -> bool {
        let far = |a: &Pt, b: &Pt| (a.0 - b.0).abs().max((a.1 - b.1).abs()) >= 4.0;
        match &self.shape {
            Shape::Pen(p) | Shape::Marker(p) => !p.is_empty(),
            Shape::Arrow(a, b) | Shape::Frame(a, b) | Shape::Mosaic(a, b) => far(a, b),
            Shape::Text(_, t) => !t.trim().is_empty(),
            Shape::Number(..) | Shape::Stamp(..) => true,
        }
    }

    /// ずらした物。
    pub fn moved(&self, dx: f32, dy: f32) -> Mark {
        let m = |p: &Pt| (p.0 + dx, p.1 + dy);
        let shape = match &self.shape {
            Shape::Pen(p) => Shape::Pen(p.iter().map(m).collect()),
            Shape::Marker(p) => Shape::Marker(p.iter().map(m).collect()),
            Shape::Arrow(a, b) => Shape::Arrow(m(a), m(b)),
            Shape::Frame(a, b) => Shape::Frame(m(a), m(b)),
            Shape::Mosaic(a, b) => Shape::Mosaic(m(a), m(b)),
            Shape::Text(p, t) => Shape::Text(m(p), t.clone()),
            Shape::Number(p, n) => Shape::Number(m(p), *n),
            Shape::Stamp(p, s) => Shape::Stamp(m(p), s.clone()),
        };
        Mark { shape, ..*self }
    }

    /// 絵に描く。(ox, oy) は絵の左上が画像のどこか。
    fn draw(&self, pm: &mut Pixmap, ox: f32, oy: f32) {
        let at = Transform::from_translate(-ox, -oy);
        let line = |pm: &mut Pixmap, pts: &[Pt], p: &Paint| {
            let mut pb = PathBuilder::new();
            pb.move_to(pts[0].0, pts[0].1);
            for q in &pts[1..] {
                pb.line_to(q.0, q.1);
            }
            if pts.len() == 1 {
                pb.line_to(pts[0].0 + 0.01, pts[0].1); // 押しただけなら点
            }
            if let Some(path) = pb.finish() {
                pm.stroke_path(&path, p, &stroke(self.line()), at, None);
            }
        };
        match &self.shape {
            Shape::Pen(p) => line(pm, p, &paint(self.color)),
            Shape::Marker(p) => {
                // 下の字が読めるよう、色を薄めて掛け合わせる
                let mix = |c: u32| 255 - (255 - c) * 55 / 100;
                let c = self.color;
                let pale = mix(c >> 16 & 255) << 16 | mix(c >> 8 & 255) << 8 | mix(c & 255);
                line(pm, p, &Paint { blend_mode: BlendMode::Multiply, ..paint(pale) });
            }
            Shape::Arrow(a, b) => {
                let (dx, dy) = (b.0 - a.0, b.1 - a.1);
                let len = dx.hypot(dy).max(0.01);
                let (ux, uy) = (dx / len, dy / len);
                let head = self.head().min(len);
                let neck = (b.0 - ux * head * 0.8, b.1 - uy * head * 0.8);
                line(pm, &[*a, neck], &paint(self.color));
                let (hx, hy) = (b.0 - ux * head, b.1 - uy * head);
                let half = head * 0.55;
                let mut pb = PathBuilder::new();
                pb.move_to(b.0, b.1);
                pb.line_to(hx - uy * half, hy + ux * half);
                pb.line_to(hx + uy * half, hy - ux * half);
                pb.close();
                if let Some(path) = pb.finish() {
                    pm.fill_path(&path, &paint(self.color), FillRule::Winding, at, None);
                }
            }
            Shape::Frame(a, b) => {
                let (l, t, r, btm) = corners(*a, *b);
                if let Some(rect) = Rect::from_ltrb(l, t, r, btm) {
                    pm.stroke_path(&PathBuilder::from_rect(rect), &paint(self.color), &stroke(self.line()), at, None);
                }
            }
            Shape::Mosaic(..) => self.mosaic(pm, ox as i32, oy as i32),
            Shape::Text(p, t) => {
                let h = self.text_px();
                let k = h / FS;
                if let Some(path) = FontBook::system().chain_of(&TEXT_FONTS).path_of(t) {
                    let at = Transform::from_translate(p.0 - ox, p.1 - oy + h).pre_scale(k, k);
                    // 写真や表の上でも読めるよう、字の周りに反対の明るさの縁を付ける
                    pm.stroke_path(&path, &paint(on(self.color)), &stroke(FS * 0.16), at, None);
                    pm.fill_path(&path, &paint(self.color), FillRule::Winding, at, None);
                }
            }
            Shape::Number(p, n) => {
                let r = self.number_radius();
                if let Some(c) = PathBuilder::from_circle(p.0, p.1, r) {
                    pm.fill_path(&c, &paint(self.color), FillRule::Winding, at, None);
                    pm.stroke_path(&c, &paint(on(self.color)), &stroke((self.size * 0.4).max(1.0)), at, None);
                }
                let text = n.to_string();
                let chain = FontBook::system().chain_of(&TEXT_FONTS);
                if let (Some(path), Some(ink)) = (chain.path_of(&text), chain.ink_of(&text)) {
                    let k = (r * 1.1 / ink.height()).min(r * 1.35 / ink.width());
                    let (cx, cy) = ((ink.right - ink.left) / 2.0, (ink.descent - ink.ascent) / 2.0);
                    let at = Transform::from_translate(p.0 - ox, p.1 - oy).pre_scale(k, k).pre_translate(-cx, -cy);
                    pm.fill_path(&path, &paint(on(self.color)), FillRule::Winding, at, None);
                    pm.stroke_path(&path, &paint(on(self.color)), &stroke(FS * 0.04), at, None);
                }
            }
            Shape::Stamp(p, s) => {
                let side = self.stamp_side().round().max(8.0);
                let st = render(s, side as u32, Opts::default(), None);
                let (x, y) = ((p.0 - side / 2.0 - ox).round() as i32, (p.1 - side / 2.0 - oy).round() as i32);
                pm.draw_pixmap(x, y, st.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
            }
        }
    }

    /// 四角の中を、ますごとの平均の色で塗る（ますは画像の左上から数えるので、少しずつ広げてもちらつかない）。
    fn mosaic(&self, pm: &mut Pixmap, ox: i32, oy: i32) {
        let whole = Area::of(pm).moved(ox, oy);
        let Some(a) = self.area(whole) else { return };
        let (n, width) = (self.cell(), pm.width() as usize);
        let data = pm.data_mut();
        let at = |x: i32, y: i32| ((y - oy) as usize * width + (x - ox) as usize) * 4;
        let mut y0 = a.y;
        while y0 < a.y + a.h {
            let y1 = ((y0.div_euclid(n) + 1) * n).min(a.y + a.h);
            let mut x0 = a.x;
            while x0 < a.x + a.w {
                let x1 = ((x0.div_euclid(n) + 1) * n).min(a.x + a.w);
                let mut sum = [0u32; 3];
                for y in y0..y1 {
                    for px in data[at(x0, y)..at(x0, y) + (x1 - x0) as usize * 4].as_chunks::<4>().0 {
                        (0..3).for_each(|c| sum[c] += u32::from(px[c]));
                    }
                }
                let count = ((x1 - x0) * (y1 - y0)) as u32;
                let mean = [(sum[0] / count) as u8, (sum[1] / count) as u8, (sum[2] / count) as u8, 255];
                for y in y0..y1 {
                    data[at(x0, y)..at(x0, y) + (x1 - x0) as usize * 4].as_chunks_mut::<4>().0.fill(mean);
                }
                x0 = x1;
            }
            y0 = y1;
        }
    }

    /// 今の絵の上に描いた後の、書き換わる所だけの絵（引いている途中の見え方。大きな画像でも軽い）。
    pub fn patch(&self, flat: &Pixmap) -> Option<(Area, Pixmap)> {
        let a = self.area(Area::of(flat))?;
        let mut pm = crop(flat, a);
        self.draw(&mut pm, a.x as f32, a.y as f32);
        Some((a, pm))
    }

    /// 絵に焼き込む。
    pub fn bake(&self, flat: &mut Pixmap) {
        if let Some((a, p)) = self.patch(flat) {
            blit(flat, &p, a.x, a.y);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn white() -> Pixmap {
        let mut pm = Pixmap::new(300, 200).unwrap();
        pm.fill(tiny_skia::Color::WHITE);
        // モザイクで混ざるよう、縦じまを引く
        for y in 0..200 {
            for x in (0..300).step_by(2) {
                pm.pixels_mut()[y * 300 + x] = tiny_skia::ColorU8::from_rgba(0, 0, 0, 255).premultiply();
            }
        }
        pm
    }

    fn all() -> Vec<Mark> {
        let shapes = vec![
            Shape::Pen(vec![(20.0, 20.0), (60.0, 80.0), (90.0, 30.0)]),
            Shape::Marker(vec![(100.0, 100.0), (180.0, 100.0)]),
            Shape::Arrow((250.0, 180.0), (150.0, 60.0)),
            Shape::Frame((40.0, 50.0), (200.0, 150.0)),
            Shape::Mosaic((60.0, 60.0), (140.0, 120.0)),
            Shape::Text((50.0, 60.0), "確認 OK".into()),
            Shape::Number((150.0, 100.0), 12),
            Shape::Stamp((150.0, 100.0), Box::default()),
        ];
        shapes.into_iter().map(|shape| Mark { shape, color: COLORS[0].0, size: 4.0 }).collect()
    }

    /// 評価関数: どの道具も、書き換わると言った四角の外を変えず、中は変え、画像は不透明のまま。
    #[test]
    fn every_tool_draws_inside_its_area_only() {
        for m in all() {
            let base = white();
            let a = m.area(Area::of(&base)).unwrap();
            let mut full = base.clone();
            m.draw(&mut full, 0.0, 0.0); // 切り取らずに直に描く（四角が小さすぎれば、外が変わって見つかる）
            let mut changed = 0;
            for y in 0..200 {
                for x in 0..300 {
                    let same = full.pixel(x, y) == base.pixel(x, y);
                    assert!(same || a.contains((x as i32, y as i32)), "{:?}: 四角の外（{x},{y}）を変えた", m.shape);
                    assert_eq!(full.pixel(x, y).unwrap().alpha(), 255, "{:?}: 透けた", m.shape);
                    changed += usize::from(!same);
                }
            }
            assert!(changed > 50, "{:?}: 描けていない（{changed}）", m.shape);
        }
    }

    /// 引いている途中の見え方（patch）と、焼き込んだ物（bake）が同じ。
    #[test]
    fn the_live_view_equals_the_result() {
        for m in all() {
            let base = white();
            let (a, p) = m.patch(&base).unwrap();
            let mut baked = base.clone();
            m.bake(&mut baked);
            assert_eq!(crop(&baked, a).data(), p.data(), "{:?}", m.shape);
        }
    }

    #[test]
    fn the_mosaic_hides_the_detail() {
        let mut pm = white();
        Mark { shape: Shape::Mosaic((60.0, 60.0), (140.0, 120.0)), color: 0, size: 4.0 }.bake(&mut pm);
        let (a, b) = (pm.pixel(100, 90).unwrap(), pm.pixel(101, 90).unwrap());
        assert_eq!(a, b, "隣の画素の違い（細かい字）が消える");
        assert!((100..155).contains(&a.red()), "平均の色: {}", a.red());
        assert_ne!(pm.pixel(150, 90), pm.pixel(151, 90), "外はそのまま");
    }

    #[test]
    fn the_marker_keeps_the_letters_below() {
        let mut pm = white();
        Mark { shape: Shape::Marker(vec![(100.0, 100.0), (180.0, 100.0)]), color: COLORS[1].0, size: 4.0 }.bake(&mut pm);
        assert_eq!(pm.pixel(140, 100).unwrap().red(), 0, "黒い字は黒いまま");
        let paper = pm.pixel(141, 100).unwrap();
        assert!(paper.blue() < 160 && paper.red() > 240, "白い所は色が付く: {paper:?}");
    }

    #[test]
    fn only_real_marks_are_kept_and_moves_shift_the_area() {
        let m = |shape| Mark { shape, color: 0, size: 4.0 };
        assert!(!m(Shape::Arrow((5.0, 5.0), (6.0, 6.0))).is_real(), "押しただけの矢印は捨てる");
        assert!(!m(Shape::Text((0.0, 0.0), "  ".into())).is_real());
        assert!(m(Shape::Arrow((5.0, 5.0), (30.0, 6.0))).is_real());
        let whole = Area { x: 0, y: 0, w: 1000, h: 1000 };
        for a in all() {
            let (p, q) = (a.area(whole).unwrap(), a.moved(200.0, 300.0).area(whole).unwrap());
            assert_eq!(p.moved(200, 300), q, "{:?}", a.shape);
        }
        assert!(m(Shape::Mosaic((-50.0, -50.0), (-10.0, -10.0))).area(whole).is_none(), "画像の外なら描かない");
    }
}
