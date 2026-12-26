//! 撮った画像の名前の決まり: 先頭の字と、付ける物（日付・時刻・連番）を「_」でつなぐ（キャプチャ_20261226_153012）。
//!
//! 設定には 1 つの字で覚える（`手順書_{日付}_{連番}`）。連番は、保存先にある同じ形の名前の、いちばん大きい番号の次
//! （数え直しの控えが要らず、ファイルを消しても番号が戻って前の物と紛れない）。日付も付ければ、日ごとに 001 から始まる。

use crate::files::safe_name;
use chrono::NaiveDateTime;

/// 名前に付けられる物。名前の中では、この順に並ぶ。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Date,
    Time,
    Count,
}

impl Part {
    pub const ALL: [Part; 3] = [Part::Date, Part::Time, Part::Count];

    pub fn label(self) -> &'static str {
        ["日付", "時刻", "連番"][self as usize]
    }

    /// 設定の字の中での書き方。
    fn token(self) -> String {
        format!("{{{}}}", self.label())
    }
}

/// 初めの決まり。
pub const DEFAULT: &str = "キャプチャ_{日付}_{時刻}";
/// 先頭の字の長さの上限。
const HEAD_MAX: usize = 40;

/// 名前の決まり。
#[derive(Debug, Clone, PartialEq)]
pub struct Rule {
    pub head: String,
    parts: [bool; 3],
}

impl Rule {
    /// 設定の字を読む。使えないなら、直し方の分かる文を返す。
    pub fn parse(text: &str) -> Result<Rule, String> {
        let mut rest = text.trim();
        let mut parts = [false; 3];
        for p in Part::ALL.into_iter().rev() {
            if let Some(left) = rest.strip_suffix(&p.token()) {
                parts[p as usize] = true;
                rest = left.trim_end_matches('_');
            }
        }
        if !parts.contains(&true) {
            return Err("名前に、日付・時刻・連番のどれかを付けてください".into());
        }
        if let Some(c) = rest.chars().find(|c| "\\/:*?\"<>|{}".contains(*c) || c.is_control()) {
            return Err(format!("「{c}」はファイルの名前に使えません"));
        }
        if rest.chars().count() > HEAD_MAX {
            return Err(format!("先頭の字は {HEAD_MAX} 字までです"));
        }
        Ok(Rule { head: rest.into(), parts })
    }

    /// 設定の字から（読めなければ初めの決まり）。
    pub fn of(text: &str) -> Rule {
        Rule::parse(text).or_else(|_| Rule::parse(DEFAULT)).expect("初めの決まりは読める")
    }

    pub fn has(&self, p: Part) -> bool {
        self.parts[p as usize]
    }

    /// 付ける物を入・切する。最後の 1 つは外せない（どの画像も同じ名前になるため）。→ 変えられたか
    pub fn toggle(&mut self, p: Part) -> bool {
        let mut next = self.parts;
        next[p as usize] = !next[p as usize];
        let ok = next.contains(&true);
        if ok {
            self.parts = next;
        }
        ok
    }

    fn join(&self, part: impl Fn(Part) -> String) -> String {
        let head = Some(self.head.clone()).filter(|h| !h.is_empty());
        let parts = Part::ALL.into_iter().filter(|p| self.has(*p)).map(part);
        head.into_iter().chain(parts).collect::<Vec<_>>().join("_")
    }

    /// 名前を作る（拡張子なし）。taken は、保存先にある名前（拡張子なし）。
    pub fn name<'a>(&self, at: NaiveDateTime, taken: impl IntoIterator<Item = &'a str>) -> String {
        let make = |count: &str| {
            safe_name(&self.join(|p| match p {
                Part::Date => at.format("%Y%m%d").to_string(),
                Part::Time => at.format("%H%M%S").to_string(),
                Part::Count => count.into(),
            }))
        };
        if !self.has(Part::Count) {
            return make("");
        }
        // 連番は名前の最後。その前が同じ形の名前から、番号を拾う（時刻は毎回違うので、数字 6 けたなら同じ形と見る）
        let front = make("0");
        let front = &front[..front.len() - 1];
        let front = if self.has(Part::Time) { &front[..front.len() - "153012_".len()] } else { front };
        let number = |n: &str| {
            let rest = n.strip_prefix(front)?;
            let rest = match rest.split_once('_').filter(|_| self.has(Part::Time)) {
                Some((time, rest)) if time.len() == 6 && time.bytes().all(|b| b.is_ascii_digit()) => rest,
                None if !self.has(Part::Time) => rest,
                _ => return None,
            };
            rest.parse::<u32>().ok().filter(|_| rest.bytes().all(|b| b.is_ascii_digit()))
        };
        let last = taken.into_iter().filter_map(number).max().unwrap_or(0);
        make(&format!("{:03}", last.saturating_add(1)))
    }
}

/// 設定に覚える字。
impl std::fmt::Display for Rule {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(&self.join(Part::token))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn name(rule: &str, taken: &[&str]) -> String {
        let at = chrono::NaiveDate::from_ymd_opt(2026, 12, 26).unwrap().and_hms_opt(9, 5, 3).unwrap();
        Rule::parse(rule).unwrap().name(at, taken.iter().copied())
    }

    #[test]
    fn names_follow_the_rule() {
        assert_eq!(name(DEFAULT, &[]), "キャプチャ_20261226_090503");
        assert_eq!(name("{日付}_{連番}", &[]), "20261226_001", "先頭の字は無くてもよい");
        assert_eq!(name("手順 1_{連番}", &[]), "手順_1_001", "空白は _ にする（保存の決まり）");
    }

    #[test]
    fn numbers_continue_from_the_largest_of_the_same_shape() {
        let taken = ["20261226_001", "20261226_007", "20261225_090", "20261226_x", "20261226_9_2", "2026122"];
        assert_eq!(name("{日付}_{連番}", &taken), "20261226_008", "日ごとに数える");
        assert_eq!(name("手順 1_{連番}", &["手順_1_001", "手順_1_002", "手順_1_"]), "手順_1_003", "保存で直された名前も同じ形と見る");
        assert_eq!(name("a_{連番}", &["a_999", "a_2"]), "a_1000", "3 けたを超えても続ける");
        assert_eq!(name("a_{時刻}_{連番}", &["a_080000_004", "a_08000_009"]), "a_090503_005", "時刻が違っても続きの番号");
    }

    #[test]
    fn the_rule_is_kept_as_one_text() {
        for t in [DEFAULT, "{連番}", "手順書_{日付}_{連番}", "a_b_{日付}_{時刻}_{連番}"] {
            assert_eq!(Rule::parse(t).unwrap().to_string(), t);
        }
        let mut r = Rule::of("手順書_{日付}");
        assert!(!r.toggle(Part::Date), "最後の 1 つは外せない");
        assert!(r.toggle(Part::Count) && r.toggle(Part::Date));
        assert_eq!(r.to_string(), "手順書_{連番}");
    }

    #[test]
    fn bad_rules_say_what_to_fix() {
        for (rule, say) in [("", "どれか"), ("手順書", "どれか"), ("a/b_{日付}", "使えません"), ("{時間}_{日付}", "使えません")]
        {
            assert!(Rule::parse(rule).unwrap_err().contains(say), "{rule}");
        }
        assert!(Rule::parse(&format!("{}_{{日付}}", "あ".repeat(HEAD_MAX + 1))).unwrap_err().contains("まで"));
        assert_eq!(Rule::of("{壊れた"), Rule::parse(DEFAULT).unwrap(), "読めない設定は初めの決まりに戻す");
    }
}
