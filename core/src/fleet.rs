//! 利用状況と指示（LotScope と同じ形）: どの PC がどの版で動いているか・使用の履歴・使用の停止と更新の指示。
//!
//! 置き場は、更新の置き場のアプリのフォルダの下:
//! ```text
//! <アプリのフォルダ>\
//!   admin\                     管理者だけが書く（共有フォルダの権限を絞れる）
//!     access.json              権限の表（access.rs）
//!     settings.json            { historyDays }
//!     orders\<PC@ログイン>.json { key, login, pc, ban?: {by, byPc, reason, at}, update?: {version, by, byPc, reason, at} }
//!   users\                     全員が書く（各 PC は自分の名前のファイルだけ）
//!     now\<PC@ログイン>.json     動いている合図（BEAT ごとに書き直し、終わるときに消す）
//!     history\<PC@ログイン>.json まとめ（初めて・最後・起動の回数・合計の時間・版の移り変わり）
//!     sessions\<PC@ログイン>.<年-月>.json  起動ごとの記録
//! ```
//! - 起動ごとの記録を人ごとのフォルダに分けないのは、版を探す `release::scan` が見るフォルダの数を増やさないため
//! - アプリのフォルダが無ければ書かない（置き場の無い所にフォルダを作らない）
//! - アプリの中の決まりで、共有フォルダの権限の代わりではない

use crate::access::{Role, Table};
use crate::distribute::Who;
use crate::paths::{read_json, read_known, write_json};
use chrono::{Duration, NaiveDateTime};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

/// 合図を書く間隔。指示もこの間隔で読む。
pub const BEAT: std::time::Duration = std::time::Duration::from_secs(20);
/// 合図がこの長さ途絶えたら「動いていない」（秒）。
const TTL: i64 = 75;
/// まとめと起動ごとの記録を書く間隔（秒。合図のたびに書くと、共有が重くなる）。
const SAVE_EVERY: i64 = 300;
/// 履歴を残す日数（既定と、決められる範囲）。
pub const KEEP_DAYS: i64 = 365;
pub const KEEP_RANGE: (i64, i64) = (30, 3650);
/// まとめに残す版の移り変わりの数。
const VERSIONS_KEPT: usize = 10;

const TIME: &str = "%Y-%m-%dT%H:%M:%S";

fn text(t: NaiveDateTime) -> String {
    t.format(TIME).to_string()
}

pub fn time(v: &Value) -> Option<NaiveDateTime> {
    NaiveDateTime::parse_from_str(v.as_str()?, TIME).ok()
}

/// いま（この PC の時刻）。
pub fn now() -> NaiveDateTime {
    chrono::Local::now().naive_local()
}

/// ファイルの名前にする「PC@ログイン」。使えない字は _ に替え、替えたら元の名前の指紋を足す（別の人とぶつからない）。
pub fn key_of(who: &Who) -> String {
    let or = |s: &str| if s.is_empty() { "?".to_string() } else { s.to_string() };
    let raw = format!("{}@{}", or(&who.pc), or(&who.login));
    let safe: String =
        raw.chars().map(|c| if c.is_whitespace() || c.is_control() || "\\/:*?\"<>|".contains(c) { '_' } else { c }).take(100).collect();
    if safe == raw && !safe.starts_with('.') {
        return safe;
    }
    format!("{}-{}", safe.trim_start_matches('.'), &format!("{:x}", Sha256::digest(raw.as_bytes()))[..6])
}

/// 名前として受け取ってよい key か（置き場の外を指さない）。
fn key_ok(key: &str) -> bool {
    (1..=120).contains(&key.chars().count()) && !key.starts_with('.') && !key.contains(['\\', '/', ':', '*', '?', '"', '<', '>', '|'])
}

/// 置き場（アプリのフォルダ）の中の場所。
#[derive(Debug, Clone, PartialEq)]
pub struct Place(pub PathBuf);

