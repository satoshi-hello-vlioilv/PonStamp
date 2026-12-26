//! アクセス権限（LotScope と同じ形）: だれが（Windows のログイン名・PC 名）どの権限区分か。
//!
//! 表は更新の置き場のアプリのフォルダの `admin\access.json`（管理者だけが書けるフォルダにできるよう、利用状況の `users\` と分けてある）。
//! ```text
//! { schema:1, app_id, rows: [ { id, rev, login, pc, role, on, note } ] }
//! ```
//! - 当てる順: ログイン名と PC 名の両方が合う行 → ログイン名だけの行 → PC 名だけの行 → どちらも空の行。同じ段なら後の行。「有効」を切った行は当てない
//! - 名前は、大文字・小文字と全角・半角の違いを見ない
//! - 登録の無い人は一般ユーザー。管理者（メンテナンス者以上）が 1 人も居ないうちは、だれでも操作できる（最初の 1 人が表を作れる）
//! - アプリの中の決まりで、共有フォルダの権限の代わりではない（フォルダに書ける人は、ファイルを直に書き換えられる）

use crate::distribute::Who;
use crate::paths::{read_known, write_json};
use serde_json::{json, Value};
use std::path::Path;
use std::time::Duration;

/// 権限区分（下から上へ。上の区分は下の区分のことが全部できる）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Role {
    Operator,
    User,
    Maintainer,
    Developer,
}

impl Role {
    /// 上から並べる順（選ぶ欄）。
    pub const ALL: [Role; 4] = [Role::Developer, Role::Maintainer, Role::User, Role::Operator];

    pub fn label(self) -> &'static str {
        match self {
            Role::Operator => "設備作業者",
            Role::User => "一般ユーザー",
            Role::Maintainer => "メンテナンス者",
            Role::Developer => "開発者",
        }
    }

    /// できることの説明（選ぶ欄・自分の札）。
    pub fn about(self) -> &'static str {
        match self {
            Role::Operator => "使うだけ。管理は開けない",
            Role::User => "使う人。管理は見るだけ",
            Role::Maintainer => "配る・止める・下の権限を決める",
            Role::Developer => "すべてできる・禁止されない",
        }
    }

    pub fn of(label: &str) -> Option<Role> {
        Role::ALL.into_iter().find(|r| r.label() == label)
    }

    /// 管理する人か（メンテナンス者以上）。
    pub fn manages(self) -> bool {
        self >= Role::Maintainer
    }

    /// その区分を人に与えてよいか（自分より下だけ。開発者は全部）。
    pub fn may_grant(self, to: Role) -> bool {
        self == Role::Developer || (self.manages() && to < self)
    }
}

/// 表の 1 行。
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub id: String,
    /// 直すたびに増える番号（ほかの人が先に直したことに気づくため）
    pub rev: u64,
    pub login: String,
    pub pc: String,
    pub role: Role,
    pub on: bool,
    pub note: String,
}

impl Row {
    pub fn from_value(v: &Value) -> Option<Row> {
        let s = |k: &str| v[k].as_str().unwrap_or("").to_string();
        Some(Row {
            id: s("id"),
            rev: v["rev"].as_u64().unwrap_or(0),
            login: s("login"),
            pc: s("pc"),
            role: Role::of(v["role"].as_str()?)?,
            on: v["on"] != false,
            note: s("note"),
        })
    }

    pub fn to_value(&self) -> Value {
        json!({"id": self.id, "rev": self.rev, "login": self.login, "pc": self.pc, "role": self.role.label(), "on": self.on, "note": self.note})
    }
}

/// 権限の表。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Table {
    pub rows: Vec<Row>,
}

/// 名前を比べる形（全角の英数字を半角に・前後の空白を外す・大文字に）。
fn fold(s: &str) -> String {
    let half = |c: char| match c {
        '\u{ff01}'..='\u{ff5e}' => char::from_u32(c as u32 - 0xfee0).unwrap_or(c),
        '\u{3000}' => ' ',
        c => c,
    };
    s.chars().map(half).collect::<String>().trim().to_uppercase()
}

/// だれかに当てた答え。
#[derive(Debug, Clone, PartialEq)]
pub struct Grant {
    pub role: Role,
    /// 決めている行（登録が無ければ None）
    pub row: Option<String>,
    /// 管理者がもう居るか（居ないうちは、だれでも操作できる）
    pub managed: bool,
}

impl Grant {
    /// 登録も管理者も無いとき（更新の置き場を使っていない PC も）。
    pub fn free() -> Grant {
        Grant { role: Role::User, row: None, managed: false }
    }

