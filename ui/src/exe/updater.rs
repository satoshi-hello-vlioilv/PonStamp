//! 窓の更新の係（裏の糸と画面への答え）。取り込み・入れ替えの中身は ps_core::update、置き場の探し方は ps_core::release。
//!
//! - 確かめる: 起動の直後・30 分ごと・画面の「今すぐ確かめる」・更新の置き場を変えたとき
//! - 置き場 = 設定の「更新の置き場」（無ければ app/brand.json の既定）＋ 配る入口から入れた PC が控えた入口の置き場
//! - 配る版が決まっていればその版（前の版へ戻すときも）、決まっていなければいちばん新しい版を、使っている間に取り込む
//! - 置き場を控える（次の起動の最初、窓を出す前にも確かめる: 閉じている間に配った版も 1 回の起動で入る）
//! - 状態が変わるたびに知らせる（画面の札とトレイのメニューが変わる）

use ps_core::access::Table;
use ps_core::brand::brand;
use ps_core::distribute::{self, Layout, Who};
use ps_core::fleet::Place;
use ps_core::paths::{now_text, Paths};
use ps_core::release::{self, Scan};
use ps_core::{place, update};
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

/// 確かめる間隔。
const EVERY: Duration = Duration::from_secs(30 * 60);

type Listener = Box<dyn Fn(&Value) + Send + Sync>;

/// 置き場の決め方（設定の「更新の置き場」とフォルダの名前）。
#[derive(Clone, PartialEq)]
pub struct Source {
    pub path: String,
    pub layout: Layout,
}

/// 置き場をたどった結果。
pub struct Look {
    pub found: PathBuf,
    adjusted: bool,
    scan: Scan,
    /// 権限の表・指示・利用状況の置き場
    pub home: Place,
}

pub struct Updater {
    pub paths: Paths,
    pub who: Who,
    /// この PC のアプリ（app）から動いているか。開発・共有から動くときは取り込まない
    pub installed: bool,
    /// いま動いている版
    pub current: String,
    state: Mutex<Map<String, Value>>,
    wake: (Mutex<bool>, Condvar),
    listener: Mutex<Option<Listener>>,
    /// 前にたどった置き場（管理の画面と合図の係が、毎回たどり直さないため）
    home: Mutex<Option<(Source, Place)>>,
    /// 前に出した配布の画面の答え（開いた瞬間に出し、裏で確かめ直す）
    view: Mutex<Option<(Source, Value)>>,
    /// 置いている・写している最中の進み具合
    progress: Mutex<Value>,
}

/// 更新の置き場: 設定の値（空なら app/brand.json の既定）に、配る入口から入れた PC が控えた入口の置き場を後ろの候補として足す。
pub fn source_of(paths: &Paths, setting: &str) -> String {
    let base = if setting.trim().is_empty() { brand().update_source.clone() } else { setting.to_string() };
    match distribute::remembered_entry(paths) {
        Some(dir) if !base.contains(&*dir.to_string_lossy()) => {
            if base.trim().is_empty() {
                dir.display().to_string()
            } else {
                format!("{base};{}", dir.display())
            }
        }
        _ => base,
    }
}

impl Updater {
    pub fn new(paths: Paths, installed: bool, current: String) -> Arc<Updater> {
        let mut st = Map::new();
        st.insert("state".into(), json!(if installed { "idle" } else { "off" }));
        st.insert("current".into(), json!(current));
        if !installed {
            st.insert(
                "detail".into(),
                json!("この PC へ写したアプリで動いていないので、更新は取り込みません（開発・共有から直に開いた形）"),
            );
        }
        Arc::new(Updater {
            paths,
            who: Who::here(),
            installed,
            current,
            state: Mutex::new(st),
            wake: (Mutex::new(false), Condvar::new()),
            listener: Mutex::new(None),
            home: Mutex::new(None),
            view: Mutex::new(None),
            progress: Mutex::new(Value::Null),
        })
    }

    /// 状態が変わったら呼ぶ物（画面への知らせ・トレイのメニュー）。
    pub fn listen(&self, f: impl Fn(&Value) + Send + Sync + 'static) {
        *self.listener.lock().unwrap() = Some(Box::new(f));
    }

