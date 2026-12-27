//! 作り物の窓（撮影の道具・試験が使う）。窓だけが答えること（保存・常駐・ショートカット・更新・配布）に、決まった答えを返す。
//! 登録した印と設定は覚える（画面の操作が、保存を通って読み戻せる）。

use crate::api::{Backend, Folder, Order, Res, Take};
use ps_core::access::{self, Role, Table};
use ps_core::distribute::Who;
use ps_core::fleet;
use ps_core::hotkey::ACTIONS;
use ps_core::naming::{self, Rule};
use ps_core::paths::now_text;
use ps_core::shot::text::Word;
use ps_core::shot::{Area, Screen};
use ps_core::stamp::FontBook;
use serde_json::{json, Map, Value};
use std::cell::RefCell;
use std::path::Path;
use std::sync::{Arc, Mutex};
use tiny_skia::{FillRule, Paint, Pixmap, Rect, Transform};

pub struct Demo {
    state: Mutex<Value>,
    /// 保存した名前（拡張子なし）
    pub files: Mutex<Vec<String>>,
    shared: Mutex<Shared>,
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
            "captureName": naming::DEFAULT, "autoSave": "",
            "autostart": {"on": true, "can": true},
            "snipKey": {"can": true, "on": false, "chosen": false},
            "info": {"shell": "gpui", "name": "PonStamp", "version": version, "installed": true, "root": "C:\\Users\\yamada\\AppData\\Local\\PonStamp"},
            "shortcut": {"ask": false, "links": ["C:\\Users\\yamada\\Desktop\\PonStamp.lnk", "C:\\Users\\yamada\\AppData\\Roaming\\Microsoft\\Windows\\Start Menu\\Programs\\PonStamp.lnk"]},
            "update": {"state": "latest", "current": version, "checkedAt": "2026-10-27 09:30"},
            "notes": [],
            "me": {"login": ME.1, "pc": ME.0, "role": Role::Developer.label(), "row": "r1", "managed": true, "canManage": true, "canView": true, "linked": true},
        });
        for a in &ACTIONS {
            state[a.key] = json!(a.default);
        }
        Demo { state: Mutex::new(state), files: Mutex::default(), shared: Mutex::new(Shared::new(version)) }
    }

    /// 初めて開いた PC（登録した印なし・ショートカットを尋ねる）。
    pub fn first(version: &str) -> Demo {
        let d = Demo::new(version);
        {
            let mut s = d.state.lock().unwrap();
            s["presets"] = json!([]);
            s["shortcut"] = json!({"ask": true, "links": []});
            s["autostart"] = json!({"on": false, "can": true});
            s["me"] = json!({"login": ME.1, "pc": ME.0, "role": Role::User.label(), "managed": false, "canManage": true, "canView": true, "linked": false});
        }
        d
    }
}

/// 場面で配られてくる新しい版。
pub const NEXT: &str = "9.9.9";
/// 作り物の自分（PC 名・ログイン名）。
const ME: (&str, &str) = ("SOUMU-01", "sato");

fn who_me() -> Who {
    Who { login: ME.1.into(), pc: ME.0.into() }
}

/// 版 v の、真ん中の数を d だけ動かした版（2.3.0 の 1 つ前は 2.2.0）。
fn step(v: &str, d: i64) -> String {
    let p: Vec<i64> = v.split('.').map(|x| x.parse().unwrap_or(0)).collect();
    format!("{}.{}.0", p[0], (p.get(1).unwrap_or(&0) + d).max(0))
}

/// 置き場にある物（版・権限の表・利用状況）の作り物。配る版は version の 1 つ前の版を前に配っていた形。
struct Shared {
    release: Value,
    progress: Value,
    table: Table,
    fleet: Vec<Value>,
}

