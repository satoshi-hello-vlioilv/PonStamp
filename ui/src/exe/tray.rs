//! 通知領域（タスクバーの右下）のアイコンとメニュー。
//!
//! - 左クリック: 窓を出す（隠れていれば前へ）
//! - 右クリック: 開く / 画面を撮る / 登録した印（押すとそのままコピー。窓を開かない） / 保存フォルダを開く / Windows 起動時に常駐する /
//!   （新しい版があれば）新しい版に更新 / 終了
//! - メニューは登録した印・常駐・更新が変わるたびに作り直す（refresh）
//!
//! メニューの中身（`spec`）は窓に依らず、試験で確かめる。Windows だけが本物の通知領域に出す（tray-icon）。

use crate::{Cmd, Ctx};
use ps_core::brand::brand;
#[cfg(windows)]
use ps_ui::api::Folder;
use ps_ui::api::Take;
use serde_json::Value;

/// メニューに直に並べる登録した印の数（多いときは窓から）。
pub const PRESETS_IN_MENU: usize = 10;

/// メニューの 1 行。
#[cfg_attr(not(windows), allow(dead_code))]
#[derive(Debug, Clone, PartialEq)]
pub enum Item {
    Text { id: String, label: String, enabled: bool },
    Check { id: String, label: String, enabled: bool, checked: bool },
    Sep,
}

#[cfg_attr(not(windows), allow(dead_code))]
fn text(id: impl Into<String>, label: impl Into<String>, enabled: bool) -> Item {
    Item::Text { id: id.into(), label: label.into(), enabled }
}

/// 登録した印の名前（並びの順。番号は登録した印の番号のまま）。通知領域と右クリックのメニューが使う。
pub fn preset_names(st: &Value) -> Vec<String> {
    st["presets"].as_array().into_iter().flatten().map(|p| p["name"].as_str().unwrap_or("").to_string()).collect()
}

/// メニューを決める材料（窓に依らない値だけ。試験で直に作れる）。
#[cfg_attr(not(windows), allow(dead_code))]
pub struct Data {
    pub preset_names: Vec<String>,
    pub has_last: bool,
    pub can_autostart: bool,
    pub autostart_on: bool,
    pub update: Option<String>,
    /// 管理者に使用を止められている
    pub banned: bool,
    /// 撮り方ごとのショートカットキーの字（使わないなら空）
    pub keys: [String; 3],
}

#[cfg_attr(not(windows), allow(dead_code))]
impl Data {
    pub fn of(ctx: &Ctx) -> Data {
        let st = ctx.store.load();
        Data {
            preset_names: preset_names(&st),
            has_last: st["last"].is_object(),
            can_autostart: ctx.installed || ctx.dev,
            autostart_on: ctx.autostart_status()["on"] == true,
            update: ctx.updater.ready(),
            banned: crate::fleet::banned(),
            keys: Take::ALL.map(|t| st[t.action().key].as_str().unwrap_or("").to_string()),
        }
    }
}

/// メニューの中身を決める。
#[cfg_attr(not(windows), allow(dead_code))]
pub fn spec(d: &Data) -> Vec<Item> {
    if d.banned {
        let stopped = text("open", "使用禁止になっています（押すと理由を見られます）", true);
        return vec![stopped, Item::Sep, text("quit", "終了", true)];
    }
    let presets = &d.preset_names;
    let mut items = vec![text("open", format!("{} を開く", brand().name), true), Item::Sep];
    for t in Take::ALL {
        let key = &d.keys[t as usize];
        let key = if key.is_empty() { String::new() } else { format!("（{key}）") };
        items.push(text(format!("take:{}", t.key()), format!("{}{key}", t.action().label), true));
    }
    items.push(Item::Sep);
    items.push(text("hint", "電子印: 押すとコピー（貼り付けは Ctrl+V）", false));
    if d.has_last {
        items.push(text("copy:last", "  いま作っている印", true));
    }
    for (i, p) in presets.iter().take(PRESETS_IN_MENU).enumerate() {
        items.push(text(format!("copy:{i}"), format!("  {p}"), true));
    }
    if presets.len() > PRESETS_IN_MENU {
        items.push(text("open", format!("  ほかの印（{} 件）は窓から…", presets.len() - PRESETS_IN_MENU), true));
    }
    items.push(Item::Sep);
    items.push(text("shots", "撮った画像の保存フォルダを開く", true));
    items.push(text("folder", "電子印の保存フォルダを開く", true));
    items.push(Item::Check {
        id: "autostart".into(),
        label: "Windows 起動時に常駐する".into(),
        enabled: d.can_autostart,
        checked: d.autostart_on,
    });
    if let Some(v) = &d.update {
        items.push(Item::Sep);
        items.push(text("update", format!("新しい版 {v} に更新する（開き直す）"), true));
    }
    items.push(Item::Sep);
    items.push(text("quit", "終了", true));
    items
}

