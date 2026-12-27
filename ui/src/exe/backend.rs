//! 画面からの問い合わせに、本物で答える（関数で直接）。
//!
//! 置き場・保存先に触る重い物（共有・BOX は遅い）は、画面が裏の糸から呼ぶ。失敗は利用者に見せる日本語の文で返す。

use crate::{autostart, clip, lnk, send, snap, snipkey, Cmd, Ctx};
use ps_core::access::{self, Change, Changed, Row, Table};
use ps_core::brand::brand;
use ps_core::fleet::{self, Order, Place};
use ps_core::hotkey::ACTIONS;
use ps_core::naming::{Part, Rule};
use ps_core::paths::read_json;
use ps_core::release::DISTRIBUTE;
use ps_core::shot::text::Word;
use ps_core::{files, install, pngx};
use ps_ui::api::{Backend, Folder, Res, Take};
use serde_json::{json, Map, Value};
use std::path::Path;
use std::sync::{Arc, Mutex};
use tiny_skia::Pixmap;

pub struct Real {
    ctx: Arc<Ctx>,
}

impl Real {
    pub fn new(ctx: Arc<Ctx>) -> Real {
        Real { ctx }
    }
}

/// 保存先のフォルダを OS の既定で開く（無ければ作る）。画面のボタンと通知領域のメニューが使う。
pub fn open_folder(ctx: &Ctx, which: Folder) -> Result<(), String> {
    let dir = ctx.folder(which);
    std::fs::create_dir_all(&dir).map_err(|e| format!("保存先のフォルダを作れません（{}）: {e}", dir.display()))?;
    explore(&dir)
}

/// フォルダの窓を開く。ファイルを渡すと、そのファイルを選んだ形で（Windows の外では、入っているフォルダを開くだけ）。
fn explore(at: &Path) -> Result<(), String> {
    #[cfg(windows)]
    let run = {
        use std::os::windows::process::CommandExt;
        let mut c = std::process::Command::new("explorer");
        // explorer は「/select,"場所"」の形だけを読む（引用符を付ける所を自分で決める。ファイルの名前に " は使えない）
        if at.is_file() {
            c.raw_arg(format!("/select,\"{}\"", at.display()));
        } else {
            c.arg(at);
        }
        c.spawn()
    };
    #[cfg(not(windows))]
    let run = std::process::Command::new("xdg-open").arg(if at.is_file() { at.parent().unwrap_or(at) } else { at }).spawn();
    run.map(|_| ()).map_err(|e| format!("開けません（{}）: {e}", at.display()))
}

fn now() -> chrono::NaiveDateTime {
    chrono::Local::now().naive_local()
}

impl Real {
    /// 管理の置き場と、権限の表。見るだけの人にも出すが、見られない区分には断る。
    fn managed(&self) -> Res<(Place, Table)> {
        let home = self.ctx.updater.home(&self.ctx.source())?;
        let table = Table::load(&home.access())?;
        if !table.grant(&self.ctx.updater.who).can_view() {
            return Err("管理の画面を開ける権限がありません".into());
        }
        Ok((home, table))
    }

    /// 管理する人だけの操作の門。
    fn manager(&self) -> Res<Place> {
        let (home, table) = self.managed()?;
        if !table.grant(&self.ctx.updater.who).can_manage() {
            return Err("この操作ができるのは、開発者・メンテナンス者だけです".into());
        }
        Ok(home)
    }

    fn access_answer(&self, home: &Place, table: &Table) -> Value {
        let who = &self.ctx.updater.who;
        let mut me = table.grant(who).to_value();
        (me["login"], me["pc"]) = (json!(who.login), json!(who.pc));
        json!({"rows": table.rows.iter().map(Row::to_value).collect::<Vec<_>>(), "me": me, "place": home.0})
    }
}

impl Backend for Real {
    fn load(&self) -> Value {
        let ctx = &self.ctx;
        let mut st = ctx.store.load();
        let b = brand();
        st["autostart"] = ctx.autostart_status();
        st["snipKey"] = snipkey::status(&b.name);
        st["info"] = json!({
            "shell": "gpui", "name": b.name, "version": ctx.version, "installed": ctx.installed, "exe": ctx.me, "root": ctx.paths.root,
            "commit": env!("PONSTAMP_BUILD_COMMIT"), "dev": ctx.dev,
        });
        st["shortcut"] = if ctx.installed {
            install::status(&ctx.paths, &lnk::places(), &lnk::OsLinks, &ctx.names(), true)["shortcut"].clone()
        } else {
            json!({"ask": false})
        };
        st["update"] = ctx.updater.status();
        st["updateSourceUsed"] = json!(ctx.source().path);
        st["me"] = ctx.fleet.status();
        st["hotkeyProblems"] = ctx.hotkey_problems.lock().unwrap().clone();
        st["notes"] = json!(ctx.notes.lock().unwrap().clone());
        st
    }

    fn save_last(&self, value: Value) -> Res<()> {
        self.ctx.store.set_last(value)
    }