impl Place {
    pub fn access(&self) -> PathBuf {
        self.0.join("admin").join("access.json")
    }
    fn settings(&self) -> PathBuf {
        self.0.join("admin").join("settings.json")
    }
    fn orders(&self) -> PathBuf {
        self.0.join("admin").join("orders")
    }
    fn users(&self, kind: &str) -> PathBuf {
        self.0.join("users").join(kind)
    }
    fn order(&self, key: &str) -> PathBuf {
        self.orders().join(format!("{key}.json"))
    }
    fn now(&self, key: &str) -> PathBuf {
        self.users("now").join(format!("{key}.json"))
    }
    fn history(&self, key: &str) -> PathBuf {
        self.users("history").join(format!("{key}.json"))
    }
    fn session(&self, key: &str, month: &str) -> PathBuf {
        self.users("sessions").join(format!("{key}.{month}.json"))
    }

    /// 履歴を残す日数。
    pub fn keep_days(&self) -> i64 {
        read_json(&self.settings()).and_then(|v| v["historyDays"].as_i64()).unwrap_or(KEEP_DAYS).clamp(KEEP_RANGE.0, KEEP_RANGE.1)
    }

    pub fn set_keep_days(&self, days: i64) -> Result<(), String> {
        if !(KEEP_RANGE.0..=KEEP_RANGE.1).contains(&days) {
            return Err(format!("残す日数は {}〜{} で入れてください", KEEP_RANGE.0, KEEP_RANGE.1));
        }
        write_json(&self.settings(), &json!({"historyDays": days}))
    }

    /// 起動ごとの記録のファイル（key・年-月・場所）。新しい月から。
    fn session_files(&self) -> Vec<(String, String, PathBuf)> {
        let mut out: Vec<_> = files(&self.users("sessions"))
            .into_iter()
            .filter_map(|(stem, p)| {
                let (key, month) = stem.rsplit_once('.')?;
                Some((key.to_string(), month.to_string(), p))
            })
            .collect();
        out.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        out
    }

    /// 残す日数より古い起動の記録を消す（key があればその PC の分だけ）。→ (消したファイル, 消した回数)
    pub fn prune(&self, key: Option<&str>, now: NaiveDateTime) -> (usize, usize) {
        let from = text(now - Duration::days(self.keep_days()));
        let (mut gone, mut runs) = (0, 0);
        for (k, month, p) in self.session_files() {
            // 境の月より新しいファイルは開かない
            if key.is_some_and(|x| x != k) || month.as_str() > &from[..7] {
                continue;
            }
            let list = array(&p);
            let keep: Vec<Value> = list.iter().filter(|s| s["start"].as_str().unwrap_or("") >= from.as_str()).cloned().collect();
            let removed = if keep.is_empty() {
                std::fs::remove_file(&p).is_ok()
            } else {
                keep.len() < list.len() && write_json(&p, &json!(keep)).is_ok()
            };
            if removed {
                gone += usize::from(keep.is_empty());
                runs += list.len() - keep.len();
            }
        }
        (gone, runs)
    }
}

/// フォルダの中の JSON（拡張子を除いた名前・場所）。
fn files(dir: &Path) -> Vec<(String, PathBuf)> {
    let list = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path());
    list.filter_map(|p| Some((p.file_name()?.to_str()?.strip_suffix(".json")?.to_string(), p))).collect()
}

fn array(p: &Path) -> Vec<Value> {
    read_json(p).and_then(|v| v.as_array().cloned()).unwrap_or_default()
}

/// この PC の、いまの起動。
pub struct Session {
    pub key: String,
    who: Who,
    version: String,
    start: NaiveDateTime,
    last: NaiveDateTime,
    /// 動いていた秒（PC が眠っていた間は数えない）
    sec: i64,
    /// 前の起動までの合計。初めの 1 回だけまとめを読んで決める
    before: Option<i64>,
    /// この起動の前の版（版が変わった最初の起動だけ）
    from: Option<String>,
    saved: NaiveDateTime,
}

impl Session {
    pub fn new(who: Who, version: &str, now: NaiveDateTime) -> Session {
        Session { key: key_of(&who), who, version: version.into(), start: now, last: now, sec: 0, before: None, from: None, saved: now }
    }

