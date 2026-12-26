//! どのアプリを使っていても効くショートカットキー（画面キャプチャ）の決まり: 何に使えるか・書き方・使える組み合わせ。
//!
//! 設定（state.json）は「Ctrl+Alt+S」の形の文字。空なら使わない。Windows に届け出るのは窓の `exe/hotkeys.rs`。

use std::fmt;

/// ショートカットキーで動かせること。
pub struct Action {
    /// 設定のキー
    pub key: &'static str,
    pub label: &'static str,
    pub default: &'static str,
}

/// 並びは画面に出す順（番号は窓が Windows に届け出る番号にもなる）。
pub const ACTIONS: [Action; 3] = [
    Action { key: "hotkeyRegion", label: "範囲・窓を選んで撮る", default: "Ctrl+Alt+S" },
    Action { key: "hotkeyFull", label: "画面全体を撮る", default: "Ctrl+Alt+F" },
    Action { key: "hotkeyRepeat", label: "前と同じ範囲を撮る", default: "Ctrl+Alt+R" },
];

/// キーの組み合わせ。key は A〜Z・0〜9・F1〜F24。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Hotkey {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub win: bool,
    key: String,
}

fn function_key(key: &str) -> Option<u32> {
    key.strip_prefix('F').filter(|n| !n.starts_with('0')).and_then(|n| n.parse().ok()).filter(|n| (1..=24).contains(n))
}

impl Hotkey {
    /// 使える組み合わせか確かめて作る。ほかのアプリの操作（Ctrl+C・F5 など）を奪う組み合わせは断る。
    pub fn new(ctrl: bool, alt: bool, shift: bool, win: bool, key: &str) -> Result<Hotkey, String> {
        let key = key.trim().to_uppercase();
        let mods = [ctrl, alt, shift, win].iter().filter(|m| **m).count();
        let letter = key.len() == 1 && key.as_bytes()[0].is_ascii_alphanumeric();
        if function_key(&key).is_some() {
            if mods == 0 {
                return Err(format!("{key} だけでは使えません（Ctrl・Alt・Shift のどれかと一緒に押してください）"));
            }
        } else if !letter {
            return Err("使えるのは、A〜Z・0〜9・F1〜F24 です".into());
        } else if mods < 2 {
            return Err("Ctrl＋Alt＋S のように、Ctrl・Alt・Shift のうち 2 つ以上と一緒に押してください".into());
        }
        Ok(Hotkey { ctrl, alt, shift, win, key })
    }

    pub fn parse(s: &str) -> Result<Hotkey, String> {
        let mut parts: Vec<&str> = s.split('+').map(str::trim).collect();
        let key = parts.pop().unwrap_or("");
        let mut m = [false; 4];
        for p in parts {
            let i = ["ctrl", "alt", "shift", "win"].iter().position(|n| p.eq_ignore_ascii_case(n));
            m[i.ok_or_else(|| format!("キーの書き方が違います: {s}"))?] = true;
        }
        Hotkey::new(m[0], m[1], m[2], m[3], key)
    }

    /// Windows のキーの番号（仮想キー）。
    pub fn vk(&self) -> u32 {
        // 英数字の番号は ASCII と同じ。VK_F1 = 0x70
        function_key(&self.key).map_or_else(|| u32::from(self.key.as_bytes()[0]), |n| 0x6F + n)
    }
}

impl fmt::Display for Hotkey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (on, name) in [(self.ctrl, "Ctrl+"), (self.alt, "Alt+"), (self.shift, "Shift+"), (self.win, "Win+")] {
            if on {
                f.write_str(name)?;
            }
        }
        f.write_str(&self.key)
    }
}

/// 設定に書く形にそろえる（空は「使わない」）。
pub fn normalize(s: &str) -> Result<String, String> {
    if s.trim().is_empty() {
        return Ok(String::new());
    }
    Hotkey::parse(s).map(|h| h.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_text_round_trips() {
        for a in ACTIONS {
            assert_eq!(normalize(a.default).unwrap(), a.default, "既定はどれも使える形");
        }
        assert_eq!(normalize(" shift + ctrl+a ").unwrap(), "Ctrl+Shift+A", "書き方をそろえる");
        assert_eq!(normalize("ctrl+f12").unwrap(), "Ctrl+F12");
        assert_eq!(normalize("  ").unwrap(), "");
        assert_eq!(Hotkey::parse("Ctrl+Alt+S").unwrap().vk(), 0x53);
        assert_eq!(Hotkey::parse("Ctrl+F12").unwrap().vk(), 0x7B);
        assert_eq!(Hotkey::parse("Ctrl+Alt+0").unwrap().vk(), 0x30);
    }

    #[test]
    fn keys_that_steal_from_other_apps_are_refused() {
        for bad in ["Ctrl+C", "Alt+F", "S", "F5", "Ctrl+Alt+Enter", "Ctrl+Alt+", "Hyper+Alt+S", "Ctrl+F25", "Ctrl+Alt+あ"] {
            assert!(normalize(bad).is_err(), "{bad}");
        }
    }
}
