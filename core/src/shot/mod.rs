//! 画面キャプチャ（撮った画面・範囲の決め方・書き込み）。窓にも OS にも依らない。
//!
//! - 画面を写す所だけが OS の物（窓の `exe/screen.rs`）。ここは写した後: どこを切り取るか（`pick`）・何を書き込むか（`mark`）・
//!   元に戻す（`doc`）を、試験で直に確かめられる形で持つ
//! - 座標はどれも**画像の画素**（表示倍率に依らない）。窓の側が、画面の倍率を掛けて指の位置を画素に直してから渡す

pub mod doc;
pub mod mark;
pub mod secret;
pub mod sheet;
pub mod text;
mod tidy;

pub use doc::Doc;
pub use mark::{Mark, Shape, Tool};

use std::sync::Arc;
use tiny_skia::Pixmap;

/// これより短い引きずりは「押しただけ」と見る（画素）。
const CLICK_SLOP: i32 = 5;

/// 画像の中の四角（画素。幅・高さは 1 以上）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Area {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Area {
    /// 2 つの点を角にした四角（どの向きに引いてもよい）。
    pub fn between(a: (i32, i32), b: (i32, i32)) -> Area {
        Area { x: a.0.min(b.0), y: a.1.min(b.1), w: (a.0 - b.0).abs(), h: (a.1 - b.1).abs() }
    }

    /// 重なる所（無ければ None）。
    pub fn clip(self, to: Area) -> Option<Area> {
        let (x, y) = (self.x.max(to.x), self.y.max(to.y));
        let (r, b) = ((self.x + self.w).min(to.x + to.w), (self.y + self.h).min(to.y + to.h));
        (r > x && b > y).then_some(Area { x, y, w: r - x, h: b - y })
    }

    pub fn contains(self, p: (i32, i32)) -> bool {
        p.0 >= self.x && p.1 >= self.y && p.0 < self.x + self.w && p.1 < self.y + self.h
    }

    pub fn moved(self, dx: i32, dy: i32) -> Area {
        Area { x: self.x + dx, y: self.y + dy, ..self }
    }

    /// 端か角を p まで引いた四角（side: 横・縦の向き。-1 は左・上、1 は右・下、0 は動かさない）。反対側を越えて引いてもよい。
    pub fn pulled(self, side: (i32, i32), p: (i32, i32)) -> Area {
        let ends = |side: i32, from: i32, len: i32, to: i32| match side {
            0 => (from, from + len),
            s if s < 0 => (to, from + len),
            _ => (from, to),
        };
        let ((x0, x1), (y0, y1)) = (ends(side.0, self.x, self.w, p.0), ends(side.1, self.y, self.h, p.1));
        let a = Area::between((x0, y0), (x1, y1));
        Area { w: a.w.max(1), h: a.h.max(1), ..a }
    }

    /// 画像の全体。
    pub fn of(pm: &Pixmap) -> Area {
        Area { x: 0, y: 0, w: pm.width() as i32, h: pm.height() as i32 }
    }
}

/// 写した 1 枚の画面（モニター 1 つ）。
#[derive(Clone)]
pub struct Screen {
    /// 机の上（すべてのモニターを並べた座標）での左上
    pub x: i32,
    pub y: i32,
    /// 表示倍率（125% なら 1.25）
    pub scale: f32,
    pub image: Arc<Pixmap>,
    /// 見えている窓（手前から順・この画像の中の座標・画面の外は切ってある）
    pub windows: Vec<Area>,
    /// 写したときの指の位置（この画面の中にあれば）
    pub cursor: Option<(i32, i32)>,
}

impl Screen {
    pub fn area(&self) -> Area {
        Area::of(&self.image)
    }

    /// その点にある、いちばん手前の窓（無ければ画面全体）。
    pub fn window_at(&self, p: (i32, i32)) -> Area {
        self.windows.iter().copied().find(|w| w.contains(p)).unwrap_or(self.area())
    }

    /// 引きずらずに、押しただけか。
    pub fn is_click(press: (i32, i32), now: (i32, i32)) -> bool {
        let a = Area::between(press, now);
        a.w < CLICK_SLOP && a.h < CLICK_SLOP
    }

    /// 押した所と今の所から、切り取る四角を決める: 引きずれば範囲、押しただけならその点の窓。
    pub fn pick(&self, press: (i32, i32), now: (i32, i32)) -> Area {
        if Self::is_click(press, now) {
            return self.window_at(press);
        }
        let a = Area::between(press, now);
        Area { w: a.w.max(1), h: a.h.max(1), ..a }.clip(self.area()).unwrap_or(self.area())
    }

