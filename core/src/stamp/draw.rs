//! 印影を描く（版 1.5 までの app/js/stamp.js の描き方を、同じ数式のまま Rust に移した物）。
//!
//! 画面のプレビューも、書き出す PNG も、この 1 つの道を通る（同じ物は同じ描き方）。
//! 描く単位は 1000（印の一辺）。原点は印の中心。枠と字は別の層に描き（かすれは枠と字で効き方が違う）、最後に重ねる。

use super::font::{Chain, FontBook, FS};
use super::kasure;
use super::settings::{Kind, Settings};
use chrono::NaiveDate;
use tiny_skia::{FillRule, LineCap, LineJoin, Paint, Path, PathBuilder, Pixmap, PixmapPaint, Rect, Stroke, Transform};

/// 字の縦横の伸び縮みの上限（長体・平体）。和文の組版で長体・平体を 70% までに留める慣習（1/0.7 ≈ 1.43）に合わせる。
/// これを超えて枠に合わせると、字が棒のように潰れたり引き伸ばされたりする（stamp の試験が測る）。
pub const MAX_DISTORT: f32 = 1.4;
/// 文字枠合わせの基準字。
const REF: char = '国';

/// どこを描くか（試験が枠と字を分けて測る）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Parts {
    pub frame: bool,
    pub text: bool,
}

impl Parts {
    pub const ALL: Parts = Parts { frame: true, text: true };
    pub const FRAME: Parts = Parts { frame: true, text: false };
    pub const TEXT: Parts = Parts { frame: false, text: true };
}

/// 描き方の選び。
#[derive(Debug, Clone, Copy)]
pub struct Opts {
    pub parts: Parts,
    /// 日付に使う「今日」（試験は決めた日を渡す。無ければ実際の今日）
    pub today: Option<NaiveDate>,
    /// 字の大きさ（%）の上限（試験が上限を外して測るときだけ。無ければ種類ごとの上限）
    pub text_cap: Option<f64>,
}

impl Default for Opts {
    fn default() -> Self {
        Opts { parts: Parts::ALL, today: None, text_cap: None }
    }
}

/// 字ごとの伸び縮みの記録（試験が字のゆがみ・箱の重なりを測る）。
#[derive(Debug, Clone)]
pub struct Note {
    pub text: String,
    pub sx: f32,
    pub sy: f32,
    /// 字の箱 [x0, y0, x1, y1]（描く単位 1000・原点は印の中心）
    pub boxed: [f32; 4],
}

/// 1 つの層（枠か字）を描く道具。canvas の `ctx` と同じ考えで、いまの変換を持って道筋を塗る。
struct Layer<'a> {
    pm: Pixmap,
    base: Transform,
    paint: Paint<'static>,
    chain: &'a Chain<'a>,
    s: &'a Settings,
    parts: Parts,
    date: String,
    /// 字の大きさの倍率
    scale: f32,
    trace: Option<&'a mut Vec<Note>>,
}

fn chars_of(s: &str) -> Vec<char> {
    s.chars().filter(|c| !c.is_whitespace()).collect()
}

/// n 字を cols 列に分けたときの列ごとの字の数（右の列から埋める。最後の列が短い）。
fn column_counts(n: usize, cols: usize) -> Vec<usize> {
    let rows = n.div_ceil(cols);
    (0..cols).map(|c| n.saturating_sub(c * rows).min(rows)).filter(|&v| v > 0).collect()
}

/// 角印の列数（自動）: ゆがみの上限の中で、字が最も大きく描ける並べ方（字の面積 ÷ 箱の面積が最大）。同じなら列の多い方（縦書きの列）。
fn best_columns(n: usize) -> usize {
    let (mut best, mut best_fill) = (1, -1.0_f32);
    for cols in 1..=n {
        let counts = column_counts(n, cols);
        if counts.len() != cols {
            continue;
        }
        let fill: f32 = counts
            .iter()
            .map(|&cnt| {
                let (w, h) = (1.0 / cols as f32, 1.0 / cnt as f32);
                cnt as f32 * (w).min(h * MAX_DISTORT) * (h).min(w * MAX_DISTORT)
            })
            .sum();
        if fill >= best_fill - 1e-9 {
            best = cols;
            best_fill = fill;
        }
    }
    best
}