    /// 配る・止める・権限を決める、ができるか。
    pub fn can_manage(&self) -> bool {
        !self.managed || self.role.manages()
    }

    /// 管理の画面を見られるか。
    pub fn can_view(&self) -> bool {
        !self.managed || self.role > Role::Operator
    }

    pub fn may_grant(&self, to: Role) -> bool {
        !self.managed || self.role.may_grant(to)
    }

    pub fn to_value(&self) -> Value {
        json!({"role": self.role.label(), "row": self.row, "managed": self.managed, "canManage": self.can_manage(), "canView": self.can_view()})
    }
}

impl Table {
    /// 読む（無ければ空の表）。壊れて読めないときは、空の表と取り違えて「だれでも操作できる」にしないよう、理由を返す。
    pub fn load(file: &Path) -> Result<Table, String> {
        // 表はアプリのフォルダの admin\ の中
        let root = file.ancestors().nth(2).unwrap_or(file);
        let Some(v) = read_known(file, root).map_err(|e| format!("権限の表 {e}"))? else { return Ok(Table::default()) };
        let rows = v["rows"].as_array().ok_or_else(|| format!("権限の表の形が違います（{}）", file.display()))?;
        Ok(Table { rows: rows.iter().filter_map(Row::from_value).collect() })
    }

    /// 管理者（メンテナンス者以上の有効な行）が居るか。
    pub fn managed(&self) -> bool {
        self.rows.iter().any(|r| r.on && r.role.manages())
    }

    pub fn grant(&self, who: &Who) -> Grant {
        let (login, pc) = (fold(&who.login), fold(&who.pc));
        let rank = |r: &Row| {
            let (l, p) = (fold(&r.login), fold(&r.pc));
            let fits = (l.is_empty() || l == login) && (p.is_empty() || p == pc);
            (r.on && fits).then_some(u8::from(!l.is_empty()) * 2 + u8::from(!p.is_empty()))
        };
        // max_by_key は同じ点なら後の行を返す
        let row = self.rows.iter().filter_map(|r| Some((rank(r)?, r))).max_by_key(|(n, _)| *n).map(|(_, r)| r);
        Grant { role: row.map_or(Role::User, |r| r.role), row: row.map(|r| r.id.clone()), managed: self.managed() }
    }

    fn find(&self, id: &str) -> Result<usize, String> {
        self.rows.iter().position(|r| r.id == id).ok_or_else(|| "この行は、ほかの人がもう消しました。表を読み直してください".into())
    }

    /// 変えたあとの表で、自分の立場が保たれているか。
    fn keeps_me(&self, after: &Table, who: &Who) -> Result<(), String> {
        let (now, then) = (self.grant(who), after.grant(who));
        if now.managed && now.role != then.role {
            return Err("自分の権限区分は、自分では変えられません。ほかの管理者に頼んでください".into());
        }
        if !now.managed && then.managed && !then.role.manages() {
            return Err("最初に、あなた自身を「開発者」か「メンテナンス者」で登録してください（ほかの人を先に管理者にすると、あなたが操作できなくなります）".into());
        }
        Ok(())
    }

    /// 1 行を足す（id が空）・直す。→ (新しい表, 足した・直した行の id)
    fn put(&self, who: &Who, mut row: Row) -> Result<(Table, String), String> {
        let me = self.grant(who);
        if !me.can_manage() {
            return Err("権限を決められるのは、開発者・メンテナンス者だけです".into());
        }
        for v in [&mut row.login, &mut row.pc, &mut row.note] {
            *v = v.trim().to_string();
        }
        if row.note.chars().count() > 200 {
            return Err("備考は 200 字までにしてください".into());
        }
        let old = if row.id.is_empty() { None } else { Some(self.find(&row.id)?) };
        let before = old.map(|i| self.rows[i].role);
        if before.is_some_and(|b| me.managed && b > me.role) {
            return Err(format!("自分より上の区分（{}）の行は直せません", before.map_or("", Role::label)));
        }
        if before != Some(row.role) && !(me.may_grant(row.role) && before.is_none_or(|b| me.may_grant(b))) {
            return Err(format!("{}が決められるのは、自分より下の区分だけです", me.role.label()));
        }
        let same = |r: &&Row| r.id != row.id && fold(&r.login) == fold(&row.login) && fold(&r.pc) == fold(&row.pc);
        if self.rows.iter().any(|r| same(&r)) {
            return Err("同じログインID と PC名の行がもうあります。そちらを直してください".into());
        }
        let mut after = self.clone();
        let id = match old {
            Some(i) => {
                row.rev = self.rows[i].rev + 1;
                after.rows[i] = row;
                after.rows[i].id.clone()
            }
            None => {
                let n = self.rows.iter().filter_map(|r| r.id.strip_prefix('r')?.parse::<u64>().ok()).max().unwrap_or(0) + 1;
                (row.id, row.rev) = (format!("r{n}"), 1);
                after.rows.push(row);
                format!("r{n}")
            }
        };
        self.keeps_me(&after, who)?;
        Ok((after, id))
    }

