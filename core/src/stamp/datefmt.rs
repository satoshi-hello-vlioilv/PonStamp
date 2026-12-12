//! 日付の書式（版 1.5 までの app/js/stamp.js の formatDate・legacyDateTpl と同じ決まり）。
//!
//! 書式は Excel の表示形式と同じ記号で書く（事務で見慣れた型。記号の外の字はそのまま出す。記号の字をそのまま出すときは "" で囲む）:
//!   yyyy 2026・yy 26・e 8（和暦の年）・ee 08・g R・gg 令・ggg 令和・m 11・mm 11（2 桁）・d 4・dd 04・aaa 水・aaaa 水曜日
//! 大文字・小文字は区別しない。

use chrono::{Datelike, NaiveDate};

/// 決まった書式（画面が今日の日付の例を付けて並べる）。quick はよく使う形（札で並べる。ほかは「ほかの形」の一覧）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Preset {
    pub v: &'static str,
    pub quick: bool,
}

const fn p(v: &'static str, quick: bool) -> Preset {
    Preset { v, quick }
}

pub const DATE_PRESETS: [Preset; 14] = [
    p("'yy.m.d", true),
    p("yy.m.d", true),
    p("yy/m/d", true),
    p("yyyy/m/d", true),
    p("yyyy/mm/dd", true),
    p("ge.m.d", true),
    p("ggge年m月d日", true),
    p("yyyy.m.d", false),
    p("yy/mm/dd", false),
    p("yyyy-mm-dd", false),
    p("ge/m/d", false),
    p("e.m.d", false),
    p("yyyy年m月d日", false),
    p("yy年m月d日", false),
];

/// 書式の記号（画面の説明が並べる。例は 2026-11-04）。
pub const DATE_TOKENS: [(&str, &str); 10] = [
    ("yyyy", "西暦 4 桁"),
    ("yy", "西暦 2 桁"),
    ("e", "和暦の年"),
    ("g", "R"),
    ("ggg", "令和"),
    ("m", "月"),
    ("mm", "月 2 桁"),
    ("d", "日"),
    ("dd", "日 2 桁"),
    ("aaa", "曜日"),
];

struct Era {
    from: (i32, u32, u32),
    g: &'static str,
    gg: &'static str,
    ggg: &'static str,
}

/// 元号（始まる日の新しい順）。g・gg・ggg と e はこれで決める。
const ERAS: [Era; 3] = [
    Era { from: (2019, 5, 1), g: "R", gg: "令", ggg: "令和" },
    Era { from: (1989, 1, 8), g: "H", gg: "平", ggg: "平成" },
    Era { from: (1926, 12, 25), g: "S", gg: "昭", ggg: "昭和" },
];

const WEEK: [char; 7] = ['日', '月', '火', '水', '木', '金', '土'];

/// 記号を探す順（JavaScript の正規表現の並びと同じ。長い方を先に）。
const TOKENS: [&str; 13] = ["yyyy", "yy", "ggg", "gg", "g", "ee", "e", "mm", "m", "dd", "d", "aaaa", "aaa"];

fn two(v: i64) -> String {
    format!("{v:02}")
}