    /// 画面へ。
    pub fn status(&self) -> Value {
        let mut s = self.state.lock().unwrap().clone();
        s.insert("failed".into(), json!(update::failed_versions(&self.paths)));
        Value::Object(s)
    }

    /// 開き直せば入れ替わる版（無ければ None）。
    pub fn ready(&self) -> Option<String> {
        let s = self.state.lock().unwrap();
        (s.get("state") == Some(&json!("ready"))).then(|| s.get("ready").and_then(Value::as_str).unwrap_or("").to_string())
    }

    fn set(&self, pairs: Value) {
        {
            let mut s = self.state.lock().unwrap();
            for k in ["ready", "direction", "detail", "problem"] {
                s.remove(k);
            }
            if let Value::Object(m) = pairs {
                s.extend(m);
            }
        }
        let st = self.status();
        if let Some(f) = self.listener.lock().unwrap().as_ref() {
            f(&st);
        }
    }

    /// すぐ確かめる。
    pub fn wake(&self) {
        *self.wake.0.lock().unwrap() = true;
        self.wake.1.notify_all();
    }

    /// 裏の糸: 確かめて、間隔を空けて繰り返す。source は置き場の今の値を返す。
    /// moved: 置き場が引っ越していたとき（新しい置き場を設定に書く。続けて新しい方を確かめる）
    pub fn run(
        self: &Arc<Self>,
        source: impl Fn() -> Source + Send + 'static,
        moved: impl Fn(&Path) -> bool + Send + 'static,
        log: fn(&str),
    ) {
        if !self.installed {
            return;
        }
        let me = self.clone();
        std::thread::spawn(move || loop {
            if me.check(&source(), log).is_some_and(|to| moved(&to)) {
                me.check(&source(), log);
            }
            let (m, cv) = (&me.wake.0, &me.wake.1);
            let g = m.lock().unwrap();
            let (mut g, _) = cv.wait_timeout_while(g, EVERY, |w| !*w).unwrap();
            *g = false;
        });
    }

    /// 置き場をたどる（場所と、前にたどった置き場を覚える）。
    fn look(&self, source: &Source) -> Result<Look, String> {
        let (found, adjusted) = release::locate_source(&source.path)?;
        let scan = release::scan(&found, &brand().app_id);
        let home = distribute::home_of(&found, &scan, &source.layout);
        *self.home.lock().unwrap() = Some((source.clone(), home.clone()));
        Ok(Look { found, adjusted, scan, home })
    }

    /// 権限の表・指示・利用状況の置き場（前にたどった所がまだあれば、たどり直さない）。
    pub fn home(&self, source: &Source) -> Result<Place, String> {
        let known = self.home.lock().unwrap().clone();
        match known {
            Some((s, h)) if s == *source && h.0.is_dir() => Ok(h),
            _ => self.look(source).map(|l| l.home),
        }
    }

    /// 配る操作の門: 置き場をたどり、自分にその権限があるか。
    fn gate(&self, source: &Source) -> Result<Look, String> {
        let look = self.look(source)?;
        if !Table::load(&look.home.access())?.grant(&self.who).can_manage() {
            return Err("この操作ができるのは、開発者・メンテナンス者だけです".into());
        }
        Ok(look)
    }

