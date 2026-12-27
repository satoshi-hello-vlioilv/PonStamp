//! 書き込み中の 1 枚: 撮った画像・書いた物の並び・切り抜き・元に戻す。

use super::{crop, Area, Mark, Shape};
use std::sync::Arc;
use tiny_skia::Pixmap;

/// 元に戻せる回数。
const UNDO_MAX: usize = 100;

#[derive(Debug, Clone, Default, PartialEq)]
struct State {
    marks: Vec<Mark>,
    /// 切り抜き（撮った画像の座標。None は全体）
    crop: Option<Area>,
}

/// 書き込み中の 1 枚。
#[derive(Clone)]
pub struct Doc {
    base: Arc<Pixmap>,
    scale: f32,
    now: State,
    undo: Vec<State>,
    redo: Vec<State>,
    /// 書いた物を焼き込んだ画像（切り抜く前）
    flat: Arc<Pixmap>,
}

impl Doc {
    pub fn new(base: Arc<Pixmap>, scale: f32) -> Doc {
        Doc { flat: base.clone(), base, scale, now: State::default(), undo: vec![], redo: vec![] }
    }

    /// 撮った画面の表示倍率。
    pub fn scale(&self) -> f32 {
        self.scale
    }

    pub fn marks(&self) -> &[Mark] {
        &self.now.marks
    }

    /// 書いた物を焼き込んだ画像（切り抜く前。書き込みの座標はこの上）。
    pub fn flat(&self) -> &Arc<Pixmap> {
        &self.flat
    }

    /// 撮ったままの画像。
    pub fn base(&self) -> &Arc<Pixmap> {
        &self.base
    }

    /// その四角の、モザイクで隠れている割合（0〜1。いちばん広く掛かる 1 つで測る）。
    pub fn veiled(&self, a: Area) -> f32 {
        let whole = Area::of(&self.base);
        let size = |a: Area| (a.w * a.h) as f32;
        let veil = self.now.marks.iter().filter(|m| matches!(m.shape, Shape::Mosaic(..))).filter_map(|m| m.area(whole)?.clip(a));
        veil.map(|v| size(v) / size(a).max(1.0)).fold(0.0, f32::max)
    }

