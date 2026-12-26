//! 配布の置き場を変える（LotScope と同じ形）: いまの置き場の中身を新しい場所へ写し、前の置き場に「引っ越し先」を残す。
//!
//! - アプリのフォルダごと写す（版・配る版・配る入口・権限の表・利用状況）。新しい場所の隣の一時フォルダへ写し終えてから名前を付ける
//! - 前の置き場は消さない。配る版の覚え（distribute.json）に `movedTo: {dir, setAt, setBy, setPc}` を足し、各 PC が次に確かめたときに
//!   新しい置き場へ移る（2.1 までの版は、前の置き場の配る版でこの仕組みのある版になってから移る）
//! - 新しい場所にもうこのアプリの置き場があれば、写さずに切り替える

use crate::distribute::{app_folder, copy_synced, edit_distribute, Layout, Progress, Who};
use crate::pack::files_under;
use crate::paths::{now_text, same_place};
use crate::release::{self, DISTRIBUTE};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

/// 変え方。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// いまの置き場を写す
    Copy,
    /// 新しい場所にもうこのアプリの置き場がある: 切り替えるだけ
    Switch,
    /// 空のまま切り替える
    Empty,
}

/// 変える前の確かめ。
#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    pub mode: Mode,
    /// 新しい置き場のアプリのフォルダ
    pub app: PathBuf,
    pub files: usize,
    pub bytes: u64,
}

impl Plan {
    pub fn to_value(&self) -> Value {
        let mode = match self.mode {
            Mode::Copy => "copy",
            Mode::Switch => "switch",
            Mode::Empty => "empty",
        };
        json!({"mode": mode, "app": self.app, "files": self.files, "bytes": self.bytes})
    }
}

/// 写す物（「.」で始まる物〈置いている途中・消している途中・錠〉と、いま動いている合図は写さない）。
fn to_copy(app: &Path) -> Result<Vec<(String, PathBuf)>, String> {
    let list = files_under(app).map_err(|e| format!("いまの置き場を読めません（{}）: {e}", app.display()))?;
    Ok(list
        .into_iter()
        .filter(|(rel, _)| !rel.split('/').any(|n| n.starts_with('.') || n.ends_with(".lock")) && !rel.starts_with("users/now/"))
        .collect())
}

/// 新しい置き場 to（アプリのフォルダを入れる所）へ変えられるか。from: いまの置き場（届かなければ None）。
pub fn plan(from: Option<&Path>, to: &Path, layout: &Layout, app_id: &str, copy: bool) -> Result<Plan, String> {
    if !to.is_absolute() {
        return Err("新しい置き場は、ドライブ名か \\\\ から始まる場所で書いてください".into());
    }
    if !to.is_dir() {
        return Err(format!("フォルダがありません（{}）。先に作るか、ある場所を選んでください", to.display()));
    }
    let there = release::scan(to, app_id);
    let old = from.map(|f| app_folder(f, &release::scan(f, app_id), layout));
    // 名前は、いまのアプリのフォルダのまま（決めてあれば、決めた名前）
    let name = old.as_deref().filter(|_| !layout.app_set).and_then(|o| o.file_name()?.to_str()).unwrap_or(&layout.app).to_string();
    let app = app_folder(to, &there, &Layout { app: name, ..layout.clone() });
    if let Some(old) = &old {
        if to != old.as_path() && to.starts_with(old) {
            return Err("いまの置き場の中には置けません".into());
        }
        if same_place(old, &app) {
            return Err("いまの置き場と同じ場所です".into());
        }
    }
    if there.distribute.is_some() || !there.versions.is_empty() {
        return Ok(Plan { mode: Mode::Switch, app, files: 0, bytes: 0 });
    }
    if app.is_dir() && std::fs::read_dir(&app).is_ok_and(|mut d| d.next().is_some()) {
        return Err(format!("{} にはもう別の物が入っています。空の場所を選んでください", app.display()));
    }
    match old.filter(|o| copy && o.is_dir()) {
        Some(old) => {
            let list = to_copy(&old)?;
            let bytes = list.iter().filter_map(|(_, p)| std::fs::metadata(p).ok()).map(|m| m.len()).sum();
            Ok(Plan { mode: Mode::Copy, app, files: list.len(), bytes })
        }
        None => Ok(Plan { mode: Mode::Empty, app, files: 0, bytes: 0 }),
    }
}