/// 日付 d を書式 tpl で書く。
pub fn format_date(tpl: &str, d: NaiveDate) -> String {
    let (y, m, dd) = (d.year(), d.month(), d.day());
    let era = ERAS.iter().find(|e| d >= NaiveDate::from_ymd_opt(e.from.0, e.from.1, e.from.2).expect("元号の始まる日"));
    let ey = era.map_or(y, |e| y - e.from.0 + 1);
    let wd = WEEK[d.weekday().num_days_from_sunday() as usize];
    let chars: Vec<char> = tpl.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    'scan: while i < chars.len() {
        // "…" の中はそのまま（閉じる " が無ければ " も字）
        if chars[i] == '"' {
            if let Some(j) = chars[i + 1..].iter().position(|&c| c == '"') {
                out.extend(&chars[i + 1..i + 1 + j]);
                i += j + 2;
                continue;
            }
        }
        for t in TOKENS {
            let n = t.len();
            if i + n <= chars.len() && chars[i..i + n].iter().zip(t.chars()).all(|(a, b)| a.to_ascii_lowercase() == b) {
                match t {
                    "yyyy" => out.push_str(&y.to_string()),
                    "yy" => out.push_str(&two(i64::from(y % 100))),
                    "e" => out.push_str(&ey.to_string()),
                    "ee" => out.push_str(&two(i64::from(ey))),
                    "g" => out.push_str(era.map_or("", |e| e.g)),
                    "gg" => out.push_str(era.map_or("", |e| e.gg)),
                    "ggg" => out.push_str(era.map_or("", |e| e.ggg)),
                    "m" => out.push_str(&m.to_string()),
                    "mm" => out.push_str(&two(i64::from(m))),
                    "d" => out.push_str(&dd.to_string()),
                    "dd" => out.push_str(&two(i64::from(dd))),
                    "aaa" => out.push(wd),
                    _ => {
                        out.push(wd);
                        out.push_str("曜日");
                    }
                }
                i += n;
                continue 'scan;
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

/// 1.4 までの日付の形（年の書き方 dateFmt・区切り dateSep・2 桁 pad）→ 書式。
pub fn legacy_tpl(date_fmt: &str, date_sep: &str, pad: bool) -> String {
    let year = match date_fmt {
        "y4" => "yyyy",
        "y2n" => "yy",
        "r" => "ge",
        "rk" => "ggge",
        "rn" => "e",
        _ => "'yy",
    };
    let (m, d) = if pad { ("mm", "dd") } else { ("m", "d") };
    if date_sep == "kanji" {
        return format!("{year}年{m}月{d}日");
    }
    let sep = if date_sep == "/" || date_sep == "-" { date_sep } else { "." };
    format!("{year}{sep}{m}{sep}{d}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(y: i32, m: u32, dd: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, dd).unwrap()
    }

    /// 記号ごとの値（大文字も同じ・"…" の中はそのまま）。tools/date-eval.mjs の 1 項目目と同じ。
    #[test]
    fn every_token_has_its_value() {
        let day = d(2026, 11, 4); // 水曜日
        let want = [
            ("yyyy", "2026"),
            ("yy", "26"),
            ("e", "8"),
            ("ee", "08"),
            ("g", "R"),
            ("gg", "令"),
            ("ggg", "令和"),
            ("m", "11"),
            ("mm", "11"),
            ("d", "4"),
            ("dd", "04"),
            ("aaa", "水"),
            ("aaaa", "水曜日"),
            ("'yy.m.d", "'26.11.4"),
            ("yyyy/mm/dd", "2026/11/04"),
            ("ge/m/d", "R8/11/4"),
            ("ggge年m月d日", "令和8年11月4日"),
            ("\"Date:\" yyyy", "Date: 2026"),
            ("YYYY/M/D", "2026/11/4"),
            ("\"yyyy", "\"2026"),
        ];
        for (tpl, v) in want {
            assert_eq!(format_date(tpl, day), v, "{tpl}");
        }
    }

    #[test]
    fn eras_change_on_their_first_day() {
        assert_eq!(format_date("ggge年m月d日", d(2019, 4, 30)), "平成31年4月30日");
        assert_eq!(format_date("ggge年m月d日", d(2019, 5, 1)), "令和1年5月1日");
        assert_eq!(format_date("ge.m.d", d(1989, 1, 7)), "S64.1.7");
        assert_eq!(format_date("ge.m.d", d(1989, 1, 8)), "H1.1.8");
        // 昭和より前は元号が無い（年はそのまま）
        assert_eq!(format_date("ggge", d(1900, 1, 1)), "1900");
    }

    #[test]
    fn presets_are_fourteen_and_seven_are_quick() {
        assert_eq!(DATE_PRESETS.len(), 14);
        assert_eq!(DATE_PRESETS.iter().filter(|p| p.quick).count(), 7);
        let mut v: Vec<&str> = DATE_PRESETS.iter().map(|p| p.v).collect();
        v.sort_unstable();
        v.dedup();
        assert_eq!(v.len(), 14, "重ならない");
    }

    /// 1.4 の dateText をそのまま写した物（引き継ぎの確かめの相手）。
    fn old(fmt: &str, sep: &str, pad: bool, day: NaiveDate) -> String {
        let (y, m, dd) = (day.year(), day.month(), day.day());
        let p = |v: u32| if pad { format!("{v:02}") } else { v.to_string() };
        let yy = format!("{:02}", y % 100);
        let ry = y - 2018;
        let year = match fmt {
            "y4" => y.to_string(),
            "y2n" => yy,
            "r" => format!("R{ry}"),
            "rk" => format!("令和{ry}"),
            "rn" => ry.to_string(),
            _ => format!("'{yy}"),
        };
        if sep == "kanji" {
            return format!("{year}年{}月{}日", p(m), p(dd));
        }
        let sep = if sep == "/" || sep == "-" { sep } else { "." };
        format!("{year}{sep}{}{sep}{}", p(m), p(dd))
    }

    /// 1.4 の形（年の書き方 6 × 区切り 4 × 2 桁 2）を書式に直して書いた字が、1.4 の描き方と同じ。
    #[test]
    fn the_old_forms_carry_over_to_the_same_text() {
        let mut n = 0;
        for fmt in ["y2", "y2n", "y4", "r", "rk", "rn"] {
            for sep in [".", "/", "-", "kanji"] {
                for pad in [false, true] {
                    for day in [d(2026, 11, 4), d(2027, 1, 9)] {
                        n += 1;
                        assert_eq!(format_date(&legacy_tpl(fmt, sep, pad), day), old(fmt, sep, pad, day), "{fmt} {sep} {pad}");
                    }
                }
            }
        }
        assert_eq!(n, 96);
    }
}
