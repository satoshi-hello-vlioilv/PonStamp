//! 何枚かの画像を、並べて 1 枚にまとめる（手順書・報告）。
//!
//! 並べ方はどれも「何列か」だけの違い: 縦は 1 列、横は枚数と同じ列、格子はおよそ正方形。画像は縮めない（字が読めなくなるため）。

use super::{blit, Area, Mark, Shape};
use tiny_skia::{Color, ColorU8, Pixmap};

/// 並べ方。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lay {
    Down,
    Across,
    Grid,
}

impl Lay {
    pub const ALL: [Lay; 3] = [Lay::Down, Lay::Across, Lay::Grid];

    pub fn label(self) -> &'static str {
        match self {
            Lay::Down => "縦",
            Lay::Across => "横",
            Lay::Grid => "格子",
        }
    }

    fn columns(self, n: usize) -> usize {
        match self {
            Lay::Down => 1,
            Lay::Across => n,
            Lay::Grid => (1..).find(|c| c * c >= n).unwrap_or(1),
        }
    }
}

/// まとめ方。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sheet {
    pub lay: Lay,
    /// 画像の左に、1 からの番号を振る
    pub numbers: bool,
}

/// 画像の間と、まわりの余白・番号の円の半径（表示倍率 100% での画素）。
const GAP: f32 = 24.0;
const RADIUS: f32 = 15.0;
/// 番号の色（書き込みの番号〈赤・青…〉と見分けられる墨色）と、画像の縁の線。
const INK: u32 = 0x1d2330;
const EDGE: u8 = 0xc4;
/// 作れる大きさの上限（画素）: 1 辺と、全体。
const SIDE: u64 = 30_000;
const TOTAL: u64 = 100_000_000;

impl Sheet {
    /// 出来上がりの大きさと、それぞれの画像の置き場。sizes は (幅, 高さ)。
    pub fn plan(&self, sizes: &[(u32, u32)], scale: f32) -> Result<((u32, u32), Vec<Area>), String> {
        let columns = self.lay.columns(sizes.len()).max(1);
        let gap = (GAP * scale).round() as u64;
        let badge = if self.numbers { (RADIUS * scale * 2.0 + GAP * scale / 2.0).round() as u64 } else { 0 };
        let (mut wide, mut tall) = (vec![0u64; columns.min(sizes.len())], vec![0u64; sizes.len().div_ceil(columns)]);
        for (i, &(w, h)) in sizes.iter().enumerate() {
            let (c, r) = (i % columns, i / columns);
            (wide[c], tall[r]) = (wide[c].max(w.into()), tall[r].max(h.into()));
        }
        // 列（行）の始まり: 前の列の幅と間を足していく。最後の値は、全体の長さになる
        let starts = |lens: &[u64], lead: u64| {
            let mut at = gap + lead;
            let mut v = Vec::with_capacity(lens.len() + 1);
            for l in lens {
                v.push(at);
                at += l + gap + lead;
            }
            v.push(at - lead);
            v
        };
        let (xs, ys) = (starts(&wide, badge), starts(&tall, 0));
        let (w, h) = (xs[xs.len() - 1], ys[ys.len() - 1]);
        if w > SIDE || h > SIDE || w * h > TOTAL {
            return Err("大きすぎて 1 枚にまとめられません。枚数を減らすか、並べ方を変えてください".into());
        }
        let places = sizes.iter().enumerate().map(|(i, &(w, h))| Area {
            x: xs[i % columns] as i32,
            y: ys[i / columns] as i32,
            w: w as i32,
            h: h as i32,
        });
        Ok(((w as u32, h as u32), places.collect()))
    }

