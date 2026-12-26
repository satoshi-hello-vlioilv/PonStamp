//! 作り物の窓（撮影の道具・試験が使う）。窓だけが答えること（保存・常駐・ショートカット・更新・配布）に、決まった答えを返す。
//! 登録した印と設定は覚える（画面の操作が、保存を通って読み戻せる）。

use crate::api::{Backend, Folder, Res, Take};
use ps_core::hotkey::ACTIONS;
use ps_core::shot::{Area, Screen};
use ps_core::stamp::FontBook;
use serde_json::{json, Map, Value};
use std::sync::{Arc, Mutex};
use tiny_skia::{FillRule, Paint, Pixmap, Rect, Transform};

pub struct Demo {
    state: Mutex<Value>,
}

impl Demo {
    /// 使い込んだ状態（登録した印 3 つ・常駐あり・ショートカットあり・最新の版）。
    pub fn new(version: &str) -> Demo {
        let size = json!({"mitome": 10.5, "date": 15, "square": 21});
        let mut state = json!({
            "presets": [
                {"name": "認印 山田", "s": {"type": "mitome", "name": "山田", "color": "#d6343a", "size": size}},
                {"name": "日付印 総務", "s": {"type": "date", "name": "山田", "dept": "総務課", "color": "#d6343a", "size": size}},
                {"name": "社印", "s": {"type": "square", "square": "株式会社見本之印", "color": "#d6343a", "size": size}},
            ],
            "last": null,
            "outputDir": "C:\\Users\\yamada\\Pictures\\電子印",
            "captureDir": "C:\\Users\\yamada\\Pictures\\画面キャプチャ",
            "updateSource": "\\\\fs01\\共有\\Releases",
            "updateSourceUsed": "\\\\fs01\\共有\\Releases",
            "releaseFolder": "", "versionsFolder": "",
            "autostart": {"on": true, "can": true},
            "snipKey": {"can": true, "on": false, "chosen": false},
            "info": {"shell": "gpui", "name": "PonStamp", "version": version, "installed": true, "root": "C:\\Users\\yamada\\AppData\\Local\\PonStamp"},
            "shortcut": {"ask": false, "links": ["C:\\Users\\yamada\\Desktop\\PonStamp.lnk", "C:\\Users\\yamada\\AppData\\Roaming\\Microsoft\\Windows\\Start Menu\\Programs\\PonStamp.lnk"]},
            "update": {"state": "latest", "current": version, "checkedAt": "2026-10-27 09:30"},
            "notes": [],
        });
        for a in &ACTIONS {
            state[a.key] = json!(a.default);
        }
        Demo { state: Mutex::new(state) }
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
    fn save_png(&self, _png: Vec<u8>, name: &str, _dpi: u32, to: Folder) -> Res<String> {
        let dir = self.state.lock().unwrap()[to.key()].as_str().unwrap_or("").to_string();
        Ok(format!("{dir}\\{name}.png"))
    }
    fn copy_png(&self, _png: Vec<u8>, _dpi: u32) -> Res<bool> {
        Ok(true)
    }
    fn open_folder(&self, _which: Folder) -> Res<()> {
        Ok(())
    }
    fn capture(&self, _take: Take, _delay: u64) -> Res<()> {
        Ok(())
    }
    fn pause_hotkeys(&self, _pause: bool) -> Res<()> {
        Ok(())
    }
    fn snip_key(&self) -> Res<Value> {
        Ok(self.state.lock().unwrap()["snipKey"].clone())
    }
    fn set_snip_key(&self, on: bool) -> Res<Value> {
        let mut s = self.state.lock().unwrap();
        s["snipKey"] = json!({"can": true, "on": on, "chosen": false});
        Ok(s["snipKey"].clone())
    }
    fn set_autostart(&self, on: bool) -> Res<Value> {
        let mut s = self.state.lock().unwrap();
        s["autostart"]["on"] = json!(on);
        Ok(s["autostart"].clone())
    }
    fn update_check(&self) -> Res<()> {
        Ok(())
    }
    fn update_apply(&self) -> Res<()> {
        Ok(())
    }
    fn probe_source(&self, value: &str) -> Res<Value> {
        Ok(json!({"ok": !value.is_empty(), "message": if value.is_empty() { "置き場が空です" } else { "置き場に届きました（版 1.5.0）" }}))
    }
    fn shortcut_make(&self) -> Res<Value> {
        Ok(json!({"made": ["デスクトップ", "スタート"], "problems": []}))
    }
    fn shortcut_decline(&self) -> Res<()> {
        Ok(())
    }
    fn release_view(&self) -> Res<Value> {
        let v = self.state.lock().unwrap()["info"]["version"].as_str().unwrap_or("1.0.0").to_string();
        Ok(release(&v))
    }
    fn release_place(&self, _name: &str, _zip: Vec<u8>) -> Res<Value> {
        Ok(json!({"version": "9.9.9"}))
    }
    fn release_distribute(&self, version: &str) -> Res<Value> {
        Ok(json!({"version": version, "notes": []}))
    }
    fn release_remove(&self, version: &str) -> Res<Value> {
        Ok(json!({"version": version}))
    }
    fn notify(&self, _text: &str) {}
}

/// 作り物の画面（w×h 画素）: 表計算の窓の上に、会話の窓が重なっている。撮影の道具と、画面を写せない OS の試しが使う。
pub fn screen(w: u32, h: u32, scale: f32) -> Screen {
    let mut pm = Pixmap::new(w, h).expect("画面の大きさ");
    pm.fill(tiny_skia::Color::from_rgba8(38, 78, 112, 255));
    let k = scale;
    let whole = Area::of(&pm);
    let (fw, fh) = (w as f32, h as f32);
    let rect = |pm: &mut Pixmap, x: f32, y: f32, rw: f32, rh: f32, c: u32| {
        let mut p = Paint::default();
        p.set_color_rgba8((c >> 16) as u8, (c >> 8) as u8, c as u8, 255);
        if let Some(r) = Rect::from_xywh(x, y, rw, rh) {
            pm.fill_rect(r, &p, Transform::identity(), None);
        }
    };
    let say = |pm: &mut Pixmap, x: f32, y: f32, color: u32, text: &str| {
        let chain = FontBook::system().chain_of(&["Yu Gothic", "Meiryo", "IPAexGothic", "IPAPGothic"]);
        if let Some(path) = chain.path_of(text) {
            let s = 14.0 * k / ps_core::stamp::font::FS;
            let mut p = Paint::default();
            p.set_color_rgba8((color >> 16) as u8, (color >> 8) as u8, color as u8, 255);
            pm.fill_path(&path, &p, FillRule::Winding, Transform::from_translate(x, y).pre_scale(s, s), None);
        }
    };
    // 表計算の窓
    let (sx, sy, sw, sh) = (fw * 0.06, fh * 0.08, fw * 0.62, fh * 0.76);
    rect(&mut pm, sx, sy, sw, sh, 0xffffff);
    rect(&mut pm, sx, sy, sw, 34.0 * k, 0x1f6f43);
    let (cw, ch) = (sw / 6.0, 30.0 * k);
    let top = sy + 60.0 * k;
    rect(&mut pm, sx, top, sw, ch, 0xe8f0ea);
    let rows = ((sh - 60.0 * k) / ch) as usize;
    for i in 0..=rows {
        rect(&mut pm, sx, top + i as f32 * ch, sw, 1.0, 0xd0d7dd);
    }
    for i in 0..6 {
        rect(&mut pm, sx + i as f32 * cw, top, 1.0, rows as f32 * ch, 0xd0d7dd);
    }
    say(&mut pm, sx + 12.0 * k, sy + 22.0 * k, 0xffffff, "見積書_2026年12月.xlsx");
    for (i, row) in [
        ["品名", "数量", "単価", "金額", "納期", "担当"],
        ["ノートパソコン", "12", "148,000", "1,776,000", "1月15日", "佐藤"],
        ["モニター", "24", "32,500", "780,000", "1月15日", "佐藤"],
        ["キーボード", "24", "8,900", "213,600", "1月10日", "鈴木"],
        ["設置作業", "1", "120,000", "120,000", "1月20日", "高橋"],
        ["合計", "", "", "2,889,600", "", ""],
    ]
    .iter()
    .enumerate()
    {
        for (j, t) in row.iter().enumerate() {
            say(&mut pm, sx + cw * j as f32 + 8.0 * k, top + ch * i as f32 + 20.0 * k, 0x1d2330, t);
        }
    }
    // 会話の窓
    let (tx, ty, tw, th) = (fw * 0.56, fh * 0.3, fw * 0.36, fh * 0.52);
    rect(&mut pm, tx - 2.0, ty - 2.0, tw + 4.0, th + 4.0, 0x8b97a6);
    rect(&mut pm, tx, ty, tw, th, 0xf6f7fb);
    rect(&mut pm, tx, ty, tw, 34.0 * k, 0x4a55a8);
    for (i, right) in [false, true, false].into_iter().enumerate() {
        let bx = if right { tx + tw * 0.34 } else { tx + 16.0 * k };
        rect(&mut pm, bx, ty + (54.0 + 74.0 * i as f32) * k, tw * 0.6, 56.0 * k, if right { 0xdfe6ff } else { 0xffffff });
    }
    // 下の帯
    rect(&mut pm, 0.0, fh - 44.0 * k, fw, 44.0 * k, 0xe9edf2);
    say(&mut pm, tx + 12.0 * k, ty + 22.0 * k, 0xffffff, "営業チーム");
    say(&mut pm, tx + 28.0 * k, ty + 87.0 * k, 0x1d2330, "見積の確認をお願いします");
    say(&mut pm, tx + tw * 0.34 + 12.0 * k, ty + 161.0 * k, 0x1d2330, "はい、午後に見ます");
    say(&mut pm, tx + 28.0 * k, ty + 235.0 * k, 0x1d2330, "納期は 1月15日です");
    let area = |x: f32, y: f32, w: f32, h: f32| Area { x: x as i32, y: y as i32, w: w as i32, h: h as i32 };
    let windows = [area(tx, ty, tw, th), area(sx, sy, sw, sh)].into_iter().filter_map(|a| a.clip(whole)).collect();
    Screen { x: 0, y: 0, scale, image: Arc::new(pm), windows, cursor: Some(((sx + sw * 0.3) as i32, (sy + sh * 0.5) as i32)) }
}
