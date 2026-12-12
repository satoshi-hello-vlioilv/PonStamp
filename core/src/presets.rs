//! 登録した印の並び（版 1.5 までの app/js/presets.js と同じ決まり）。画面にも窓にも依らない。
//!
//! どれも元の並びを変えず、新しい並びを返す。番号がおかしい・名前が空などは Err（利用者に見せる日本語）。
//! 並びの順は、通知領域・右クリックのメニューの順と Ctrl+1〜9 の番号でもある。
//! 保存（state.json の presets）は `[{name, s}]` の JSON のまま（store.rs）。ここはそれを型にして読み書きする。

use crate::stamp::Settings;
use serde_json::{json, Value};

/// 名前の長さの上限（字）。
pub const NAME_MAX: usize = 20;
/// Ctrl+番号でコピーできる数。
pub const SHORTCUT_COUNT: usize = 9;

#[derive(Debug, Clone, PartialEq)]
pub struct Preset {
    pub name: String,
    pub s: Settings,
}

/// 保存の中身から読む（名前の無い物・印の無い物は飛ばす）。
pub fn from_value(v: &Value) -> Vec<Preset> {
    v.as_array()
        .map(|a| {
            a.iter()
                .filter_map(|p| {
                    let name = p.get("name")?.as_str().filter(|n| !n.is_empty())?;
                    let s = p.get("s").filter(|s| s.is_object())?;
                    Some(Preset { name: name.to_string(), s: Settings::from_value(s) })
                })
                .collect()
        })
        .unwrap_or_default()
}

/// 保存の形にする。
pub fn to_value(list: &[Preset]) -> Value {
    Value::Array(list.iter().map(|p| json!({"name": p.name, "s": p.s.to_value()})).collect())
}

fn check(list: &[Preset], i: usize) -> Result<(), String> {
    if i < list.len() {
        Ok(())
    } else {
        Err("その登録した印が見つかりません".into())
    }
}

/// 名前を整える（前後の空白を除き、長すぎれば切る）。空なら Err。
pub fn clean_name(name: &str) -> Result<String, String> {
    let n: String = name.trim().chars().take(NAME_MAX).collect();
    if n.is_empty() {
        Err("名前が空です".into())
    } else {
        Ok(n)
    }
}

/// i 番目を、いまの印 s で上書き（名前はそのまま）。
pub fn overwrite(list: &[Preset], i: usize, s: &Settings) -> Result<Vec<Preset>, String> {
    check(list, i)?;
    Ok(list.iter().enumerate().map(|(k, p)| if k == i { Preset { name: p.name.clone(), s: s.clone() } } else { p.clone() }).collect())
}

/// i 番目の名前を変える。ほかの印と同じ名前は断る（同じ名前は、どれを呼ぶか分からなくなる）。
pub fn rename(list: &[Preset], i: usize, name: &str) -> Result<Vec<Preset>, String> {
    check(list, i)?;
    let n = clean_name(name)?;
    if list.iter().enumerate().any(|(k, p)| k != i && p.name == n) {
        return Err(format!("「{n}」はもうあります。別の名前にしてください"));
    }
    Ok(list.iter().enumerate().map(|(k, p)| if k == i { Preset { name: n.clone(), s: p.s.clone() } } else { p.clone() }).collect())
}

/// i 番目を d（-1 = 上・+1 = 下）だけ動かす。端を越えるなら、そのままの並び。
pub fn move_by(list: &[Preset], i: usize, d: i32) -> Result<Vec<Preset>, String> {
    check(list, i)?;
    let j = i as i64 + i64::from(d);
    let mut out = list.to_vec();
    if j >= 0 && (j as usize) < list.len() {
        out.swap(i, j as usize);
    }
    Ok(out)
}

/// i 番目を消す。
pub fn remove(list: &[Preset], i: usize) -> Result<Vec<Preset>, String> {
    check(list, i)?;
    Ok(list.iter().enumerate().filter(|(k, _)| *k != i).map(|(_, p)| p.clone()).collect())
}

/// いまの印を新しく足す（同じ名前があれば Err。上書きは overwrite で明示する）。
pub fn add(list: &[Preset], name: &str, s: &Settings) -> Result<Vec<Preset>, String> {
    let n = clean_name(name)?;
    if list.iter().any(|p| p.name == n) {
        return Err(format!(
            "「{n}」はもうあります。上書きするときは、その印を呼び出して変え、「いまの印」の行の「上書き」を押してください"
        ));
    }
    let mut out = list.to_vec();
    out.push(Preset { name: n, s: s.clone() });
    Ok(out)
}

