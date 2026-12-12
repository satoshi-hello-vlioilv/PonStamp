//! 作り物の窓（撮影の道具・試験が使う）。窓だけが答えること（保存・常駐・ショートカット・更新・配布）に、決まった答えを返す。
//! 登録した印と設定は覚える（画面の操作が、保存を通って読み戻せる）。

use crate::api::{Backend, Res};
use serde_json::{json, Map, Value};
use std::sync::Mutex;

pub struct Demo {
    state: Mutex<Value>,
    /// 窓へ渡された物の記録（試験が見る）
    pub log: Mutex<Vec<String>>,
}

impl Demo {
    /// 使い込んだ状態（登録した印 3 つ・常駐あり・ショートカットあり・最新の版）。
    pub fn new(version: &str) -> Demo {
        let size = json!({"mitome": 10.5, "date": 15, "square": 21});
        let state = json!({
            "presets": [
                {"name": "認印 山田", "s": {"type": "mitome", "name": "山田", "color": "#d6343a", "size": size}},
                {"name": "日付印 総務", "s": {"type": "date", "name": "山田", "dept": "総務課", "color": "#d6343a", "size": size}},
                {"name": "社印", "s": {"type": "square", "square": "株式会社見本之印", "color": "#d6343a", "size": size}},
            ],
            "last": null,
            "outputDir": "C:\\Users\\yamada\\Pictures\\電子印",
            "updateSource": "\\\\fs01\\共有\\Releases",
            "updateSourceUsed": "\\\\fs01\\共有\\Releases",
            "releaseFolder": "", "versionsFolder": "",
            "autostart": {"on": true, "can": true},
            "info": {"shell": "gpui", "name": "PonStamp", "version": version, "installed": true, "root": "C:\\Users\\yamada\\AppData\\Local\\PonStamp"},
            "shortcut": {"ask": false, "links": ["C:\\Users\\yamada\\Desktop\\PonStamp.lnk", "C:\\Users\\yamada\\AppData\\Roaming\\Microsoft\\Windows\\Start Menu\\Programs\\PonStamp.lnk"]},
            "update": {"state": "latest", "current": version, "checkedAt": "2026-10-27 09:30"},
            "notes": [],
        });
        Demo { state: Mutex::new(state), log: Mutex::new(Vec::new()) }
    }

    /// 初めて開いた PC（登録した印なし・ショートカットを尋ねる）。
    pub fn first(version: &str) -> Demo {
        let d = Demo::new(version);
        {
            let mut s = d.state.lock().unwrap();
            s["presets"] = json!([]);
            s["shortcut"] = json!({"ask": true, "links": []});
            s["autostart"] = json!({"on": false, "can": true});
        }
        d
    }

    /// 取り込んだ新しい版がある状態。
    pub fn update_ready(version: &str, next: &str) -> Demo {
        let d = Demo::new(version);
        d.state.lock().unwrap()["update"] = json!({"state": "ready", "current": version, "ready": next, "direction": "up"});
        d
    }

    fn note(&self, s: String) {
        self.log.lock().unwrap().push(s);
    }

    pub fn presets(&self) -> Value {
        self.state.lock().unwrap()["presets"].clone()
    }
}

fn release(version: &str) -> Value {
    let next = {
        let mut p: Vec<u32> = version.split('.').map(|x| x.parse().unwrap_or(0)).collect();
        if let Some(l) = p.last_mut() {
            *l += 1;
        }
        p.iter().map(u32::to_string).collect::<Vec<_>>().join(".")
    };
    json!({
        "reachable": true, "found": "\\\\fs01\\共有\\Releases", "adjusted": false,
        "appFolder": "\\\\fs01\\共有\\Releases\\PonStamp", "versionsFolder": "\\\\fs01\\共有\\Releases\\PonStamp\\versions",
        "names": {"app": "PonStamp", "versions": "versions", "appSet": false},
        "distributed": {"version": version, "entry": "PonStamp.exe"},
        "versions": [
            {"version": next, "placedAt": "2026-10-27T10:12:00", "placedBy": "sato", "placedPc": "PC-0123", "bytes": 9437184, "inVersions": true},
            {"version": version, "placedAt": "2026-10-20T16:40:00", "placedBy": "sato", "placedPc": "PC-0123", "bytes": 9332736, "inVersions": true},
        ],
        "entry": {"exists": true, "path": "\\\\fs01\\共有\\Releases\\PonStamp\\PonStamp.exe"},
        "problems": [],
    })
}

impl Backend for Demo {
    fn load(&self) -> Value {
        self.state.lock().unwrap().clone()
    }
    fn save_last(&self, value: Value) -> Res<()> {
        self.state.lock().unwrap()["last"] = value;
        Ok(())
    }
    fn save_presets(&self, value: Value) -> Res<()> {
        self.state.lock().unwrap()["presets"] = value;
        Ok(())
    }
    fn set_settings(&self, patch: Map<String, Value>) -> Res<Value> {
        let mut s = self.state.lock().unwrap();
        for (k, v) in patch {
            s[k] = v;
        }
        Ok(s.clone())
    }
    fn save_png(&self, png: Vec<u8>, name: &str, dpi: u32) -> Res<String> {
        self.note(format!("save {name} {dpi}dpi {}bytes", png.len()));
        Ok(format!("C:\\Users\\yamada\\Pictures\\電子印\\{name}.png"))
    }
    fn copy_png(&self, png: Vec<u8>, dpi: u32) -> Res<bool> {
        self.note(format!("copy {dpi}dpi {}bytes", png.len()));
        Ok(true)
    }
    fn open_folder(&self) -> Res<()> {
        self.note("open_folder".into());
        Ok(())
    }
    fn reveal(&self, path: &str) -> Res<()> {
        self.note(format!("reveal {path}"));
        Ok(())
    }
    fn set_autostart(&self, on: bool) -> Res<Value> {
        let mut s = self.state.lock().unwrap();
        s["autostart"]["on"] = json!(on);
        Ok(s["autostart"].clone())
    }
    fn update_status(&self) -> Value {
        self.state.lock().unwrap()["update"].clone()
    }
    fn update_check(&self) -> Res<()> {
        Ok(())
    }
    fn update_apply(&self) -> Res<()> {
        self.note("update_apply".into());
        Ok(())
    }
    fn probe_source(&self, value: &str) -> Res<Value> {
        Ok(json!({"ok": !value.is_empty(), "message": if value.is_empty() { "置き場が空です" } else { "置き場に届きました（版 1.5.0）" }}))
    }
    fn shortcut_make(&self) -> Res<Value> {
        Ok(json!({"made": ["デスクトップ", "スタート"], "problems": []}))
    }
    fn shortcut_decline(&self) -> Res<Value> {
        Ok(json!({}))
    }
    fn release_view(&self) -> Res<Value> {
        let v = self.state.lock().unwrap()["info"]["version"].as_str().unwrap_or("1.0.0").to_string();
        Ok(release(&v))
    }
    fn release_place(&self, name: &str, zip: Vec<u8>) -> Res<Value> {
        self.note(format!("place {name} {}bytes", zip.len()));
        Ok(json!({"version": "9.9.9"}))
    }
    fn release_distribute(&self, version: &str) -> Res<Value> {
        self.note(format!("distribute {version}"));
        Ok(json!({"version": version, "notes": []}))
    }
    fn release_remove(&self, version: &str) -> Res<Value> {
        self.note(format!("remove {version}"));
        Ok(json!({"version": version}))
    }
    fn notify(&self, text: &str) {
        self.note(format!("notify {text}"));
    }
    fn hide(&self) {}
    fn quit(&self) {}
}
