//! 画面からの問い合わせに、本物で答える（関数で直接）。
//!
//! 置き場・保存先に触る重い物（共有・BOX は遅い）は、画面が裏の糸から呼ぶ。失敗は利用者に見せる日本語の文で返す。

use crate::{autostart, clip, lnk, send, snap, snipkey, Cmd, Ctx};
use ps_core::brand::brand;
use ps_core::hotkey::ACTIONS;
use ps_core::{files, install, pngx};
use ps_ui::api::{Backend, Folder, Res, Take};
use serde_json::{json, Map, Value};
use std::sync::Arc;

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
    let opener = if cfg!(windows) { "explorer" } else { "xdg-open" };
    std::process::Command::new(opener).arg(&dir).spawn().map(|_| ()).map_err(|e| format!("開けません（{}）: {e}", dir.display()))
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
        st["updateSourceUsed"] = json!(ctx.update_source());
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

    fn save_png(&self, png: Vec<u8>, name: &str, dpi: u32, to: Folder) -> Res<String> {
        let png = pngx::with_dpi(&png, dpi)?;
        files::save(&self.ctx.folder(to), name, &png).map(|p| p.display().to_string())
    }

    fn copy_png(&self, png: Vec<u8>, dpi: u32) -> Res<bool> {
        if !cfg!(windows) {
            return Ok(false);
        }
        let png = pngx::with_dpi(&png, dpi)?;
        let dib = pngx::dibv5(&pngx::decode(&png)?, dpi);
        clip::put(&png, &dib)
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

    fn release_view(&self) -> Res<Value> {
        let ctx = &self.ctx;
        Ok(ctx.updater.release_view(&ctx.update_source(), &ctx.layout()))
    }

    fn release_place(&self, name: &str, zip: Vec<u8>) -> Res<Value> {
        let ctx = &self.ctx;
        ctx.updater.place(&ctx.update_source(), &ctx.layout(), name, &zip)
    }

    fn release_distribute(&self, version: &str) -> Res<Value> {
        let ctx = &self.ctx;
        ctx.updater.distribute(&ctx.update_source(), &ctx.layout(), version)
    }

    fn release_remove(&self, version: &str) -> Res<Value> {
        let ctx = &self.ctx;
        ctx.updater.remove(&ctx.update_source(), version)
    }

    fn notify(&self, text: &str) {
        send(Cmd::Toast(text.to_string()));
    }
}