/// 作り物の PC: PC 名・ログイン名・区分・版（配る版からの差）・動いているか・最後に動いた（時間前）・起動の回数・時間・指示。
type Pc = (&'static str, &'static str, Role, i64, bool, i64, i64, i64, &'static str);
const PCS: [Pc; 14] = [
    ("SOUMU-01", "sato", Role::Developer, 1, true, 0, 420, 980, ""),
    ("SOUMU-02", "suzuki", Role::Maintainer, 0, true, 0, 301, 656, ""),
    ("KEIRI-01", "tanaka", Role::User, -1, true, 0, 212, 486, ""),
    ("KEIRI-02", "ito", Role::User, -1, true, 0, 180, 402, "update"),
    ("EIGYO-01", "yamada", Role::User, -1, true, 0, 155, 290, ""),
    ("EIGYO-02", "abe", Role::User, -1, false, 168, 12, 8, "ban"),
    ("EIGYO-03", "ono", Role::User, 0, true, 0, 240, 510, ""),
    ("EIGYO-04", "mori", Role::User, 0, false, 3, 133, 202, ""),
    ("GENBA-01", "kato", Role::Operator, -2, false, 120, 40, 61, ""),
    ("GENBA-02", "endo", Role::Operator, 0, true, 0, 190, 333, ""),
    ("GENBA-03", "okada", Role::Operator, 0, false, 40, 51, 47, ""),
    ("KAIGI-01", "imai", Role::User, 0, false, 70, 64, 74, ""),
    ("KAIGI-02", "ueda", Role::User, 0, false, 96, 22, 19, ""),
    ("HOSHU-01", "kudo", Role::Maintainer, 0, false, 26, 77, 80, ""),
];

fn ago(hours: i64) -> String {
    (ps_core::fleet::now() - chrono::Duration::hours(hours)).format("%Y-%m-%dT%H:%M:%S").to_string()
}

impl Shared {
    fn new(version: &str) -> Shared {
        let root = "\\\\fs01\\共有\\Releases";
        let put = |v: String, days: i64, bytes: u64| json!({"version": v, "placedAt": ago(days * 24), "placedBy": "suzuki", "placedPc": "SOUMU-02", "source": format!("PonStamp-{v}-windows.zip"), "bytes": bytes, "inVersions": true});
        let release = json!({
            "reachable": true, "found": root, "adjusted": false, "folder": root, "checkedAt": now_text(),
            "appFolder": format!("{root}\\PonStamp"), "versionsFolder": format!("{root}\\PonStamp\\versions"),
            "names": {"app": "PonStamp", "versions": "versions", "appSet": false},
            "distributed": {"version": version, "previous": step(version, -1), "entry": "PonStamp.exe", "setAt": ago(50), "setBy": "suzuki", "setPc": "SOUMU-02"},
            "versions": [put(step(version, 1), 0, 9_437_184), put(version.into(), 2, 9_332_736), put(step(version, -1), 9, 9_227_468)],
            "entry": {"exists": true, "path": format!("{root}\\PonStamp\\PonStamp.exe")},
            "problems": [],
        });
        let fleet = PCS.iter().map(|&(pc, login, role, d, online, hours, sessions, h, order)| {
            let who = Who { login: login.into(), pc: pc.into() };
            let stamp = |reason: &str| json!({"by": "sato", "byPc": "SOUMU-01", "reason": reason, "at": ago(1)});
            let order = match order {
                "ban" => json!({"ban": stamp("PC の入れ替えのため")}),
                "update" => json!({"update": stamp("")}),
                _ => Value::Null,
            };
            json!({"key": fleet::key_of(&who), "pc": pc, "login": login, "role": if login == "kudo" { Role::User } else { role }.label(), "version": step(version, d), "online": online,
                   "firstAt": ago(24 * 60), "lastAt": ago(hours), "sessions": sessions, "totalSec": h * 3600 + 700, "order": order})
        });
        let rows = PCS.iter().filter(|p| p.2 != Role::User).enumerate().map(|(i, p)| access::Row {
            id: format!("r{}", i + 1),
            rev: 1,
            // 現場の PC は、だれが使っても同じ区分にする見本
            login: if p.2 == Role::Operator { String::new() } else { p.1.into() },
            pc: if p.2 == Role::Operator { p.0.into() } else { String::new() },
            role: p.2,
            on: p.1 != "kudo",
            note: match p.1 {
                "sato" => "最初の管理者",
                "kudo" => "4 月から担当を外れる",
                "kato" => "現場の共用 PC",
                _ => "",
            }
            .into(),
        });
        Shared { release, progress: Value::Null, table: Table { rows: rows.collect() }, fleet: fleet.collect() }
    }

    fn access(&self, id: Option<String>) -> Value {
        let mut me = self.table.grant(&who_me()).to_value();
        (me["login"], me["pc"]) = (json!(ME.1), json!(ME.0));
        json!({"rows": self.table.rows.iter().map(access::Row::to_value).collect::<Vec<_>>(), "me": me, "place": self.release["appFolder"], "id": id})
    }
}

/// 作り物の使用の履歴（動いている PC の、今日と前の日の起動）。
fn sessions(fleet: &[Value], latest: &str, key: Option<&str>, limit: usize) -> Value {
    let mut items = vec![];
    for day in 0..6i64 {
        for (i, x) in fleet.iter().enumerate().filter(|(i, x)| (*i as i64 + day) % 3 != 2 && key.is_none_or(|k| x["key"] == k)) {
            let live = day == 0 && x["online"] == true;
            let start = (chrono::Local::now() - chrono::Duration::days(day)).format("%Y-%m-%d").to_string();
            let from = (day == 2 && x["version"] == latest).then(|| step(latest, -1));
            items.push(json!({"start": format!("{start}T{:02}:{:02}:00", 9 - i / 8, 59 - (i * 7) % 60), "end": format!("{start}T17:{:02}:00", 10 + i), "sec": 27_000 - 900 * i,
                              "version": if day > 2 { json!(step(latest, -1)) } else { x["version"].clone() }, "from": from, "live": live,
                              "key": x["key"], "pc": x["pc"], "login": x["login"], "role": x["role"]}));
        }
    }
    let more = items.len() > limit;
    items.truncate(limit);
    json!({"items": items, "more": more, "historyDays": fleet::KEEP_DAYS})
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
    fn save_png(&self, _png: Vec<u8>, name: Option<&str>, _dpi: u32, to: Folder) -> Res<String> {
        let name = name.map_or_else(|| self.next_name(), |n| Ok(n.into()))?;
        self.files.lock().unwrap().push(name.clone());
        Ok(format!("{}\\{name}.png", self.state.lock().unwrap()[to.key()].as_str().unwrap_or("")))
    }
    fn save_pdf(&self, from: &Path, _body: Vec<u8>) -> Res<String> {
        let name = format!("{}_印", from.file_stem().unwrap_or_default().to_string_lossy());
        self.files.lock().unwrap().push(name.clone());
        Ok(from.with_file_name(format!("{name}.pdf")).display().to_string())
    }
    fn reveal(&self, _file: &Path) -> Res<()> {
        Ok(())
    }
    fn next_name(&self) -> Res<String> {
        let rule = Rule::of(self.state.lock().unwrap()["captureName"].as_str().unwrap_or(""));
        Ok(rule.name(fleet::now(), self.files.lock().unwrap().iter().map(String::as_str)))
    }
    fn copy_png(&self, _png: Vec<u8>, _dpi: u32) -> Res<Option<u32>> {
        Ok(Some(1))
    }
    fn read_text(&self, image: &Pixmap) -> Res<Vec<Word>> {
        // 撮影・試験で撮るのは、作り物の画面（1600×1000・1.25 倍）の全体か窓のどれか。大きさから、どこかを決める
        let (screen, words) = draw(1600, 1000, 1.25);
        let all = [screen.area()].into_iter().chain(screen.windows.iter().copied());
        let from = all.into_iter().find(|a| (a.w, a.h) == (image.width() as i32, image.height() as i32));
        Ok(from.map_or(vec![], |a| {
            words.into_iter().filter(|w| w.area.clip(a) == Some(w.area)).map(|w| Word { area: w.area.moved(-a.x, -a.y), ..w }).collect()
        }))
    }
    fn discard(&self, _copied: Option<u32>, file: Option<&str>) -> Res<()> {
        self.files.lock().unwrap().retain(|n| file.is_none_or(|f| !f.ends_with(&format!("\\{n}.png"))));
        Ok(())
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
    fn release_view(&self, _cached: bool) -> Res<Value> {
        Ok(self.shared.lock().unwrap().release.clone())
    }
    fn release_progress(&self) -> Value {
        self.shared.lock().unwrap().progress.clone()
    }
    fn release_place(&self, _name: &str, _zip: Vec<u8>) -> Res<Value> {
        Ok(json!({"version": "9.9.9"}))
    }
    fn release_distribute(&self, version: &str) -> Res<Value> {
        let r = &mut self.shared.lock().unwrap().release;
        let old = r["distributed"]["version"].clone();
        r["distributed"] =
            json!({"version": version, "previous": old, "setAt": now_text(), "setBy": ME.1, "setPc": ME.0, "entry": "PonStamp.exe"});
        Ok(json!({"version": version, "notes": []}))
    }
    fn release_remove(&self, version: &str) -> Res<Value> {
        if let Some(list) = self.shared.lock().unwrap().release["versions"].as_array_mut() {
            list.retain(|v| v["version"] != json!(version));
        }
        Ok(json!({"version": version}))
    }
    fn release_recommend(&self, _version: &str, on: bool) -> Res<Value> {
        let r = &mut self.shared.lock().unwrap().release;
        r["distributed"]["recommended"] = if on { json!({"setAt": now_text(), "setBy": ME.1, "setPc": ME.0}) } else { Value::Null };
        Ok(r["distributed"].clone())
    }
    fn place_plan(&self, to: &str, copy: bool) -> Res<Value> {
        if to.is_empty() {
            return Err("新しい置き場は、ドライブ名か \\\\ から始まる場所で書いてください".into());
        }
        Ok(json!({"mode": if copy { "copy" } else { "empty" }, "app": format!("{to}\\PonStamp"), "files": 41, "bytes": 28_311_552}))
    }
    fn place_move(&self, _to: &str, _copy: bool) -> Res<Value> {
        Ok(json!([]))
    }
    fn access_view(&self) -> Res<Value> {
        let s = self.shared.lock().unwrap();
        Ok(s.access(None))
    }
    fn access_change(&self, row: Value, remove: bool) -> Res<Value> {
        let mut s = self.shared.lock().unwrap();
        let (id, new) = (row["id"].as_str().unwrap_or("").to_string(), access::Row::from_value(&row));
        match (remove, id.is_empty()) {
            (true, _) => s.table.rows.retain(|r| r.id != id),
            (_, true) => s.table.rows.extend(new.map(|r| access::Row { id: "new".into(), ..r })),
            _ => s.table.rows.iter_mut().filter(|r| r.id == id).zip(new).for_each(|(r, n)| *r = n),
        }
        Ok(s.access(Some(id)))
    }
    fn fleet_view(&self) -> Res<Value> {
        let s = self.shared.lock().unwrap();
        let latest = &s.release["distributed"]["version"];
        let mut items = s.fleet.clone();
        for x in &mut items {
            let dev = x["role"] == Role::Developer.label();
            x["counted"] = json!(!dev);
            x["outdated"] = json!(!dev && x["version"] != *latest);
        }
        let me = s.table.grant(&who_me()).to_value();
        Ok(
            json!({"items": items, "latest": latest, "distributed": true, "me": me, "key": fleet::key_of(&who_me()), "place": s.release["appFolder"]}),
        )
    }
    fn fleet_sessions(&self, key: Option<&str>, limit: usize) -> Res<Value> {
        let s = self.shared.lock().unwrap();
        let latest = s.release["distributed"]["version"].as_str().unwrap_or("");
        Ok(sessions(&s.fleet, latest, key, limit))
    }
    fn fleet_order(&self, order: Order, keys: &[String], reason: &str) -> Res<Value> {
        let mut s = self.shared.lock().unwrap();
        for x in s.fleet.iter_mut().filter(|x| keys.iter().any(|k| x["key"] == json!(k))) {
            let stamp = json!({"by": ME.1, "byPc": ME.0, "reason": reason, "at": now_text()});
            match order {
                Order::Ban => x["order"]["ban"] = stamp,
                Order::Update(_) => x["order"]["update"] = stamp,
                Order::Allow => x["order"]["ban"] = Value::Null,
                Order::Cancel => x["order"]["update"] = Value::Null,
            }
        }
        Ok(json!({"done": keys, "skipped": []}))
    }
    fn fleet_forget(&self, key: &str) -> Res<()> {
        self.shared.lock().unwrap().fleet.retain(|x| x["key"] != json!(key));
        Ok(())
    }
    fn fleet_keep(&self, _days: i64) -> Res<usize> {
        Ok(12)
    }
    fn order_recheck(&self) -> Res<()> {
        Ok(())
    }
    fn order_delay(&self) -> Res<Value> {
        let mut s = self.state.lock().unwrap();
        s["me"]["update"]["delayed"] = json!(true);
        Ok(s["me"].clone())
    }
    fn show(&self) {}
    fn quit(&self) {}
    fn notify(&self, _text: &str) {}
}

/// 作り物の画面（w×h 画素）: 表計算の窓の上に、会話の窓が重なっている。撮影の道具と、画面を写せない OS の試しが使う。
pub fn screen(w: u32, h: u32, scale: f32) -> Screen {
    draw(w, h, scale).0
}

/// 作り物の画面と、書いてある字の場所。
fn draw(w: u32, h: u32, scale: f32) -> (Screen, Vec<Word>) {
    let words = RefCell::new(vec![]);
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
            // 読み取りの答えと同じく、日本語は 1 字ずつ、英数字は続く所を 1 語に分ける
            let i = |v: f32| v.round() as i32;
            let mut from = 0;
            let ends = text.char_indices().filter_map(|(n, c)| {
                let next = n + c.len_utf8();
                let split = text[next..].chars().next().is_none_or(|d| !c.is_ascii_graphic() || !d.is_ascii_graphic());
                split.then_some(next)
            });
            for end in ends {
                let (left, word) = (chain.advance_of(&text[..from]), &text[from..end]);
                from = end;
                let Some(b) = chain.path_of(word).map(|p| p.bounds()) else { continue };
                let area = Area { x: i(x + (left + b.left()) * s), y: i(y - 13.0 * k), w: i(b.width() * s), h: i(16.0 * k) };
                words.borrow_mut().push(Word { text: word.into(), area });
            }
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
    words.borrow_mut().retain(|w| w.area.x as f32 + (w.area.w as f32) < tx || (w.area.y as f32) < ty); // 上の窓に隠れる字
    rect(&mut pm, tx - 2.0, ty - 2.0, tw + 4.0, th + 4.0, 0x8b97a6);
    rect(&mut pm, tx, ty, tw, th, 0xf6f7fb);
    rect(&mut pm, tx, ty, tw, 34.0 * k, 0x4a55a8);
    for (i, right) in [false, true, false, false].into_iter().enumerate() {
        let bx = if right { tx + tw * 0.34 } else { tx + 16.0 * k };
        rect(&mut pm, bx, ty + (54.0 + 74.0 * i as f32) * k, tw * 0.6, 56.0 * k, if right { 0xdfe6ff } else { 0xffffff });
    }
    // 下の帯
    rect(&mut pm, 0.0, fh - 44.0 * k, fw, 44.0 * k, 0xe9edf2);
    say(&mut pm, tx + 12.0 * k, ty + 22.0 * k, 0xffffff, "営業チーム");
    say(&mut pm, tx + 28.0 * k, ty + 87.0 * k, 0x1d2330, "見積の確認をお願いします");
    say(&mut pm, tx + tw * 0.34 + 12.0 * k, ty + 161.0 * k, 0x1d2330, "はい、午後に見ます");
    say(&mut pm, tx + 28.0 * k, ty + 235.0 * k, 0x1d2330, "納期は 1月15日です");
    say(&mut pm, tx + 28.0 * k, ty + 309.0 * k, 0x1d2330, "佐藤 090-1234-5678 / s.sato@example.co.jp");
    let area = |x: f32, y: f32, w: f32, h: f32| Area { x: x as i32, y: y as i32, w: w as i32, h: h as i32 };
    let windows = [area(tx, ty, tw, th), area(sx, sy, sw, sh)].into_iter().filter_map(|a| a.clip(whole)).collect();
    let cursor = Some(((sx + sw * 0.3) as i32, (sy + sh * 0.5) as i32));
    (Screen { x: 0, y: 0, scale, image: Arc::new(pm), windows, cursor }, words.into_inner())
}

/// 作り物の窓を開く（試験用。描かずに動かす）。
#[cfg(test)]
pub(crate) fn headless(w: f32, h: f32) -> (gpui::HeadlessAppContext, gpui::AnyWindowHandle) {
    let ts = std::sync::Arc::new(gpui_wgpu::CosmicTextSystem::new(&crate::theme::ui_font()));
    let mut cx = gpui::HeadlessAppContext::with_platform(ts, std::sync::Arc::new(crate::Assets), || Ok(None));
    let win = cx
        .open_window(gpui::size(gpui::px(w), gpui::px(h)), |window, cx| {
            crate::init(cx);
            crate::connect(cx, std::sync::Arc::new(Demo::new("2.1.0")));
            crate::main_view(window, cx)
        })
        .expect("窓を作れません");
    cx.run_until_parked();
    (cx, win.into())
}
