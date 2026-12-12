//! 印影の評価関数（版 1.5 までは tools/stamp-eval.mjs・textsize-eval.mjs・kasure-eval.mjs が本物のブラウザで測っていた物を、Rust の描き方で測る）。
//!
//! 見本を本物の描き方（ps_core::stamp::render）で描き、数で測って基準と比べる。基準を外れたら、どの見本のどの値かを出して止まる。
//!
//! - 字の精度（旧 stamp-eval）: ゆがみ・字と枠の隙間・列の高さのそろい・並べ方の片寄り・字の左右のずれ
//! - 字の大きさの上限（旧 textsize-eval）: 種類ごとの上限が、「字どうしが重ならず・枠の外へは枠の太さの半分まで・画像の端で切れない」いちばん大きい所にあるか
//! - かすれ（旧 kasure-eval）: 枠の縁から欠け、字は読める。強さに沿って増える
//!
//! 日本語の字体が無い PC では飛ばす。CI は字体を入れ、PS_REQUIRE_FONTS=1 で「無いと失敗」にする。

use chrono::NaiveDate;
use ps_core::stamp::{render, Kind, Note, Opts, Parts, Settings};
use tiny_skia::Pixmap;

fn fonts_ok() -> bool {
    let ok = ps_core::stamp::FontBook::system().can_draw_japanese();
    if !ok {
        assert!(std::env::var_os("PS_REQUIRE_FONTS").is_none(), "日本語の字体が無い（PS_REQUIRE_FONTS）");
        eprintln!("（日本語の字体が無いので、この試験は飛ばします）");
    }
    ok
}

/// 見本（文字数 1〜15・平たい字・込み入った字・長い上段・英字を混ぜる）。
fn samples() -> Vec<Settings> {
    let m = |name: &str| Settings { kind: Kind::Mitome, name: name.into(), ..Settings::default() };
    let d = |dept: &str, name: &str, tpl: &str| Settings {
        kind: Kind::Date,
        dept: dept.into(),
        name: name.into(),
        date_tpl: tpl.into(),
        ..Settings::default()
    };
    let q = |t: &str| Settings { kind: Kind::Square, square: t.into(), ..Settings::default() };
    vec![
        m("林"),
        m("山田"),
        m("佐々木"),
        m("一ノ瀬"),
        m("長谷川"),
        m("勅使河原"),
        m("五十嵐太郎"),
        m("小鳥遊"),
        d("総務課", "山田", "'yy.m.d"),
        d("株式会社見本商事", "長谷川", "'yy.m.d"),
        d("経理", "一", "'yy.m.d"),
        d("ABC", "Smith", "yyyy.m.d"),
        q("社印"),
        q("見本之印"),
        q("株式会社見本之印"),
        q("株式会社見本商事代表取締役之印"),
    ]
}

const TODAY: Option<NaiveDate> = NaiveDate::from_ymd_opt(2026, 11, 4);

fn plain(s: &Settings) -> Settings {
    Settings { kasure: 0.0, tilt: 0.0, ..s.clone() }
}

fn opts(parts: Parts) -> Opts {
    Opts { parts, today: TODAY, text_cap: None }
}

/// 不透明度が半分を超える画素（印のインクのある所）。
fn mask(pm: &Pixmap) -> Vec<bool> {
    pm.data().as_chunks::<4>().0.iter().map(|p| p[3] > 127).collect()
}

fn pct(v: f32, px: u32) -> f32 {
    (v / px as f32 * 1000.0).round() / 10.0
}

// ---------------------------------------------------------------- 字の精度

/// 枠のインクからの距離（2 回なめる近似の距離変換）。
fn distance(frame: &[bool], px: usize) -> Vec<f32> {
    let inf = 1e9_f32;
    let mut d: Vec<f32> = frame.iter().map(|&f| if f { 0.0 } else { inf }).collect();
    let at = |d: &[f32], x: isize, y: isize| {
        if x < 0 || y < 0 || x >= px as isize || y >= px as isize {
            inf
        } else {
            d[y as usize * px + x as usize]
        }
    };
    let r2 = std::f32::consts::SQRT_2;
    for y in 0..px as isize {
        for x in 0..px as isize {
            let i = y as usize * px + x as usize;
            d[i] =
                d[i].min(at(&d, x - 1, y) + 1.0).min(at(&d, x, y - 1) + 1.0).min(at(&d, x - 1, y - 1) + r2).min(at(&d, x + 1, y - 1) + r2);
        }
    }
    for y in (0..px as isize).rev() {
        for x in (0..px as isize).rev() {
            let i = y as usize * px + x as usize;
            d[i] =
                d[i].min(at(&d, x + 1, y) + 1.0).min(at(&d, x, y + 1) + 1.0).min(at(&d, x + 1, y + 1) + r2).min(at(&d, x - 1, y + 1) + r2);
        }
    }
    d
}

