//! 画像から読み取った字の並べ方: 語（字と場所）の集まりを、見たとおりの行と列に組み直す。
//!
//! 読み取り（Windows）は、語ごとの場所を返す。日本語は 1 字ごとに分かれて返るので、間の空き方でつなぐ:
//!   - 狭い空き … つなぐ（日本語）・空白を 1 つ（英数字どうし）
//!   - 広い空き … 列の区切り。タブにする（Excel に貼ると、そのままセルに分かれる）

use super::Area;

/// 読み取った 1 語。
#[derive(Debug, Clone, PartialEq)]
pub struct Word {
    pub text: String,
    pub area: Area,
}

/// 続けて読める 1 まとまり（1 行のうち、広い空きで区切った 1 つ）。
#[derive(Debug, Clone, PartialEq)]
pub struct Span {
    pub text: String,
    pub area: Area,
    /// 字ごとの場所（text の字と同じ数。足した空白は、前の字の右端）
    pub at: Vec<Area>,
}

impl Span {
    fn push(&mut self, w: &Word) {
        self.text.push_str(&w.text);
        self.at.extend(letters(w));
        self.area = join(self.area, w.area);
    }

    /// i 番目から n 字の場所。
    pub fn part(&self, i: usize, n: usize) -> Area {
        self.at[i..i + n].iter().copied().reduce(join).unwrap_or(self.area)
    }

    /// i 番目から n 字を隠すための場所。語の途中で切れる側は、字の場所が見積もりなので、字の高さの半分だけ広く取る
    /// （隣の字まで隠れるより、隠し漏れる方が困る）。
    pub fn cover(&self, i: usize, n: usize) -> Area {
        let (a, end) = (self.part(i, n), i + n);
        let cut = |k: usize| k > 0 && k < self.at.len() && self.at[k - 1].x + self.at[k - 1].w == self.at[k].x;
        let more = |k: usize| if cut(k) { a.h / 2 } else { 0 };
        let left = (a.x - more(i)).max(self.area.x);
        let right = (a.x + a.w + more(end)).min(self.area.x + self.area.w);
        Area { x: left, w: right - left, ..a }
    }
}

/// 語の中の字ごとの場所（語の幅を、字の幅の比〈日本語 2・英数字 1〉で分ける）。
fn letters(w: &Word) -> Vec<Area> {
    let wide = |c: char| if is_wide(c) { 2.0 } else { 1.0 };
    let all: f32 = w.text.chars().map(wide).sum();
    let mut x = 0.0;
    let at = |x: f32| (w.area.w as f32 * x / all).round() as i32;
    w.text
        .chars()
        .map(|c| {
            let from = at(x);
            x += wide(c);
            Area { x: w.area.x + from, w: (at(x) - from).max(1), ..w.area }
        })
        .collect()
}

/// 列の区切りと見る空き（字の高さの何倍か）。
const GAP_COLUMN: f32 = 1.4;
/// 英数字の間に空白を置く空き（字の高さの何倍か）。
const GAP_SPACE: f32 = 0.18;

fn is_wide(c: char) -> bool {
    c >= '\u{2e80}'
}

fn join(a: Area, b: Area) -> Area {
    let (x, y) = (a.x.min(b.x), a.y.min(b.y));
    Area { x, y, w: (a.x + a.w).max(b.x + b.w) - x, h: (a.y + a.h).max(b.y + b.h) - y }
}

/// 語を、上から下・左から右の行に分ける（縦の重なりが、低い方の半分を超えれば同じ行）。
fn rows(mut words: Vec<Word>) -> Vec<Vec<Word>> {
    words.retain(|w| !w.text.trim().is_empty());
    words.sort_by_key(|w| (w.area.y * 2 + w.area.h, w.area.x));
    let mut rows: Vec<(Area, Vec<Word>)> = vec![];
    for w in words {
        let a = w.area;
        // 「ー」「、」のように低い字でも、中心が行の中にあれば同じ行
        let same = |r: Area| {
            let over = (r.y + r.h).min(a.y + a.h) - r.y.max(a.y);
            let mid = a.y + a.h / 2;
            over * 2 > r.h.min(a.h) && (mid > r.y && mid < r.y + r.h)
        };
        match rows.iter_mut().rev().find(|(r, _)| same(*r)) {
            Some((r, list)) => {
                *r = join(*r, a);
                list.push(w);
            }
            None => rows.push((a, vec![w])),
        }
    }
    rows.sort_by_key(|(r, _)| r.y);
    rows.into_iter()
        .map(|(_, mut l)| {
            l.sort_by_key(|w| w.area.x);
            l
        })
        .collect()
}

/// 行ごとの、続けて読めるまとまり。
pub fn spans(words: Vec<Word>) -> Vec<Vec<Span>> {
    rows(words)
        .into_iter()
        .map(|row| {
            let tall = row.iter().map(|w| w.area.h).max().unwrap_or(1) as f32;
            let mut out: Vec<Span> = vec![];
            for w in row {
                let gap = |s: &Span| (w.area.x - s.area.x - s.area.w) as f32 / tall;
                match out.last_mut() {
                    Some(s) if gap(s) < GAP_COLUMN => {
                        let (a, b) = (s.text.chars().last().unwrap_or(' '), w.text.chars().next().unwrap_or(' '));
                        if !is_wide(a) && !is_wide(b) && gap(s) > GAP_SPACE {
                            s.text.push(' ');
                            s.at.push(Area { x: s.area.x + s.area.w - 1, w: 1, ..s.area });
                        }
                        s.push(&w);
                    }
                    _ => out.push(Span { at: letters(&w), text: w.text, area: w.area }),
                }
            }
            out.iter_mut().for_each(|s| super::tidy::tidy(&mut s.text, &mut s.at));
            out
        })
        .collect()
}