    /// 切り取る。
    pub fn cut(&self, a: Area) -> Pixmap {
        crop(&self.image, a)
    }
}

/// 四角を切り取る（画像の外は切る。まったく外なら全体）。
pub fn crop(pm: &Pixmap, a: Area) -> Pixmap {
    let a = a.clip(Area::of(pm)).unwrap_or(Area::of(pm));
    let mut out = Pixmap::new(a.w as u32, a.h as u32).expect("1 画素以上");
    let (sw, dw) = (pm.width() as usize * 4, a.w as usize * 4);
    for (row, line) in out.data_mut().chunks_exact_mut(dw).enumerate() {
        let from = (a.y as usize + row) * sw + a.x as usize * 4;
        line.copy_from_slice(&pm.data()[from..from + dw]);
    }
    out
}

/// 四角の中を w×h の画素に縮める（どの画素も平均に数える。縮めた画面の字がつぶれない）。同じ大きさなら切り取るだけ。
pub fn shrink(pm: &Pixmap, a: Area, w: u32, h: u32) -> Pixmap {
    let from = crop(pm, a);
    let (fw, fh) = (from.width() as usize, from.height() as usize);
    let (w, h) = ((w as usize).clamp(1, fw), (h as usize).clamp(1, fh));
    if (w, h) == (fw, fh) {
        return from;
    }
    let mut out = Pixmap::new(w as u32, h as u32).expect("1 画素以上");
    // 先に縦をまとめて 1 行にし、次に横をまとめる（重みは画素の重なりの長さ）
    let spans = |n: usize, to: usize| -> Vec<(usize, usize, f32, f32)> {
        let k = n as f32 / to as f32;
        (0..to)
            .map(|i| {
                let (s, e) = (i as f32 * k, ((i + 1) as f32 * k).min(n as f32));
                let (first, last) = (s as usize, ((e.ceil() as usize).max(1) - 1).min(n - 1));
                (first, last, (first + 1) as f32 - s, e - last as f32)
            })
            .collect()
    };
    let weight = |i: usize, &(first, last, head, tail): &(usize, usize, f32, f32)| match i {
        _ if first == last => 1.0,
        i if i == first => head,
        i if i == last => tail,
        _ => 1.0,
    };
    let columns = spans(fw, w);
    let mut row = vec![0f32; fw * 4];
    for (ys, line) in spans(fh, h).iter().zip(out.data_mut().chunks_exact_mut(w * 4)) {
        row.fill(0.0);
        let mut total = 0.0;
        for y in ys.0..=ys.1 {
            let k = weight(y, ys);
            total += k;
            row.iter_mut().zip(&from.data()[y * fw * 4..(y + 1) * fw * 4]).for_each(|(r, v)| *r += f32::from(*v) * k);
        }
        for (xs, px) in columns.iter().zip(line.as_chunks_mut::<4>().0) {
            let (mut sum, mut n) = ([0f32; 4], 0.0);
            for x in xs.0..=xs.1 {
                let k = weight(x, xs);
                n += k;
                (0..4).for_each(|c| sum[c] += row[x * 4 + c] * k);
            }
            (0..4).for_each(|c| px[c] = (sum[c] / (n * total)).round().min(255.0) as u8);
        }
    }
    out
}

/// 絵を (x, y) にそのまま置く（はみ出す所は捨てる）。
pub(crate) fn blit(to: &mut Pixmap, from: &Pixmap, x: i32, y: i32) {
    let Some(a) = Area::of(from).moved(x, y).clip(Area::of(to)) else { return };
    let (sw, dw, n) = (from.width() as usize * 4, to.width() as usize * 4, a.w as usize * 4);
    for row in 0..a.h as usize {
        let s = ((a.y - y) as usize + row) * sw + (a.x - x) as usize * 4;
        let d = (a.y as usize + row) * dw + a.x as usize * 4;
        to.data_mut()[d..d + n].copy_from_slice(&from.data()[s..s + n]);
    }
}