#[cfg(windows)]
pub use imp::Tray;
#[cfg(not(windows))]
pub use stub::Tray;

#[cfg(not(windows))]
mod stub {
    use super::*;
    use std::sync::Arc;

    /// Windows 以外には通知領域を出さない（窓の糸の見回りは同じ形で動く）。
    pub struct Tray;

    impl Tray {
        pub fn create(_ctx: &Arc<Ctx>) -> Option<Tray> {
            None
        }
        pub fn events(&self) -> Vec<Cmd> {
            vec![]
        }
        pub fn refresh(&self, _ctx: &Ctx) {}
    }
}

#[cfg(windows)]
mod imp {
    use super::*;
    use crate::autostart;
    use std::sync::Arc;
    use tray_icon::menu::{CheckMenuItem, IsMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem};
    use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

    pub struct Tray {
        icon: TrayIcon,
        ctx: Arc<Ctx>,
    }

    /// メニューの 1 行を押したときの動き。
    fn on_menu(ctx: &Arc<Ctx>, id: &str) -> Vec<Cmd> {
        match id {
            "open" => vec![Cmd::Show],
            "folder" | "shots" => match crate::backend::open_folder(ctx, if id == "shots" { Folder::Capture } else { Folder::Stamp }) {
                Ok(()) => vec![],
                Err(e) => vec![Cmd::Toast(e)],
            },
            "autostart" => {
                let on = ctx.autostart_status()["on"] != true;
                let said = match autostart::set(&brand().name, on, &ctx.entry_exe()) {
                    Ok(()) => (if on { "Windows 起動時に常駐します" } else { "Windows 起動時の常駐をやめました" }).to_string(),
                    Err(e) => e,
                };
                vec![Cmd::Toast(said), Cmd::Refresh]
            }
            "update" => match crate::relaunch(ctx) {
                Ok(()) => vec![],
                Err(e) => vec![Cmd::Toast(e)],
            },
            "quit" => vec![Cmd::Quit],
            other if other.starts_with("take:") => {
                if let Some(t) = other.strip_prefix("take:").and_then(Take::of_key) {
                    crate::snap::begin(t, 0, false);
                }
                vec![]
            }
            other => other.strip_prefix("copy:").map(|w| vec![Cmd::Copy(w.to_string())]).unwrap_or_default(),
        }
    }

    fn build(ctx: &Ctx) -> Result<Menu, String> {
        let menu = Menu::new();
        for it in spec(&Data::of(ctx)) {
            let r = match it {
                Item::Text { id, label, enabled } => menu.append(&MenuItem::with_id(id, label, enabled, None)),
                Item::Check { id, label, enabled, checked } => menu.append(&CheckMenuItem::with_id(id, label, enabled, checked, None)),
                Item::Sep => menu.append(&PredefinedMenuItem::separator() as &dyn IsMenuItem),
            };
            r.map_err(|e| e.to_string())?;
        }
        Ok(menu)
    }

