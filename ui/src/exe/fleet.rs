//! 合図と指示の係（裏の糸）: この PC が動いている合図を置き場に書き、自分の権限と受けている指示を読む。中身の決まりは ps_core::fleet・access。
//!
//! - BEAT（20 秒）ごとに 1 回。置き場に書けない PC でも、読む方（権限・指示）は続ける
//! - 置き場に届かない間は、最後に確かめた権限と指示のまま（me.json に控える。止めた PC が、回線を抜いても使えるようにならない）
//! - 更新の指示: 知らせてから GRACE 待って、取り込んだ版で開き直す（相手は 1 回だけ GRACE 延ばせる）
//! - この PC へ写したアプリのときだけ動く（開発の窓は、置き場に記録を残さない）

use crate::updater::Updater;
use crate::{send, Cmd, Ctx};
use ps_core::access::Table;
use ps_core::fleet::{self, now, Place, Session, BEAT};
use ps_core::paths::{read_json, write_json};
use ps_core::release::DISTRIBUTE;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// 更新の指示を知らせてから、開き直すまで。
const GRACE: Duration = Duration::from_secs(300);

/// 使用を止められているか（撮影・コピー・ショートカットキーが見る）。
static BANNED: AtomicBool = AtomicBool::new(false);

pub fn banned() -> bool {
    BANNED.load(Ordering::SeqCst)
}

/// 更新の指示の締め切り。
struct Due {
    version: String,
    at: Instant,
    delayed: bool,
}

pub struct Fleet {
    session: Mutex<Session>,
    /// 画面へ渡す自分の様子（core の Grant::to_value ＋ login・pc・key・linked・ban・update）
    me: Mutex<Value>,
    due: Mutex<Option<Due>>,
    wake: (Mutex<bool>, Condvar),
}

impl Fleet {
    pub fn new(updater: &Updater) -> Fleet {
        let session = Session::new(updater.who.clone(), &updater.current, now());
        let mut me = ps_core::access::Grant::free().to_value();
        if updater.installed {
            // 最後に確かめた権限と指示から始める（置き場に届く前から、止めた PC は止まったまま）
            if let Some(Value::Object(old)) = read_json(&updater.paths.me()) {
                me.as_object_mut().expect("object").extend(old);
                // 更新の指示は控えから始めない（その版で開き直した後かもしれない。まだなら、置き場に届いたときに受け直す）
                me["update"] = Value::Null;
            }
        }
        for (k, v) in
            [("login", json!(updater.who.login)), ("pc", json!(updater.who.pc)), ("key", json!(session.key)), ("linked", json!(false))]
        {
            me[k] = v;
        }
        BANNED.store(me["ban"].is_object(), Ordering::SeqCst);
        Fleet { session: Mutex::new(session), me: Mutex::new(me), due: Mutex::new(None), wake: (Mutex::new(false), Condvar::new()) }
    }

    /// 画面へ（更新の指示には、残りの秒と、もう延ばしたかを足す）。
    pub fn status(&self) -> Value {
        let mut me = self.me.lock().unwrap().clone();
        if let Some(d) = self.due.lock().unwrap().as_ref() {
            me["update"]["left"] = json!(d.at.saturating_duration_since(Instant::now()).as_secs());
            me["update"]["delayed"] = json!(d.delayed);
        }
        me
    }

    /// すぐ確かめ直す。
    pub fn wake(&self) {
        *self.wake.0.lock().unwrap() = true;
        self.wake.1.notify_all();
    }

    /// 更新を 1 回だけ延ばす。
    pub fn delay(&self) -> Result<(), String> {
        let mut due = self.due.lock().unwrap();
        let d = due.as_mut().filter(|d| !d.delayed).ok_or("延ばせるのは 1 回だけです")?;
        (d.at, d.delayed) = (Instant::now().max(d.at) + GRACE, true);
        Ok(())
    }