/// 置き場を変える（写して、前の置き場に引っ越し先を残す）。→ 引っ越し先を残せなかったとき等の知らせ
pub fn go(
    from: Option<&Path>,
    to: &Path,
    layout: &Layout,
    app_id: &str,
    copy: bool,
    who: &Who,
    progress: Progress,
) -> Result<Vec<String>, String> {
    let plan = plan(from, to, layout, app_id, copy)?;
    if let (Mode::Copy, Some(from)) = (plan.mode, from) {
        let old = app_folder(from, &release::scan(from, app_id), layout);
        let name = plan.app.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let tmp = plan.app.with_file_name(format!(".{name}.copying-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let copied = copy_all(&old, &tmp, plan.bytes, progress).and_then(|()| {
            // 名前だけの空のフォルダがあれば外してから
            let _ = std::fs::remove_dir(&plan.app);
            std::fs::rename(&tmp, &plan.app).map_err(|e| format!("新しい置き場に名前を付けられません: {e}"))
        });
        if let Err(e) = copied {
            let _ = std::fs::remove_dir_all(&tmp);
            return Err(e);
        }
    }
    let mut notes = vec![];
    // 新しい置き場の覚えに、前の引っ越し先が残っていれば外す（前の場所へ戻すとき、行ったり来たりしない）
    if plan.app.join(DISTRIBUTE).is_file() {
        edit_distribute(to, app_id, |_, d| {
            d.remove("movedTo");
            Ok(())
        })?;
    }
    if let Some(from) = from.filter(|f| release::scan(f, app_id).distribute.is_some()) {
        let mark = json!({"dir": to, "setAt": now_text(), "setBy": who.login, "setPc": who.pc});
        let left = edit_distribute(from, app_id, |_, d| {
            d.insert("movedTo".into(), mark);
            Ok(())
        });
        if let Err(e) = left {
            notes.push(format!("前の置き場に引っ越し先を残せませんでした。ほかの PC は、設定の「更新の置き場」を手で変えてください: {e}"));
        }
    }
    Ok(notes)
}

fn copy_all(from: &Path, to: &Path, total: u64, progress: Progress) -> Result<(), String> {
    let mut done = 0;
    for (rel, p) in to_copy(from)? {
        let dest = rel.split('/').fold(to.to_path_buf(), |a, n| a.join(n));
        std::fs::create_dir_all(dest.parent().unwrap_or(to)).map_err(|e| format!("新しい置き場にフォルダを作れません: {e}"))?;
        copy_synced(&p, &dest, |n| {
            done += n;
            progress("新しい置き場へ写しています", done, total.max(done));
        })?;
    }
    Ok(())
}