    /// 動いている合図を書く。まとめと起動ごとの記録は、初めと SAVE_EVERY ごとに。
    pub fn beat(&mut self, place: &Place, now: NaiveDateTime) -> Result<(), String> {
        if !place.0.is_dir() {
            return Err("更新の置き場に届きません".into());
        }
        self.sec += (now - self.last).num_seconds().clamp(0, TTL);
        self.last = now;
        let v = json!({"key": self.key, "login": self.who.login, "pc": self.who.pc, "version": self.version, "at": text(now), "start": text(self.start), "sec": self.sec});
        write_json(&place.now(&self.key), &v)?;
        if self.before.is_none() || (now - self.saved).num_seconds() >= SAVE_EVERY {
            self.save(place, now)?;
        }
        Ok(())
    }

    fn save(&mut self, place: &Place, now: NaiveDateTime) -> Result<(), String> {
        let file = place.history(&self.key);
        let mut h = read_json(&file).filter(Value::is_object).unwrap_or_else(|| json!({"firstAt": text(self.start)}));
        let first = self.before.is_none();
        let before = *self.before.get_or_insert_with(|| h["totalSec"].as_i64().unwrap_or(0));
        if first {
            h["sessions"] = json!(h["sessions"].as_i64().unwrap_or(0) + 1);
            let old = h["version"].as_str().unwrap_or("").to_string();
            if old != self.version {
                let mut list = h["versions"].as_array().cloned().unwrap_or_default();
                list.push(json!({"version": self.version, "at": text(self.start)}));
                h["versions"] = json!(list.split_off(list.len().saturating_sub(VERSIONS_KEPT)));
                self.from = (!old.is_empty()).then_some(old);
            }
            place.prune(Some(&self.key), now);
        }
        let new = json!({"key": self.key, "login": self.who.login, "pc": self.who.pc, "version": self.version, "lastAt": text(now), "totalSec": before + self.sec});
        h.as_object_mut().expect("object").extend(new.as_object().expect("object").clone());
        write_json(&file, &h)?;
        let (start, month) = (text(self.start), self.start.format("%Y-%m").to_string());
        let file = place.session(&self.key, &month);
        let mut list = array(&file);
        list.retain(|s| s["start"] != json!(start));
        list.push(json!({"start": start, "end": text(now), "sec": self.sec, "version": self.version, "from": self.from}));
        write_json(&file, &json!(list))?;
        self.saved = now;
        Ok(())
    }

    /// 終わる: 記録を書き切り、合図を消す。
    pub fn leave(&mut self, place: &Place, now: NaiveDateTime) {
        if self.before.is_some() && self.beat(place, now).is_ok() {
            let _ = self.save(place, now);
        }
        let _ = std::fs::remove_file(place.now(&self.key));
    }
}

/// いまも合図が届いているか（書いた PC の時計とファイルの時刻の、近い方で見る。PC どうしの時計のずれで「動いていない」にしない）。
fn alive(v: &Value, file: &Path, now: NaiveDateTime) -> bool {
    let near = |t: Option<NaiveDateTime>| t.is_some_and(|t| (now - t).num_seconds().abs() < TTL);
    let written =
        || std::fs::metadata(file).and_then(|m| m.modified()).ok().map(|t| chrono::DateTime::<chrono::Local>::from(t).naive_local());
    near(time(&v["at"])) || near(written())
}

/// 動いている PC の合図（key → 中身）。長く途絶えた合図は、落ちた PC の残り物なので消す。
fn live(place: &Place, now: NaiveDateTime) -> Map<String, Value> {
    let mut out = Map::new();
    for (key, p) in files(&place.users("now")) {
        let Some(v) = read_json(&p) else { continue };
        if alive(&v, &p, now) {
            out.insert(key, v);
        } else if time(&v["at"]).is_some_and(|t| (now - t).num_days() >= 1) {
            let _ = std::fs::remove_file(&p);
        }
    }
    out
}

