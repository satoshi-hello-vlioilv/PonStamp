//! 自己診断（PONSTAMP_SELFTEST=<結果のファイル> で起こしたときだけ、窓が開いたあとに流す）。
//!
//! 本物の窓（Windows は Win32・Linux は X）で、画面と窓の命令が通しで動くかを確かめ、結果を書いて終わる。
//! 保存・コピーは、画面が使うのと同じ口（`Backend`）と本物のボタンを通す（口を飛ばして中身を直に呼ぶと、口の不具合〈値を落とす〉を見逃す。
//! 1.1.0 で、コピー・保存が「解像度の値が違います」で止まったのを見逃した）。
//! 保存した PNG の解像度は、書き終えたあとにここで読んで確かめる。結果の形
//! （`cargo tools selftest`・`verify` が読む）: { ok, results: [{name, ok, info}], saved: […], shell: {…} }

use crate::{locate::log, winctl, Ctx};
use gpui::{App, AsyncApp};
use ps_core::install;
use ps_core::stamp::{export_png, Kind, Settings};
use ps_ui::admin::Tab;
use ps_ui::api::{Folder, Take};
use ps_ui::card::CardAct;
use ps_ui::on_main;
use serde_json::{json, Value};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

const LIMIT: Duration = Duration::from_secs(150);

/// 画面で起きた止まり（panic）の記録（「画面のエラーが無い」の確かめ）。
static PANICS: Mutex<Vec<String>> = Mutex::new(Vec::new());
static DONE: OnceLock<()> = OnceLock::new();

/// 時間切れの見張りと、止まりの記録を仕掛ける（窓を作る前に）。
pub fn arm(ctx: Arc<Ctx>) {
    let prev = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        PANICS.lock().unwrap_or_else(|e| e.into_inner()).push(info.to_string());
        prev(info);
    }));
    std::thread::spawn(move || {
        std::thread::sleep(LIMIT);
        finish(&ctx, json!({"ok": false, "error": format!("{} 秒で終わりませんでした", LIMIT.as_secs())}));
    });
}

struct Run {
    results: Vec<Value>,
    saved: Vec<Value>,
}

impl Run {
    fn check(&mut self, name: &str, ok: bool, info: impl std::fmt::Display) {
        self.results.push(json!({"name": name, "ok": ok, "info": info.to_string()}));
    }
}

/// そうなるまで待つ（5 秒まで）。→ なったか
async fn wait_for(cx: &mut AsyncApp, ok: impl Fn() -> bool) -> bool {
    for _ in 0..50 {
        if ok() {
            return true;
        }
        cx.background_executor().timer(Duration::from_millis(100)).await;
    }
    ok()
}

/// 札が出るのを待って（5 秒まで）、ボタンを押す。札の窓は保存と別の流れで開くので、ファイルのほうが先にできることがある。→ 押せたか
async fn press_card(cx: &mut AsyncApp, act: CardAct) -> bool {
    for _ in 0..50 {
        if cx.update(|cx| crate::snap::press_card(act, cx)) {
            return true;
        }
        cx.background_executor().timer(Duration::from_millis(100)).await;
    }
    false
}

/// 望みの知らせが出るまで待つ（5 秒まで。出なければ、そのとき出ている知らせ）。→ (知らせの字, 失敗の知らせか)
async fn wait_toast(cx: &mut AsyncApp, want: fn(&str) -> bool) -> (String, bool) {
    let mut toast = None;
    for _ in 0..50 {
        cx.background_executor().timer(Duration::from_millis(100)).await;
        toast = cx.update(|cx| on_main(cx, |me, _| me.toast_text())).flatten();
        if toast.as_ref().is_some_and(|(t, _)| want(t)) {
            break;
        }
    }
    toast.unwrap_or_default()
}