struct Precision {
    distortion: f32,
    gap: f32,
    columns: f32,
    layout: f32,
    center: f32,
}

fn precision(s: &Settings) -> Precision {
    let px = 600_u32;
    let s = plain(s);
    let mut trace: Vec<Note> = Vec::new();
    render(&s, px, opts(Parts::ALL), Some(&mut trace));
    let frame = mask(&render(&s, px, opts(Parts::FRAME), None));
    let text = mask(&render(&s, px, opts(Parts::TEXT), None));
    let dist = distance(&frame, px as usize);
    let (mut gap, mut x0, mut x1) = (f32::INFINITY, px as f32, 0.0_f32);
    for y in 0..px as usize {
        for x in 0..px as usize {
            if text[y * px as usize + x] {
                gap = gap.min(dist[y * px as usize + x]);
                x0 = x0.min(x as f32);
                x1 = x1.max(x as f32);
            }
        }
    }
    let boxes: Vec<[f32; 4]> = trace.iter().map(|t| t.boxed).collect();
    let (ux0, uy0) = (boxes.iter().map(|b| b[0]).fold(f32::MAX, f32::min), boxes.iter().map(|b| b[1]).fold(f32::MAX, f32::min));
    let (ux1, uy1) = (boxes.iter().map(|b| b[2]).fold(f32::MIN, f32::max), boxes.iter().map(|b| b[3]).fold(f32::MIN, f32::max));
    let mut cols: Vec<(i32, f32, f32)> = Vec::new();
    for b in &boxes {
        let k = ((b[0] + b[2]) / 2.0).round() as i32;
        match cols.iter_mut().find(|c| c.0 == k) {
            Some(c) => {
                c.1 = c.1.min(b[1]);
                c.2 = c.2.max(b[3]);
            }
            None => cols.push((k, b[1], b[3])),
        }
    }
    let spans: Vec<f32> = cols.iter().map(|c| c.2 - c.1).collect();
    let is_date = s.kind == Kind::Date;
    let columns =
        if is_date { 1.0 } else { spans.iter().copied().fold(f32::MAX, f32::min) / spans.iter().copied().fold(f32::MIN, f32::max) };
    let layout = if is_date { 0.0 } else { ((ux0 + ux1) / 2.0).hypot((uy0 + uy1) / 2.0) / 10.0 };
    let distortion = trace.iter().map(|t| (t.sx / t.sy).max(t.sy / t.sx)).fold(0.0_f32, f32::max);
    let center = if cols.len() > 1 { 0.0 } else { pct(((x0 + x1) / 2.0 - px as f32 / 2.0).abs(), px) };
    Precision {
        distortion: (distortion * 100.0).round() / 100.0,
        gap: pct(if gap.is_finite() { gap } else { 0.0 }, px),
        columns: (columns * 100.0).round() / 100.0,
        layout: (layout * 10.0).round() / 10.0,
        center,
    }
}

/// 基準（これを外れたら直す）。ゆがみ 1.4 は、和文の組版で長体・平体を 70% までに留める慣習（1/0.7 ≈ 1.43）。
#[test]
fn letters_keep_their_shape_and_a_gap_to_the_frame() {
    if !fonts_ok() {
        return;
    }
    let mut bad = Vec::new();
    for s in samples() {
        let p = precision(&s);
        let name = format!("{} {}{}", s.kind.key(), s.name, if s.kind == Kind::Square { &s.square } else { "" });
        let mut why = Vec::new();
        if p.distortion > 1.4 {
            why.push(format!("ゆがみ {} > 1.4", p.distortion));
        }
        if p.gap < 2.5 {
            why.push(format!("隙間 {}% < 2.5%", p.gap));
        }
        if p.columns < 0.97 {
            why.push(format!("列の高さのそろい {} < 0.97", p.columns));
        }
        if p.layout > 1.0 {
            why.push(format!("ますの片寄り {}% > 1%", p.layout));
        }
        if p.center > 1.0 {
            why.push(format!("字の左右のずれ {}% > 1%", p.center));
        }
        if !why.is_empty() {
            bad.push(format!("{name}: {}", why.join("・")));
        }
    }
    assert!(bad.is_empty(), "基準を外れた見本:\n{}", bad.join("\n"));
}

// ---------------------------------------------------------------- 字の大きさの上限

struct Fit {
    outside: f32,
    cut: bool,
    clash: bool,
}

