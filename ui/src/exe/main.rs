//! PonStamp（画面キャプチャと電子印）の窓（GPUI）。設計は docs/DESIGN.md。
//!
//! 役割の分け方:
//!   - 画面（ps_ui。GPUI で描く）: 印を描く・設定を選ぶ。窓へは `Backend` の口だけで話す
//!   - この exe: 窓・通知領域の常駐・1 つだけ起動・画面を撮る（screen・hotkeys・snipkey・snap）・保存（解像度つき PNG）・クリップボード・Windows 起動時の常駐・
//!     ショートカット・右クリックのメニュー・配布と更新・自己診断
//!
//! 起動の流れ（LotScope と同じ形。update.rs）:
//!   配る入口・共有の exe → この PC の app\ へ写して入口を開く → 入口は版ごとの写し desktop\<印>\ へ渡す →
//!   写しが窓として動く（起動の最初に取り込み済みの版へ入れ替え・置き場を確かめる。入れ替えたら開き直す）

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod autostart;
mod backend;
mod clip;
mod fleet;
mod hotkeys;
mod lnk;
mod locate;
mod proc;
#[cfg(windows)]
mod reg;
mod screen;
mod selftest;
mod shellmenu;
mod single;
mod snap;
mod snipkey;
mod toast;
mod tray;
mod updater;
mod winctl;

use gpui::{px, size, App, AppContext as _, AsyncApp, Bounds, TitlebarOptions, WindowBounds, WindowOptions};
use locate::log;
use ps_core::brand::{brand, version};
use ps_core::paths::{same_place, Paths};
use ps_core::shot::Screen;
use ps_core::store::Store;
use ps_core::{distribute, install, update};
use ps_ui::api::{Folder, Take};
use ps_ui::on_main;
use ps_ui::shell::MIN_VIEW;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;
use updater::{Source, Updater};

/// 起動の最初に置き場を確かめるとき、届くのを待つ長さ（過ぎたら待たずに開き、裏の確かめに任せる）。
const LAUNCH_CHECK_WAIT: Duration = Duration::from_secs(5);
/// 答えを画面へ返してから閉じるまで。
const QUIT_DELAY: Duration = Duration::from_millis(150);
/// 前の窓から渡されて開いたとき、前の窓が印を手放すのを待つ長さ。
const HANDED_PATIENCE: Duration = Duration::from_secs(15);
/// 窓の見回りの間（裏の糸・通知領域・2 つ目の窓からの頼みを、窓の糸で受ける）。
const TICK: Duration = Duration::from_millis(100);

/// 窓の糸へ頼む物（裏の糸・通知領域・2 つ目の窓から）。
pub enum Cmd {
    /// 窓を出す（隠れていれば前へ）
    Show,
    /// 窓を隠す（通知領域に常駐を続ける）
    Hide,
    /// 画面の右下に小さな知らせ
    Toast(String),
    Quit,
    /// 撮る間、窓をどける（知らせは出さない）
    Away,
    /// 画面を写し終えた（inside: この窓のボタンから撮った）
    Grabbed {
        take: Take,
        inside: bool,
        screens: Result<Vec<Screen>, String>,
    },
    /// 範囲・窓を選んで撮る（Windows のキーから）
    Snip,
    /// 登録した印をコピーする（"last" か番号）
    Copy(String),
    /// 更新の状態が変わった
    Update(Value),
    /// 自分の権限・受けている指示が変わった
    Me,
    /// 新しい版で開き直す（管理者の指示の時間が来た・通知領域のメニュー）。保存していない物は先に保存し、できなければ開き直さずに言う
    Restart,
    /// 通知領域のメニューを作り直す・設定を画面で読み直す
    Refresh,
}

static CMD: OnceLock<Mutex<Sender<Cmd>>> = OnceLock::new();

/// 窓の糸へ頼む。
pub fn send(c: Cmd) {
    if let Some(tx) = CMD.get() {
        let _ = tx.lock().unwrap_or_else(|e| e.into_inner()).send(c);
    }
}

