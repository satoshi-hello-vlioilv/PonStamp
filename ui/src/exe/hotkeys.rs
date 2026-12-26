//! どのアプリを使っていても効くショートカットキー（Windows の RegisterHotKey）。
//!
//! 専用の糸が届け出て、押された知らせを待つ。押されたら**その場で画面を写し**、写した物を窓の糸へ渡す
//! （窓の見回りを待つと、開いていたメニューや知らせが消えてしまう）。ほかの OS では何もしない（届け出は成功とみなす）。

use ps_core::hotkey::{Hotkey, ACTIONS};
use ps_ui::api::Take;
use serde_json::{Map, Value};

/// 設定の中身から届け出る（前の届け出は外す）。→ 使えなかった物（設定のキー → 理由）。pause なら外すだけ。
pub fn apply(st: &Value, pause: bool) -> Value {
    let keys: Vec<(Take, Hotkey)> =
        Take::ALL.into_iter().filter(|_| !pause).filter_map(|t| Some((t, Hotkey::parse(st[t.action().key].as_str()?).ok()?))).collect();
    let taken = imp::register(keys);
    let problems = taken.into_iter().map(|t| {
        let key = ACTIONS[t as usize].key;
        let said = format!("{} はほかのアプリが使っているので効きません。別のキーにしてください", st[key].as_str().unwrap_or(""));
        (key.to_string(), Value::String(said))
    });
    Value::Object(problems.collect::<Map<_, _>>())
}

#[cfg(windows)]
mod imp {
    use super::*;
    use std::sync::mpsc::{channel, Sender};
    use std::sync::{Mutex, OnceLock};
    use std::time::Duration;
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::System::Threading::GetCurrentThreadId;
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN,
    };
    use windows::Win32::UI::WindowsAndMessaging::{GetMessageW, PeekMessageW, PostThreadMessageW, MSG, PM_NOREMOVE, WM_APP, WM_HOTKEY};

    type Job = (Vec<(Take, Hotkey)>, Sender<Vec<Take>>);
    struct Desk {
        thread: u32,
        jobs: Mutex<Vec<Job>>,
    }
    static DESK: OnceLock<Desk> = OnceLock::new();

    fn mods(h: &Hotkey) -> HOT_KEY_MODIFIERS {
        [(h.ctrl, MOD_CONTROL), (h.alt, MOD_ALT), (h.shift, MOD_SHIFT), (h.win, MOD_WIN)]
            .into_iter()
            .filter(|(on, _)| *on)
            .fold(MOD_NOREPEAT, |m, (_, k)| m | k)
    }

    /// 糸の中身: 頼みが来たら届け出直し、押されたら写す。
    fn serve(ready: Sender<u32>) {
        let mut msg = MSG::default();
        unsafe {
            // 知らせの受け口を作ってから、糸の番号を渡す（先に渡すと、最初の頼みが届かない）
            let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);
            let _ = ready.send(GetCurrentThreadId());
        }
        let mut on: Vec<Take> = vec![];
        while unsafe { GetMessageW(&mut msg, None, 0, 0) }.0 > 0 {
            match msg.message {
                WM_APP => {
                    let jobs = DESK.get().map(|d| std::mem::take(&mut *d.jobs.lock().unwrap_or_else(|e| e.into_inner())));
                    for (keys, answer) in jobs.unwrap_or_default() {
                        for t in on.drain(..) {
                            let _ = unsafe { UnregisterHotKey(None, t as i32 + 1) };
                        }
                        let mut taken = vec![];
                        for (t, h) in keys {
                            match unsafe { RegisterHotKey(None, t as i32 + 1, mods(&h), h.vk()) } {
                                Ok(()) => on.push(t),
                                Err(_) => taken.push(t),
                            }
                        }
                        let _ = answer.send(taken);
                    }
                }
                WM_HOTKEY => {
                    if let Some(t) = Take::ALL.into_iter().find(|t| *t as usize + 1 == msg.wParam.0) {
                        crate::snap::grab_now(t);
                    }
                }
                _ => {}
            }
        }
    }

    pub fn register(keys: Vec<(Take, Hotkey)>) -> Vec<Take> {
        let desk = DESK.get_or_init(|| {
            let (tx, rx) = channel();
            std::thread::spawn(move || serve(tx));
            Desk { thread: rx.recv().unwrap_or(0), jobs: Mutex::default() }
        });
        let (tx, rx) = channel();
        desk.jobs.lock().unwrap_or_else(|e| e.into_inner()).push((keys, tx));
        let _ = unsafe { PostThreadMessageW(desk.thread, WM_APP, WPARAM(0), LPARAM(0)) };
        rx.recv_timeout(Duration::from_secs(5)).unwrap_or_default()
    }
}

#[cfg(not(windows))]
mod imp {
    use super::*;

    pub fn register(_keys: Vec<(Take, Hotkey)>) -> Vec<Take> {
        vec![]
    }
}
