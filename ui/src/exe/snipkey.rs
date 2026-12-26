//! Windows の画面キャプチャのキー（Shift+Windows+S）で PonStamp を開く（設定で入れたときだけ。初めは入れない）。
//!
//! キーの入力は見張らない（対策ソフトに疑われる作りを避ける）。Windows 11 はこのキーが押されると、`ms-screenclip:` の「既定のアプリ」を開く。
//! そこで、この PC の利用者（HKCU）に「このアプリも開ける」と登録し、どれを使うかは利用者が Windows の設定で選ぶ
//! （選んだ印は Windows が守っていて、アプリからは書けない。書こうともしない）。
//!   - 押されると、Windows が "<この PC の入口の exe>" --snip を起こす。動いている窓があれば頼み（"snip"）を渡して終わり、無ければ常駐で開いて撮る
//!   - 登録を外せば、Windows は残った物（ふつうは Snipping Tool）を開く。まれに、次に押したとき、どれで開くかを尋ねる
//!   - アドレスの中身（撮り方の指定など）は受け取らない（登録に %1 を書かない。よそから渡された字を引数にしない）

// 登録の中身は、Windows のほかでは試験だけが読む
#![cfg_attr(not(windows), allow(dead_code))]

use serde_json::{json, Value};
use std::path::Path;

/// 押されたときの引数。
pub const SNIP_ARG: &str = "--snip";
/// 窓への頼みの字（single::wake）。
pub const REQUEST: &str = "snip";

/// 登録する中身（登録の名前・起動の文・説明）。
pub struct Entry<'a> {
    pub app: &'a str,
    pub about: &'a str,
    pub exe: &'a Path,
    pub icon: &'a Path,
}

impl Entry<'_> {
    fn command(&self) -> String {
        format!("\"{}\" {SNIP_ARG}", self.exe.display())
    }

    /// 書く物: (キーの場所, [(値の名前, 値)])。
    fn keys(&self) -> Vec<(String, Vec<(&'static str, String)>)> {
        let (id, icon) = (prog_id(self.app), format!("\"{}\",0", self.icon.display()));
        let (class, caps) = (class_key(self.app), caps_key(self.app));
        vec![
            (class.clone(), vec![("", format!("URL:画面キャプチャ（{}）", self.app)), ("URL Protocol", String::new())]),
            (format!(r"{class}\DefaultIcon"), vec![("", icon.clone())]),
            (format!(r"{class}\shell\open\command"), vec![("", self.command())]),
            (
                caps.clone(),
                vec![("ApplicationName", self.app.into()), ("ApplicationDescription", self.about.into()), ("ApplicationIcon", icon)],
            ),
            (format!(r"{caps}\URLAssociations"), vec![(PROTOCOL, id)]),
        ]
    }
}

const PROTOCOL: &str = "ms-screenclip";
/// 「既定のアプリ」に並ぶアプリの一覧（値の名前 = アプリ名・中身 = Capabilities の場所）。
const APPS: &str = r"Software\RegisteredApplications";

fn prog_id(app: &str) -> String {
    format!("{app}.screenclip")
}

fn class_key(app: &str) -> String {
    format!(r"Software\Classes\{}", prog_id(app))
}

fn caps_key(app: &str) -> String {
    format!(r"Software\{app}\Capabilities")
}

/// 様子: can（この OS で使えるか）・on（登録したか）・chosen（Windows がこのアプリを開くか）。
pub fn status(app: &str) -> Value {
    let on = imp::command(app).is_some();
    json!({"can": cfg!(windows), "on": on, "chosen": on && imp::chosen().is_some_and(|id| id.eq_ignore_ascii_case(&prog_id(app)))})
}

/// 登録する（何度でもよい）。
pub fn add(e: &Entry) -> Result<(), String> {
    imp::add(e)
}

/// 登録を外す（無くてもよい）。
pub fn remove(app: &str) -> Result<(), String> {
    imp::remove(app)
}

/// 登録があり、指す先が違えば直す。→ 直したか
pub fn repair(e: &Entry) -> Result<bool, String> {
    match imp::command(e.app) {
        Some(now) if now != e.command() => imp::add(e).map(|()| true),
        _ => Ok(false),
    }
}

/// Windows の設定の「既定のアプリ」の、このアプリの所を開く。
pub fn choose(app: &str) -> Result<(), String> {
    imp::open(&format!("ms-settings:defaultapps?registeredAppUser={app}"))
}