/// 窓の中の共有の物（命令・通知領域・更新の係が使う）。
pub struct Ctx {
    pub paths: Paths,
    pub store: Store,
    /// いま動いている exe
    pub me: PathBuf,
    /// この PC へ写したアプリから動いているか
    pub installed: bool,
    /// 開発（作業ツリー・--here・PONSTAMP_NO_HANDOFF）
    pub dev: bool,
    /// 常駐で起こされた（窓を出さない）
    pub tray_only: bool,
    pub version: String,
    pub updater: Arc<Updater>,
    pub fleet: fleet::Fleet,
    /// 窓を隠しているか（開き直すとき、次の窓も同じ形で開く）
    pub hidden: AtomicBool,
    /// 起動のときの知らせ（写せなかった・取り込めなかった等）。画面が出す
    pub notes: Mutex<Vec<String>>,
    pub selftest: Option<PathBuf>,
    /// 効かなかったショートカットキー（設定のキー → 理由）
    pub hotkey_problems: Mutex<Value>,
    /// 頼み事つきで起こされたとき、画面が出たらすること（request の字）
    pub pending: Mutex<Option<String>>,
}

impl Ctx {
    /// 常駐とショートカットが指す exe（この PC の入口。写していなければ今の exe）。
    pub fn entry_exe(&self) -> PathBuf {
        if self.installed {
            self.paths.app().join(&brand().exe)
        } else {
            self.me.clone()
        }
    }

    /// 保存先（電子印・画面キャプチャ）。
    pub fn folder(&self, which: Folder) -> PathBuf {
        PathBuf::from(self.store.load()[which.key()].as_str().unwrap_or(""))
    }

    /// 置き場に作るフォルダの名前（設定の「アプリのフォルダ」「版を置くフォルダ」。空なら既定）。
    pub fn layout(&self) -> distribute::Layout {
        let st = self.store.load();
        distribute::Layout::new(st["releaseFolder"].as_str().unwrap_or(""), st["versionsFolder"].as_str().unwrap_or(""), &brand().name)
    }

    pub fn source(&self) -> Source {
        Source { path: updater::source_of(&self.paths, self.store.load()["updateSource"].as_str().unwrap_or("")), layout: self.layout() }
    }

    /// 更新の置き場を設定に書く（置き場が引っ越したとき）。
    pub fn set_source(&self, to: &Path) -> Result<(), String> {
        let patch = json!({"updateSource": to}).as_object().cloned().unwrap_or_default();
        self.store.set_settings(&patch).map(|_| ())
    }

    pub fn autostart_status(&self) -> Value {
        let reg = autostart::registered(&brand().name);
        let on = reg.as_deref().is_some_and(|c| autostart::points_to(c, &self.entry_exe()));
        json!({"on": on, "can": self.installed || self.dev, "registered": reg})
    }

    /// Windows の画面キャプチャのキーに登録する中身。
    pub fn snip_entry(&self) -> snipkey::Entry<'static> {
        static EXE: OnceLock<PathBuf> = OnceLock::new();
        let exe = EXE.get_or_init(|| self.entry_exe());
        snipkey::Entry { app: &brand().name, about: &brand().subtitle, exe, icon: shortcut_icon(&self.paths) }
    }

    /// 右クリックのメニューを今の登録した印で書き直す（この PC のアプリ・開発のときだけ。自己診断では触らない）。
    pub fn sync_shell_menu(&self) {
        if !(self.installed || self.dev) || self.selftest.is_some() {
            return;
        }
        let st = self.store.load();
        let rows = shellmenu::entries(&self.entry_exe(), st["last"].is_object(), &tray::preset_names(&st), tray::PRESETS_IN_MENU);
        if let Err(e) = shellmenu::sync(&brand().name, shortcut_icon(&self.paths), &rows) {
            log(&format!("MENU {e}"));
        }
    }

    /// ショートカットキーを、いまの設定で届け出る（pause なら休ませる。使用を止められている間も休ませる）。
    pub fn apply_hotkeys(&self, pause: bool) {
        let pause = pause || fleet::banned();
        let problems = hotkeys::apply(&self.store.load(), pause);
        if !pause {
            for e in problems.as_object().into_iter().flatten().filter_map(|(_, e)| e.as_str()) {
                log(&format!("HOTKEY {e}"));
            }
            *self.hotkey_problems.lock().unwrap() = problems;
        }
    }

    pub fn names(&self) -> install::Names<'static> {
        let b = brand();
        install::Names { name: &b.name, exe: &b.exe, description: &b.subtitle, icon: shortcut_icon(&self.paths).clone() }
    }
}