/// 貼り付ける字（行は改行・列はタブ）。列のある所は、同じ列が同じ位置に来るよう、空いた列にもタブを置く。
pub fn paste(rows: &[Vec<Span>]) -> String {
    let mut out = vec![];
    let mut i = 0;
    while i < rows.len() {
        // 2 つ以上に分かれた行が続く所を、1 つの表と見る（合計の行のように 1 つだけの行も、前後が表なら混ぜる）
        let end = (i..rows.len()).take_while(|&k| rows[k].len() > 1 || (k > i && rows.get(k + 1).is_some_and(|r| r.len() > 1))).count() + i;
        if end > i + 1 {
            let cols = columns(&rows[i..end]);
            for r in &rows[i..end] {
                let mut cells = vec![String::new(); cols.len()];
                for s in r {
                    let c = cols.iter().position(|&(a, b)| s.area.x < b && s.area.x + s.area.w > a).unwrap_or(0);
                    if !cells[c].is_empty() {
                        cells[c].push(' ');
                    }
                    cells[c].push_str(&s.text);
                }
                out.push(cells.join("\t").trim_end_matches('\t').to_string());
            }
            i = end;
        } else {
            out.push(rows[i].iter().map(|s| s.text.as_str()).collect::<Vec<_>>().join("\t"));
            i += 1;
        }
    }
    out.join("\n")
}

/// 表の列（左右の範囲）: 横に重なるまとまりどうしを 1 つの列にする。
fn columns(rows: &[Vec<Span>]) -> Vec<(i32, i32)> {
    let mut all: Vec<(i32, i32)> = rows.iter().flatten().map(|s| (s.area.x, s.area.x + s.area.w)).collect();
    all.sort();
    let mut cols: Vec<(i32, i32)> = vec![];
    for (a, b) in all {
        match cols.last_mut() {
            Some(c) if a < c.1 => c.1 = c.1.max(b),
            _ => cols.push((a, b)),
        }
    }
    cols
}

/// 評価関数: 字の誤りの率（直すのに要る「足す・消す・替える」の数 ÷ 正しい字の数）。空白の違いは数えない。
pub fn error_rate(want: &str, got: &str) -> f32 {
    let clean = |s: &str| s.chars().filter(|c| !c.is_whitespace()).collect::<Vec<_>>();
    let (a, b) = (clean(want), clean(got));
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.iter().enumerate() {
        let mut diag = row[0];
        row[0] = i + 1;
        for (j, y) in b.iter().enumerate() {
            let next = (diag + usize::from(x != y)).min(row[j] + 1).min(row[j + 1] + 1);
            diag = std::mem::replace(&mut row[j + 1], next);
        }
    }
    row[b.len()] as f32 / a.len().max(1) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 字を 1 つずつ、幅 w・高さ 20 で並べる（読み取りが返す形）。
    fn put(out: &mut Vec<Word>, x: i32, y: i32, w: i32, text: &str) {
        for (i, c) in text.chars().enumerate() {
            out.push(Word { text: c.to_string(), area: Area { x: x + w * i as i32, y, w: w - 1, h: 20 } });
        }
    }

    fn word(x: i32, y: i32, w: i32, h: i32, text: &str) -> Word {
        Word { text: text.into(), area: Area { x, y, w, h } }
    }

    #[test]
    fn letters_are_joined_and_latin_words_keep_a_space() {
        let mut l = vec![];
        put(&mut l, 0, 0, 20, "見積の確認");
        l.push(word(104, 2, 60, 18, "Excel"));
        l.push(word(172, 2, 50, 18, "2024"));
        put(&mut l, 0, 40, 20, "次の行");
        l.reverse();
        assert_eq!(paste(&spans(l)), "見積の確認Excel 2024\n次の行");
    }

    #[test]
    fn a_table_becomes_cells_even_with_holes() {
        let mut l = vec![];
        for (y, row) in [["品名", "数量", "金額"], ["机", "2", "8000"], ["合計", "", "8000"]].into_iter().enumerate() {
            for (x, t) in row.into_iter().enumerate() {
                put(&mut l, x as i32 * 200, y as i32 * 30, 20, t);
            }
        }
        assert_eq!(paste(&spans(l)), "品名\t数量\t金額\n机\t2\t8000\n合計\t\t8000", "空いたセルも列をずらさない");
    }

    #[test]
    fn low_letters_stay_on_their_line() {
        let l = vec![
            word(0, 0, 18, 20, "サ"),
            word(20, 8, 18, 3, "ー"),
            word(40, 0, 18, 20, "バ"),
            word(60, 14, 5, 5, "、"),
            word(80, 1, 18, 19, "機"),
        ];
        assert_eq!(paste(&spans(l)), "サーバ、機");
    }

    #[test]
    fn error_rate_counts_edits() {
        assert_eq!(error_rate("見積の確認", "見積 の確認"), 0.0);
        assert!((error_rate("見積の確認", "見積の確誌") - 0.2).abs() < 1e-6);
        assert!((error_rate("abcd", "abd") - 0.25).abs() < 1e-6);
        assert_eq!(error_rate("ab", ""), 1.0);
    }
}