/// 呼び出した後に変えたか: 呼び出した直後の印（控え）といまの印を、印の見た目に関わる値だけで比べる。
/// プレビューの地・解像度（設定）は印ごとの物ではないので数えない。
pub fn changed(base: &Settings, now: &Settings) -> bool {
    let norm = |s: &Settings| Settings { bg: String::new(), dpi: 0, ..s.clone() };
    norm(base) != norm(now)
}

/// Ctrl+番号（'1'〜'9'）→ 登録した印の番号（無ければ None）。
pub fn shortcut_index(key: &str, count: usize) -> Option<usize> {
    let n: usize = key.parse().ok()?;
    (1..=SHORTCUT_COUNT.min(count)).contains(&n).then(|| n - 1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stamp::Kind;

    fn list() -> Vec<Preset> {
        let s = |kind, name: &str| Settings { kind, name: name.into(), ..Settings::default() };
        vec![
            Preset { name: "認印 山田".into(), s: s(Kind::Mitome, "山田") },
            Preset { name: "日付印 総務".into(), s: s(Kind::Date, "山田") },
            Preset { name: "社印".into(), s: s(Kind::Square, "山田") },
        ]
    }
    fn names(l: &[Preset]) -> Vec<&str> {
        l.iter().map(|p| p.name.as_str()).collect()
    }

    #[test]
    fn overwrite_keeps_the_name_and_the_original_list() {
        let l = list();
        let o = overwrite(&l, 0, &Settings { name: "山田太郎".into(), ..Settings::default() }).unwrap();
        assert_eq!((o[0].name.as_str(), o[0].s.name.as_str()), ("認印 山田", "山田太郎"));
        assert_eq!(l[0].s.name, "山田", "元の並びは変えない");
        assert!(overwrite(&l, 3, &Settings::default()).unwrap_err().contains("見つかりません"));
    }

    #[test]
    fn names_are_trimmed_unique_and_short() {
        let l = list();
        assert_eq!(names(&rename(&l, 2, "  会社印 ").unwrap()), ["認印 山田", "日付印 総務", "会社印"]);
        assert!(rename(&l, 2, "   ").unwrap_err().contains('空'));
        assert!(rename(&l, 2, "認印 山田").unwrap_err().contains("もうあります"));
        assert_eq!(names(&rename(&l, 0, "認印 山田").unwrap()), names(&l), "自分と同じ名前は変えないだけ");
        assert_eq!(clean_name(&"あ".repeat(30)).unwrap().chars().count(), 20);
    }

    #[test]
    fn moving_swaps_and_stops_at_the_ends() {
        let l = list();
        assert_eq!(names(&move_by(&l, 1, -1).unwrap()), ["日付印 総務", "認印 山田", "社印"]);
        assert_eq!(names(&move_by(&l, 1, 1).unwrap()), ["認印 山田", "社印", "日付印 総務"]);
        assert_eq!(names(&move_by(&l, 0, -1).unwrap()), names(&l));
        assert_eq!(names(&move_by(&l, 2, 1).unwrap()), names(&l));
    }

    #[test]
    fn remove_and_add() {
        let l = list();
        assert_eq!(names(&remove(&l, 1).unwrap()), ["認印 山田", "社印"]);
        assert_eq!(names(&add(&l, "角印 2", &Settings::default()).unwrap()), ["認印 山田", "日付印 総務", "社印", "角印 2"]);
        assert!(add(&l, "社印", &Settings::default()).unwrap_err().contains("もうあります"));
    }

    #[test]
    fn changed_ignores_the_background_and_the_resolution() {
        let base = Settings::default();
        assert!(!changed(&base, &base.clone()));
        assert!(!changed(&base, &Settings { bg: "paper".into(), dpi: 1200, ..base.clone() }));
        assert!(changed(&base, &Settings { name: "山田太郎".into(), ..base.clone() }));
        assert!(changed(&base, &Settings { size_mitome: 12.0, ..base.clone() }));
    }

    #[test]
    fn shortcut_numbers() {
        assert_eq!(shortcut_index("1", 3), Some(0));
        assert_eq!(shortcut_index("3", 3), Some(2));
        assert_eq!(shortcut_index("4", 3), None);
        assert_eq!(shortcut_index("0", 12), None);
        assert_eq!(shortcut_index("9", 12), Some(8));
        assert_eq!(shortcut_index("a", 3), None);
    }

    #[test]
    fn the_saved_form_round_trips_and_skips_broken_entries() {
        let l = list();
        assert_eq!(from_value(&to_value(&l)), l);
        let v = json!([{"name": "", "s": {}}, {"name": "x"}, {"name": "y", "s": 5}, {"name": "ok", "s": {"name": "鈴木"}}]);
        let r = from_value(&v);
        assert_eq!((r.len(), r[0].name.as_str(), r[0].s.name.as_str()), (1, "ok", "鈴木"));
    }
}