/// ショートカットが指すアイコン: 作業場所の icon\<絵の指紋>.ico（書けなければ入口の exe の中の絵）。
fn shortcut_icon(p: &Paths) -> &'static PathBuf {
    static I: OnceLock<PathBuf> = OnceLock::new();
    I.get_or_init(|| {
        install::icon_file(p, include_bytes!("../../../app/stamp.ico")).unwrap_or_else(|e| {
            log(&format!("SHORTCUT アイコンを書き出せません（exe の絵を使います）: {e}"));
            p.app().join(&brand().exe)
        })
    })
}

fn has_arg(name: &str) -> bool {
    std::env::args().any(|a| a == name)
}

fn arg_u32(name: &str) -> Option<u32> {
    let args: Vec<String> = std::env::args().collect();
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).and_then(|v| v.parse().ok())
}

/// 開発: 作業ツリーの target の下・--here・PONSTAMP_NO_HANDOFF。この PC へ写さず、そのまま動く。
fn dev_mode(me: &Path) -> bool {
    has_arg("--here")
        || std::env::var_os("PONSTAMP_NO_HANDOFF").is_some()
        || me
            .ancestors()
            .any(|d| d.file_name().is_some_and(|n| n == "target") && d.parent().is_some_and(|p| p.join("Cargo.toml").is_file()))
}

/// 次の窓へ渡す引数（常駐で起こされたら、次も窓を出さない。頼み事つきで起こされたら、その頼みも渡す）。
fn pass_args(hidden: bool) -> Vec<String> {
    let mut out = vec![];
    if hidden {
        out.push(autostart::TRAY_ARG.to_string());
    }
    if let Some(which) = copy_arg() {
        out.extend([shellmenu::COPY_ARG.to_string(), which]);
    }
    if has_arg(snipkey::SNIP_ARG) {
        out.push(snipkey::SNIP_ARG.to_string());
    }
    out
}

fn copy_arg() -> Option<String> {
    shellmenu::copy_target(&std::env::args().collect::<Vec<_>>())
}

/// 頼み事つきで起こされたか（右クリックのメニューからのコピー・Windows のキーからの撮影）。窓は出さない。
fn asked() -> Option<String> {
    copy_arg().map(|which| format!("copy:{which}")).or_else(|| has_arg(snipkey::SNIP_ARG).then(|| snipkey::REQUEST.to_string()))
}

/// もう開いている窓に頼む（頼み事が無ければ「前に出て」。常駐で起こされた 2 つ目は何も頼まない）。
fn ask_running(root: &Path) {
    log("START ほかの窓が開いているので、頼んで閉じます");
    let request = asked().unwrap_or_else(|| if has_arg(autostart::TRAY_ARG) { "tray".into() } else { String::new() });
    winctl::let_front();
    single::wake(root, &request);
}

/// exe を、この exe が終わるのを待つ印つきで起こす。
fn spawn_waiting(exe: &Path) -> Result<(), String> {
    spawn_next(exe, pass_args(has_arg(autostart::TRAY_ARG)))
}

fn spawn_next(exe: &Path, pass: Vec<String>) -> Result<(), String> {
    let mut args = vec!["--wait-pid".to_string(), std::process::id().to_string()];
    args.extend(pass);
    std::process::Command::new(exe)
        .args(&args)
        .current_dir(exe.parent().unwrap_or(Path::new(".")))
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("{} を開けません: {e}", exe.display()))
}

/// 写す仕事を 1 台で同時に 1 つだけにする（初めての PC でダブルクリックを 2 回しても、写しがぶつからない）。
struct InstallLock(PathBuf);