    /// 裏の糸を始める。
    pub fn run(ctx: &Arc<Ctx>) {
        if !ctx.installed {
            return;
        }
        let ctx = ctx.clone();
        std::thread::spawn(move || loop {
            let me = &ctx.fleet;
            if let Ok(home) = ctx.updater.home(&ctx.source()) {
                me.once(&ctx, &home);
            } else if std::mem::replace(&mut me.me.lock().unwrap()["linked"], json!(false)) == true {
                send(Cmd::Me);
            }
            me.push_update(&ctx);
            let (m, cv) = (&me.wake.0, &me.wake.1);
            let (mut g, _) = cv.wait_timeout_while(m.lock().unwrap(), BEAT, |w| !*w).unwrap();
            *g = false;
        });
    }

    /// 1 回分: 合図を書き、権限と指示を読み、変わっていれば知らせる。
    fn once(&self, ctx: &Ctx, home: &Place) {
        let wrote = self.session.lock().unwrap().beat(home, now());
        // 表・指示が読めないときは、前のまま（読めないのを「管理者なし」「指示なし」と取り違えない）
        let Ok(table) = Table::load(&home.access()) else { return };
        let grant = table.grant(&ctx.updater.who);
        let distributed = read_json(&home.0.join(DISTRIBUTE)).and_then(|d| d["version"].as_str().map(str::to_string));
        let key = self.session.lock().unwrap().key.clone();
        let Ok(orders) = fleet::order_for(home, &key, grant.role, distributed.as_deref(), &ctx.version) else { return };
        let mut new = grant.to_value();
        new.as_object_mut().expect("object").extend(orders.as_object().cloned().unwrap_or_default());
        for k in ["login", "pc", "key"] {
            new[k] = self.me.lock().unwrap()[k].clone();
        }
        new["linked"] = json!(wrote.is_ok());
        let old = std::mem::replace(&mut *self.me.lock().unwrap(), new.clone());
        if old == new {
            return;
        }
        let _ = write_json(&ctx.paths.me(), &new);
        BANNED.store(new["ban"].is_object(), Ordering::SeqCst);
        if old["ban"].is_object() != new["ban"].is_object() {
            crate::locate::log(if new["ban"].is_object() {
                "FLEET 使用を止められました"
            } else {
                "FLEET 使用の許可に戻りました"
            });
        }
        send(Cmd::Me);
    }

    /// 更新の指示を進める: 取り込みを急がせ、締め切りが来たら開き直す。
    fn push_update(&self, ctx: &Ctx) {
        let want = self.me.lock().unwrap()["update"]["version"].as_str().map(str::to_string);
        let mut due = self.due.lock().unwrap();
        let Some(version) = want else {
            *due = None;
            return;
        };
        let ready = ctx.updater.ready().as_deref() == Some(version.as_str());
        if !ready {
            ctx.updater.wake();
        }
        match due.as_ref() {
            Some(d) if d.version == version => {
                if ready && Instant::now() >= d.at {
                    crate::locate::log(&format!("FLEET 更新の指示で、版 {version} で開き直します"));
                    send(Cmd::OrderedUpdate);
                }
            }
            _ => {
                *due = Some(Due { version, at: Instant::now() + GRACE, delayed: false });
                drop(due);
                send(Cmd::Me);
                send(Cmd::Toast("新しい版への更新が指示されました。5 分後に開き直します".into()));
            }
        }
    }

    /// 終わる前に、記録を書き切って合図を消す（置き場が遅くても、終わるのを長く待たせない）。
    pub fn leave(ctx: &Arc<Ctx>) {
        if !ctx.installed {
            return;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            if let Ok(home) = ctx.updater.home(&ctx.source()) {
                ctx.fleet.session.lock().unwrap().leave(&home, now());
            }
            let _ = tx.send(());
        });
        let _ = rx.recv_timeout(Duration::from_secs(2));
    }
}