    fn save_presets(&self, value: Value) -> Res<()> {
        self.ctx.store.set_presets(value)?;
        send(Cmd::Refresh);
        self.ctx.sync_shell_menu();
        Ok(())
    }

    fn set_settings(&self, patch: Map<String, Value>) -> Res<Value> {
        let mut st = self.ctx.store.set_settings(&patch)?;
        if ACTIONS.iter().any(|a| patch.contains_key(a.key)) {
            self.ctx.apply_hotkeys(false);
            send(Cmd::Refresh); // 通知領域のメニューのキーの字も直す
        }
        st["hotkeyProblems"] = self.ctx.hotkey_problems.lock().unwrap().clone();
        if patch.contains_key("updateSource") {
            self.ctx.updater.wake();
        }
        Ok(st)
    }

    fn save_png(&self, png: Vec<u8>, name: Option<&str>, dpi: u32, to: Folder) -> Res<String> {
        /// 名前を決めてから置くまでを 1 つずつにする（続けて撮っても、同じ連番を 2 つに付けない）
        static ONE: Mutex<()> = Mutex::new(());
        let png = pngx::with_dpi(&png, dpi)?;
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let name = name.map_or_else(|| self.next_name(), |n| Ok(n.into()))?;
        files::save(&self.ctx.folder(to), &name, &png).map(|p| p.display().to_string())
    }

    fn next_name(&self) -> Res<String> {
        let rule = Rule::of(self.ctx.store.load()["captureName"].as_str().unwrap_or(""));
        let taken = if rule.has(Part::Count) { files::png_names(&self.ctx.folder(Folder::Capture)) } else { vec![] };
        Ok(rule.name(now(), taken.iter().map(String::as_str)))
    }

    fn read_text(&self, image: &Pixmap) -> Res<Vec<Word>> {
        ps_ui::ocr::read(image)
    }

    fn discard(&self, copied: Option<u32>, file: Option<&str>) -> Res<()> {
        if let Some(mark) = copied {
            clip::clear(mark)?;
        }
        match file.map(std::fs::remove_file) {
            Some(Err(e)) if e.kind() != std::io::ErrorKind::NotFound => Err(format!("保存したファイルを消せませんでした: {e}")),
            _ => Ok(()),
        }
    }

    fn copy_png(&self, png: Vec<u8>, dpi: u32) -> Res<Option<u32>> {
        if !cfg!(windows) {
            return Ok(None);
        }
        let png = pngx::with_dpi(&png, dpi)?;
        let dib = pngx::dibv5(&pngx::decode(&png)?, dpi);
        clip::put(&png, &dib)
    }

    fn save_pdf(&self, from: &Path, body: Vec<u8>) -> Res<String> {
        let name = format!("{}_印", from.file_stem().unwrap_or_default().to_string_lossy());
        let beside = from.parent().map(|dir| files::save_as(dir, &name, "pdf", &body));
        // 書き込めない所（添付を開いた一時の場所・見るだけの共有）にある PDF は、電子印の保存先に置く
        let put = beside
            .unwrap_or_else(|| Err(String::new()))
            .or_else(|_| files::save_as(&self.ctx.folder(Folder::Stamp), &name, "pdf", &body))?;
        Ok(put.display().to_string())
    }

    fn reveal(&self, file: &Path) -> Res<()> {
        if !file.is_file() {
            return Err(format!("ファイルがありません（{}）", file.display()));
        }
        explore(file)
    }

    fn open_folder(&self, which: Folder) -> Res<()> {
        open_folder(&self.ctx, which)
    }

    fn capture(&self, take: Take, delay: u64) -> Res<()> {
        snap::begin(take, delay, true);
        Ok(())
    }

    fn pause_hotkeys(&self, pause: bool) -> Res<()> {
        self.ctx.apply_hotkeys(pause);
        Ok(())
    }

    fn snip_key(&self) -> Res<Value> {
        Ok(snipkey::status(&brand().name))
    }

    fn set_snip_key(&self, on: bool) -> Res<Value> {
        let app = &brand().name;
        if on {
            if !self.ctx.installed && !self.ctx.dev {
                return Err("この PC へ写したアプリで開いたときに設定できます（配られた exe から一度開いてください）".into());
            }
            snipkey::add(&self.ctx.snip_entry())?;
            snipkey::choose(app)?;
        } else {
            snipkey::remove(app)?;
        }
        Ok(snipkey::status(app))
    }

    fn set_autostart(&self, on: bool) -> Res<Value> {
        let ctx = &self.ctx;
        if !ctx.installed && !ctx.dev {
            return Err("この PC へ写したアプリで開いたときに設定できます（配られた exe から一度開いてください）".into());
        }
        autostart::set(&brand().name, on, &ctx.entry_exe())?;
        send(Cmd::Refresh);
        Ok(ctx.autostart_status())
    }