impl InstallLock {
    fn take(p: &Paths) -> Option<InstallLock> {
        let file = p.work().join("install.lock");
        let _ = std::fs::create_dir_all(p.work());
        for _ in 0..600 {
            if std::fs::OpenOptions::new().write(true).create_new(true).open(&file).is_ok() {
                return Some(InstallLock(file));
            }
            // 2 分より古い錠は、止まった前の物
            let stale = std::fs::metadata(&file)
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.elapsed().ok())
                .is_some_and(|e| e > Duration::from_secs(120));
            if stale {
                let _ = std::fs::remove_file(&file);
                continue;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        None
    }
}

impl Drop for InstallLock {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// 起動のはじめ（窓を作る前）。配る入口・共有の exe ならこの PC へ写して入口を開き、入口なら版ごとの写しへ渡す。
/// 渡したら true（この exe は終わる）。写せなければ理由を notes に足して、このまま動く。
fn hand_off(p: &Paths, me: &Path, notes: &mut Vec<String>) -> bool {
    let b = brand();
    // 配る入口（置き場のアプリのフォルダの exe）: 配る版を取り込んでこの PC に据える
    if let Some(folder) = distribute::entry_folder(me, &b.app_id) {
        let _lock = InstallLock::take(p);
        return match distribute::install_from_entry(p, &folder, &b.app_id, &|t| log(&format!("INSTALL {t}"))) {
            Ok(v) => {
                log(&format!("INSTALL 配る入口（{}）から版 {v} をこの PC へ据えました", folder.display()));
                spawn_waiting(&p.app().join(&b.exe)).map_err(|e| notes.push(e)).is_ok()
            }
            Err(e) => {
                log(&format!("INSTALL 配る入口から取り込めないので、入口のまま開きます: {e}"));
                notes.push(format!("この PC へ写せませんでした（入口のまま開いています）: {e}"));
                false
            }
        };
    }
    match update::plan(p, me, &b.exe, &b.app_id, false) {
        update::Step::Stay => false,
        update::Step::Handoff => match update::copy_for_run(p, me) {
            // 同じ版がもう動いている: 写しを開くまでもなく、ここで頼む（開くと、前の窓が終わるのを待つ間だけ遅れる）
            Ok(copy) if single::busy(&p.root) && proc::running(&b.exe).iter().any(|(_, exe)| same_place(exe, &copy)) => {
                ask_running(&p.root);
                true
            }
            Ok(copy) => spawn_waiting(&copy).map_err(|e| log(&format!("START 写しを開けないので、入口のまま開きます: {e}"))).is_ok(),
            Err(e) => {
                log(&format!("START 版ごとの写しを作れないので、入口のまま開きます: {e}"));
                false
            }
        },
        update::Step::Localize(dist) => {
            let _lock = InstallLock::take(p);
            let version = update::validate_dist(&dist, &b.exe, &b.app_id, None).unwrap_or_default();
            if update::should_localize(p, &version) {
                if let Err(e) = update::localize(p, &dist, &b.exe, &b.app_id) {
                    log(&format!("INSTALL この PC へ写せないので、共有のまま開きます: {e}"));
                    notes.push(format!("この PC へ写せませんでした（共有のまま開いています）: {e}"));
                    return false;
                }
                log(&format!("INSTALL {} からこの PC へ写しました（版 {version}）", dist.display()));
            }
            spawn_waiting(&p.app().join(&b.exe)).map_err(|e| notes.push(e)).is_ok()
        }
    }
}

/// 前の版の窓が常駐していれば終わらせて、この版で開く（「1 つだけ起動」の印を取る前に）。
/// 終わらせないと、新しい版を開いても前の版の窓が前に出るだけになる（update::stale_windows）。
fn supersede(p: &Paths, me: &Path) {
    for pid in update::stale_windows(p, me, std::process::id(), &proc::running(&brand().exe)) {
        let ended = proc::terminate(pid) && proc::wait_gone(pid, Duration::from_secs(5));
        log(&format!("START 前の版の窓（pid {pid}）{}", if ended { "を終わらせ、この版で開きます" } else { "を終わらせられません" }));
    }
}

/// 少し待ってから終わる（答えが画面へ届いてから）。
fn exit_soon(ctx: &Arc<Ctx>, code: i32, why: &str) {
    let (ctx, why) = (ctx.clone(), why.to_string());
    std::thread::spawn(move || {
        std::thread::sleep(QUIT_DELAY);
        fleet::Fleet::leave(&ctx);
        single::release();
        log(&format!("EXIT {why}"));
        std::process::exit(code);
    });
}

/// 入口（この PC の app の exe）で開き直して、この窓を閉じる。入口はこの窓が終わるのを待ってから、版ごとの写しへ渡す。
/// 窓を隠していたなら、次も隠したまま開く。
pub fn relaunch(ctx: &Arc<Ctx>) -> Result<(), String> {
    if !ctx.installed {
        return Err("この PC へ写したアプリで開いていないので、開き直せません".into());
    }
    // 頼み事（コピー・撮影）は、画面が出る前に開き直すときだけ次へ渡す
    let asked = ctx.pending.lock().unwrap().is_some();
    let hidden = ctx.hidden.load(Ordering::SeqCst);
    let pass =
        if asked { pass_args(has_arg(autostart::TRAY_ARG)) } else { hidden.then(|| autostart::TRAY_ARG.to_string()).into_iter().collect() };
    spawn_next(&ctx.paths.app().join(&brand().exe), pass)?;
    exit_soon(ctx, 0, "開き直す（入口へ渡した）");
    Ok(())
}

/// 起動の最初（窓を出す前）: 入れ替えた版の見張り・取り込み済みの版へ入れ替え・置き場を確かめる。開き直すなら true（この exe は終わる）。
fn start(ctx: &Arc<Ctx>) -> bool {
    let p = &ctx.paths;
    if !ctx.installed {
        return false;
    }
    if let update::Guard::Reverted(a) = update::guard_applied(p) {
        log(&format!("UPDATE 版 {} の画面が出ないので、前の版 {} に戻して開き直します", a.from, a.to));
        if relaunch(ctx).is_ok() {
            return true;
        }
    }
    // 通しの確かめ（cargo tools verify）だけ: 名乗りに selftest_broken がある版は、画面を出す前に終わる（起動できない版の真似）
    if ctx.selftest.is_some() && update::manifest(&p.app()).is_some_and(|m| m["selftest_broken"] == true) {
        log("SELFTEST 起動できない版の真似として終わります");
        std::process::exit(3);
    }
    let source = update::remembered_source(p).unwrap_or_default();
    match update::launch_check(p, &source, &brand().app_id, &ctx.version, LAUNCH_CHECK_WAIT, &|t| log(&format!("UPDATE {t}"))) {
        update::Launch::Staged(v) => log(&format!("UPDATE 起動の最初に版 {v} を取り込みました")),
        update::Launch::Nothing(why) => log(&format!("UPDATE 起動の最初の確かめ: {why}")),
        update::Launch::Slow => log("UPDATE 起動の最初の確かめ: 置き場に届かないので、裏で確かめます"),
        update::Launch::Failed(e) => {
            log(&format!("UPDATE {e}"));
            ctx.notes.lock().unwrap().push(format!("{e}（使っている間に、もう一度試します）"));
        }
    }
    match update::apply_staged(p) {
        Ok(Some(a)) => {
            log(&format!("UPDATE {} → {} に入れ替えました。開き直します", a.from, a.to));
            if relaunch(ctx).is_ok() {
                return true;
            }
        }
        Ok(None) => {}
        Err(e) => {
            log(&format!("UPDATE 入れ替えられません: {e}"));
            ctx.notes.lock().unwrap().push(format!("新しい版に入れ替えられませんでした（次に開いたときにもう一度試します）: {e}"));
        }
    }
    settle(ctx);
    false
}

/// この PC のアプリで動いているときの片付け: ショートカットを直す・古い写しを消す・前の形の常駐を移す・常駐の指す先を直す。
fn settle(ctx: &Arc<Ctx>) {
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let p = &ctx.paths;
        for f in install::maintain(p, &lnk::places(), &lnk::pinned(), &lnk::OsLinks, &ctx.names()) {
            log(&format!("SHORTCUT {f}"));
        }
        update::cleanup_copies(p, &ctx.me);
        let name = &brand().name;
        // 前の形（Flask 版）がスタートアップに置いた .vbs を外し、exe の常駐に置き換える
        for vbs in locate::legacy_startups().into_iter().filter(|f| f.is_file()) {
            match std::fs::remove_file(&vbs).map_err(|e| e.to_string()).and_then(|_| autostart::set(name, true, &ctx.entry_exe())) {
                Ok(()) => log(&format!("AUTOSTART 前の形の {} を外し、exe の常駐に置き換えました", vbs.display())),
                Err(e) => log(&format!("AUTOSTART 前の形の常駐を移せません: {e}")),
            }
        }
        // 常駐が前の場所（共有の exe など）を指していれば、この PC の入口に直す
        if autostart::registered(name).is_some_and(|c| !autostart::points_to(&c, &ctx.entry_exe())) {
            let _ = autostart::set(name, true, &ctx.entry_exe());
            log("AUTOSTART 常駐の指す先をこの PC の入口に直しました");
        }
        match snipkey::repair(&ctx.snip_entry()) {
            Ok(true) => log("SNIPKEY 登録の指す先をこの PC の入口に直しました"),
            Ok(false) => {}
            Err(e) => log(&format!("SNIPKEY {e}")),
        }
    });
}