impl Layer<'_> {
    /// 字の箱（中心 cx・cy・幅 w・高さ h）と伸び縮みを記録する。
    fn note(&mut self, text: &str, (sx, sy): (f32, f32), (cx, cy, w, h): (f32, f32, f32, f32)) {
        if let Some(t) = self.trace.as_deref_mut() {
            t.push(Note { text: text.to_string(), sx, sy, boxed: [cx - w / 2.0, cy - h / 2.0, cx + w / 2.0, cy + h / 2.0] });
        }
    }

    /// 字の箱を字の大きさ（%）に合わせる。小さくするときは箱をその場で縮める（字の間が空く）。
    /// 大きくするときは字の並び全体を印の中心から広げる（箱の位置も同じ倍率で外へ）: 字どうしの間も同じ割合で広がり、字が重ならない。
    fn fit_text(&self, cx: f32, cy: f32, w: f32, h: f32) -> (f32, f32, f32, f32) {
        let k = self.scale;
        if k > 1.0 {
            (cx * k, cy * k, w * k, h * k)
        } else {
            (cx, cy, w * k, h * k)
        }
    }

    fn fill_stroke(&mut self, path: &Path, at: Transform, sw: f32) {
        self.pm.fill_path(path, &self.paint, FillRule::Winding, at, None);
        if sw > 0.0 {
            let stroke = Stroke { width: sw, line_join: LineJoin::Round, line_cap: LineCap::Butt, ..Stroke::default() };
            self.pm.stroke_path(path, &self.paint, &stroke, at, None);
        }
    }

    /// 1 文字を箱（中心 cx・cy・幅 w・高さ h）に合わせて描く。基準字「国」で拡大率を決め、縦長の印鑑らしい字形に。
    fn glyph(&mut self, ch: char, cx: f32, cy: f32, w: f32, h: f32) {
        if !self.parts.text {
            return;
        }
        let (cx, cy, w, h) = self.fit_text(cx, cy, w, h);
        let sw = self.s.bold as f32 * FS / 100.0;
        let Some(r) = self.chain.ink_of(&REF.to_string()) else { return };
        let (rw, rh) = (r.width() + sw, r.height() + sw);
        let (mut sx, mut sy) = (w / rw, h / rh);
        if sy > sx * MAX_DISTORT {
            sy = sx * MAX_DISTORT;
        }
        if sx > sy * MAX_DISTORT {
            sx = sy * MAX_DISTORT;
        }
        self.note(&ch.to_string(), (sx, sy), (cx, cy, w, h));
        let Some(m) = self.chain.ink_of(&ch.to_string()) else { return };
        let Some(path) = self.chain.path_of(&ch.to_string()) else { return };
        let (x, y) = ((m.left - m.right) / 2.0, (m.ascent - m.descent) / 2.0);
        let at = self.base.pre_translate(cx, cy).pre_scale(sx, sy).pre_translate(x, y);
        self.fill_stroke(&path, at, sw);
    }

    /// 横書き 1 行を箱に合わせて描く。字の高さは基準字「国」で決める（平たい「一」などを縦に引き伸ばさない）。
    /// 横には伸ばさず、長い行は MAX_DISTORT まで横に詰め、それでも入らなければ字を小さくする。
    fn line(&mut self, text: &str, cx: f32, cy: f32, w: f32, h: f32) {
        if text.is_empty() || !self.parts.text {
            return;
        }
        let (cx, cy, w, h) = self.fit_text(cx, cy, w, h);
        let sw = self.s.bold as f32 * FS / 100.0;
        let Some(m) = self.chain.ink_of(text) else { return };
        let Some(r) = self.chain.ink_of(&REF.to_string()) else { return };
        let gw = m.width() + sw;
        let rh = r.height() + sw;
        let mut sy = h / rh;
        let sx = (w / gw).min(sy);
        if sy > sx * MAX_DISTORT {
            sy = sx * MAX_DISTORT;
        }
        self.note(text, (sx, sy), (cx, cy, w, h));
        let Some(path) = self.chain.path_of(text) else { return };
        let (x, y) = ((m.left - m.right) / 2.0, (m.ascent - m.descent) / 2.0);
        let at = self.base.pre_translate(cx, cy).pre_scale(sx, sy).pre_translate(x, y);
        self.fill_stroke(&path, at, sw);
    }

    /// 字を W×H の箱へ、右の列から上→下に並べる。短い列も列の高さいっぱいに割り付ける（下に空きのますを作らない）。
    fn columns_of(&mut self, cs: &[char], counts: &[usize], w: f32, h: f32, inset: f32) {
        let mut i = 0;
        for (col, &cnt) in counts.iter().enumerate() {
            let (cw, chh) = (w / counts.len() as f32, h / cnt as f32);
            let x = w / 2.0 - (col as f32 + 0.5) * cw;
            for row in 0..cnt {
                self.glyph(cs[i], x, -h / 2.0 + (row as f32 + 0.5) * chh, cw * inset, chh * inset);
                i += 1;
            }
        }
    }

    fn circle(&mut self, r: f32, lw: f32) {
        if !self.parts.frame {
            return;
        }
        if let Some(p) = PathBuilder::from_circle(0.0, 0.0, r) {
            let stroke = Stroke { width: lw, ..Stroke::default() };
            self.pm.stroke_path(&p, &self.paint, &stroke, self.base, None);
        }
    }

    fn draw_mitome(&mut self, lw: f32) {
        let r = 500.0 - lw / 2.0 - 6.0;
        self.circle(r, lw);
        let ri = r - lw / 2.0 - r * 0.07;
        let cs = chars_of(&self.s.name);
        let n = cs.len();
        if n == 0 {
            return;
        }
        if n <= 3 {
            let hh = ri
                * 2.0
                * if n == 1 {
                    0.66
                } else if n == 2 {
                    0.86
                } else {
                    0.9
                };
            let ch = hh / n as f32;
            for (i, &c) in cs.iter().enumerate() {
                let top = -hh / 2.0 + i as f32 * ch;
                let bot = top + ch;
                let ye = top.abs().max(bot.abs());
                let half = (ri * ri - ye * ye).max(0.0).sqrt();
                let w = (2.0 * half * 0.95).min(ch * 1.6);
                self.glyph(c, 0.0, (top + bot) / 2.0, w, ch * 0.93);
            }
        } else {
            // 4 字以上は 2 列（右の列が姓・左の列が名の形）。円に内接する縦長の箱に並べる
            let counts = column_counts(n, 2);
            let rows = counts[0] as f32;
            let aspect = rows / 2.0 * 1.15;
            let w = (2.0 * ri * 0.98) / (1.0 + aspect * aspect).sqrt();
            self.columns_of(&cs, &counts, w, w * aspect, 0.94);
        }
    }

    fn draw_date(&mut self, lw: f32) {
        let r = 500.0 - lw / 2.0 - 6.0;
        self.circle(r, lw);
        let ri = r - lw / 2.0;
        let yl = r * 0.3;
        let tl = lw * 0.75;
        let hl = (r * r - yl * yl).sqrt();
        if self.parts.frame {
            let mut pb = PathBuilder::new();
            pb.move_to(-hl, -yl);
            pb.line_to(hl, -yl);
            pb.move_to(-hl, yl);
            pb.line_to(hl, yl);
            if let Some(p) = pb.finish() {
                let stroke = Stroke { width: tl, ..Stroke::default() };
                self.pm.stroke_path(&p, &self.paint, &stroke, self.base, None);
            }
        }
        // 中段：日付
        let mid_h = (yl * 2.0 - tl) * 0.58;
        let mid_w = 2.0 * (ri * ri - yl * yl).sqrt() * 0.86;
        let date = self.date.clone();
        self.line(&date, 0.0, 0.0, mid_w, mid_h);
        // 上段・下段
        let region_h = ri - yl - tl / 2.0;
        let th = region_h * 0.5;
        let cy = yl + tl / 2.0 + region_h * 0.12 + th / 2.0;
        let y_far = cy + th / 2.0;
        let w = 2.0 * (ri * ri - y_far * y_far).max(0.0).sqrt() * 0.9;
        let (dept, name) = (self.s.dept.trim().to_string(), self.s.name.trim().to_string());
        self.line(&dept, 0.0, -cy, w, th);
        self.line(&name, 0.0, cy, w, th);
    }

    fn draw_square(&mut self, lw: f32) {
        let half = 500.0 - lw / 2.0 - 6.0;
        if self.parts.frame {
            if let Some(rect) = Rect::from_xywh(-half, -half, half * 2.0, half * 2.0) {
                let stroke = Stroke { width: lw, line_join: LineJoin::Miter, ..Stroke::default() };
                self.pm.stroke_path(&PathBuilder::from_rect(rect), &self.paint, &stroke, self.base, None);
            }
        }
        let inner = half - lw / 2.0 - 35.0;
        let cs = chars_of(&self.s.square);
        let n = cs.len();
        if n == 0 {
            return;
        }
        let cols = if self.s.sq_cols == "auto" {
            best_columns(n)
        } else {
            let v = self.s.sq_cols.parse::<f64>().ok().filter(|v| *v != 0.0).unwrap_or(1.0);
            (v.clamp(1.0, n as f64)) as usize
        };
        self.columns_of(&cs, &column_counts(n, cols), inner * 2.0, inner * 2.0, 0.92);
    }
}