fn fit(s: &Settings, text_size: f64) -> Fit {
    let px = 400_u32;
    // 測る間だけ上限を外す（描き方は種類ごとの上限で字を止めるため）
    let s = Settings { text_size, ..plain(s) };
    let mut trace: Vec<Note> = Vec::new();
    let text = render(&s, px, Opts { text_cap: Some(1000.0), ..opts(Parts::TEXT) }, Some(&mut trace));
    let b: Vec<[f32; 4]> = trace.iter().map(|t| t.boxed).collect();
    let clash = (0..b.len()).any(|i| {
        (i + 1..b.len()).any(|j| b[i][2].min(b[j][2]) - b[i][0].max(b[j][0]) > 0.5 && b[i][3].min(b[j][3]) - b[i][1].max(b[j][1]) > 0.5)
    });
    let outer = 0.494 * px as f32;
    let (mut out, mut cut) = (0.0_f32, false);
    for (i, on) in mask(&text).into_iter().enumerate() {
        if !on {
            continue;
        }
        let (x, y) = ((i % px as usize) as f32, (i / px as usize) as f32);
        if x == 0.0 || y == 0.0 || x == px as f32 - 1.0 || y == px as f32 - 1.0 {
            cut = true;
        }
        let (dx, dy) = ((x + 0.5 - px as f32 / 2.0).abs(), (y + 0.5 - px as f32 / 2.0).abs());
        let r = if s.kind == Kind::Square { dx.max(dy) } else { dx.hypot(dy) };
        out = out.max(r - outer);
    }
    Fit { outside: pct(out.max(0.0), px), cut, clash }
}

/// 字の大きさの上限は、決まり（字どうしが重ならず・はみ出し ≤ 枠の太さの半分・画像の端で切れない）で出した値と同じ。
/// 上限を外して 100% から 5% 刻みで測り、どれかの見本が決まりを外れる 1 つ手前を「決まりで出した上限」とする。
#[test]
fn the_text_size_limits_sit_where_the_rule_puts_them() {
    if !fonts_ok() {
        return;
    }
    let allow = Settings::default().border as f32 / 2.0;
    for kind in Kind::ALL {
        let group: Vec<Settings> = samples().into_iter().filter(|s| s.kind == kind).collect();
        let mut best = 100;
        for v in (100..=200).step_by(5) {
            let ok = group.iter().all(|s| {
                let f = fit(s, f64::from(v));
                !f.clash && !f.cut && f.outside <= allow
            });
            if !ok {
                break;
            }
            best = v;
        }
        assert_eq!(f64::from(best), kind.text_max(), "{} の決まりで出した上限 {best}%・設定の上限 {}%", kind.key(), kind.text_max());
    }
}

// ---------------------------------------------------------------- かすれ

struct Wear {
    frame: f64,
    text: f64,
    rim: f64,
}

/// かすれ k（0〜100）で、枠・字のほとんど消えた画素の割合（%）と、枠の欠けが地につながる割合（%）。3 種類の印 × 模様 4 通りの平均。
fn wear_at(k: f64) -> Wear {
    let px = 400_u32;
    let stamps = [
        Settings { kind: Kind::Mitome, name: "山田".into(), ..Settings::default() },
        Settings { kind: Kind::Date, name: "山田".into(), dept: "総務課".into(), ..Settings::default() },
        Settings { kind: Kind::Square, square: "株式会社見本之印".into(), ..Settings::default() },
    ];
    let (mut f_sum, mut t_sum, mut r_sum, mut n) = (0.0, 0.0, 0.0, 0.0);
    for st in &stamps {
        for seed in 1..=4 {
            let base = Settings { kasure: 0.0, tilt: 0.0, seed, ..st.clone() };
            let f0 = mask(&render(&base, px, opts(Parts::FRAME), None));
            let t0 = mask(&render(&base, px, opts(Parts::TEXT), None));
            let is_f: Vec<bool> = f0.iter().zip(&t0).map(|(&f, &t)| f && !t).collect();
            let is_t: Vec<bool> = f0.iter().zip(&t0).map(|(&f, &t)| t && !f).collect();
            let ground: Vec<bool> = f0.iter().zip(&t0).map(|(&f, &t)| !f && !t).collect();
            let (nf, nt) = (is_f.iter().filter(|&&v| v).count() as f64, is_t.iter().filter(|&&v| v).count() as f64);
            let d = render(&Settings { kasure: k, ..base.clone() }, px, opts(Parts::ALL), None);
            let gone: Vec<bool> = d.data().as_chunks::<4>().0.iter().map(|p| p[3] < 32).collect();
            let hf = (0..gone.len()).filter(|&i| is_f[i] && gone[i]).count() as f64;
            let ht = (0..gone.len()).filter(|&i| is_t[i] && gone[i]).count() as f64;
            // 地から、消えた枠の画素を伝ってたどれる所（縁から食い込んだ欠け）
            let pxu = px as usize;
            let mut seen = ground.clone();
            let mut stack: Vec<usize> = (0..seen.len()).filter(|&i| seen[i]).collect();
            let mut rim = 0.0;
            while let Some(i) = stack.pop() {
                let (x, y) = (i % pxu, i / pxu);
                let mut nb = Vec::with_capacity(4);
                if x > 0 {
                    nb.push(i - 1);
                }
                if x + 1 < pxu {
                    nb.push(i + 1);
                }
                if y > 0 {
                    nb.push(i - pxu);
                }
                if y + 1 < pxu {
                    nb.push(i + pxu);
                }
                for j in nb {
                    if !seen[j] && is_f[j] && gone[j] {
                        seen[j] = true;
                        rim += 1.0;
                        stack.push(j);
                    }
                }
            }
            f_sum += hf / nf * 100.0;
            t_sum += ht / nt * 100.0;
            r_sum += if hf > 0.0 { rim / hf * 100.0 } else { 100.0 };
            n += 1.0;
        }
    }
    Wear { frame: f_sum / n, text: t_sum / n, rim: r_sum / n }
}