/// 窓の見回り: 裏の糸・通知領域・2 つ目の窓からの頼みを、窓の糸で受ける。
async fn watch(win: gpui::AnyWindowHandle, ctx: Arc<Ctx>, rx: Receiver<Cmd>, cx: &mut AsyncApp) {
    let tray = tray::Tray::create(&ctx);
    let mut told = false;
    let mut opened = false;
    loop {
        cx.background_executor().timer(TICK).await;
        let mut cmds: Vec<Cmd> = rx.try_iter().collect();
        if let Some(req) = single::woken() {
            cmds.extend(request_cmd(&req));
        }
        if let Some(t) = &tray {
            cmds.extend(t.events());
        }
        let quit = cx.update(|cx| {
            if !opened {
                // 画面が出た（確かめの合図）: 入れ替えた直後の版を「起動できた」とする。頼み事つきで起こされていれば、それをする
                opened = true;
                if ctx.installed {
                    update::confirm(&ctx.paths);
                }
                if let Some(req) = ctx.pending.lock().unwrap().take() {
                    cmds.extend(request_cmd(&req));
                }
                if ctx.selftest.is_some() {
                    selftest::start(ctx.clone(), cx);
                }
            }
            let mut quit = false;
            for c in cmds {
                match c {
                    Cmd::Show => {
                        ctx.hidden.store(false, Ordering::SeqCst);
                        let _ = cx.update_window(win, |_, window, cx| {
                            winctl::show(window);
                            on_main(cx, |me, cx| me.on_shown(window, cx));
                        });
                    }
                    Cmd::Hide => {
                        ctx.hidden.store(true, Ordering::SeqCst);
                        let _ = cx.update_window(win, |_, window, _| winctl::hide(window));
                        if !told {
                            told = true;
                            toast::show(cx, "通知領域（右下の ^ の中）で動いています。終了は右クリックから");
                        }
                    }
                    Cmd::Away => {
                        let _ = cx.update_window(win, |_, window, _| winctl::hide(window));
                    }
                    Cmd::Grabbed { take, inside, screens } => snap::grabbed(win, take, inside, screens, cx),
                    Cmd::Toast(t) => toast::show(cx, &t),
                    Cmd::Quit => {
                        log("EXIT 終了");
                        quit = true;
                    }
                    Cmd::Snip => {
                        std::thread::spawn(|| snap::grab_now(Take::Region));
                    }
                    // 使用を止められている間は、窓を出して理由を見せる
                    Cmd::Copy(_) if fleet::banned() => send(Cmd::Show),
                    Cmd::Copy(which) => {
                        on_main(cx, |me, cx| me.copy_for(&which, cx));
                    }
                    Cmd::Update(st) => {
                        on_main(cx, |me, cx| me.set_update(st, cx));
                        if let Some(t) = &tray {
                            t.refresh(&ctx);
                        }
                    }
                    Cmd::Me => {
                        ctx.apply_hotkeys(false);
                        let me = ctx.fleet.status();
                        on_main(cx, |v, cx| v.set_me(me, cx));
                        if let Some(t) = &tray {
                            t.refresh(&ctx);
                        }
                    }
                    Cmd::Restart => {
                        // 撮っている途中なら、次の見回りに回す
                        if !snap::busy() {
                            let saved = on_main(cx, |me, cx| me.save_unsaved(cx)).unwrap_or(Ok(()));
                            if let Err(e) = saved.and_then(|()| relaunch(&ctx)) {
                                log(&format!("UPDATE 開き直せませんでした: {e}"));
                                toast::show(cx, &e);
                            }
                        }
                    }
                    Cmd::Refresh => {
                        if let Some(t) = &tray {
                            t.refresh(&ctx);
                        }
                        let st = ps_ui::api::api(cx).0.load();
                        on_main(cx, |me, cx| me.refresh(st, cx));
                    }
                }
            }
            quit
        });
        if quit {
            fleet::Fleet::leave(&ctx);
            single::release();
            if (ctx.installed || ctx.dev) && ctx.selftest.is_none() {
                if let Err(e) = shellmenu::remove(&brand().name) {
                    log(&format!("MENU {e}"));
                }
            }
            cx.update(|cx| cx.quit());
            break;
        }
    }
}