/// 撮った画像が n 枚になるまで待つ（5 秒まで）。→ いまの枚数
async fn wait_shots(cx: &mut AsyncApp, n: usize) -> usize {
    let mut shots = 0;
    for _ in 0..50 {
        cx.background_executor().timer(Duration::from_millis(100)).await;
        shots = cx.update(|cx| on_main(cx, |me, cx| me.shot_count(cx))).unwrap_or(0);
        if shots >= n {
            break;
        }
    }
    shots
}

/// 画面が出たあとに診断を始める（窓の糸で、確かめの合間に画面を動かす）。
pub fn start(ctx: Arc<Ctx>, cx: &mut App) {
    cx.spawn(async move |cx| {
        let mut run = Run { results: vec![], saved: vec![] };
        // 1. 画面が描けた（プレビューに色が付く）
        let mut ready = false;
        for _ in 0..100 {
            ready = cx.update(|cx| on_main(cx, |me, _| me.has_preview())).unwrap_or(false);
            if ready {
                break;
            }
            cx.background_executor().timer(Duration::from_millis(100)).await;
        }
        run.check("プレビューが描ける", ready, if ready { "描けた" } else { "出ない" });
        let backend = cx.update(|cx| ps_ui::api::api(cx).0);
        let base = cx.update(|cx| on_main(cx, |me, _| me.current_settings().clone())).unwrap_or_default();
        // 2. 印の種類ごとに書き出し、窓に保存させる（解像度つき）
        for kind in Kind::ALL {
            let s = Settings { kind, dpi: 600, ..base.clone() };
            let want = (s.size() / 25.4 * 600.0).round() as u32;
            let px = s.export_px();
            run.check(
                &format!("{} の画素の数が mm と dpi に合う", kind.key()),
                px == want,
                format!("{px}px（{}mm・600dpi なら {want}px）", s.size()),
            );
            let b = backend.clone();
            let name = format!("selftest_{}", kind.key());
            let r = cx
                .background_executor()
                .spawn(async move {
                    let png = export_png(&s)?;
                    b.save_png(png, Some(&name), 600, Folder::Stamp)
                })
                .await;
            match r {
                Ok(path) => run.saved.push(json!({"type": kind.key(), "path": path, "dpi": 600})),
                Err(e) => run.check(&format!("{} を保存できる", kind.key()), false, e),
            }
        }
        // 3. クリップボード（Windows は窓が置く。ほかの OS は画面が置くので native=false）
        let one = Settings { kind: Kind::Mitome, dpi: 300, ..base.clone() };
        let b = backend.clone();
        let c = cx.background_executor().spawn(async move { b.copy_png(export_png(&one)?, 300) }).await;
        run.check("クリップボードへ置ける", matches!(c, Ok(n) if n.is_some() == cfg!(windows)), format!("{c:?}"));
        // 3b. 本物の「コピー」: 押すと知らせが「コピーしました」になる（失敗の知らせが出ない）
        cx.update(|cx| on_main(cx, |me, cx| me.copy_stamp(cx)));
        let (text, err) = wait_toast(cx, |_| true).await;
        run.check("コピーのボタンで、コピーできる", text.starts_with("コピーしました") && !err, text);
        // 3c. 通知領域・右クリックのメニューからのコピー（窓の頼み Cmd::Copy と同じ道）
        cx.update(|cx| on_main(cx, |me, cx| me.copy_for("last", cx)));
        let (text, err) = wait_toast(cx, |t| t.contains("をコピーしました")).await;
        run.check("メニューからのコピーができる", text.contains("をコピーしました") && !err, text);
        // 3d. ものさし（印と同じ道。Windows は窓が解像度つきで置く）
        let b = backend.clone();
        let r = cx.background_executor().spawn(async move { b.copy_png(ps_core::ruler::export_png(300)?, 300) }).await;
        run.check("ものさしをコピーできる", matches!(r, Ok(n) if n.is_some() == cfg!(windows)), format!("{r:?}"));
        // 4. 登録した印を覚え、読み直せる
        let before = ctx.store.load();
        let mut list = before["presets"].as_array().cloned().unwrap_or_default();
        let old = list.clone();
        list.push(json!({"name": "自己診断", "s": {"type": "mitome", "name": "試"}}));
        let saved = backend.save_presets(Value::Array(list));
        let after = ctx.store.load();
        run.check(
            "登録した印を覚える",
            saved.is_ok() && after["presets"].as_array().is_some_and(|a| a.iter().any(|p| p["name"] == "自己診断")),
            after["presets"].as_array().map_or(0, Vec::len),
        );
        let _ = backend.save_presets(Value::Array(old));
        // 5. 画面を撮る: 写した物が真っ黒でない・ボタンと同じ道で撮ると、書き込みの画面に入り、保存できる
        let shot = cx.background_executor().spawn(async { crate::screen::grab() }).await;
        let info = match &shot {
            Ok(all) => {
                all.iter().map(|s| format!("{}×{}（{} 倍・窓 {}）", s.image.width(), s.image.height(), s.scale, s.windows.len())).collect()
            }
            Err(e) => vec![e.clone()],
        };
        let lit = shot.is_ok_and(|all| all.iter().any(|s| s.image.pixels().iter().any(|p| p.red() | p.green() | p.blue() != 0)));
        run.check("画面を写せる", lit, info.join(" / "));
        let problems = ctx.hotkey_problems.lock().unwrap().clone();
        run.check("ショートカットキーが効く", problems.as_object().is_some_and(|p| p.is_empty()), problems);
        let _ = backend.capture(Take::Full, 0);
        let shots = wait_shots(cx, 1).await;
        run.check("ボタンから撮ると、書き込みの画面に入る", shots == 1, format!("{shots} 枚"));
        // コピーの知らせを待ってから保存する（同時に進めると、後から出た知らせが前の知らせを消す）
        let (text, err) = wait_toast(cx, |t| t.contains("コピーしました。このまま")).await;
        run.check("撮るとそのままコピーされる", text.contains("コピーしました") && !err, text);
        cx.update(|cx| on_main(cx, |me, cx| me.save_shot(cx)));
        let (text, err) = wait_toast(cx, |t| t.contains("保存しました")).await;
        run.check("撮った画像を保存できる", text.contains("保存しました") && !err, text);
        // 5b. キー・メニューと同じ道: 選ぶ幕が画面をぴったり覆い、全体を選ぶと撮れて、幕が片付く
        crate::snap::begin(Take::Region, 0, false);
        let mut veils = vec![];
        for _ in 0..50 {
            cx.background_executor().timer(Duration::from_millis(100)).await;
            let now = cx.update(crate::snap::veil_sizes);
            // 開いた直後は大きさが落ち着いていないので、同じ値が 2 回続くまで見る
            if !now.is_empty() && now == veils {
                break;
            }
            veils = now;
        }
        run.check("選ぶ幕が、画面をぴったり覆う", !veils.is_empty() && veils.iter().all(|(real, want)| real == want), format!("{veils:?}"));
        cx.update(|cx| crate::snap::type_on_veil("f", cx));
        let shots = wait_shots(cx, 2).await;
        let left = cx.update(crate::snap::veil_sizes).len();
        run.check("キーから撮れて、幕が片付く", shots == 2 && left == 0, format!("{shots} 枚・残った幕 {left}"));
        // 5c. Windows のキー（Shift+Windows+S）の道: 起こされた 2 つ目の exe が頼んで終わり、この窓が選ぶ幕を出す
        let asked = Instant::now();
        let second = std::process::Command::new(&ctx.me).arg(crate::snipkey::SNIP_ARG).env_remove("PONSTAMP_SELFTEST").spawn();
        let mut veiled = false;
        while !veiled && asked.elapsed() < Duration::from_secs(20) {
            cx.background_executor().timer(Duration::from_millis(20)).await;
            veiled = !cx.update(crate::snap::veil_sizes).is_empty();
        }
        let took = asked.elapsed();
        run.check(
            "Windows のキーから呼ばれると、すぐ選ぶ幕が出る",
            second.is_ok() && veiled && took < Duration::from_secs(3),
            format!("{took:?}"),
        );
        // 押しただけでは撮らず、選んだ所で「撮る」を待つ。Enter（「撮る」と同じ）で撮れる
        cx.background_executor().timer(Duration::from_millis(500)).await;
        cx.update(crate::snap::click_on_veil);
        cx.background_executor().timer(Duration::from_millis(500)).await;
        let held = cx.update(|cx| crate::snap::held_on_veil(cx));
        let waiting = cx.update(|cx| on_main(cx, |me, cx| me.shot_count(cx))) == Some(2);
        cx.update(|cx| crate::snap::type_on_veil("enter", cx));
        let shots = wait_shots(cx, 3).await;
        run.check(
            "窓を押すと選んだまま待ち、Enter で撮れる",
            held.is_some() && waiting && shots == 3,
            format!("選んだ所 {held:?}・待つ {waiting}・{shots} 枚"),
        );
        // 5d. 並びから 1 枚を消し、元に戻す
        cx.update(|cx| on_main(cx, |me, cx| me.remove_open_shot(cx)));
        let (text, _) = wait_toast(cx, |t| t.contains("消しました")).await;
        let less = wait_shots(cx, 2).await;
        cx.update(|cx| on_main(cx, |me, cx| me.undo_last(cx)));
        let back = wait_shots(cx, 3).await;
        run.check(
            "撮った画像を 1 枚だけ消せて、元に戻せる",
            text.contains("1 枚消しました") && (less, back) == (2, 3),
            format!("{less} 枚 → {back} 枚"),
        );
        // 5e. 自動で保存: 撮るだけで決めた名前のファイルができ、札のごみ箱で捨てると一緒に消え、元に戻すとまた保存する
        let set = |cx: &mut AsyncApp, auto: bool, name: String| {
            cx.update(|cx| {
                on_main(cx, |me, cx| {
                    me.set_auto_save(auto, cx);
                    me.set_shot_name(name, cx);
                })
            })
        };
        let (was, dir) = (ctx.store.load(), ctx.folder(Folder::Capture));
        set(cx, true, "自己診断_{連番}".into());
        let kept = || ctx.store.load()["autoSave"] == "on" && ctx.store.load()["captureName"] == "自己診断_{連番}";
        let st = wait_for(cx, kept).await;
        cx.background_executor().timer(Duration::from_millis(300)).await; // 画面の控えに届くまで
                                                                          // 保存先に前からある物は数えない
        let made = || ps_core::files::png_names(&dir).iter().filter(|n| n.starts_with("自己診断_")).count();
        let first = made();
        crate::snap::begin(Take::Full, 0, false);
        let auto = wait_for(cx, || made() == first + 1).await;
        let pressed = press_card(cx, CardAct::Discard).await;
        let gone = wait_for(cx, || made() == first).await && wait_shots(cx, 3).await == 3;
        let undone = press_card(cx, CardAct::Undo).await;
        let back = wait_for(cx, || made() == first + 1).await && wait_shots(cx, 4).await == 4;
        run.check(
            "撮ると自動で保存され、札で捨てると一緒に消え、元に戻せる",
            st && auto && pressed && gone && undone && back,
            format!("設定 {st}・保存 {auto}・札 {pressed}・片付け {gone}・戻す {undone}/{back}"),
        );
        // 後始末: 確かめで作ったファイルと設定を残さない
        press_card(cx, CardAct::Discard).await;
        wait_for(cx, || made() == first).await;
        set(cx, was["autoSave"] == "on", was["captureName"].as_str().unwrap_or("").into());
        // 5f. 手前に留める: 札から留めると窓が 1 つ増え、並びから消しても残り、閉じると減る
        let windows = |cx: &mut AsyncApp| cx.update(|cx| cx.windows().len());
        crate::snap::begin(Take::Full, 0, false);
        wait_shots(cx, 4).await;
        cx.background_executor().timer(Duration::from_millis(300)).await;
        let before = windows(cx);
        let pinned = press_card(cx, CardAct::Pin).await;
        cx.background_executor().timer(Duration::from_millis(500)).await;
        let shown = cx.update(|cx| ps_ui::pin::all(cx).len());
        let resized =
            cx.update(|cx| ps_ui::pin::all(cx).first().is_some_and(|w| w.update(cx, |p, window, cx| p.step(false, window, cx)).is_ok()));
        cx.background_executor().timer(Duration::from_millis(300)).await;
        let topmost = cx
            .update(|cx| ps_ui::pin::all(cx).first().is_some_and(|w| w.update(cx, |_, window, _| winctl::on_top(window)).unwrap_or(false)));
        cx.update(|cx| {
            for w in ps_ui::pin::all(cx) {
                let _ = w.update(cx, |p, window, cx| p.act(ps_ui::pin::PinAct::Close, window, cx));
            }
        });
        cx.background_executor().timer(Duration::from_millis(300)).await;
        let left = cx.update(|cx| ps_ui::pin::all(cx).len());
        run.check(
            "撮った画像を手前に留め、大きさを変え、閉じられる",
            pinned && shown == 1 && resized && topmost && left == 0,
            format!("札 {pinned}・窓 {before}・留めた {shown}・大きさ {resized}・手前 {topmost}・閉じた後 {left}"),
        );
        // 5g. 画像の字: 読めるか、読めないなら「わけ」を言う（読み取りの言語は、入っていない PC がある。精度は examples/ocr で測る）
        let b = backend.clone();
        let text = cx
            .background_executor()
            .spawn(async move {
                let screen = ps_ui::demo::screen(1600, 1000, 1.25);
                b.read_text(&screen.cut(screen.windows[0]))
            })
            .await;
        run.check(
            "画像の字を読める（読めないなら、わけを言う）",
            match &text {
                Ok(words) => cfg!(windows) && !words.is_empty(),
                Err(e) => !e.is_empty(),
            },
            text.map_or_else(|e| e, |w| format!("{} 語", w.len())),
        );
        // 5h. 管理の画面: 3 つの面を順に描き、置き場に届くなら、画面と同じ口で中身を読める
        for tab in [Tab::Release, Tab::Fleet, Tab::Access] {
            cx.update(|cx| {
                let main = cx.windows().into_iter().next();
                main.map(|w| w.update(cx, |_, window, cx| on_main(cx, |me, cx| me.open_admin(Some(tab), window, cx))))
            });
            cx.background_executor().timer(Duration::from_millis(400)).await;
        }
        let b = backend.clone();
        let (place, read) = cx
            .background_executor()
            .spawn(async move { (b.release_view(false), [b.fleet_view(), b.access_view(), b.fleet_sessions(None, 10)]) })
            .await;
        let there = place.as_ref().is_ok_and(|v| v["reachable"] == true);
        let failed: Vec<String> = read.into_iter().filter_map(Result::err).collect();
        run.check(
            "管理の画面が、置き場の中身を読める",
            place.is_ok() && there == failed.is_empty(),
            format!("届く: {there} {}", failed.join(" / ")),
        );
        // 5i. PDF に印を押す: 元の PDF はそのまま、隣に別の名前で置かれ、もう 1 度開ける
        let b = backend.clone();
        let stamped = cx
            .background_executor()
            .spawn(async move {
                use ps_core::pdf::{sample, Paper, Put};
                let dir = std::env::temp_dir().join(format!("ponstamp-pdf-{}", std::process::id()));
                let from = dir.join("見本.pdf");
                let body = sample();
                let r = (|| -> Result<bool, String> {
                    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
                    std::fs::write(&from, &body).map_err(|e| e.to_string())?;
                    let paper = Paper::open(std::fs::read(&from).map_err(|e| e.to_string())?)?;
                    let image = Arc::new(ps_core::stamp::render(&Default::default(), 200, Default::default(), None));
                    let new = b.save_pdf(&from, paper.stamped(&[Put { page: 0, at: (100.0, 300.0), size: (60.0, 60.0), image }])?)?;
                    let (old, new) = (std::fs::read(&from).map_err(|e| e.to_string())?, std::fs::read(new).map_err(|e| e.to_string())?);
                    let differs = paper.draw(0, 1.0)? != Paper::open(new.clone())?.draw(0, 1.0)?;
                    Ok(old == body && new.starts_with(&body) && differs)
                })();
                let _ = std::fs::remove_dir_all(&dir);
                r
            })
            .await;
        run.check(
            "PDF に印を押して、別の名前で保存できる",
            stamped == Ok(true),
            stamped.map_or_else(|e| e, |ok| format!("元のまま・印が見える: {ok}")),
        );
        // 6. 画面の止まりが無い
        let panics = PANICS.lock().unwrap_or_else(|e| e.into_inner()).clone();
        run.check("画面のエラーが無い", panics.is_empty(), panics.join(" / "));
        let ok = run.results.iter().all(|r| r["ok"] == true);
        finish(&ctx, json!({"ok": ok, "results": run.results, "saved": run.saved}));
    })
    .detach();
}