fn parse_color(c: &str) -> (u8, u8, u8) {
    let h = c.trim().trim_start_matches('#');
    let v = u32::from_str_radix(h, 16).unwrap_or(0xd6343a);
    let v = if h.len() == 3 { ((v >> 8) & 0xf) * 0x110000 + ((v >> 4) & 0xf) * 0x1100 + (v & 0xf) * 0x11 } else { v };
    (((v >> 16) & 0xff) as u8, ((v >> 8) & 0xff) as u8, (v & 0xff) as u8)
}

/// 枠か字（選んだ方だけ）を px 四方の層に描く。
fn paint_layer(s: &Settings, chain: &Chain, px: u32, parts: Parts, date: &str, scale: f32, trace: Option<&mut Vec<Note>>) -> Pixmap {
    let pm = Pixmap::new(px, px).expect("印の大きさ");
    let mut paint = Paint::default();
    let (r, g, b) = parse_color(&s.color);
    paint.set_color_rgba8(r, g, b, 255);
    paint.anti_alias = true;
    let t = (s.tilt as f32).to_radians();
    let mut base = Transform::from_scale(px as f32 / 1000.0, px as f32 / 1000.0).pre_translate(500.0, 500.0).pre_rotate(s.tilt as f32);
    if s.kind == Kind::Square {
        let k = 1.0 / (t.cos().abs() + t.sin().abs());
        base = base.pre_scale(k, k);
    }
    let mut layer = Layer { pm, base, paint, chain, s, parts, date: date.to_string(), scale, trace };
    let lw = 1000.0 * s.border as f32 / 100.0;
    match s.kind {
        Kind::Date => layer.draw_date(lw),
        Kind::Square => layer.draw_square(lw),
        Kind::Mitome => layer.draw_mitome(lw),
    }
    layer.pm
}