/// 2 つ目の窓の頼み事 → 窓の糸への頼み。
fn request_cmd(req: &str) -> Vec<Cmd> {
    match req {
        "tray" => vec![],
        "" => vec![Cmd::Show],
        snipkey::REQUEST => vec![Cmd::Snip],
        r => match r.strip_prefix("copy:") {
            Some(which) => vec![Cmd::Copy(which.to_string())],
            None => vec![Cmd::Show],
        },
    }
}

fn main() {
    let me = std::env::current_exe().unwrap_or_default();
    let paths = Paths::new(&locate::local_root());
    if let Some(pid) = arg_u32("--wait-pid") {
        proc::wait_gone(pid, Duration::from_secs(30));
    }
    let dev = dev_mode(&me);
    let mut notes = vec![];
    if !dev && hand_off(&paths, &me, &mut notes) {
        return;
    }
    let b = brand();
    let installed = update::running_installed(&paths, &me, &b.exe);
    // 動いている版: この PC のアプリなら名乗り（app\app.json）、ほかはこの exe の版
    let current =
        if installed { update::dist_version(&paths.app()).unwrap_or_else(|| version().to_string()) } else { version().to_string() };
    if installed {
        supersede(&paths, &me);
    }
    // 1 つだけ起動: 前の窓から渡されて開いた（更新・開き直し・この PC へ写した後）なら、前の窓が終わりきるまで少し待って握る
    let root = locate::local_root();
    let handed = arg_u32("--wait-pid").is_some();
    match single::acquire_within(&root, if handed { HANDED_PATIENCE } else { Duration::ZERO }) {
        Ok(Some(i)) => single::hold(i),
        Ok(None) => {
            ask_running(&root);
            return;
        }
        Err(e) => log(&format!("START 1 つだけ起動の印を握れません（そのまま開きます）: {e}")),
    }
    let store = Store::new(&paths.state(), &locate::default_output());
    if let Some(from) = store.import_legacy(&locate::legacy_states()) {
        log(&format!("START 前の形の設定と登録した印を引き継ぎました（{}）", from.display()));
    }
    log(&format!(
        "START 版 {current}・{}・exe {}",
        if installed {
            "この PC のアプリ"
        } else if dev {
            "開発"
        } else {
            "写していない形"
        },
        me.display()
    ));
    let selftest = std::env::var_os("PONSTAMP_SELFTEST").map(PathBuf::from);
    let updater = Updater::new(paths.clone(), installed, current.clone());
    let tray_only = (has_arg(autostart::TRAY_ARG) || asked().is_some()) && selftest.is_none();
    let ctx = Arc::new(Ctx {
        fleet: fleet::Fleet::new(&updater),
        hidden: AtomicBool::new(tray_only),
        updater,
        paths,
        store,
        me,
        installed,
        dev,
        tray_only,
        version: current,
        notes: Mutex::new(notes),
        selftest,
        hotkey_problems: Mutex::new(json!({})),
        pending: Mutex::new(asked()),
    });
    if start(&ctx) {
        return;
    }
    let (tx, rx) = std::sync::mpsc::channel();
    let _ = CMD.set(Mutex::new(tx));
    // 更新の状態が変わったら、画面へ知らせ、通知領域のメニューを作り直す
    ctx.updater.listen(|st| send(Cmd::Update(st.clone())));
    ctx.sync_shell_menu();
    ctx.apply_hotkeys(false);
    if ctx.selftest.is_some() {
        selftest::arm(ctx.clone());
    }
    let (src, dst) = (ctx.clone(), ctx.clone());
    let moved = move |to: &Path| match dst.set_source(to) {
        Ok(()) => {
            log(&format!("UPDATE 更新の置き場が {} に変わりました", to.display()));
            send(Cmd::Refresh);
            true
        }
        Err(e) => {
            log(&format!("UPDATE 新しい置き場を設定に書けません: {e}"));
            false
        }
    };
    ctx.updater.run(move || src.source(), moved, log);
    fleet::Fleet::run(&ctx);

    let rx = Mutex::new(Some(rx));
    gpui_platform::application().with_assets(ps_ui::Assets).run(move |cx: &mut App| {
        ps_ui::init(cx);
        ps_ui::connect(cx, Arc::new(backend::Real::new(ctx.clone())));
        let b = brand();
        let bounds = Bounds::centered(None, size(px(1180.), px(800.)), cx);
        let opts = WindowOptions {
            titlebar: Some(TitlebarOptions { title: Some(format!("{} — {}", b.name, b.subtitle).into()), ..Default::default() }),
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(size(px(MIN_VIEW.0), px(MIN_VIEW.1))),
            app_id: Some(b.app_id.clone()),
            show: !ctx.tray_only,
            ..Default::default()
        };
        let opened = cx.open_window(opts, |window, cx| {
            // 窓の ×: 閉じずに隠す（通知領域に常駐を続ける）
            window.on_window_should_close(cx, |_, _| {
                send(Cmd::Hide);
                false
            });
            ps_ui::main_view(window, cx)
        });
        if !ctx.tray_only {
            cx.activate(true);
        }
        let rx = rx.lock().unwrap().take().expect("受け口は 1 度だけ");
        let ctx2 = ctx.clone();
        cx.spawn(async move |cx| match opened.await {
            Ok(win) => watch(win.into(), ctx2, rx, cx).await,
            Err(e) => {
                log(&format!("FAIL 窓を作れません: {e}"));
                selftest::finish(&ctx2, json!({"ok": false, "error": format!("窓を作れません: {e}")}));
                cx.update(|cx| cx.quit());
            }
        })
        .detach();
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_work_tree_is_dev() {
        assert!(dev_mode(Path::new(env!("CARGO_MANIFEST_DIR")).join("target").join("debug").join("PonStamp").as_path()));
        assert!(!dev_mode(Path::new("/home/u/.local/share/PonStamp/app/PonStamp")));
    }

    #[test]
    fn requests_from_a_second_window_become_commands() {
        assert!(matches!(request_cmd("").as_slice(), [Cmd::Show]));
        assert!(request_cmd("tray").is_empty());
        assert!(matches!(request_cmd(snipkey::REQUEST).as_slice(), [Cmd::Snip]));
        assert!(matches!(request_cmd("copy:2").as_slice(), [Cmd::Copy(w)] if w == "2"));
        assert!(matches!(request_cmd("copy:last").as_slice(), [Cmd::Copy(w)] if w == "last"));
    }
}