#[cfg(windows)]
mod imp {
    use super::*;
    use crate::reg;
    use windows::core::{w, HSTRING};
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED,
    };
    use windows::Win32::UI::Shell::{
        ApplicationAssociationRegistration, IApplicationAssociationRegistration, SHChangeNotify, ShellExecuteW, AL_EFFECTIVE,
        AT_URLPROTOCOL, SHCNE_ASSOCCHANGED, SHCNF_IDLIST,
    };
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    /// 登録してある起動の文。
    pub fn command(app: &str) -> Option<String> {
        reg::read(&format!(r"{}\shell\open\command", class_key(app)), "")
    }

    /// 開き方が変わったと Windows に知らせる。
    fn told() {
        unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
    }

    pub fn add(e: &Entry) -> Result<(), String> {
        for (path, values) in e.keys() {
            let values: Vec<(&str, &str)> = values.iter().map(|(n, v)| (*n, v.as_str())).collect();
            reg::put(&path, &values)?;
        }
        reg::put(APPS, &[(e.app, &caps_key(e.app))])?;
        told();
        Ok(())
    }

    pub fn remove(app: &str) -> Result<(), String> {
        reg::remove(APPS, app)?;
        reg::remove_tree(&caps_key(app))?;
        reg::remove_tree(&class_key(app))?;
        told();
        Ok(())
    }

    /// いま Windows が開く物（登録の名前）。
    pub fn chosen() -> Option<String> {
        unsafe {
            let init = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let ask =
                CoCreateInstance::<_, IApplicationAssociationRegistration>(&ApplicationAssociationRegistration, None, CLSCTX_INPROC_SERVER)
                    .and_then(|r| r.QueryCurrentDefault(&HSTRING::from(PROTOCOL), AT_URLPROTOCOL, AL_EFFECTIVE));
            let id = ask.ok().and_then(|p| {
                let s = p.to_string().ok();
                CoTaskMemFree(Some(p.0 as _));
                s
            });
            if init.is_ok() {
                CoUninitialize();
            }
            id
        }
    }

    pub fn open(uri: &str) -> Result<(), String> {
        let r = unsafe { ShellExecuteW(None, w!("open"), &HSTRING::from(uri), None, None, SW_SHOWNORMAL) };
        // 32 より大きければ開けた（ShellExecute の決まり）
        if r.0 as isize > 32 {
            return Ok(());
        }
        Err("Windows の設定を開けません。スタート →「設定」→「アプリ」→「既定のアプリ」から選んでください".into())
    }
}

#[cfg(not(windows))]
mod imp {
    use super::*;

    const ONLY: &str = "Shift+Windows+S は Windows だけで使えます";

    pub fn command(_app: &str) -> Option<String> {
        None
    }
    pub fn add(_e: &Entry) -> Result<(), String> {
        Err(ONLY.into())
    }
    pub fn remove(_app: &str) -> Result<(), String> {
        Ok(())
    }
    pub fn chosen() -> Option<String> {
        None
    }
    pub fn open(_uri: &str) -> Result<(), String> {
        Err(ONLY.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_registration_opens_the_entry_and_takes_no_outside_text() {
        let exe = Path::new(r"C:\Users\山田 太郎\AppData\Local\PonStamp\app\PonStamp.exe");
        let e = Entry { app: "PonStamp", about: "画面キャプチャと電子印", exe, icon: exe };
        let keys = e.keys();
        let value = |path: &str, name: &str| {
            let (_, values) = keys.iter().find(|(p, _)| p == path).unwrap_or_else(|| panic!("{path} がない"));
            values.iter().find(|(n, _)| *n == name).map(|(_, v)| v.clone())
        };
        let command = value(r"Software\Classes\PonStamp.screenclip\shell\open\command", "").unwrap();
        assert_eq!(command, format!("\"{}\" --snip", exe.display()), "空白のある場所でも動くよう \" で囲む");
        assert!(!command.contains('%'), "よそから渡されたアドレスを引数にしない");
        assert_eq!(value(r"Software\Classes\PonStamp.screenclip", "URL Protocol").as_deref(), Some(""), "アドレスを開く物の印");
        assert_eq!(value(r"Software\PonStamp\Capabilities\URLAssociations", "ms-screenclip").as_deref(), Some("PonStamp.screenclip"));
    }

    #[cfg(windows)]
    #[test]
    fn add_repair_remove() {
        let app = format!("PonStampTest{}", std::process::id());
        let entry = |exe| Entry { app: &app, about: "試し", exe: Path::new(exe), icon: Path::new(exe) };
        assert!(!repair(&entry(r"C:\a\x.exe")).unwrap(), "入れていなければ、直さない（勝手に登録しない）");
        assert_eq!(status(&app)["on"], false);
        add(&entry(r"C:\a\x.exe")).unwrap();
        assert_eq!(status(&app)["on"], true);
        assert!(!repair(&entry(r"C:\a\x.exe")).unwrap());
        assert!(repair(&entry(r"C:\b\x.exe")).unwrap(), "指す先が変われば直す");
        assert_eq!(imp::command(&app).as_deref(), Some(r#""C:\b\x.exe" --snip"#));
        remove(&app).unwrap();
        remove(&app).unwrap();
        assert_eq!(status(&app)["on"], false, "外すのは何度でもよい");
        let _ = crate::reg::remove_tree(&format!(r"Software\{app}"));
    }
}