/// 印影を px 四方に描く（透明な地に印。画素は premultiplied の RGBA）。trace に字ごとの伸び縮みを足す（試験用）。
pub fn render(s: &Settings, px: u32, opts: Opts, trace: Option<&mut Vec<Note>>) -> Pixmap {
    let book = FontBook::system();
    let chain = book.chain(&s.font);
    let today = opts.today.unwrap_or_else(|| chrono::Local::now().date_naive());
    let date = s.date_text_on(today);
    let parts = opts.parts;
    let scale = s.text_scale_capped(opts.text_cap) as f32;
    let k = s.kasure / 100.0;
    if k <= 0.0 {
        return paint_layer(s, &chain, px, parts, &date, scale, trace);
    }
    // かすれは枠と字に分けて効かせ、重ねる（字は弱く）
    let depth = kasure::depth(k);
    // 線の太さ（px）: 枠は枠の太さ・字は画の太さのおよそ（印の一辺の 1.2%）
    let line_frame = f64::from(px) * s.border / 100.0;
    let line_text = f64::from(px) * 0.012;
    let mut out = if parts.frame {
        let mut f = paint_layer(s, &chain, px, Parts::FRAME, &date, scale, None);
        kasure::wear(&mut f, depth, s.seed, line_frame);
        f
    } else {
        Pixmap::new(px, px).expect("印の大きさ")
    };
    if parts.text {
        let mut t = paint_layer(s, &chain, px, Parts::TEXT, &date, scale, trace);
        kasure::wear(&mut t, depth * kasure::TEXT, s.seed.wrapping_add(1), line_text);
        out.draw_pixmap(0, 0, t.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
    }
    out
}
