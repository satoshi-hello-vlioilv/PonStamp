//! かすれ（版 1.5 までの app/js/stamp.js の wear・KASURE と同じ数式。乱数も同じ mulberry32 なので、同じ種なら同じ模様になる）。
//!
//! 利用者が決めた形: 字が読めなくならないよう、枠の縁が欠ける形にする（2026-11-04）。
//! 押した印は、紙に強く当たる枠の縁から欠ける。そこで、インクの縁からの近さ（ならしたインクの薄さ）と大きめの模様を足し、
//! 境を越えた所を欠く: 欠けは縁から内へ食い込み、塊になる（点々の穴にしない）。強いほど深く・多く欠ける。
//! 枠と字は分けて描き、字には弱くだけ効かせる（字の縁が少し荒れるだけ）。

use tiny_skia::Pixmap;

/// band: 縁からどこまでを「縁」とみるか（線の太さに対する比）・edge: 縁の近さの効き・from/span/curve: 強さ k に対する境
/// text: 字への効き（枠の何倍か）・fine: 縁を荒らす細かい模様の混ぜ方・coarse: 大きい模様の効き・soft: 欠けの境の幅（小さいほどくっきり）
const BAND: f64 = 0.55;
const EDGE: f64 = 0.8;
const FROM: f64 = 1.4;
const SPAN: f64 = 0.55;
const CURVE: f64 = 0.3;
/// 字への効き（枠の何倍か）
pub const TEXT: f64 = 0.4;
const FINE: f64 = 0.3;
const COARSE: f64 = 0.5;
const SOFT: f64 = 0.03;

/// かすれの強さ k（0〜1）に対する、欠ける深さ。
pub fn depth(k: f64) -> f64 {
    SPAN * k.powf(CURVE)
}

/// 乱数（mulberry32。JavaScript の Math.imul と同じ 32 ビットの回り込み）。
struct Rng(u32);

impl Rng {
    fn next(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x6D2B_79F5);
        let a = self.0;
        let mut t = (a ^ (a >> 15)).wrapping_mul(1 | a);
        t = t.wrapping_add((t ^ (t >> 7)).wrapping_mul(61 | t)) ^ t;
        f64::from(t ^ (t >> 14)) / 4_294_967_296.0
    }
}

fn make_grid(g: usize, rnd: &mut Rng) -> Vec<f32> {
    (0..(g + 1) * (g + 1)).map(|_| rnd.next() as f32).collect()
}

/// 格子の乱数をなめらかに（smoothstep）補間して引く。
fn sample(a: &[f32], g: usize, u: f64, v: f64) -> f64 {
    let x0 = (u.floor() as usize).min(g - 1);
    let y0 = (v.floor() as usize).min(g - 1);
    let (fx, fy) = (u - x0 as f64, v - y0 as f64);
    let (sx, sy) = (fx * fx * (3.0 - 2.0 * fx), fy * fy * (3.0 - 2.0 * fy));
    let i = y0 * (g + 1) + x0;
    let at = |k: usize| f64::from(a[k]);
    (at(i) * (1.0 - sx) + at(i + 1) * sx) * (1.0 - sy) + (at(i + g + 1) * (1.0 - sx) + at(i + g + 2) * sx) * sy
}

/// 箱でならす（横→縦の 2 回。端は端の値で延ばす）。a は px×px の 0〜1。
fn box_blur(a: &[f32], px: usize, r: usize) -> Vec<f32> {
    let n = (2 * r + 1) as f32;
    let pass = |src: &[f32], horizontal: bool| -> Vec<f32> {
        let mut dst = vec![0.0_f32; src.len()];
        let at = |o: usize, i: isize| -> f32 {
            let i = i.clamp(0, px as isize - 1) as usize;
            if horizontal {
                src[o * px + i]
            } else {
                src[i * px + o]
            }
        };
        for o in 0..px {
            let mut acc: f32 = (-(r as isize)..=r as isize).map(|i| at(o, i)).sum();
            for i in 0..px {
                let k = if horizontal { o * px + i } else { i * px + o };
                dst[k] = acc / n;
                acc += at(o, i as isize + r as isize + 1) - at(o, i as isize - r as isize);
            }
        }
        dst
    };
    pass(&pass(a, true), false)
}