    /// 1 回確かめる（取り込みまで）。→ 置き場が引っ越していれば、引っ越し先
    pub fn check(&self, source: &Source, log: fn(&str)) -> Option<PathBuf> {
        let b = brand();
        self.set(json!({"state": "checking"}));
        {
            let mut s = self.state.lock().unwrap();
            s.insert("source".into(), json!(source.path));
            s.insert("checkedAt".into(), json!(chrono::Local::now().format("%Y-%m-%d %H:%M").to_string()));
        }
        update::remember_source(&self.paths, &source.path);
        if source.path.trim().is_empty() {
            let _ = std::fs::remove_file(self.paths.want());
            self.set(json!({"state": "off", "detail": "更新の置き場が決まっていません（設定の「更新」で決められます）"}));
            return None;
        }
        let look = match self.look(source) {
            Ok(l) => l,
            Err(e) => {
                self.set(json!({"state": "error", "problem": e}));
                return None;
            }
        };
        let moved = place::moved_to(&look.scan, &b.app_id);
        if moved.is_some() {
            return moved;
        }
        {
            let mut s = self.state.lock().unwrap();
            s.insert("found".into(), json!(look.found.display().to_string()));
            s.insert("adjusted".into(), json!(look.adjusted));
            s.insert("distributed".into(), look.scan.distribute.as_ref().map(|d| d.raw.clone()).unwrap_or(Value::Null));
        }
        self.take(&look.scan, log);
        self.remember_view(source, &look);
        None
    }

    /// 配る版を選んで、取り込む。
    fn take(&self, scan: &Scan, log: fn(&str)) {
        update::remember_want(&self.paths, scan);
        let (target, direction) = match update::pick(scan, &update::failed_versions(&self.paths), &self.current) {
            update::Pick::Take(t, d) => (t, d),
            update::Pick::Stay(why) => {
                // いまの版が最新なら、取り込みかけの別の版は捨てる（配る版が戻された等）
                if why.is_none() && update::staged(&self.paths).is_some() {
                    update::drop_stage(&self.paths);
                }
                return self.set(match why {
                    Some(w) => json!({"state": "latest", "detail": w}),
                    None => json!({"state": "latest"}),
                });
            }
        };
        if update::staged(&self.paths).is_some_and(|s| s["version"] == json!(target.version)) {
            return self.set(json!({"state": "ready", "ready": target.version, "direction": direction}));
        }
        self.set(json!({"state": "staging", "detail": target.version}));
        match update::stage_release(&self.paths, target, &brand().app_id, &|_| {}) {
            Ok(_) => {
                log(&format!("UPDATE 版 {} を取り込みました（{}）", target.version, target.zip_path().display()));
                self.set(json!({"state": "ready", "ready": target.version, "direction": direction}));
            }
            Err(e) => {
                log(&format!("UPDATE 版 {} を取り込めません: {e}", target.version));
                self.set(json!({"state": "error", "problem": format!("版 {} を取り込めません: {e}", target.version)}));
            }
        }
    }

    /// 配布の画面。cached なら、前に出した答えがあればそれを（checkedAt に、確かめた時刻）。
    pub fn release_view(&self, source: &Source, cached: bool) -> Value {
        if cached {
            if let Some((_, v)) = self.view.lock().unwrap().as_ref().filter(|(s, _)| s == source) {
                let mut v = v.clone();
                v["cached"] = json!(true);
                return v;
            }
        }
        match self.look(source) {
            Ok(look) => self.remember_view(source, &look),
            Err(e) => json!({"reachable": false, "why": e, "folder": source.path, "found": null, "versions": []}),
        }
    }

    fn remember_view(&self, source: &Source, look: &Look) -> Value {
        let mut v = distribute::view_of(&look.scan, &look.found, look.adjusted, &source.path, &source.layout);
        v["checkedAt"] = json!(now_text());
        *self.view.lock().unwrap() = Some((source.clone(), v.clone()));
        v
    }

    /// 置いている・写している最中の進み具合（{stage, done, total}。していなければ null）。
    pub fn progress(&self) -> Value {
        self.progress.lock().unwrap().clone()
    }

    /// 長い仕事を 1 度に 1 つだけ、進み具合を出しながら。
    fn long<T>(&self, work: impl FnOnce(distribute::Progress) -> Result<T, String>) -> Result<T, String> {
        {
            let mut p = self.progress.lock().unwrap();
            if !p.is_null() {
                return Err("ほかの版を置いている（写している）最中です。終わってからもう一度押してください".into());
            }
            *p = json!({"stage": "置き場を確かめています", "done": 0, "total": 0});
        }
        let r = work(&|stage, done, total| *self.progress.lock().unwrap() = json!({"stage": stage, "done": done, "total": total}));
        *self.progress.lock().unwrap() = Value::Null;
        self.wake();
        r
    }