/// 利用状況: PC ごとの 1 行。distributed は配る版（無ければ、開発者を除くいちばん新しい版を基準にする）。
pub fn fleet(place: &Place, table: &Table, distributed: Option<&str>, now: NaiveDateTime) -> Value {
    let live = live(place, now);
    let mut all: Map<String, Value> = files(&place.users("history")).into_iter().filter_map(|(k, p)| Some((k, read_json(&p)?))).collect();
    // まとめがまだ書けていない PC も、合図があれば載せる
    for (k, v) in &live {
        let h = all.entry(k.clone()).or_insert_with(|| json!({"sessions": 1, "totalSec": v["sec"], "firstAt": v["start"]}));
        for f in ["login", "pc", "version"] {
            h[f] = v[f].clone();
        }
        h["lastAt"] = v["at"].clone();
    }
    let role = |v: &Value| table.grant(&who_of(v)).role;
    let counted = |v: &Value| role(v) != Role::Developer;
    let newest = all.values().filter(|v| counted(v)).filter_map(|v| v["version"].as_str()).max_by_key(|v| crate::release::parse_version(v));
    let latest = distributed.or(newest).unwrap_or("").to_string();
    let items: Vec<Value> = all
        .iter()
        .map(|(key, v)| {
            let mut x = v.clone();
            let outdated = counted(v) && !latest.is_empty() && v["version"] != json!(latest);
            x["key"] = json!(key);
            x["role"] = json!(role(v).label());
            x["online"] = json!(live.contains_key(key));
            x["counted"] = json!(counted(v));
            x["outdated"] = json!(outdated);
            x["order"] = read_json(&place.order(key)).unwrap_or(Value::Null);
            x
        })
        .collect();
    json!({"items": items, "latest": latest, "distributed": distributed.is_some()})
}

fn who_of(v: &Value) -> Who {
    Who { login: v["login"].as_str().unwrap_or("").into(), pc: v["pc"].as_str().unwrap_or("").into() }
}

/// 使用の履歴（新しい順に limit 件まで。key があればその PC だけ）。月の新しいファイルから、足りるまでだけ読む。
pub fn sessions(place: &Place, table: &Table, key: Option<&str>, limit: usize, now: NaiveDateTime) -> Value {
    let live = live(place, now);
    let (mut out, mut month, mut more): (Vec<Value>, String, bool) = (vec![], String::new(), false);
    for (k, m, p) in place.session_files() {
        if key.is_some_and(|x| x != k) {
            continue;
        }
        if m != month && out.len() > limit {
            more = true;
            break;
        }
        month = m;
        let names = live.get(&k).cloned().or_else(|| read_json(&place.history(&k))).unwrap_or_else(|| names_of_key(&k));
        let who = who_of(&names);
        let role = table.grant(&who).role.label();
        for mut s in array(&p) {
            s["live"] = json!(live.get(&k).is_some_and(|l| l["start"] == s["start"]));
            for (f, v) in [("key", &k), ("pc", &who.pc), ("login", &who.login)] {
                s[f] = json!(v);
            }
            s["role"] = json!(role);
            out.push(s);
        }
    }
    out.sort_by(|a, b| b["start"].as_str().cmp(&a["start"].as_str()));
    more |= out.len() > limit;
    out.truncate(limit);
    json!({"items": out, "more": more, "historyDays": place.keep_days()})
}

fn names_of_key(key: &str) -> Value {
    let (pc, login) = key.split_once('@').unwrap_or((key, ""));
    json!({"pc": pc, "login": login})
}

/// 記録を消す（使わなくなった PC）。動いている PC・使用を止めている PC の記録は消さない。
pub fn forget(place: &Place, key: &str, now: NaiveDateTime) -> Result<(), String> {
    if !key_ok(key) {
        return Err("PC の名前の形が違います".into());
    }
    if live(place, now).contains_key(key) {
        return Err("いま動いている PC の記録は消せません".into());
    }
    if read_json(&place.order(key)).is_some_and(|o| o["ban"].is_object()) {
        return Err("使用禁止の PC の記録は消せません。先に許可に戻してください（記録を消すと、禁止したことも分からなくなるため）".into());
    }
    let mut paths = vec![place.now(key), place.history(key), place.order(key)];
    paths.extend(place.session_files().into_iter().filter(|(k, ..)| k == key).map(|(.., p)| p));
    for p in paths.iter().filter(|p| p.exists()) {
        std::fs::remove_file(p).map_err(|e| format!("{} を消せません: {e}", p.display()))?;
    }
    Ok(())
}

/// 管理者の指示。
#[derive(Debug, Clone, PartialEq)]
pub enum Order {
    /// 使用を止める
    Ban,
    /// 許可に戻す
    Allow,
    /// この版（配る版）に更新させる
    Update(String),
    /// 更新の指示を取り消す
    Cancel,
}