/// 層（枠か字）にかすれをかける。depth: 欠ける深さ・seed: 模様の種・line: 線の太さ（px。縁の広さを決める）。
pub fn wear(pm: &mut Pixmap, depth: f64, seed: u32, line: f64) {
    if depth <= 0.0 {
        return;
    }
    let px = pm.width() as usize;
    let a: Vec<f32> = pm.data().as_chunks::<4>().0.iter().map(|p| f32::from(p[3]) / 255.0).collect();
    let near = box_blur(&a, px, ((line * BAND).round() as usize).max(1));
    let mut rnd = Rng(seed.wrapping_mul(9973).wrapping_add(7));
    let (g0n, g1n, g2n) = (5_usize, 26_usize, 110_usize);
    let g1 = make_grid(g1n, &mut rnd);
    let g2 = make_grid(g2n, &mut rnd);
    let g0 = make_grid(g0n, &mut rnd);
    let t = FROM - depth;
    let data = pm.data_mut();
    for y in 0..px {
        let (v0, v1, v2) = (y as f64 / px as f64 * g0n as f64, y as f64 / px as f64 * g1n as f64, y as f64 / px as f64 * g2n as f64);
        for x in 0..px {
            let i = y * px + x;
            if a[i] == 0.0 {
                continue;
            }
            let xf = x as f64 / px as f64;
            let n = sample(&g1, g1n, xf * g1n as f64, v1) * (1.0 - FINE) + sample(&g2, g2n, xf * g2n as f64, v2) * FINE;
            let m = (sample(&g0, g0n, xf * g0n as f64, v0) - 0.5) * COARSE;
            let v = n + m + EDGE * (1.0 - f64::from(near[i]));
            let f = ((t - v) / SOFT + 0.5).clamp(0.0, 1.0);
            for c in &mut data[i * 4..i * 4 + 4] {
                *c = (f64::from(*c) * f).round() as u8;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 乱数の列が JavaScript の mulberry32 と同じ（値は Node で測った。種は seed * 9973 + 7）。
    #[test]
    fn the_random_numbers_match_the_javascript_ones() {
        let near = |a: f64, b: f64| (a - b).abs() < 1e-15;
        let mut r = Rng(9973 + 7);
        let got = [r.next(), r.next(), r.next()];
        let want = [0.102_344_488_492_235_54, 0.908_207_093_831_151_7, 0.521_352_651_529_014_1];
        assert!(got.iter().zip(want).all(|(a, b)| near(*a, b)), "{got:?}");
        let mut q = Rng(123_456_u32.wrapping_mul(9973).wrapping_add(7));
        assert!(near(q.next(), 0.584_410_256_240_516_9) && near(q.next(), 0.225_598_789_984_360_3));
        assert_ne!(Rng(1).next(), Rng(2).next());
    }

    #[test]
    fn nothing_changes_without_depth_and_empty_stays_empty() {
        let mut pm = Pixmap::new(64, 64).unwrap();
        pm.fill(tiny_skia::Color::from_rgba8(200, 50, 50, 255));
        let before = pm.data().to_vec();
        wear(&mut pm, 0.0, 1, 4.0);
        assert_eq!(pm.data(), &before[..]);
        let mut empty = Pixmap::new(32, 32).unwrap();
        wear(&mut empty, 0.5, 1, 4.0);
        assert!(empty.data().iter().all(|&c| c == 0));
    }

    #[test]
    fn a_stronger_wear_removes_more_ink() {
        let ink = |depth: f64| {
            let mut pm = Pixmap::new(96, 96).unwrap();
            pm.fill(tiny_skia::Color::from_rgba8(200, 50, 50, 255));
            wear(&mut pm, depth, 3, 4.0);
            pm.data().as_chunks::<4>().0.iter().map(|p| u32::from(p[3])).sum::<u32>()
        };
        assert!(ink(0.2) > ink(0.4) && ink(0.4) > ink(0.55), "{} {} {}", ink(0.2), ink(0.4), ink(0.55));
    }
}
