//! この PC の作業場所の中の置き場と、JSON の読み書き。
//!
//! ```text
//! <作業場所>\                 %LOCALAPPDATA%\PonStamp（試験・開発は PONSTAMP_LOCAL_ROOT で差し替える）
//!   state.json               設定・登録した印・最後の印（store.rs）
//!   app\                     この PC のアプリ（<exe>・app.json・README.md）。ショートカットと常駐はここの exe（入口）を指す
//!   desktop\<印>\<exe>       版ごとに写した exe。窓として動くのはこちら（動いている窓が app を掴まないので、app を入れ替えられる）
//!   update\stage\            裏で取り込み、確かめ終えた次の版（stage.json がその記録）
//!   update\old\              直前の版の控え
//!   update\applied.json      入れ替えた直後の印（画面が出たら消す。出ないまま次の起動になれば控えへ戻す）
//!   update\FAILED.json       起動できなかった版（もう取り込まない）
//!   update\source.json       更新の置き場の控え（次の起動の最初に確かめる）
//!   install.json             ショートカットの記録（「今後たずねない」）
//!   entry.json               配る入口から入れた PC が控えた、入口の置き場（更新の置き場の候補になる）
//!   want.json                配る版（置き場の distribute.json の写し）
//!   me.json                  自分の権限と受けている指示の控え（置き場に届かない間も、最後に確かめた物のまま）
//!   icon\<指紋>.ico          ショートカットが指すアイコン
//!   logs\app.log             記録
//! ```

use serde_json::Value;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct Paths {
    pub root: PathBuf,
}

impl Paths {
    pub fn new(root: &Path) -> Paths {
        Paths { root: root.to_path_buf() }
    }
    pub fn app(&self) -> PathBuf {
        self.root.join("app")
    }
    pub fn desktop(&self) -> PathBuf {
        self.root.join("desktop")
    }
    pub fn work(&self) -> PathBuf {
        self.root.join("update")
    }
    pub fn stage(&self) -> PathBuf {
        self.work().join("stage")
    }
    pub fn stage_record(&self) -> PathBuf {
        self.work().join("stage.json")
    }
    pub fn old(&self) -> PathBuf {
        self.work().join("old")
    }
    pub fn applied(&self) -> PathBuf {
        self.work().join("applied.json")
    }
    pub fn failed(&self) -> PathBuf {
        self.work().join("FAILED.json")
    }
    pub fn source_record(&self) -> PathBuf {
        self.work().join("source.json")
    }
    pub fn want(&self) -> PathBuf {
        self.root.join("want.json")
    }
    /// ショートカットの記録
    pub fn install_record(&self) -> PathBuf {
        self.root.join("install.json")
    }
    /// 配る入口の置き場の控え
    pub fn entry_record(&self) -> PathBuf {
        self.root.join("entry.json")
    }
    /// 自分の権限と、受けている指示の控え（置き場に届かない間も、最後に確かめた物のまま）
    pub fn me(&self) -> PathBuf {
        self.root.join("me.json")
    }
    pub fn icons(&self) -> PathBuf {
        self.root.join("icon")
    }
    pub fn state(&self) -> PathBuf {
        self.root.join("state.json")
    }
    pub fn logs(&self) -> PathBuf {
        self.root.join("logs")
    }
}

/// JSON の中身を読む（メモ帳が付ける先頭の BOM は外す）。
pub fn parse_json(body: &[u8]) -> serde_json::Result<Value> {
    serde_json::from_slice(body.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(body))
}

/// JSON を読む。無い・読めなければ None。
pub fn read_json(p: &Path) -> Option<Value> {
    parse_json(&std::fs::read(p).ok()?).ok()
}

/// 置き場のファイルを読む。無いと言えるのは、置き場 root に届いていて、そのファイルだけが無いとき。
/// 回線が切れた・読めない・壊れているのを「無い」と取り違えると、止めた PC が使えるようになるなど、決まりが外れてしまう。
pub fn read_known(p: &Path, root: &Path) -> Result<Option<Value>, String> {
    match std::fs::read(p) {
        Ok(b) => parse_json(&b).map(Some).map_err(|e| format!("{} の形が違います: {e}", p.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound && root.is_dir() => Ok(None),
        Err(e) => Err(format!("{} を読めません: {e}", p.display())),
    }
}

/// 同じ場所か（リンク・短い名前などの書き方の違いは、実際の場所に直して比べる。Windows は大文字・小文字を見ない）。
pub fn same_place(a: &Path, b: &Path) -> bool {
    let real = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let (x, y) = (real(a), real(b));
    if cfg!(windows) {
        x.to_string_lossy().to_lowercase() == y.to_string_lossy().to_lowercase()
    } else {
        x == y
    }
}

/// JSON を書く（一時ファイル → 名前の付け替え。途中で止まっても前か後のどちらか）。
pub fn write_json(p: &Path, v: &Value) -> Result<(), String> {
    let body = serde_json::to_vec_pretty(v).unwrap_or_default();
    write_atomic(p, &body)
}

/// ファイルを書く（一時ファイル → 名前の付け替え）。
pub fn write_atomic(p: &Path, body: &[u8]) -> Result<(), String> {
    if let Some(d) = p.parent() {
        std::fs::create_dir_all(d).map_err(|e| format!("{} を作れません: {e}", d.display()))?;
    }
    let tmp = p.with_extension(format!("tmp-{}", std::process::id()));
    std::fs::write(&tmp, body).map_err(|e| format!("{} を書けません: {e}", tmp.display()))?;
    std::fs::rename(&tmp, p).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("{} を書けません: {e}", p.display())
    })
}

/// 記録に書く今の時刻（この PC の暦）。
pub fn now_text() -> String {
    chrono::Local::now().format("%Y-%m-%dT%H:%M:%S").to_string()
}

#[cfg(test)]
pub fn tmp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("ps-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_round_trip_and_bom() {
        let d = tmp("json");
        let f = d.join("a").join("x.json");
        write_json(&f, &serde_json::json!({"k": "値"})).unwrap();
        assert_eq!(read_json(&f).unwrap()["k"], "値");
        std::fs::write(&f, b"\xEF\xBB\xBF{\"k\":1}").unwrap();
        assert_eq!(read_json(&f).unwrap()["k"], 1, "メモ帳が付ける BOM も読む");
        let left: Vec<_> = std::fs::read_dir(f.parent().unwrap()).unwrap().flatten().map(|e| e.file_name()).collect();
        assert_eq!(left.len(), 1, "一時ファイルを残さない: {left:?}");
        let _ = std::fs::remove_dir_all(&d);
    }

    /// 置き場の JSON はほかの人も書ける。深い入れ子で落ちない（serde_json 1.0.157 より前は、部品の内部の名前を使った
    /// 数十 KB のファイルでスタックがあふれ、起動のたびにアプリごと落ちた。RUSTSEC-2026-0650）。
    #[test]
    fn deeply_nested_json_does_not_crash() {
        let mut body = "1".to_string();
        for _ in 0..400 {
            let text = format!("{}{body}{}", "[".repeat(120), "]".repeat(120)).replace('\\', "\\u005c").replace('"', "\\u0022");
            body = format!(r#"{{"$serde_json::private::RawValue":"{text}"}}"#);
        }
        // 読めても断っても、戻ってくればよい（落ちるとプロセスごと止まる）
        let _ = parse_json(body.as_bytes());
        assert!(parse_json("[".repeat(100_000).as_bytes()).is_err(), "ふつうの深い入れ子は断る");
    }
}