    fn update_check(&self) -> Res<()> {
        if !self.ctx.installed {
            return Err("この PC へ写したアプリで開いたときに確かめられます".into());
        }
        self.ctx.updater.wake();
        Ok(())
    }

    /// 取り込んだ版で開き直す。
    fn update_apply(&self) -> Res<()> {
        let v = self.ctx.updater.ready().ok_or("開き直して入れ替える版がありません")?;
        crate::locate::log(&format!("UPDATE 開き直して {v} にします"));
        crate::relaunch(&self.ctx)
    }

    fn probe_source(&self, value: &str) -> Res<Value> {
        Ok(crate::updater::Updater::probe(value))
    }

    fn shortcut_make(&self) -> Res<Value> {
        install::make(&self.ctx.paths, &lnk::places(), &lnk::OsLinks, &self.ctx.names())
    }

    fn shortcut_decline(&self) -> Res<()> {
        install::decline(&self.ctx.paths)
    }

    fn release_view(&self, cached: bool) -> Res<Value> {
        Ok(self.ctx.updater.release_view(&self.ctx.source(), cached))
    }

    fn release_progress(&self) -> Value {
        self.ctx.updater.progress()
    }

    fn release_place(&self, name: &str, zip: Vec<u8>) -> Res<Value> {
        self.ctx.updater.place(&self.ctx.source(), name, &zip)
    }

    fn release_distribute(&self, version: &str) -> Res<Value> {
        self.ctx.updater.distribute(&self.ctx.source(), version)
    }

    fn release_remove(&self, version: &str) -> Res<Value> {
        self.ctx.updater.remove(&self.ctx.source(), version)
    }

    fn release_recommend(&self, version: &str, on: bool) -> Res<Value> {
        self.ctx.updater.recommend(&self.ctx.source(), version, on)
    }

    fn place_plan(&self, to: &str, copy: bool) -> Res<Value> {
        self.ctx.updater.move_plan(&self.ctx.source(), Path::new(to), copy)
    }

    fn place_move(&self, to: &str, copy: bool) -> Res<Value> {
        let notes = self.ctx.updater.move_to(&self.ctx.source(), Path::new(to), copy)?;
        self.ctx.set_source(Path::new(to))?;
        self.ctx.updater.wake();
        self.ctx.fleet.wake();
        send(Cmd::Refresh);
        Ok(json!(notes))
    }

    fn access_view(&self) -> Res<Value> {
        let (home, table) = self.managed()?;
        Ok(self.access_answer(&home, &table))
    }

    fn access_change(&self, row: Value, remove: bool) -> Res<Value> {
        let (home, _) = self.managed()?;
        let change = if remove {
            Change::Remove(row["id"].as_str().unwrap_or("").into(), row["rev"].as_u64().unwrap_or(0))
        } else {
            Change::Put(Row::from_value(&row).ok_or("権限区分を選んでください")?)
        };
        Ok(match access::change(&home.access(), &brand().app_id, &self.ctx.updater.who, change)? {
            Changed::Conflict(row) => json!({"conflict": row.to_value()}),
            Changed::Done(table, id) => {
                self.ctx.fleet.wake();
                let mut v = self.access_answer(&home, &table);
                v["id"] = json!(id);
                v
            }
        })
    }

    fn fleet_view(&self) -> Res<Value> {
        let (home, table) = self.managed()?;
        let d = read_json(&home.0.join(DISTRIBUTE));
        let mut v = fleet::fleet(&home, &table, d.as_ref().and_then(|d| d["version"].as_str()), now());
        v["me"] = table.grant(&self.ctx.updater.who).to_value();
        v["key"] = json!(fleet::key_of(&self.ctx.updater.who));
        v["place"] = json!(home.0);
        Ok(v)
    }

    fn fleet_sessions(&self, key: Option<&str>, limit: usize) -> Res<Value> {
        let (home, table) = self.managed()?;
        Ok(fleet::sessions(&home, &table, key, limit, now()))
    }

    fn fleet_order(&self, order: Order, keys: &[String], reason: &str) -> Res<Value> {
        let (home, table) = self.managed()?;
        fleet::order(&home, &table, &self.ctx.updater.who, keys, &order, reason, now())
    }

    fn fleet_forget(&self, key: &str) -> Res<()> {
        fleet::forget(&self.manager()?, key, now())
    }

    fn fleet_keep(&self, days: i64) -> Res<usize> {
        let home = self.manager()?;
        home.set_keep_days(days)?;
        Ok(home.prune(None, now()).1)
    }

    fn order_recheck(&self) -> Res<()> {
        self.ctx.fleet.wake();
        Ok(())
    }

    fn order_delay(&self) -> Res<Value> {
        self.ctx.fleet.delay()?;
        Ok(self.ctx.fleet.status())
    }

    fn show(&self) {
        send(Cmd::Show);
    }

    fn quit(&self) {
        send(Cmd::Quit);
    }

    fn notify(&self, text: &str) {
        send(Cmd::Toast(text.to_string()));
    }
}