    fn remove(&self, who: &Who, id: &str) -> Result<Table, String> {
        let me = self.grant(who);
        let i = self.find(id)?;
        if !me.can_manage() || !me.may_grant(self.rows[i].role) {
            return Err(format!("{}の行は消せません（消せるのは、自分より下の区分だけです）", self.rows[i].role.label()));
        }
        let mut after = self.clone();
        after.rows.remove(i);
        self.keeps_me(&after, who)?;
        Ok(after)
    }

    fn save(&self, file: &Path, app_id: &str) -> Result<(), String> {
        write_json(file, &json!({"schema": 1, "app_id": app_id, "rows": self.rows.iter().map(Row::to_value).collect::<Vec<_>>()}))
    }
}

/// 表への変更。
#[derive(Debug, Clone)]
pub enum Change {
    /// 足す（id が空）・直す（rev は、直し始めたときの番号）
    Put(Row),
    /// 消す（id と、見ていたときの番号）
    Remove(String, u64),
}

/// 変えた結果。
#[derive(Debug, PartialEq)]
pub enum Changed {
    /// 書いた（いまの表と、足した・直した行の id）
    Done(Table, String),
    /// ほかの人が先に直していた（いまの行）。書いていない
    Conflict(Row),
}

/// 書き込みを 1 度に 1 人にする錠（置き場の `access.lock`。30 秒より古い錠は、止まった PC の残り物として外す）。
struct Lock(std::path::PathBuf);