    impl Tray {
        pub fn create(ctx: &Arc<Ctx>) -> Option<Tray> {
            let made = (|| -> Result<TrayIcon, String> {
                let px = ps_core::pngx::decode(ps_ui::imaging::ICON_PNG)?;
                let icon = Icon::from_rgba(px.rgba, px.width, px.height).map_err(|e| e.to_string())?;
                TrayIconBuilder::new()
                    .with_icon(icon)
                    .with_tooltip(format!("{} — {}", brand().name, brand().subtitle))
                    .with_menu(Box::new(build(ctx)?))
                    .with_menu_on_left_click(false)
                    .build()
                    .map_err(|e| e.to_string())
            })();
            match made {
                Ok(icon) => Some(Tray { icon, ctx: ctx.clone() }),
                Err(e) => {
                    crate::locate::log(&format!("TRAY 通知領域に出せません: {e}"));
                    None
                }
            }
        }

        /// 前の見回りの後に押された物（左クリックは窓を出す・メニューの行）。
        pub fn events(&self) -> Vec<Cmd> {
            let mut out = Vec::new();
            while let Ok(e) = TrayIconEvent::receiver().try_recv() {
                if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e {
                    out.push(Cmd::Show);
                }
            }
            while let Ok(e) = MenuEvent::receiver().try_recv() {
                out.extend(on_menu(&self.ctx, &e.id.0));
            }
            out
        }

        /// メニューを作り直す（登録した印・常駐・更新が変わったとき）。
        pub fn refresh(&self, ctx: &Ctx) {
            if let Ok(m) = build(ctx) {
                self.icon.set_menu(Some(Box::new(m)));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data() -> Data {
        Data {
            preset_names: vec!["山田".into(), "田中".into()],
            has_last: true,
            can_autostart: true,
            autostart_on: false,
            update: None,
            banned: false,
            keys: ["Ctrl+Alt+S".into(), String::new(), "Ctrl+Alt+R".into()],
        }
    }

    fn ids(d: &Data) -> Vec<String> {
        spec(d)
            .into_iter()
            .filter_map(|i| match i {
                Item::Text { id, .. } | Item::Check { id, .. } => Some(id),
                Item::Sep => None,
            })
            .collect()
    }

    #[test]
    fn the_menu_rows_keep_their_order() {
        assert_eq!(
            ids(&data()),
            [
                "open",
                "take:region",
                "take:full",
                "take:repeat",
                "hint",
                "copy:last",
                "copy:0",
                "copy:1",
                "shots",
                "folder",
                "autostart",
                "quit"
            ]
        );
        let labels: Vec<_> =
            spec(&data()).into_iter().filter_map(|i| if let Item::Text { label, .. } = i { Some(label) } else { None }).collect();
        assert!(labels.contains(&"範囲・窓を選んで撮る（Ctrl+Alt+S）".to_string()));
        assert!(labels.contains(&"画面全体を撮る".to_string()), "使わないキーは書かない");
    }

    #[test]
    fn the_update_row_appears_only_when_a_new_version_is_ready() {
        let mut d = data();
        assert!(!ids(&d).contains(&"update".to_string()));
        d.update = Some("9.9.9".into());
        let rows = ids(&d);
        assert_eq!(rows[rows.len() - 2], "update");
        assert_eq!(rows[rows.len() - 1], "quit");
    }

    #[test]
    fn a_stopped_pc_can_only_see_why_and_quit() {
        assert_eq!(ids(&Data { banned: true, update: Some("9.9.9".into()), ..data() }), ["open", "quit"]);
    }

    #[test]
    fn only_the_first_ten_presets_are_in_the_menu() {
        let mut d = data();
        d.preset_names = (0..13).map(|i| format!("印{i}")).collect();
        let rows = ids(&d);
        assert_eq!(rows.iter().filter(|r| r.starts_with("copy:") && *r != "copy:last").count(), PRESETS_IN_MENU);
        let more = spec(&d)
            .into_iter()
            .find_map(|i| match i {
                Item::Text { label, .. } if label.contains("ほかの印") => Some(label),
                _ => None,
            })
            .unwrap();
        assert!(more.contains("3 件"));
    }

    #[test]
    fn autostart_is_disabled_when_not_installed() {
        let mut d = data();
        d.can_autostart = false;
        assert!(spec(&d).iter().any(|i| matches!(i, Item::Check { enabled: false, .. })));
    }
}