/// かすれの基準: 既定の 10 で枠は少し欠け（0.3〜4%）字はほぼ欠けない（≤ 0.3%）・いちばん強い 100 で枠ははっきり欠け（12〜40%）字は読める（≤ 3%）・
/// 枠の欠けは強さに沿って増える（単調・一次の当てはまり R² ≥ 0.95・10 刻みの増え方の最大 ÷ 平均 ≤ 2.5）・欠けは縁から（≥ 85%）。
#[test]
fn the_wear_chips_the_frame_and_keeps_the_letters() {
    if !fonts_ok() {
        return;
    }
    let levels: Vec<f64> = (0..=10).map(|i| f64::from(i) * 10.0).collect();
    let rows: Vec<Wear> = levels.iter().map(|&k| wear_at(k)).collect();
    let at = |k: usize| &rows[k / 10];
    let (xs, ys): (Vec<f64>, Vec<f64>) = (levels.clone(), rows.iter().map(|r| r.frame).collect());
    let n = xs.len() as f64;
    let (mx, my) = (xs.iter().sum::<f64>() / n, ys.iter().sum::<f64>() / n);
    let sxy: f64 = xs.iter().zip(&ys).map(|(x, y)| (x - mx) * (y - my)).sum();
    let sxx: f64 = xs.iter().map(|x| (x - mx).powi(2)).sum();
    let slope = sxy / sxx;
    let ssr: f64 = xs.iter().zip(&ys).map(|(x, y)| (y - (my + slope * (x - mx))).powi(2)).sum();
    let sst: f64 = ys.iter().map(|y| (y - my).powi(2)).sum();
    let r2 = if sst > 0.0 { 1.0 - ssr / sst } else { 1.0 };
    let steps: Vec<f64> = ys.windows(2).map(|w| w[1] - w[0]).collect();
    let monotone = steps.iter().all(|&d| d >= -0.3);
    let ratio = steps.iter().copied().fold(f64::MIN, f64::max) / (steps.iter().sum::<f64>() / steps.len() as f64).max(1e-9);
    let table: String = rows
        .iter()
        .zip(&levels)
        .map(|(r, k)| format!("{k:>5.0} 枠 {:>5.1}% 字 {:>4.1}% 縁から {:>5.1}%\n", r.frame, r.text, r.rim))
        .collect();
    let mut bad = Vec::new();
    let mut want = |ok: bool, what: String| {
        if !ok {
            bad.push(what);
        }
    };
    want((0.3..=4.0).contains(&at(10).frame), format!("既定（10）の枠の欠け {:.2}（0.3〜4%）", at(10).frame));
    want(at(10).text <= 0.3, format!("既定（10）の字の欠け {:.2}（≤ 0.3%）", at(10).text));
    want((12.0..=40.0).contains(&at(100).frame), format!("いちばん強い（100）の枠の欠け {:.2}（12〜40%）", at(100).frame));
    want(at(100).text <= 3.0, format!("いちばん強い（100）の字の欠け {:.2}（≤ 3%）", at(100).text));
    want(monotone, "枠の欠けが単調に増えない".into());
    want(r2 >= 0.95, format!("枠の欠けの増え方 R² {r2:.2}（≥ 0.95）"));
    want(ratio <= 2.5, format!("10 刻みの最大 ÷ 平均 {ratio:.2}（≤ 2.5）"));
    want(at(50).rim >= 85.0 && at(100).rim >= 85.0, format!("欠けが縁から {:.1}・{:.1}（≥ 85%）", at(50).rim, at(100).rim));
    assert!(bad.is_empty(), "かすれの基準を外れた:\n{}\n{table}", bad.join("\n"));
}