    /// 見せる四角（切り抜いた所。無ければ全体）。
    pub fn view(&self) -> Area {
        self.now.crop.unwrap_or(Area::of(&self.base))
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    fn bake(&self, skip: Option<usize>) -> Arc<Pixmap> {
        if self.now.marks.is_empty() {
            return self.base.clone();
        }
        let mut pm = (*self.base).clone();
        for (_, m) in self.now.marks.iter().enumerate().filter(|(i, _)| Some(*i) != skip) {
            m.bake(&mut pm);
        }
        Arc::new(pm)
    }

    /// 変える前を控えて変える。
    fn edit(&mut self, f: impl FnOnce(&mut State)) {
        let before = self.now.clone();
        f(&mut self.now);
        if self.now == before {
            return;
        }
        self.undo.push(before);
        if self.undo.len() > UNDO_MAX {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    /// 書き足す（書いたと見なせない物は捨てる）。→ 書いたか
    pub fn add(&mut self, m: Mark) -> bool {
        self.add_all(vec![m])
    }

    /// まとめて書き足す（元に戻すのは 1 回で済む）。→ 書いたか
    pub fn add_all(&mut self, list: Vec<Mark>) -> bool {
        let view = self.view();
        let real: Vec<Mark> = list.into_iter().filter(|m| m.is_real() && m.area(view).is_some()).collect();
        if real.is_empty() {
            return false;
        }
        // 上に足すだけなので、全部を描き直さない
        for m in &real {
            m.bake(Arc::make_mut(&mut self.flat));
        }
        self.edit(|s| s.marks.extend(real));
        true
    }

    pub fn replace(&mut self, i: usize, m: Mark) {
        self.edit(|s| {
            if let Some(slot) = s.marks.get_mut(i) {
                *slot = m;
            }
        });
        self.flat = self.bake(None);
    }

    pub fn remove(&mut self, i: usize) {
        self.edit(|s| {
            if i < s.marks.len() {
                s.marks.remove(i);
            }
        });
        self.flat = self.bake(None);
    }

    /// 切り抜く（見せている所の外は切る。小さすぎる囲みは何もしない）。→ 切り抜いたか
    pub fn crop_to(&mut self, a: Area) -> bool {
        match a.clip(self.view()) {
            Some(a) if a.w >= 4 && a.h >= 4 && a != self.view() => {
                self.edit(|s| s.crop = Some(a));
                true
            }
            _ => false,
        }
    }

    fn step(&mut self, back: bool) -> bool {
        let (from, to) = if back { (&mut self.undo, &mut self.redo) } else { (&mut self.redo, &mut self.undo) };
        let Some(s) = from.pop() else { return false };
        to.push(std::mem::replace(&mut self.now, s));
        self.flat = self.bake(None);
        true
    }

    pub fn undo(&mut self) -> bool {
        self.step(true)
    }

    pub fn redo(&mut self) -> bool {
        self.step(false)
    }

    /// その点にある、いちばん上の書き込み。
    pub fn hit(&self, p: (f32, f32)) -> Option<usize> {
        let at = (p.0 as i32, p.1 as i32);
        self.now.marks.iter().rposition(|m| m.area(Area::of(&self.base)).is_some_and(|a| a.contains(at)))
    }

    /// i 番を除いた画像（動かしている間の下地）。
    pub fn without(&self, i: usize) -> Arc<Pixmap> {
        self.bake(Some(i))
    }

    /// 次に置く番号（①②③…の続き）。
    pub fn next_number(&self) -> u32 {
        self.now.marks.iter().filter_map(|m| if let Shape::Number(_, n) = m.shape { Some(n) } else { None }).max().unwrap_or(0) + 1
    }

    /// 書き出す画像（書き込みと切り抜きの後）。
    pub fn output(&self) -> Pixmap {
        crop(&self.flat, self.view())
    }

    /// 書き出す PNG（画面で見えていた大きさになる解像度つき）。
    pub fn png(&self) -> Result<Vec<u8>, String> {
        crate::pngx::encode(&self.output(), self.dpi())
    }

    pub fn dpi(&self) -> u32 {
        super::dpi_of_scale(self.scale)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc() -> Doc {
        let mut pm = Pixmap::new(120, 80).unwrap();
        pm.fill(tiny_skia::Color::WHITE);
        Doc::new(Arc::new(pm), 1.25)
    }

    fn frame(x: f32) -> Mark {
        Mark { shape: Shape::Frame((x, 10.0), (x + 30.0, 40.0)), color: 0xd6343a, size: 3.0 }
    }

    #[test]
    fn undo_and_redo_restore_the_same_picture() {
        let mut d = doc();
        let blank = d.output();
        assert!(d.add(frame(10.0)));
        assert!(d.add(frame(60.0)));
        let two = d.output();
        assert!(d.crop_to(Area { x: 5, y: 5, w: 50, h: 50 }));
        assert_eq!((d.output().width(), d.output().height()), (50, 50));
        assert!(d.undo());
        assert_eq!(d.output().data(), two.data(), "切り抜きを戻す");
        d.undo();
        d.undo();
        assert_eq!(d.output().data(), blank.data(), "すべて戻せば撮ったまま");
        assert!(!d.undo());
        d.redo();
        d.redo();
        assert_eq!(d.output().data(), two.data(), "足した順に焼いた物と、焼き直した物が同じ");
        let mut all = doc();
        assert!(all.add_all(vec![frame(10.0), frame(60.0)]));
        assert_eq!(all.output().data(), two.data());
        all.undo();
        assert!(!all.can_undo(), "まとめて足した物は、1 回で戻る");
        d.add(frame(20.0));
        assert!(!d.can_redo(), "新しく書けば、やり直しは消える");
    }

    #[test]
    fn marks_can_be_picked_moved_and_removed() {
        let mut d = doc();
        d.add(frame(10.0));
        d.add(frame(20.0));
        assert_eq!(d.hit((25.0, 20.0)), Some(1), "重なっていれば上の物");
        assert_eq!(d.hit((12.0, 20.0)), Some(0));
        assert_eq!(d.hit((100.0, 70.0)), None);
        let m = d.marks()[1].moved(50.0, 0.0);
        d.replace(1, m);
        assert_eq!(d.hit((90.0, 20.0)), Some(1));
        d.remove(0);
        assert_eq!(d.marks().len(), 1);
        d.undo();
        assert_eq!(d.marks().len(), 2);
        assert_eq!(d.without(0).data(), {
            let mut x = doc();
            x.add(d.marks()[1].clone());
            x.flat().data().to_vec()
        });
    }

    #[test]
    fn numbers_continue_and_tiny_marks_are_dropped() {
        let mut d = doc();
        assert_eq!(d.next_number(), 1);
        for _ in 0..3 {
            let n = d.next_number();
            d.add(Mark { shape: Shape::Number((40.0, 40.0), n), color: 0, size: 2.0 });
        }
        assert_eq!(d.next_number(), 4);
        d.undo();
        assert_eq!(d.next_number(), 3, "戻した番号は使い直す");
        let n = d.marks().len();
        assert!(!d.add(Mark { shape: Shape::Frame((5.0, 5.0), (6.0, 6.0)), color: 0, size: 2.0 }));
        assert!(!d.crop_to(Area { x: 1, y: 1, w: 2, h: 2 }), "押しただけの切り抜きはしない");
        assert_eq!(d.marks().len(), n);
    }

    #[test]
    fn the_png_has_the_screen_resolution() {
        let png = doc().png().unwrap();
        assert!((crate::pngx::dpi_of(&png).unwrap() - 120.0).abs() < 0.1, "125% の画面は 120 dpi");
    }

    #[test]
    fn a_mosaic_veils_only_what_it_covers() {
        let mut d = doc();
        let a = Area { x: 10, y: 10, w: 20, h: 10 };
        assert_eq!(d.veiled(a), 0.0);
        d.add(Mark { shape: Shape::Mosaic((0.0, 0.0), (20.0, 40.0)), color: 0, size: 4.0 });
        assert_eq!(d.veiled(a), 0.5);
        d.undo();
        assert_eq!(d.veiled(a), 0.0);
    }
}