    /// 並べて 1 枚にする（白い地・画像の縁に細い線）。scale は撮った画面の表示倍率。
    pub fn compose(&self, pics: &[&Pixmap], scale: f32) -> Result<Pixmap, String> {
        let sizes: Vec<_> = pics.iter().map(|p| (p.width(), p.height())).collect();
        let ((w, h), places) = self.plan(&sizes, scale)?;
        let mut out = Pixmap::new(w, h).ok_or("まとめる画像がありません")?;
        out.fill(Color::WHITE);
        let line = scale.round().max(1.0) as i32;
        let edge = ColorU8::from_rgba(EDGE, EDGE + 6, EDGE + 14, 255).premultiply();
        for (i, (pic, a)) in pics.iter().zip(places).enumerate() {
            // 地が白い画像でも、どこまでが 1 枚かが分かるように
            let around = Area { x: a.x - line, y: a.y - line, w: a.w + line * 2, h: a.h + line * 2 };
            for y in around.y..around.y + around.h {
                let from = y as usize * w as usize + around.x as usize;
                out.pixels_mut()[from..from + around.w as usize].fill(edge);
            }
            blit(&mut out, pic, a.x, a.y);
            if self.numbers {
                let r = RADIUS * scale;
                let at = (a.x as f32 - GAP * scale / 2.0 - r, a.y as f32 + r);
                Mark { shape: Shape::Number(at, i as u32 + 1), color: INK, size: (r - 6.0) / 3.0 }.bake(&mut out);
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pic(w: u32, h: u32, shade: u8) -> Pixmap {
        let mut p = Pixmap::new(w, h).unwrap();
        p.fill(Color::from_rgba8(shade, 90, 90, 255));
        p
    }

    /// 評価関数: どの並べ方でも、画像は 1 画素も変わらず・重ならず・はみ出さず、番号は画像に掛からない。
    #[test]
    fn pictures_stay_whole_and_apart() {
        let pics = [pic(300, 120, 10), pic(180, 260, 60), pic(240, 200, 110), pic(90, 40, 160), pic(400, 90, 210)];
        for (n, lay, numbers, scale) in (1..=pics.len())
            .flat_map(|n| Lay::ALL.map(|l| (n, l)))
            .flat_map(|(n, l)| [(n, l, true, 1.0), (n, l, false, 1.0), (n, l, true, 1.25), (n, l, true, 2.0)])
        {
            let sheet = Sheet { lay, numbers };
            let refs: Vec<&Pixmap> = pics[..n].iter().collect();
            let sizes: Vec<_> = refs.iter().map(|p| (p.width(), p.height())).collect();
            let ((w, h), at) = sheet.plan(&sizes, scale).unwrap();
            let out = sheet.compose(&refs, scale).unwrap();
            assert_eq!((out.width(), out.height()), (w, h));
            for (i, a) in at.iter().enumerate() {
                assert_eq!(a.clip(Area::of(&out)), Some(*a), "{lay:?} {n} 枚: {i} がはみ出した");
                assert!(at[..i].iter().all(|b| a.clip(*b).is_none()), "{lay:?} {n} 枚: {i} が重なった");
                assert_eq!(super::super::crop(&out, *a).data(), refs[i].data(), "{lay:?} {n} 枚 {scale}: {i} の中身が変わった");
            }
            assert!(out.pixels().iter().all(|p| p.alpha() == 255));
        }
    }

    #[test]
    fn the_way_of_lining_up_decides_the_shape() {
        let sizes = [(200, 100); 4];
        let shape = |lay| Sheet { lay, numbers: false }.plan(&sizes, 1.0).unwrap().0;
        assert_eq!(shape(Lay::Down), (200 + 48, 400 + 24 * 5));
        assert_eq!(shape(Lay::Across), (800 + 24 * 5, 100 + 48));
        assert_eq!(shape(Lay::Grid), (400 + 24 * 3, 200 + 24 * 3));
        let numbered = Sheet { lay: Lay::Across, numbers: true }.plan(&sizes, 1.0).unwrap();
        assert_eq!(numbered.0 .0, 800 + 24 * 5 + 42 * 4, "番号の分だけ広がる");
    }

    #[test]
    fn a_sheet_too_large_is_refused_in_words() {
        let huge = [(9000, 6000); 4];
        assert!(Sheet { lay: Lay::Down, numbers: true }.plan(&huge, 1.0).is_err());
    }
}