/// 指示を出す。相手ごとに出せたか・出さなかった理由を返す。→ {done: [key], skipped: [{key, why}]}
pub fn order(
    place: &Place,
    table: &Table,
    me: &Who,
    keys: &[String],
    what: &Order,
    reason: &str,
    now: NaiveDateTime,
) -> Result<Value, String> {
    let grant = table.grant(me);
    if !grant.managed {
        return Err(
            "先に「アクセス権限」で管理者を決めてください（だれが止めたか分からなくなるため、管理者が居ないうちは指示を出せません）".into(),
        );
    }
    if !grant.can_manage() {
        return Err("指示を出せるのは、開発者・メンテナンス者だけです".into());
    }
    let mine = key_of(me);
    let reason: String = reason.trim().chars().take(200).collect();
    let stamp = |more: Value| {
        let mut v = json!({"by": me.login, "byPc": me.pc, "reason": reason, "at": text(now)});
        v.as_object_mut().expect("object").extend(more.as_object().cloned().unwrap_or_default());
        v
    };
    let (mut done, mut skipped) = (vec![], vec![]);
    for key in keys.iter().filter(|k| key_ok(k)) {
        let known = read_json(&place.now(key)).or_else(|| read_json(&place.history(key))).unwrap_or_else(|| names_of_key(key));
        let role = table.grant(&who_of(&known)).role;
        let why = match what {
            Order::Ban if *key == mine => Some("自分の PC は使用禁止にできません"),
            Order::Ban | Order::Update(_) if role == Role::Developer => Some("開発者は対象外です"),
            Order::Ban if grant.role != Role::Developer && role >= grant.role => Some("自分と同じ区分の人は使用禁止にできません"),
            Order::Update(v) if known["version"] == json!(v) => Some("もうこの版です"),
            _ => None,
        };
        if let Some(why) = why {
            skipped.push(json!({"key": key, "why": why}));
            continue;
        }
        let file = place.order(key);
        let mut o = read_json(&file).filter(Value::is_object).unwrap_or_else(|| json!({}));
        for (k, v) in [("key", json!(key)), ("login", known["login"].clone()), ("pc", known["pc"].clone())] {
            o[k] = v;
        }
        let m = o.as_object_mut().expect("object");
        match what {
            Order::Ban => m.insert("ban".into(), stamp(json!({}))),
            Order::Update(v) => m.insert("update".into(), stamp(json!({"version": v}))),
            Order::Allow => m.remove("ban"),
            Order::Cancel => m.remove("update"),
        };
        if m.contains_key("ban") || m.contains_key("update") {
            write_json(&file, &o)?;
        } else if file.exists() {
            std::fs::remove_file(&file).map_err(|e| format!("{} を消せません: {e}", file.display()))?;
        }
        done.push(key.clone());
    }
    Ok(json!({"done": done, "skipped": skipped}))
}