    /// 画面から選んだ ZIP（読み終えたバイト列）を置き場に置く。
    pub fn place(&self, source: &Source, file_name: &str, body: &[u8]) -> Result<Value, String> {
        self.long(|progress| {
            let look = self.gate(source)?;
            std::fs::create_dir_all(self.paths.work()).map_err(|e| e.to_string())?;
            let dl = self.paths.work().join(format!("place-{}.zip", std::process::id()));
            std::fs::write(&dl, body).map_err(|e| format!("受け取った ZIP を書けません: {e}"))?;
            let r = distribute::place(&self.paths, &look.found, &source.layout, &dl, file_name, &brand().app_id, &self.who, progress);
            let _ = std::fs::remove_file(&dl);
            r
        })
    }

    /// 門を通って置き場を変え、各 PC と同じように確かめ直す。
    fn edit(&self, source: &Source, f: impl FnOnce(&Look) -> Result<Value, String>) -> Result<Value, String> {
        let r = f(&self.gate(source)?)?;
        self.wake();
        Ok(r)
    }

    /// 配る版を決める（前の版へ戻すのも同じ）。
    pub fn distribute(&self, source: &Source, version: &str) -> Result<Value, String> {
        self.edit(source, |l| distribute::set_distributed(&l.found, &source.layout, version, &brand().app_id, &self.who))
    }

    /// 推奨の札を付ける・外す。
    pub fn recommend(&self, source: &Source, version: &str, on: bool) -> Result<Value, String> {
        self.edit(source, |l| distribute::set_recommended(&l.found, &brand().app_id, version, on, &self.who))
    }

    /// 置いた版を消す（配っている版は消さない）。
    pub fn remove(&self, source: &Source, version: &str) -> Result<Value, String> {
        self.edit(source, |l| distribute::remove_version(&l.found, version, &brand().app_id))
    }

    /// いまの置き場（届かなければ None。届くのに権限が無ければ断る）。
    fn reachable(&self, source: &Source) -> Result<Option<PathBuf>, String> {
        match release::locate_source(&source.path) {
            Ok(_) => self.gate(source).map(|l| Some(l.found)),
            Err(_) => Ok(None),
        }
    }

    /// 置き場を変えられるか。
    pub fn move_plan(&self, source: &Source, to: &Path, copy: bool) -> Result<Value, String> {
        let from = self.reachable(source)?;
        place::plan(from.as_deref(), to, &source.layout, &brand().app_id, copy).map(|p| p.to_value())
    }

    /// 置き場を写して、前の置き場に引っ越し先を残す。→ 知らせ
    pub fn move_to(&self, source: &Source, to: &Path, copy: bool) -> Result<Vec<String>, String> {
        self.long(|progress| {
            let from = self.reachable(source)?;
            place::go(from.as_deref(), to, &source.layout, &brand().app_id, copy, &self.who, progress)
        })
    }

    /// 設定の「確かめる」（この PC での見え方で探し、見つけた版を言う）。
    pub fn probe(value: &str) -> Value {
        let b = brand();
        let (found, adjusted) = match release::locate_source(value) {
            Ok(f) => f,
            Err(e) => return json!({"ok": false, "message": e}),
        };
        let scan = release::scan(&found, &b.app_id);
        let vers: Vec<String> = scan.by_version().iter().map(|r| r.version.clone()).collect();
        let adj = if adjusted { "（この PC での見え方に合わせて探しました）" } else { "" };
        let dist = scan.distribute.as_ref().map(|d| format!("・配る版 {}", d.version)).unwrap_or_default();
        let problems = if scan.problems.is_empty() { String::new() } else { format!("。読めない物: {}", scan.problems.join("・")) };
        if vers.is_empty() {
            return json!({"ok": true, "message": format!("{}{adj} に届きました。このアプリの版はまだ置いてありません{problems}", found.display())});
        }
        json!({"ok": true, "message": format!("{}{adj} に届きました。版 {} 個（いちばん新しい版 {}）{dist}{problems}",
            found.display(), vers.len(), vers[0])})
    }
}