/// 引っ越し先（配る版の覚えの movedTo をたどる。2 回まで。届かない・このアプリの置き場でない所へは移らない）。
pub fn moved_to(scan: &release::Scan, app_id: &str) -> Option<PathBuf> {
    let next = |s: &release::Scan| s.distribute.as_ref()?.raw["movedTo"]["dir"].as_str().map(PathBuf::from);
    let mut at = next(scan)?;
    for _ in 0..2 {
        let there = release::scan(&at, app_id);
        there.distribute.as_ref()?;
        match next(&there) {
            Some(n) => at = n,
            None => return Some(at),
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths::{read_json, tmp, write_json};
    use crate::release::{scan, MARKER};

    const ID: &str = "me";

    fn put(root: &Path, version: &str) {
        let app = root.join("App");
        let rel = json!({"schema": 1, "app_id": ID, "name": "App", "version": version, "zip": "a.zip", "sha256": "a".repeat(64), "exe": "App.exe"});
        write_json(&app.join("versions").join(version).join(MARKER), &rel).unwrap();
        std::fs::write(app.join("versions").join(version).join("a.zip"), vec![7; 5000]).unwrap();
        write_json(
            &app.join(DISTRIBUTE),
            &json!({"schema": 1, "app_id": ID, "version": version, "entry": "App.exe", "setAt": "2026-12-01T00:00:00"}),
        )
        .unwrap();
        write_json(&app.join("admin").join("access.json"), &json!({"rows": []})).unwrap();
        write_json(&app.join("users").join("now").join("PC@a.json"), &json!({})).unwrap();
    }

    #[test]
    fn the_place_is_copied_and_every_pc_is_told() {
        let d = tmp("place-move");
        let (a, b, c) = (d.join("a"), d.join("b"), d.join("c"));
        for x in [&b, &c] {
            std::fs::create_dir_all(x).unwrap();
        }
        put(&a, "1.0.0");
        let (lay, who) = (Layout::new("", "", "App"), Who { login: "m".into(), pc: "P".into() });
        assert_eq!(moved_to(&scan(&a, ID), ID), None);
        assert!(plan(Some(&a), &a, &lay, ID, true).unwrap_err().contains("同じ場所"));
        assert!(plan(Some(&a), &a.join("App").join("versions"), &lay, ID, true).unwrap_err().contains("中には"));
        assert!(plan(Some(&a), &d.join("nowhere"), &lay, ID, true).is_err());
        let p = plan(Some(&a), &b, &lay, ID, true).unwrap();
        assert_eq!((p.mode, p.files, p.app.clone()), (Mode::Copy, 4, b.join("App")));
        let seen = std::cell::Cell::new(0);
        go(Some(&a), &b, &lay, ID, true, &who, &|_, done, total| {
            assert!(done <= total);
            seen.set(done);
        })
        .unwrap();
        assert_eq!(seen.get(), p.bytes);
        assert_eq!(scan(&b, ID).distribute.unwrap().version, "1.0.0");
        assert!(
            b.join("App").join("admin").join("access.json").is_file() && !b.join("App").join("users").exists(),
            "権限は写し、動いている合図は写さない"
        );
        assert_eq!(moved_to(&scan(&a, ID), ID), Some(b.clone()), "前の置き場を見ている PC が付いてくる");
        assert!(scan(&a, ID).find("1.0.0").is_some(), "前の置き場は消さない");
        // もう 1 度移す: 初めの置き場を見ていた PC も、いまの置き場まで付いてくる
        go(Some(&b), &c, &lay, ID, true, &who, &|_, _, _| {}).unwrap();
        assert_eq!(moved_to(&scan(&a, ID), ID), Some(c.clone()));
        // 前の場所へ戻す（もう置き場があるので、写さずに切り替える）: 行ったり来たりしない
        assert_eq!(plan(Some(&c), &a, &lay, ID, true).unwrap().mode, Mode::Switch);
        go(Some(&c), &a, &lay, ID, true, &who, &|_, _, _| {}).unwrap();
        assert_eq!((moved_to(&scan(&a, ID), ID), moved_to(&scan(&c, ID), ID)), (None, Some(a.clone())));
        assert!(read_json(&a.join("App").join(DISTRIBUTE)).unwrap()["movedTo"].is_null());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn other_things_are_not_mixed_in_and_dead_ends_are_not_followed() {
        let d = tmp("place-refuse");
        let (a, b) = (d.join("a"), d.join("b"));
        put(&a, "1.0.0");
        std::fs::create_dir_all(b.join("App")).unwrap();
        let lay = Layout::new("", "", "App");
        assert_eq!(plan(None, &b, &lay, ID, true).unwrap().mode, Mode::Empty, "いまの置き場に届かなければ、空のまま切り替える");
        assert_eq!(plan(Some(&a), &b, &lay, ID, false).unwrap().mode, Mode::Empty);
        std::fs::write(b.join("App").join("memo.txt"), "x").unwrap();
        assert!(plan(Some(&a), &b, &lay, ID, true).unwrap_err().contains("別の物"));
        edit_distribute(&a, ID, |_, o| {
            o.insert("movedTo".into(), json!({"dir": d.join("gone")}));
            Ok(())
        })
        .unwrap();
        assert_eq!(moved_to(&scan(&a, ID), ID), None, "届かない引っ越し先へは移らない");
        let _ = std::fs::remove_dir_all(&d);
    }
}