/// この PC に効いている指示 → {ban?, update?}。開発者には効かせない。更新の指示は、配る版と同じ版で、まだその版でないときだけ。
/// 読めないときは理由を返す（受ける側は、前の指示のまま）。
pub fn order_for(place: &Place, key: &str, role: Role, distributed: Option<&str>, current: &str) -> Result<Value, String> {
    let mut out = json!({});
    let Some(o) = read_known(&place.order(key), &place.0)?.filter(|_| role != Role::Developer) else { return Ok(out) };
    if o["ban"].is_object() {
        out["ban"] = o["ban"].clone();
    }
    let v = o["update"]["version"].as_str();
    if v.is_some() && v == distributed && v != Some(current) {
        out["update"] = o["update"].clone();
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::access::Row;
    use crate::paths::tmp;

    fn at(s: &str) -> NaiveDateTime {
        time(&json!(s)).unwrap()
    }

    fn who(login: &str, pc: &str) -> Who {
        Who { login: login.into(), pc: pc.into() }
    }

    fn roles(list: &[(&str, Role)]) -> Table {
        let row = |(i, (l, r)): (usize, &(&str, Role))| Row {
            id: format!("r{i}"),
            rev: 1,
            login: (*l).into(),
            pc: String::new(),
            role: *r,
            on: true,
            note: String::new(),
        };
        Table { rows: list.iter().enumerate().map(row).collect() }
    }

    fn item<'a>(f: &'a Value, key: &str) -> &'a Value {
        f["items"].as_array().unwrap().iter().find(|x| x["key"] == key).unwrap_or(&Value::Null)
    }

    #[test]
    fn keys_are_safe_file_names_and_do_not_collide() {
        assert_eq!(key_of(&who("sato", "PC-1")), "PC-1@sato");
        let (a, b) = (key_of(&who("a/b", "P")), key_of(&who("a:b", "P")));
        assert!(a != b && key_ok(&a) && key_ok(&b), "{a} {b}");
        assert!(key_ok(&key_of(&who("", "..\\x"))));
        assert!(!key_ok("..\\..\\x") && !key_ok(""));
    }

    #[test]
    fn a_run_is_counted_and_a_sleeping_pc_is_not() {
        let d = tmp("fleet-run");
        let p = Place(d.join("App"));
        let t0 = at("2026-12-26T09:00:00");
        let mut s = Session::new(who("abe", "PC1"), "2.1.0", t0);
        assert!(s.beat(&p, t0).is_err() && !p.0.exists(), "置き場の無い所にフォルダを作らない");
        std::fs::create_dir_all(&p.0).unwrap();
        for i in 0..30 {
            s.beat(&p, t0 + Duration::seconds(i * 20)).unwrap();
        }
        let table = roles(&[("sato", Role::Developer)]);
        let now = t0 + Duration::seconds(580);
        let f = fleet(&p, &table, Some("2.2.0"), now);
        let x = item(&f, "PC1@abe");
        assert_eq!((x["online"].as_bool(), x["outdated"].as_bool(), x["role"].as_str()), (Some(true), Some(true), Some("一般ユーザー")));
        // 8 時間眠っても、その間は使った時間に足さない
        s.beat(&p, now + Duration::hours(8)).unwrap();
        s.leave(&p, now + Duration::hours(8) + Duration::seconds(20));
        let f = fleet(&p, &table, Some("2.1.0"), now + Duration::hours(9));
        let x = item(&f, "PC1@abe");
        assert_eq!((x["online"].as_bool(), x["outdated"].as_bool(), x["sessions"].as_i64()), (Some(false), Some(false), Some(1)));
        assert_eq!(x["totalSec"], 580 + TTL + 20);
        // 次の起動は新しい版: 回数と合計が続き、版の移り変わりが残る
        let t1 = at("2026-12-27T09:00:00");
        let mut s = Session::new(who("abe", "PC1"), "2.2.0", t1);
        s.beat(&p, t1).unwrap();
        s.leave(&p, t1 + Duration::seconds(60));
        let h = sessions(&p, &table, None, 10, t1 + Duration::hours(1));
        let list = h["items"].as_array().unwrap();
        assert_eq!(
            (list.len(), list[0]["version"].as_str(), list[0]["from"].as_str(), list[0]["sec"].as_i64()),
            (2, Some("2.2.0"), Some("2.1.0"), Some(60))
        );
        let f = fleet(&p, &table, None, t1 + Duration::hours(1));
        let x = item(&f, "PC1@abe");
        assert_eq!((x["sessions"].as_i64(), x["versions"].as_array().unwrap().len(), f["latest"].as_str()), (Some(2), 2, Some("2.2.0")));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_running_pc_is_seen_even_when_its_clock_is_off() {
        let d = tmp("fleet-clock");
        let p = Place(d.clone());
        let real = chrono::Local::now().naive_local();
        Session::new(who("abe", "PC1"), "1.0.0", real).beat(&p, real - Duration::minutes(10)).unwrap();
        assert_eq!(item(&fleet(&p, &Table::default(), None, real), "PC1@abe")["online"], true, "ファイルの時刻で見る");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn old_runs_are_pruned_and_the_rest_is_paged() {
        let d = tmp("fleet-prune");
        let p = Place(d.clone());
        for (pc, start) in
            [("PC1", "2026-09-01T09:00:00"), ("PC1", "2026-11-20T09:00:00"), ("PC1", "2026-11-30T09:00:00"), ("PC2", "2026-12-20T09:00:00")]
        {
            let mut s = Session::new(who("abe", pc), "1.0.0", at(start));
            s.beat(&p, at(start)).unwrap();
            s.leave(&p, at(start));
        }
        let now = at("2026-12-25T12:00:00");
        let t = Table::default();
        let h = sessions(&p, &t, None, 2, now);
        assert_eq!((h["items"].as_array().unwrap().len(), h["more"].as_bool()), (2, Some(true)));
        assert_eq!(h["items"][0]["pc"], "PC2");
        assert_eq!(sessions(&p, &t, Some("PC1@abe"), 10, now)["items"].as_array().unwrap().len(), 3);
        assert!(p.set_keep_days(5).is_err());
        p.set_keep_days(30).unwrap();
        assert_eq!(p.prune(None, now), (1, 2), "9 月のファイルは消え、11 月は 1 回だけ消える");
        assert_eq!(sessions(&p, &t, None, 10, now)["items"].as_array().unwrap().len(), 2);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn orders_reach_the_right_people_only() {
        let d = tmp("fleet-orders");
        let p = Place(d.clone());
        let now = at("2026-12-26T09:00:00");
        for (l, pc) in [("dev", "D"), ("m", "M"), ("m2", "M2"), ("u", "U")] {
            Session::new(who(l, pc), "2.1.0", now).beat(&p, now).unwrap();
        }
        let keys: Vec<String> = ["D@dev", "M@m", "M2@m2", "U@u"].map(String::from).to_vec();
        let t = roles(&[("dev", Role::Developer), ("m", Role::Maintainer), ("m2", Role::Maintainer)]);
        assert!(order(&p, &Table::default(), &who("m", "M"), &keys, &Order::Ban, "", now).is_err(), "管理者が居ないうちは出せない");
        assert!(order(&p, &t, &who("u", "U"), &keys, &Order::Ban, "", now).is_err(), "一般ユーザーは出せない");
        let r = order(&p, &t, &who("m", "M"), &keys, &Order::Ban, "入れ替え中", now).unwrap();
        assert_eq!((r["done"].clone(), r["skipped"].as_array().unwrap().len()), (json!(["U@u"]), 3), "{r}");
        assert_eq!(order_for(&p, "U@u", Role::User, None, "2.1.0").unwrap()["ban"]["reason"], "入れ替え中");
        let gone = Place(p.0.join("つながらない"));
        assert!(order_for(&gone, "U@u", Role::User, None, "2.1.0").is_err(), "届かないのを、指示が無いと取り違えない");
        assert!(Table::load(&gone.access()).is_err(), "届かないのを、管理者なしと取り違えない");
        assert_eq!(order_for(&p, "U@u", Role::Developer, None, "2.1.0").unwrap(), json!({}), "開発者になった人には効かない");
        let later = now + Duration::hours(1);
        assert!(forget(&p, "U@u", later).unwrap_err().contains("使用禁止"));
        // 更新の指示は、配る版と同じ間だけ・まだその版でない間だけ
        order(&p, &t, &who("dev", "D"), &keys, &Order::Update("2.2.0".into()), "", now).unwrap();
        assert!(order_for(&p, "M@m", Role::Maintainer, Some("2.2.0"), "2.1.0").unwrap()["update"].is_object());
        assert_eq!(order_for(&p, "M@m", Role::Maintainer, Some("2.3.0"), "2.1.0").unwrap(), json!({}));
        assert_eq!(order_for(&p, "M@m", Role::Maintainer, Some("2.2.0"), "2.2.0").unwrap(), json!({}));
        order(&p, &t, &who("m", "M"), &keys, &Order::Allow, "", now).unwrap();
        assert!(order_for(&p, "U@u", Role::User, Some("2.2.0"), "2.1.0").unwrap()["ban"].is_null());
        order(&p, &t, &who("m", "M"), &keys, &Order::Cancel, "", now).unwrap();
        assert!(files(&p.orders()).is_empty(), "空の指示を残さない");
        assert!(forget(&p, "U@u", now).unwrap_err().contains("いま動いている"));
        forget(&p, "..\\x", later).unwrap_err();
        // 作り物の合図は今書いたばかりなので、ファイルの時刻が効かないよう消してから
        std::fs::remove_file(p.now("U@u")).unwrap();
        forget(&p, "U@u", later).unwrap();
        assert!(item(&fleet(&p, &t, None, later), "U@u").is_null());
        let _ = std::fs::remove_dir_all(&d);
    }
}