/// 画面の画像の解像度（dpi）: 表示倍率 100% が 96。貼り付け先で、画面で見えていた大きさになる。
pub fn dpi_of_scale(scale: f32) -> u32 {
    (96.0 * scale).round().max(1.0) as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen() -> Screen {
        Screen {
            x: 1920,
            y: 0,
            scale: 1.25,
            image: Arc::new(Pixmap::new(200, 100).unwrap()),
            windows: vec![Area { x: 10, y: 10, w: 50, h: 40 }, Area { x: 0, y: 0, w: 120, h: 90 }],
            cursor: None,
        }
    }

    #[test]
    fn a_click_takes_the_front_window_and_a_drag_takes_the_area() {
        let s = screen();
        assert_eq!(s.pick((20, 20), (22, 21)), s.windows[0], "重なっていれば手前の窓");
        assert_eq!(s.pick((100, 80), (100, 80)), s.windows[1]);
        assert_eq!(s.pick((150, 95), (150, 95)), s.area(), "窓の無い所は画面全体");
        assert_eq!(s.pick((60, 50), (20, 30)), Area { x: 20, y: 30, w: 40, h: 20 }, "どの向きに引いてもよい");
        assert_eq!(s.pick((190, 90), (900, 900)), Area { x: 190, y: 90, w: 10, h: 10 }, "画面の外は切る");
        assert_eq!(s.pick((10, 10), (60, 10)).h, 1, "真横に引いても 1 画素は残る");
    }

    #[test]
    fn an_edge_is_pulled_to_the_point() {
        let a = Area { x: 10, y: 20, w: 40, h: 30 };
        assert_eq!(a.pulled((1, 0), (70, 5)), Area { w: 60, ..a }, "右の端は横だけ動く");
        assert_eq!(a.pulled((0, -1), (0, 10)), Area { y: 10, h: 40, ..a }, "上の端は縦だけ動く");
        assert_eq!(a.pulled((-1, 1), (0, 60)), Area { x: 0, y: 20, w: 50, h: 40 }, "角は両方動く");
        assert_eq!(a.pulled((1, 0), (0, 0)), Area { x: 0, y: 20, w: 10, h: 30 }, "反対側を越えて引ける");
        assert_eq!(a.pulled((1, 0), (10, 0)).w, 1, "つぶしても 1 画素は残る");
    }

    #[test]
    fn crop_and_blit_move_the_same_pixels() {
        let mut pm = Pixmap::new(20, 10).unwrap();
        for (i, b) in pm.data_mut().iter_mut().enumerate() {
            *b = if i % 4 == 3 { 255 } else { (i / 4 % 251) as u8 };
        }
        let a = Area { x: 3, y: 2, w: 7, h: 5 };
        let c = crop(&pm, a);
        assert_eq!((c.width(), c.height()), (7, 5));
        assert_eq!(c.pixel(0, 0), pm.pixel(3, 2));
        assert_eq!(c.pixel(6, 4), pm.pixel(9, 6));
        let mut back = pm.clone();
        blit(&mut back, &c, 3, 2);
        assert_eq!(back.data(), pm.data(), "切り取って同じ所に置けば元どおり");
        blit(&mut back, &c, -3, 8);
        assert_eq!(back.pixel(0, 8), c.pixel(3, 0), "はみ出す所は捨てる");
        assert_eq!(crop(&pm, Area { x: 100, y: 100, w: 5, h: 5 }).width(), 20, "まったく外なら全体");
    }

    #[test]
    fn shrinking_keeps_the_mean_color() {
        let mut pm = Pixmap::new(301, 203).unwrap();
        for (i, p) in pm.data_mut().as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let v = if i % 301 % 2 == 0 { 0 } else { 200 };
            *p = [v, v, 100, 255];
        }
        let out = shrink(&pm, Area { x: 1, y: 1, w: 300, h: 200 }, 97, 61);
        assert_eq!((out.width(), out.height()), (97, 61));
        for p in out.pixels() {
            assert!((60..=140).contains(&p.red()) && p.blue() == 100 && p.alpha() == 255, "{p:?}");
        }
        let mean = out.pixels().iter().map(|p| f64::from(p.red())).sum::<f64>() / f64::from(97 * 61);
        assert!((mean - 100.0).abs() < 1.5, "平均の明るさは変わらない: {mean}");
        assert_eq!(shrink(&pm, Area::of(&pm), 900, 900).data(), pm.data(), "広げはしない");
    }

    #[test]
    fn dpi_follows_the_scale() {
        assert_eq!((dpi_of_scale(1.0), dpi_of_scale(1.25), dpi_of_scale(1.5)), (96, 120, 144));
    }
}