/// 自己診断の結果に窓の側の確かめを足して書き、終わる（PONSTAMP_SELFTEST が無ければ何もしない）。
pub fn finish(ctx: &Arc<Ctx>, mut result: Value) {
    let Some(path) = &ctx.selftest else { return };
    if DONE.set(()).is_err() {
        return;
    }
    // 保存した PNG に解像度が入っているか（画面からは読めないので、ここで読む）
    let mut ok = result["ok"] == true;
    if let Some(saved) = result["saved"].as_array_mut() {
        for s in saved {
            let file = s["path"].as_str().unwrap_or("");
            let dpi = std::fs::read(file).ok().and_then(|b| ps_core::pngx::dpi_of(&b));
            let want = s["dpi"].as_f64().unwrap_or(0.0);
            let good = dpi.is_some_and(|d| (d - want).abs() < 0.5);
            s["fileDpi"] = json!(dpi);
            s["ok"] = json!(good);
            ok &= good;
        }
    }
    // 更新の係が確かめ終わるのを待つ（この PC のアプリのとき。通しの確かめ（cargo tools verify）が状態を読む）
    if ctx.installed {
        let end = Instant::now() + Duration::from_secs(60);
        while Instant::now() < end {
            let st = ctx.updater.status()["state"].clone();
            if !matches!(st.as_str(), Some("idle" | "checking" | "staging")) {
                break;
            }
            std::thread::sleep(Duration::from_millis(250));
        }
    }
    result["ok"] = json!(ok);
    result["shell"] = json!({
        "version": ctx.version, "installed": ctx.installed, "exe": ctx.me, "root": ctx.paths.root, "update": ctx.updater.status(),
        "notes": ctx.notes.lock().unwrap().clone(), "autostart": ctx.autostart_status(), "source": ctx.source().path,
        "install": install::status(&ctx.paths, &crate::lnk::places(), &crate::lnk::OsLinks, &ctx.names(), ctx.installed),
    });
    result["shell"]["me"] = ctx.fleet.status();
    crate::fleet::Fleet::leave(ctx);
    let _ = std::fs::write(path, serde_json::to_vec_pretty(&result).unwrap_or_default());
    log(&format!("SELFTEST ok={ok}"));
    crate::single::release();
    std::process::exit(if ok { 0 } else { 1 });
}