impl Lock {
    fn take(file: &Path) -> Result<Lock, String> {
        let lock = file.with_extension("lock");
        if let Some(d) = file.parent() {
            std::fs::create_dir_all(d).map_err(|e| format!("置き場に書けません（{}）: {e}", d.display()))?;
        }
        for _ in 0..50 {
            match std::fs::OpenOptions::new().write(true).create_new(true).open(&lock) {
                Ok(_) => return Ok(Lock(lock)),
                Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => {
                    return Err(format!("置き場に書けません（{}）: {e}", lock.display()))
                }
                Err(_) => {}
            }
            let age = std::fs::metadata(&lock).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok());
            if age.is_some_and(|a| a > Duration::from_secs(30)) {
                let _ = std::fs::remove_file(&lock);
            } else {
                std::thread::sleep(Duration::from_millis(100));
            }
        }
        Err("ほかの人が権限の表を書いています。少し待って、もう一度保存してください".into())
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// 表を変えて書く（錠の下で読み直してから。直す前にほかの人が変えていれば、書かずにいまの行を返す）。
pub fn change(file: &Path, app_id: &str, who: &Who, c: Change) -> Result<Changed, String> {
    let _lock = Lock::take(file)?;
    let now = Table::load(file)?;
    let (id, rev) = match &c {
        Change::Put(r) => (r.id.as_str(), r.rev),
        Change::Remove(id, rev) => (id.as_str(), *rev),
    };
    if let Some(cur) = now.rows.iter().find(|r| r.id == id && r.rev != rev) {
        return Ok(Changed::Conflict(cur.clone()));
    }
    let (after, id) = match c {
        Change::Put(row) => now.put(who, row)?,
        Change::Remove(id, _) => (now.remove(who, &id)?, id),
    };
    after.save(file, app_id)?;
    Ok(Changed::Done(after, id))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths::tmp;

    fn row(login: &str, pc: &str, role: Role) -> Row {
        Row { id: String::new(), rev: 0, login: login.into(), pc: pc.into(), role, on: true, note: String::new() }
    }

    fn who(login: &str, pc: &str) -> Who {
        Who { login: login.into(), pc: pc.into() }
    }

    fn table(rows: &[(&str, &str, Role)]) -> Table {
        let rows = rows.iter().enumerate().map(|(i, (l, p, r))| Row { id: format!("r{}", i + 1), rev: 1, ..row(l, p, *r) }).collect();
        Table { rows }
    }

    #[test]
    fn the_closest_row_wins() {
        use Role::*;
        let t = table(&[("", "", Operator), ("", "PC1", User), ("sato", "", Maintainer), ("sato", "PC1", Developer)]);
        for (l, p, want) in [("sato", "PC1", Developer), ("sato", "PC2", Maintainer), ("abe", "PC1", User), ("abe", "PC2", Operator)] {
            assert_eq!(t.grant(&who(l, p)).role, want, "{l}@{p}");
        }
        assert_eq!(t.grant(&who("ＳＡＴＯ ", "pc1")).role, Developer, "全角・大文字・空白の違いは見ない");
        let mut off = t.clone();
        off.rows[3].on = false;
        assert_eq!(off.grant(&who("sato", "PC1")).role, Maintainer, "有効を切った行は当てない");
        assert_eq!(table(&[("sato", "", Developer)]).grant(&who("abe", "X")).role, User, "登録の無い人は一般ユーザー");
    }

    #[test]
    fn until_there_is_a_manager_anyone_can_start_the_table() {
        let t = Table::default();
        let me = who("abe", "PC1");
        assert!(t.grant(&me).can_manage() && t.grant(&me).can_view());
        assert!(t.put(&me, row("sato", "", Role::Developer)).unwrap_err().contains("あなた自身"), "自分を締め出さない");
        let (t, id) = t.put(&me, row("abe", "", Role::Developer)).unwrap();
        assert_eq!((id.as_str(), t.managed()), ("r1", true));
        assert!(!t.grant(&who("sato", "PC2")).can_manage(), "管理者ができたら、ほかの人は操作できない");
        assert!(t.put(&who("sato", "PC2"), row("sato", "", Role::Developer)).is_err());
    }

    #[test]
    fn nobody_raises_themselves_or_touches_people_above() {
        use Role::*;
        let t = table(&[("dev", "", Developer), ("m", "", Maintainer), ("m2", "", Maintainer), ("u", "", User)]);
        let m = who("m", "PC1");
        let edit = |i: usize, f: &dyn Fn(&mut Row)| {
            let mut r = t.rows[i].clone();
            f(&mut r);
            t.put(&m, r)
        };
        assert!(edit(3, &|r| r.role = Operator).is_ok(), "下の区分は変えられる");
        assert!(edit(3, &|r| r.role = Maintainer).is_err(), "自分と同じ区分は与えられない");
        assert!(edit(1, &|r| r.role = Developer).is_err(), "自分を上げられない");
        assert!(edit(1, &|r| r.on = false).unwrap_err().contains("自分の権限区分"), "自分の行を切れない");
        assert!(
            edit(0, &|r| r.login = "m".into()).unwrap_err().contains("自分より上"),
            "上の人の行は、名前だけの直しでも断る（乗っ取り防止）"
        );
        assert!(t.put(&m, row("m", "PC1", User)).unwrap_err().contains("自分の権限区分"), "自分に当たる新しい行でも変えられない");
        assert!(t.remove(&m, "r1").is_err() && t.remove(&m, "r3").is_err() && t.remove(&m, "r4").is_ok());
        assert!(t.remove(&who("dev", "X"), "r1").is_err(), "開発者も、自分を決めている行は消せない");
        assert!(t.put(&m, row("Ｕ", "", User)).unwrap_err().contains("もうあります"), "同じ人の行は 1 つ");
        assert!(t.put(&who("u", "X"), row("x", "", Operator)).is_err(), "一般ユーザーは変えられない");
    }

    #[test]
    fn a_change_made_by_someone_else_is_not_overwritten() {
        let d = tmp("access");
        let (f, me) = (d.join("admin").join("access.json"), who("abe", "PC1"));
        let Changed::Done(t, _) = change(&f, "app", &me, Change::Put(row("abe", "", Role::Developer))).unwrap() else { panic!() };
        assert_eq!(Table::load(&f).unwrap(), t);
        let Changed::Done(t, id) = change(&f, "app", &me, Change::Put(row("sato", "", Role::User))).unwrap() else { panic!() };
        let old = t.rows.iter().find(|r| r.id == id).unwrap().clone();
        let newer = Row { note: "先に直した".into(), ..old.clone() };
        assert!(matches!(change(&f, "app", &me, Change::Put(newer)).unwrap(), Changed::Done(..)));
        for c in [Change::Put(Row { note: "後から".into(), ..old.clone() }), Change::Remove(id.clone(), old.rev)] {
            let Changed::Conflict(cur) = change(&f, "app", &me, c).unwrap() else { panic!("ほかの人の直しを消した") };
            assert_eq!(cur.note, "先に直した");
        }
        assert!(!f.with_extension("lock").exists(), "錠を残さない");
        std::fs::write(&f, "{こわれた").unwrap();
        assert!(Table::load(&f).is_err(), "読めない表を「管理者なし」と取り違えない");
        assert!(change(&f, "app", &me, Change::Put(row("x", "", Role::User))).is_err());
        let _ = std::fs::remove_dir_all(&d);
    }
}
