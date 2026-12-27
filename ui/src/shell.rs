//! 画面の枠組みと状態。
//!
//! 画面は 1 つの `MainView` が持つ。見出しの帯（画面の切り替え）と画面: ホーム（home.rs）・電子印（左の帯＝登録した印・入力の列・
//! 印と「大きさと風合い」。rail.rs・panel.rs・stage.rs）・画面キャプチャ（capture.rs の `CaptureView`）・管理（admin の `AdminView`。管理者だけ）。その上に、重ねて出す窓（設定・更新履歴・
//! 大きさの確かめ・登録名。dialogs.rs・settings.rs）と右下の知らせ。

use crate::admin::{self, AdminView, Tab};
use crate::api::{api, run, strings, Backend, Folder, Res, Take};
use crate::capture::{self, Auto, CaptureView, StampPick};
use crate::icons::{icon, Ic};
use crate::imaging::{self, Ground};
use crate::pin::{self, PinAct};
use crate::press::{self, PressView};
use crate::settings::ver_text;
use crate::settings::{first_path, pick_one};
use crate::theme::{self, fs, pal, u};
use crate::widgets::{btn_primary_small, btn_quiet, btn_small, seg, seg_btn, tip, toast_box};
use gpui::prelude::*;
use gpui::Focusable;
use gpui::{
    div, img, rgb, AnyElement, ClipboardItem, Context, Entity, ExternalPaths, FocusHandle, FontWeight, Image, ImageFormat, IntoElement,
    KeyDownEvent, RenderImage, Task, Window,
};
use gpui_component::color_picker::{ColorPickerEvent, ColorPickerState};
use gpui_component::input::{InputEvent, InputState};
use gpui_component::slider::{SliderEvent, SliderState, SliderValue};
use ps_core::brand::brand;
use ps_core::presets::{self, Preset};
use ps_core::shot::Doc;
use ps_core::stamp::settings::FONT_CANDIDATES;
use ps_core::stamp::{export_png, FontBook, Kind, Settings};
use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// 画面の文字の大きさの段（%）。
pub const ZOOM_STEPS: [u32; 5] = [90, 100, 110, 125, 140];
/// おすすめの更新を「あとで」にしてから、また知らせるまで。
const AGAIN: Duration = Duration::from_secs(4 * 3600);
/// 窓の最小の大きさ（exe が窓に渡す）。画面の倍率で拡大した後がこれを下回らない所までが上限。
pub const MIN_VIEW: (f32, f32) = (900.0, 620.0);
const ZOOM_CAPPED: &str = "この窓の大きさでは、これより大きくできません（窓を広げると大きくできます）";

/// 画面（見出しの帯で切り替える）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Home,
    Stamp,
    Capture,
    Admin,
}

impl Page {
    /// 見出しの帯に並べる順と、名前・絵。
    const TABS: [(Page, &'static str, Ic); 4] = [
        (Page::Home, "ホーム", Ic::House),
        (Page::Capture, "画面キャプチャ", Ic::Camera),
        (Page::Stamp, "電子印", Ic::Stamp),
        (Page::Admin, "管理", Ic::ShieldCheck),
    ];
}

/// 重ねて出す窓。
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Dialog {
    None,
    Settings,
    History,
    Check,
    /// 登録名（名前を変えるときは renaming に番号）
    Name,
}

/// 知らせの「元に戻す」で戻す物。
#[derive(Clone)]
pub enum Undo {
    /// 登録した印の並び・呼び出した印・その控え
    Presets { list: Vec<Preset>, loaded: Option<usize>, base: Option<Box<Settings>> },
    /// 並びから消した、撮った画像の枚数（控えは `CaptureView` が持つ）
    Shots(usize),
    /// 前に開いていた PDF と、押した印（控えは `PressView` が持つ）
    Paper,
}

/// 元に戻せる知らせの段。ほかの知らせ（後から届く「コピーしました」など）に消されないよう、段を分けて上に積む。
const UNDOABLE: usize = 1;

/// 字をコピーした知らせ（n: 字の数）。
pub(crate) fn copied_text(n: usize) -> String {
    match n {
        0 => "そこには読み取れた文字がありません".into(),
        _ => format!("文字をコピーしました（{n} 字）。このまま Ctrl+V で貼れます"),
    }
}

/// 保存した知らせの字。フォルダの名とファイルの名だけを言う（全体の道は長く、知らせに収まらない。開くのは「保存フォルダ」）。
pub(crate) fn saved_text(path: &str) -> String {
    let mut names = path.rsplit(['\\', '/']);
    let (file, folder) = (names.next().unwrap_or_default(), names.next().unwrap_or_default());
    format!("「{folder}」フォルダに保存しました：{file}")
}

/// 知らせを出す所。
#[derive(Clone, Copy, PartialEq, Eq)]
enum ToastPlace {
    /// 画面の右下に重ねる
    Corner,
    /// 撮った画像の並びの中
    Shots,
    /// 画面キャプチャの、道具の決め事の行（コピー・保存のボタンのすぐ下）
    Tools,
}

/// 知らせ。
pub struct Toast {
    pub text: String,
    pub err: bool,
    pub undo: Option<Undo>,
}

pub struct MainView {
    pub(crate) focus: FocusHandle,
    pub(crate) page: Page,
    pub(crate) capture: Entity<CaptureView>,
    pub admin: Entity<AdminView>,
    /// PDF に印を押す画面と、電子印の画面でそれを開いているか
    pub press: Entity<PressView>,
    pub(crate) pressing: bool,
    /// 更新の指示で開き直す時刻と、残りを描き直す係
    pub(crate) order_due: Option<Instant>,
    pub(crate) order_task: Option<Task<()>>,
    /// 自分の権限の小窓を開いているか
    pub(crate) me_open: bool,
    /// 新しい組み合わせを打っている途中のショートカットキー（設定のキー）
    pub(crate) recording: Option<&'static str>,
    pub(crate) s: Settings,
    pub(crate) presets: Vec<Preset>,
    /// 呼び出した印（番号）と、呼び出した直後の印の控え（変えたかを比べる）。
    pub(crate) loaded: Option<usize>,
    pub(crate) base: Option<Settings>,
    /// 窓の答え（保存先・アプリの様子・常駐・ショートカット・更新・知らせ）。
    pub(crate) st: Value,
    /// この PC に入っている書体（字体の名前・画面に出す名前）。
    pub(crate) fonts: Vec<(String, String)>,
    pub(crate) zoom: u32,
    pub(crate) dialog: Dialog,
    /// 「直す ▾」を開いている札・書体や書式の一覧を開いているか
    pub(crate) menu: Option<usize>,
    pub(crate) font_open: bool,
    pub(crate) more_open: bool,
    pub(crate) renaming: Option<usize>,
    /// 知らせ（0: ふつう・`UNDOABLE`: 元に戻せる物）と、消す係
    pub(crate) toasts: [Option<Toast>; 2],
    toast_tasks: [Option<Task<()>>; 2],
    pub(crate) hidden_notes: HashSet<String>,
    /// 書式を自分で書く箱を出しているか（決まった形に無いときも出す）
    pub own_date: bool,
    shown_tpl: String,
    // 入力欄
    pub(crate) in_dept: Entity<InputState>,
    pub(crate) in_name: Entity<InputState>,
    pub(crate) in_square: Entity<InputState>,
    pub(crate) in_date: Entity<InputState>,
    pub(crate) in_tpl: Entity<InputState>,
    pub(crate) in_size: Entity<InputState>,
    pub(crate) in_pname: Entity<InputState>,
    pub(crate) in_out: Entity<InputState>,
    /// 撮った画像の名前の、先頭の字
    pub(crate) in_head: Entity<InputState>,
    /// 次に保存する画像の名前（設定の見本）
    pub(crate) next_name: String,
    pub(crate) in_capture: Entity<InputState>,
    pub(crate) in_source: Entity<InputState>,
    pub(crate) in_color: Entity<ColorPickerState>,
    // つまみ（印の大きさ・字の大きさ・枠の太さ・字の太さ・かすれ・傾き）
    pub(crate) sl: [Entity<SliderState>; 6],
    // 絵
    pub(crate) logo: Option<Arc<RenderImage>>,
    pub(crate) preview: Option<Arc<RenderImage>>,
    want_side: u32,
    preview_task: Option<Task<()>>,
    pub(crate) thumbs: HashMap<String, Arc<RenderImage>>,
    save_task: Option<Task<()>>,
    // 設定の窓
    pub(crate) probe_msg: Option<(bool, String)>,
    pub(crate) ruler: Option<Arc<RenderImage>>,
    pub(crate) changelog: Vec<Value>,
}

/// 画面の寸法（窓の大きさと画面の倍率で決まる。論理 px・倍率を割った後）。
pub struct Metrics {
    pub w: f32,
    pub h: f32,
    pub rail: f32,
    pub panel: f32,
    /// 帯と入力の列を除いた、印と「大きさと風合い」に使える幅
    pub box_w: f32,
    /// 「大きさと風合い」の札に取る幅（すき間を含む）
    pub side: f32,
    /// 印の並び（印・寸法・コピー）の幅 = 印の舞台の一辺
    pub stage: f32,
    pub wide_rail: bool,
}

pub(crate) const SL_SIZE: usize = 0;
pub(crate) const SL_TEXT: usize = 1;
pub(crate) const SL_BORDER: usize = 2;
pub(crate) const SL_BOLD: usize = 3;
pub(crate) const SL_KASURE: usize = 4;
pub(crate) const SL_TILT: usize = 5;

/// 撮った 1 枚について、右下の札が見せる・使う物。
pub struct Taken {
    pub id: u64,
    pub thumb: Option<Arc<RenderImage>>,
    /// 自動で保存するか
    pub saving: bool,
}

/// 窓が置かなかった画像（ほかの OS）を、画面の仕組みでクリップボードへ置く。
fn put_on_clipboard(left: Option<Vec<u8>>, cx: &mut gpui::App) {
    if let Some(png) = left {
        cx.write_to_clipboard(ClipboardItem::new_image(&Image::from_bytes(ImageFormat::Png, png)));
    }
}

fn text_input(window: &mut Window, cx: &mut Context<MainView>, placeholder: &str) -> Entity<InputState> {
    cx.new(|cx| InputState::new(window, cx).placeholder(placeholder.to_string()))
}

/// つまみ 1 本の範囲・刻み・いまの値。
struct SliderSpec {
    min: f64,
    max: f64,
    step: f64,
    value: f64,
}

/// つまみの決まり（並びは SL_* の番号。印の種類で変わる範囲もここで決める）。
fn slider_specs(s: &Settings) -> [SliderSpec; 6] {
    let (lo, hi) = s.kind.range();
    let size = s.size();
    let text_max = s.kind.text_max();
    [
        SliderSpec { min: lo.min(size), max: hi.max(size), step: 0.5, value: size },
        SliderSpec { min: 60.0, max: text_max, step: 5.0, value: s.text_size.min(text_max) },
        SliderSpec { min: 1.5, max: 9.0, step: 0.5, value: s.border },
        SliderSpec { min: 0.0, max: 10.0, step: 1.0, value: s.bold },
        SliderSpec { min: 0.0, max: 100.0, step: 5.0, value: s.kasure },
        SliderSpec { min: -15.0, max: 15.0, step: 1.0, value: s.tilt },
    ]
}

/// 書体がこの PC に無ければ、ある物の先頭に替える。
fn known_font(fonts: &[(String, String)], s: &mut Settings) {
    if !fonts.iter().any(|(f, _)| *f == s.font) {
        s.font = fonts[0].0.clone();
    }
}

/// 日付の欄に入れる今日（2026-11-04 の形）。
pub(crate) fn today_iso() -> String {
    chrono::Local::now().format("%Y-%m-%d").to_string()
}

impl MainView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let st = api(cx).0.load();
        let mut s = Settings::from_value(&st["last"]);
        let presets = presets::from_value(&st["presets"]);
        let book = FontBook::system();
        let mut fonts: Vec<(String, String)> =
            FONT_CANDIDATES.iter().filter(|(f, _)| book.has_family(f)).map(|(f, l)| ((*f).to_string(), (*l).to_string())).collect();
        if fonts.is_empty() {
            fonts.push((String::new(), "標準（明朝）".into()));
        }
        known_font(&fonts, &mut s);
        let zoom = st["zoom"].as_str().and_then(|v| v.parse::<u32>().ok()).filter(|v| ZOOM_STEPS.contains(v)).unwrap_or(100);
        theme::set_zoom(zoom);
        theme::apply(cx);
        let sl = slider_specs(&s)
            .map(|p| cx.new(|_| SliderState::new().min(p.min as f32).max(p.max as f32).step(p.step as f32).default_value(p.value as f32)));
        let changelog = serde_json::from_str::<Value>(include_str!("../../app/version.json"))
            .ok()
            .and_then(|v| v["changelog"].as_array().cloned())
            .unwrap_or_default();
        let mut me = MainView {
            focus: cx.focus_handle(),
            page: Page::Home,
            capture: cx.new(|cx| CaptureView::new(window, cx)),
            admin: cx.new(|cx| AdminView::new(window, cx)),
            press: cx.new(|_| PressView::default()),
            pressing: false,
            order_due: None,
            order_task: None,
            me_open: false,
            recording: None,
            in_dept: text_input(window, cx, "例：総務課"),
            in_name: text_input(window, cx, "例：山田"),
            in_square: text_input(window, cx, "例：株式会社見本之印"),
            in_date: text_input(window, cx, "2026-11-04"),
            in_tpl: text_input(window, cx, "例：yyyy/m/d"),
            in_size: text_input(window, cx, "mm"),
            in_pname: text_input(window, cx, ""),
            in_out: text_input(window, cx, "PNG の保存先フォルダ"),
            in_head: text_input(window, cx, "先頭の字（なし）"),
            next_name: String::new(),
            in_capture: text_input(window, cx, "撮った画像の保存先フォルダ"),
            in_source: text_input(window, cx, "例: \\\\server\\共有\\Releases"),
            in_color: cx.new(|cx| ColorPickerState::new(window, cx)),
            sl,
            shown_tpl: s.date_tpl.clone(),
            s,
            presets,
            loaded: None,
            base: None,
            st,
            fonts,
            zoom,
            dialog: Dialog::None,
            menu: None,
            font_open: false,
            more_open: false,
            renaming: None,
            toasts: Default::default(),
            toast_tasks: Default::default(),
            hidden_notes: HashSet::new(),
            own_date: false,
            logo: imaging::logo(),
            preview: None,
            want_side: 0,
            preview_task: None,
            thumbs: HashMap::new(),
            save_task: None,
            probe_msg: None,
            ruler: None,
            changelog,
        };
        me.bind(window, cx);
        me.bind_settings(window, cx);
        cx.observe_window_activation(window, |this, window, cx| {
            if window.is_window_active() {
                this.recheck_snip_key(cx);
            }
        })
        .detach();
        cx.subscribe(&me.capture.clone(), |this, _, ev: &capture::Event, cx| this.on_capture(ev, cx)).detach();
        cx.subscribe_in(&me.press.clone(), window, |this, _, ev: &press::Event, window, cx| this.on_press(ev, window, cx)).detach();
        cx.subscribe_in(&me.admin.clone(), window, |this, _, ev: &admin::Event, window, cx| match ev {
            admin::Event::Say(text, err) => this.say(text.clone(), *err, cx),
            admin::Event::Settings => this.open_dialog(Dialog::Settings, window, cx),
        })
        .detach();
        me.sync_order(cx);
        me.sync_capture(cx);
        me.sync_inputs(window, cx);
        window.focus(&me.focus, cx);
        me
    }

    /// 入力欄とつまみの変化を設定に写す。
    fn bind(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        type Put = fn(&mut Settings, &str) -> bool;
        let texts: [(Entity<InputState>, Put); 5] = [
            (self.in_dept.clone(), |s, v| std::mem::replace(&mut s.dept, v.into()) != v),
            (self.in_name.clone(), |s, v| std::mem::replace(&mut s.name, v.into()) != v),
            (self.in_square.clone(), |s, v| std::mem::replace(&mut s.square, v.into()) != v),
            (self.in_date.clone(), |s, v| std::mem::replace(&mut s.date, v.into()) != v),
            (self.in_tpl.clone(), |s, v| {
                // 空の書式は使わない（打ち直している途中は前の形のまま描く）
                !v.trim().is_empty() && std::mem::replace(&mut s.date_tpl, v.into()) != v
            }),
        ];
        for (input, put) in texts {
            cx.subscribe_in(&input, window, move |this, st, ev: &InputEvent, window, cx| {
                if matches!(ev, InputEvent::Change) {
                    let v = st.read(cx).value().to_string();
                    if put(&mut this.s, &v) {
                        this.changed(window, cx);
                    }
                }
            })
            .detach();
        }
        // 印の大きさ（mm）を打ち込む
        cx.subscribe_in(&self.in_size, window, |this, st, ev: &InputEvent, window, cx| match ev {
            InputEvent::PressEnter { .. } | InputEvent::Blur => {
                let v = st.read(cx).value().to_string();
                match v.trim().parse::<f64>() {
                    Ok(mm) if (5.0..=60.0).contains(&mm) => {
                        this.s.set_size((mm * 2.0).round() / 2.0);
                        this.changed(window, cx);
                    }
                    _ => {
                        this.say("大きさは 5〜60mm で入れてください", true, cx);
                        this.sync_inputs(window, cx);
                    }
                }
            }
            _ => {}
        })
        .detach();
        // その他の色
        cx.subscribe_in(&self.in_color, window, |this, _, ev: &ColorPickerEvent, window, cx| {
            if let ColorPickerEvent::Change(Some(c)) = ev {
                let c: gpui::Rgba = (*c).into();
                let hex =
                    format!("#{:02x}{:02x}{:02x}", (c.r * 255.0).round() as u8, (c.g * 255.0).round() as u8, (c.b * 255.0).round() as u8);
                if this.s.color != hex {
                    this.s.color = hex;
                    this.changed(window, cx);
                }
            }
        })
        .detach();
        for (i, sl) in self.sl.clone().into_iter().enumerate() {
            cx.subscribe_in(&sl, window, move |this, _, ev: &SliderEvent, window, cx| {
                if let SliderEvent::Change(v) = ev {
                    let v = f64::from(v.start());
                    match i {
                        SL_SIZE => this.s.set_size((v * 2.0).round() / 2.0),
                        SL_TEXT => this.s.text_size = v,
                        SL_BORDER => this.s.border = v,
                        SL_BOLD => this.s.bold = v,
                        SL_KASURE => this.s.kasure = v,
                        _ => this.s.tilt = v,
                    }
                    this.changed(window, cx);
                }
            })
            .detach();
        }
    }

    // ------------------------------------------------------------ 状態 → 入力欄・つまみ

    /// 設定の値を入力欄とつまみへ写す（同じ値なら触らない。打っている途中の入力を乱さない）。
    pub(crate) fn sync_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // その他の色の選び（いまの色を見せる）
        let c = u32::from_str_radix(self.s.color.trim_start_matches('#'), 16).unwrap_or(0xd6343a);
        let col: gpui::Hsla = gpui::rgb(c).into();
        if self.in_color.read(cx).value() != Some(col) {
            self.in_color.update(cx, |st, cx| st.set_value(col, window, cx));
        }
        let set = |input: &Entity<InputState>, v: &str, window: &mut Window, cx: &mut Context<Self>| {
            if input.read(cx).value().as_ref() != v {
                input.update(cx, |st, cx| st.set_value(v.to_string(), window, cx));
            }
        };
        let s = self.s.clone();
        set(&self.in_dept, &s.dept, window, cx);
        set(&self.in_name, &s.name, window, cx);
        set(&self.in_square, &s.square, window, cx);
        let date = if s.date_auto || s.date.is_empty() { today_iso() } else { s.date.clone() };
        set(&self.in_date, &date, window, cx);
        // 書式の箱は、外から書式が変わったとき（札・登録した印の呼び出し）だけ書き直す
        if self.in_tpl.read(cx).value().as_ref() != s.date_tpl
            && (self.shown_tpl != s.date_tpl || !self.in_tpl.read(cx).focus_handle(cx).is_focused(window))
        {
            self.in_tpl.update(cx, |st, cx| st.set_value(s.date_tpl.clone(), window, cx));
        }
        self.shown_tpl = s.date_tpl.clone();
        let mm = format!("{}", s.size());
        if !self.in_size.read(cx).focus_handle(cx).is_focused(window) {
            set(&self.in_size, &mm, window, cx);
        }
        for (sl, p) in self.sl.iter().zip(slider_specs(&s)) {
            sl.update(cx, |st, cx| {
                let (min, max) = (p.min as f32, p.max as f32);
                if st.min_value() != min {
                    st.set_min(min, window, cx);
                }
                if st.max_value() != max {
                    st.set_max(max, window, cx);
                }
                if (f64::from(st.value().start()) - p.value).abs() > 1e-6 {
                    st.set_value(SliderValue::Single(p.value as f32), window, cx);
                }
            });
        }
    }

    /// 設定が変わった: 入力欄・絵・保存をそろえて描き直す。
    pub(crate) fn changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sync_inputs(window, cx);
        self.want_side = 0; // 絵を描き直す
        self.schedule_save(cx);
        cx.notify();
    }

    // ------------------------------------------------------------ 寸法

    /// 窓の中の大きさ（論理 px・画面の倍率を割った後）。
    pub(crate) fn view_size(&self, window: &Window) -> (f32, f32) {
        let z = self.zoom as f32 / 100.0;
        let vs = window.viewport_size();
        (f32::from(vs.width) / z, f32::from(vs.height) / z)
    }

    pub(crate) fn metrics(&self, window: &Window) -> Metrics {
        let (w, h) = self.view_size(window);
        let wide_rail = w >= 1600.0 && h >= 1000.0;
        let rail = if wide_rail { 300.0 } else { 272.0 };
        let panel = if w < 1100.0 {
            340.0
        } else if w < 1180.0 {
            360.0
        } else {
            400.0
        };
        let box_w = w - rail - panel - 40.0;
        let side = if box_w < 400.0 {
            172.0
        } else if box_w < 600.0 {
            186.0
        } else if box_w >= 900.0 {
            264.0
        } else {
            224.0
        };
        let notices = if self.notes().is_empty() { 0.0 } else { 70.0 };
        // 印の下の並び（寸法・地・ボタン・説明・リンク）の高さ。幅が狭いと、ボタンが 2 段に折り返す分だけ高くなる
        let below = if box_w - side < 330.0 { 360.0 } else { 340.0 };
        let stage = 640.0_f32.min(h - below - notices).min(box_w - side).max(160.0);
        Metrics { w, h, rail, panel, box_w, side, stage, wide_rail }
    }

    /// 画面の倍率の段のうち、いまの窓で使える物（100 は必ず入る）。
    fn zoom_steps(&self, window: &Window) -> Vec<u32> {
        let (w, h) = self.view_size(window);
        let max = ((w / MIN_VIEW.0).min(h / MIN_VIEW.1) * self.zoom as f32).floor() as u32;
        ZOOM_STEPS.into_iter().filter(|&v| v <= max.max(100)).collect()
    }

    /// 画面の倍率の隣の段（up: 大きい方）。端なら None。
    fn next_zoom(&self, up: bool, window: &Window) -> Option<u32> {
        let steps = self.zoom_steps(window);
        // いまの倍率が段に無いこともある（大きくしてから窓を縮めたとき）。値の大小で隣を選ぶ
        if up {
            steps.into_iter().find(|&v| v > self.zoom)
        } else {
            steps.into_iter().rev().find(|&v| v < self.zoom)
        }
    }

    pub(crate) fn set_zoom(&mut self, v: u32, window: &mut Window, cx: &mut Context<Self>) {
        self.zoom = v;
        theme::set_zoom(v);
        theme::apply(cx);
        self.want_side = 0;
        let b = api(cx).0;
        std::thread::spawn(move || {
            let _ = b.set_settings(Map::from_iter([("zoom".to_string(), json!(v.to_string()))]));
        });
        self.sync_inputs(window, cx);
        cx.notify();
    }

    // ------------------------------------------------------------ 絵

    /// プレビューの絵が、いまの大きさ・設定に合っているか確かめ、合わなければ裏で描き直す。
    pub(crate) fn ensure_preview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let m = self.metrics(window);
        let scale = window.scale_factor() * self.zoom as f32 / 100.0;
        let side = ((m.stage * scale).round() as u32).clamp(200, 1000);
        if self.want_side == side {
            return;
        }
        self.want_side = side;
        let (s, cell) = (self.s.clone(), ((10.0 * scale).round() as u32).max(2));
        let ground = if s.bg == "paper" { Ground::Flat(pal::PAPER) } else { Ground::Checker { a: pal::CK1, b: pal::CK2, cell } };
        self.preview_task = Some(cx.spawn_in(window, async move |this, cx| {
            let img = cx.background_executor().spawn(async move { imaging::preview(&s, side, ground) }).await;
            this.update_in(cx, |me, window, cx| {
                if let (Some(old), Some(_)) = (me.preview.take(), img.as_ref()) {
                    let _ = window.drop_image(old);
                }
                me.preview = img;
                cx.notify();
            })
            .ok();
        }));
    }

    /// 登録した印の見本（札の地の色で描いた小さな絵。設定ごとに覚える）。
    pub(crate) fn thumb(&mut self, p: &Preset) -> Option<Arc<RenderImage>> {
        self.picture("", p, |s| imaging::thumb(s, 144, pal::PANEL))
    }

    /// 印の小さな絵（種類 kind と設定ごとに覚える）。
    fn picture(&mut self, kind: &str, p: &Preset, make: impl FnOnce(&Settings) -> Option<Arc<RenderImage>>) -> Option<Arc<RenderImage>> {
        let key = format!("{kind}{}", p.s.to_value());
        if let Some(i) = self.thumbs.get(&key) {
            return Some(i.clone());
        }
        let img = make(&p.s)?;
        self.thumbs.insert(key, img.clone());
        Some(img)
    }

    // ------------------------------------------------------------ 保存

    fn schedule_save(&mut self, cx: &mut Context<Self>) {
        let v = self.s.to_value();
        self.save_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(600)).await;
            this.update(cx, |_, cx| {
                run(cx, move |b| b.save_last(v)).detach();
            })
            .ok();
        }));
    }

    // ------------------------------------------------------------ 知らせ

    /// 右下の知らせ（action の「元に戻す」は undo を渡したとき）。
    pub(crate) fn say(&mut self, text: impl Into<String>, err: bool, cx: &mut Context<Self>) {
        self.say_with(text, err, None, cx);
    }

    fn say_with(&mut self, text: impl Into<String>, err: bool, undo: Option<Undo>, cx: &mut Context<Self>) {
        let (slot, secs) = match (&undo, err) {
            (Some(_), _) => (UNDOABLE, 8000),
            (None, true) => (0, 5000),
            (None, false) => (0, 2600),
        };
        self.set_toast(slot, Some(Toast { text: text.into(), err, undo }), cx);
        self.toast_tasks[slot] = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(secs)).await;
            this.update(cx, |me, cx| me.set_toast(slot, None, cx)).ok();
        }));
    }

    /// 知らせを替える。消した画像は、「元に戻す」が出ている間だけ持つ。
    fn set_toast(&mut self, slot: usize, next: Option<Toast>, cx: &mut Context<Self>) {
        let shots = |t: &Option<Toast>| t.as_ref().is_some_and(|t| matches!(t.undo, Some(Undo::Shots(_))));
        if shots(&self.toasts[slot]) && !shots(&next) {
            self.capture.update(cx, |v, cx| v.forget(cx));
        }
        self.toasts[slot] = next;
        cx.notify();
    }

    // ------------------------------------------------------------ 書き出し（コピー・保存）

    fn file_base(&self) -> String {
        let s = &self.s;
        match s.kind {
            Kind::Date => format!("日付印_{}_{}", s.name, s.stamp_date(chrono::Local::now().date_naive()).format("%Y%m%d")),
            Kind::Square => format!("角印_{}", s.square),
            Kind::Mitome => format!("認印_{}", s.name),
        }
    }

    /// 裏の糸で絵（PNG）を作ってクリップボードへ置き（窓が置けなければ、画面の仕組みで置く）、結果を知らせる。
    /// aloud: 窓が隠れていても分かるよう、窓の知らせにも出す。
    pub(crate) fn copy_out(
        &mut self,
        draw: impl FnOnce() -> Res<Vec<u8>> + Send + 'static,
        dpi: u32,
        done: String,
        aloud: bool,
        cx: &mut Context<Self>,
    ) {
        self.ask(
            cx,
            move |b| {
                let png = draw()?;
                Ok(b.copy_png(png.clone(), dpi)?.is_none().then_some(png))
            },
            move |me, r, cx| {
                let (text, err) = match r {
                    Ok(left) => {
                        put_on_clipboard(left, cx);
                        (done, false)
                    }
                    Err(e) => (format!("コピーできませんでした：{e}"), true),
                };
                if aloud {
                    api(cx).0.notify(&text);
                }
                me.say(text, err, cx);
            },
        );
    }

    /// 裏の糸で絵（PNG）を作って保存先へ書き、結果を知らせる。
    pub(crate) fn save_out(
        &mut self,
        draw: impl FnOnce() -> Res<Vec<u8>> + Send + 'static,
        dpi: u32,
        name: Option<String>,
        to: Folder,
        cx: &mut Context<Self>,
    ) {
        let shot = self.capture.read(cx).open_id().filter(|_| to == Folder::Capture);
        self.ask(
            cx,
            move |b| b.save_png(draw()?, name.as_deref(), dpi, to),
            move |me, r, cx| match r {
                Ok(path) => {
                    if let Some(id) = shot {
                        me.capture.update(cx, |v, cx| v.mark_saved(id, cx));
                    }
                    me.say(saved_text(&path), false, cx)
                }
                Err(e) => me.say(format!("保存できませんでした：{e}"), true, cx),
            },
        );
    }

    pub fn copy_stamp(&mut self, cx: &mut Context<Self>) {
        let s = self.s.clone();
        self.copy_out(move || export_png(&s), self.s.dpi, "コピーしました。貼り付け先で Ctrl+V".into(), false, cx);
    }

    pub(crate) fn save_stamp(&mut self, cx: &mut Context<Self>) {
        let s = self.s.clone();
        self.save_out(move || export_png(&s), self.s.dpi, Some(self.file_base()), Folder::Stamp, cx);
    }

    // ------------------------------------------------------------ 画面の切り替えと、画面キャプチャ

    /// 画面を切り替える。
    pub(crate) fn go(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        if self.page == Page::Admin && page != Page::Admin {
            self.admin.update(cx, |v, _| v.hide());
        }
        self.page = page;
        self.menu = None;
        self.sync_capture(cx);
        window.focus(&self.focus.clone(), cx);
        cx.notify();
    }

    /// PDF に押す画面を見ているか。
    pub(crate) fn in_press(&self) -> bool {
        self.page == Page::Stamp && self.pressing
    }

    /// PDF に押す画面を開く（まだ PDF が無ければ、選ぶ窓も出す）。
    pub(crate) fn go_press(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.pressing = true;
        self.go(Page::Stamp, window, cx);
        if self.press.read(cx).open.is_none() {
            self.pick_pdf(window, cx);
        }
    }

    /// PDF を選ぶ窓を出し、選んだ物を開く。
    fn pick_pdf(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(pick_one(false, "印を押す PDF を選ぶ"));
        cx.spawn_in(window, async move |this, cx| {
            let Some(path) = first_path(rx.await) else { return };
            this.update_in(cx, |me, window, cx| me.open_pdf(path, window, cx)).ok();
        })
        .detach();
    }

    /// PDF を開いて、押す画面を出す（窓に落としたときも）。
    pub fn open_pdf(&mut self, path: std::path::PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.pressing = true;
        self.go(Page::Stamp, window, cx);
        self.press.update(cx, |v, cx| v.load(path, cx));
    }

    fn on_press(&mut self, ev: &press::Event, window: &mut Window, cx: &mut Context<Self>) {
        match ev {
            press::Event::Pick => self.pick_pdf(window, cx),
            press::Event::Say(text, err) => self.say(text.clone(), *err, cx),
            press::Event::Closed(name) => self.say_with(format!("保存していない「{name}」を閉じました"), false, Some(Undo::Paper), cx),
            press::Event::Back => {
                self.pressing = false;
                cx.notify();
            }
        }
    }

    /// 管理の画面を開く（tab: 見せる面）。
    pub fn open_admin(&mut self, tab: Option<Tab>, window: &mut Window, cx: &mut Context<Self>) {
        self.dialog = Dialog::None;
        self.go(Page::Admin, window, cx);
        self.admin.update(cx, |v, cx| {
            let tab = tab.unwrap_or(v.tab);
            v.show(tab, cx)
        });
    }

    /// 管理の画面を見られなくなったら、ホームへ戻す。
    pub(crate) fn leave_admin(&mut self, cx: &mut Context<Self>) {
        if self.page == Page::Admin {
            self.admin.update(cx, |v, _| v.hide());
            self.page = Page::Home;
        }
    }

    /// ショートカットキーの字（撮り方の順。使わない・ほかのアプリが使っていて効かない物は空）。
    pub(crate) fn hotkey_texts(&self) -> [String; 3] {
        Take::ALL.map(|t| {
            let k = t.action().key;
            let works = self.st["hotkeyProblems"][k].is_null();
            self.st[k].as_str().filter(|_| works).unwrap_or("").to_string()
        })
    }

    /// 画面キャプチャと PDF に押す画面に、登録した印（画面キャプチャにはショートカットキーも）を渡す。
    pub(crate) fn sync_capture(&mut self, cx: &mut Context<Self>) {
        let mut stamps = self.presets.clone();
        // いま作っている印は、登録した印と違うときだけ足す（同じ絵を 2 つ並べない）
        if stamps.iter().all(|p| presets::changed(&p.s, &self.s)) {
            stamps.push(Preset { name: "いま作っている印".into(), s: self.s.clone() });
        }
        let stamps: Vec<_> = stamps
            .into_iter()
            .map(|p| StampPick {
                thumb: self.thumb(&p),
                clear: self.picture("clear", &p, |s| imaging::clear(&imaging::stamp_at(s, 132))),
                name: p.name,
                s: p.s,
            })
            .collect();
        self.press.update(cx, |v, cx| {
            v.stamps = stamps.clone();
            cx.notify();
        });
        let keys = self.hotkey_texts();
        self.capture.update(cx, |v, cx| {
            (v.stamps, v.keys) = (stamps, keys);
            cx.notify();
        });
    }

    /// 画面を撮る（窓が隠れ、撮り終えたら書き込みの画面で戻る）。
    pub(crate) fn take(&mut self, t: Take, delay: u64, cx: &mut Context<Self>) {
        self.act(cx, move |b| b.capture(t, delay), |_, (), _| {});
    }

    /// 撮った物を受け取る（窓が渡す）: 並びに足してクリップボードへ置く。知らせは窓が出す（card）か、ここで出す（aloud）。→ 見本
    pub fn take_shot(&mut self, image: tiny_skia::Pixmap, scale: f32, aloud: bool, cx: &mut Context<Self>) -> Option<Taken> {
        let taken = self.put_shot(image, scale, aloud, cx);
        self.capture.update(cx, |v, _| v.trim());
        taken
    }

    /// 1 枚を並びに入れて開き、コピー（自動で保存なら保存も）する。
    fn put_shot(&mut self, image: tiny_skia::Pixmap, scale: f32, aloud: bool, cx: &mut Context<Self>) -> Option<Taken> {
        let thumb = self.capture.update(cx, |v, cx| v.add(image, scale, cx));
        self.page = Page::Capture;
        self.dialog = Dialog::None;
        self.sync_capture(cx);
        let view = self.capture.read(cx);
        let (doc, id) = view.doc().cloned().zip(view.open_id())?;
        self.keep_new_shot(id, doc, aloud, cx);
        cx.notify();
        Some(Taken { id, thumb, saving: self.auto_save() })
    }

    /// 撮ったばかりの 1 枚をクリップボードへ置き、「撮ったら自動で保存」なら保存もする。
    /// 失敗は必ず言う。できたことは、窓の札が言うので、aloud のときだけここで言う。
    fn keep_new_shot(&mut self, id: u64, doc: Doc, aloud: bool, cx: &mut Context<Self>) {
        let auto = self.auto_save();
        self.ask(
            cx,
            move |b| {
                let (png, dpi) = (doc.png()?, doc.dpi());
                let copied = b.copy_png(png.clone(), dpi);
                let file = auto.then(|| b.save_png(png.clone(), None, dpi, Folder::Capture));
                Ok((png, copied, file))
            },
            move |me, r, cx| {
                let (png, copied, file) = match r {
                    Ok(v) => v,
                    Err(e) => return me.say_new_shot(format!("コピーできませんでした：{e}"), true, aloud, cx),
                };
                let mut fails = vec![];
                let mut put = Auto::default();
                match copied {
                    Ok(mark) => {
                        put_on_clipboard(mark.is_none().then_some(png), cx);
                        put.copied = mark;
                    }
                    Err(e) => fails.push(format!("コピーできませんでした：{e}")),
                }
                match file {
                    Some(Ok(path)) => put.file = Some(path),
                    Some(Err(e)) => fails.push(format!("保存できませんでした：{e}")),
                    None => {}
                }
                let saved = put.file.is_some();
                let gone = me.capture.update(cx, |v, _| match v.find(id) {
                    Some(s) if !s.auto.dropped => {
                        (s.saved, s.auto) = (saved, std::mem::take(&mut put));
                        false
                    }
                    _ => true,
                });
                // 置き終える前に捨てられていた
                if gone {
                    return me.clear_auto(put, cx);
                }
                let done = if saved {
                    "コピーして、「画面キャプチャ」フォルダに保存しました"
                } else {
                    "画像をコピーしました。このまま Ctrl+V で貼れます"
                };
                match fails.is_empty() {
                    true if aloud => me.say(done, false, cx),
                    true => {}
                    false => me.say_new_shot(fails.join("。"), true, aloud, cx),
                }
            },
        );
    }

    /// 撮ったばかりの 1 枚の知らせ（窓が隠れているときは、窓の知らせで言う）。
    fn say_new_shot(&mut self, text: String, err: bool, aloud: bool, cx: &mut Context<Self>) {
        if aloud {
            self.say(text, err, cx);
        } else {
            api(cx).0.notify(&text);
        }
    }

    /// 撮ったら自動で保存するか（設定）。
    pub fn auto_save(&self) -> bool {
        self.st["autoSave"] == "on"
    }

    /// 撮り損ねを捨てる（右下の札から）: 並びから消し、撮ったときに自動で置いた物（コピー・保存したファイル）も片付ける。
    pub fn discard_shot(&mut self, id: u64, cx: &mut Context<Self>) {
        let put = self.capture.update(cx, |v, cx| {
            let put = std::mem::replace(&mut v.find(id)?.auto, Auto { dropped: true, ..Auto::default() });
            v.remove(&[id], cx);
            Some(put)
        });
        if let Some(put) = put {
            self.clear_auto(put, cx);
        }
    }

    /// 捨てた 1 枚を戻す（右下の札から）: 並びに戻し、もう 1 度コピー（自動で保存なら保存も）する
    pub fn undiscard_shot(&mut self, id: u64, cx: &mut Context<Self>) {
        let found = self.capture.update(cx, |v, _| {
            let s = v.find(id)?;
            s.auto = Auto::default();
            Some(s.doc.clone())
        });
        let Some(doc) = found else { return };
        self.undo(Undo::Shots(1), cx);
        self.keep_new_shot(id, doc, false, cx);
    }

    fn clear_auto(&mut self, put: Auto, cx: &mut Context<Self>) {
        self.ask(
            cx,
            move |b| b.discard(put.copied, put.file.as_deref()),
            |_, r, cx| {
                if let Err(e) = r {
                    api(cx).0.notify(&e);
                }
            },
        );
    }

    /// 1 枚を、いまの見た目のまま手前に留める（小さな窓）。
    pub fn pin_shot(&mut self, id: u64, cx: &mut Context<Self>) {
        let Some(doc) = self.capture.update(cx, |v, _| Some(v.find(id)?.doc.clone())) else { return };
        let (image, scale, dpi) = (Arc::new(doc.output()), doc.scale(), doc.dpi());
        let kept = image.clone();
        let on = move |act, cx: &mut gpui::App| {
            let image = kept.clone();
            crate::on_main(cx, |me, cx| match act {
                PinAct::Copy => me.copy_out(
                    move || ps_core::pngx::encode(&image, dpi),
                    dpi,
                    "留めた画像をコピーしました。Ctrl+V で貼れます".into(),
                    true,
                    cx,
                ),
                PinAct::Edit => me.edit_pinned(id, &image, scale, cx),
                PinAct::Close => {}
            });
        };
        // 画面を変えている途中なので、終わってから窓を開く
        cx.defer(move |cx| pin::open(image, scale, on, cx));
    }

    /// 留めた画像を書き込みの画面で開く（並びから外れていたら、留めた見た目で足す）。
    fn edit_pinned(&mut self, id: u64, image: &tiny_skia::Pixmap, scale: f32, cx: &mut Context<Self>) {
        self.page = Page::Capture;
        self.dialog = Dialog::None;
        self.capture.update(cx, |v, cx| match v.position(id) {
            Some(i) => v.open(i, cx),
            None => {
                v.add(image.clone(), scale, cx);
            }
        });
        self.sync_capture(cx);
        api(cx).0.show();
        cx.notify();
    }

    /// 書き込んだ画像をコピーする。
    fn copy_shot(&mut self, done: &str, cx: &mut Context<Self>) {
        let Some(doc) = self.capture.read(cx).doc().cloned() else { return };
        let dpi = doc.dpi();
        self.copy_out(move || doc.png(), dpi, done.into(), false, cx);
    }

    /// 撮った画像を保存し、窓が隠れていても分かるよう、窓の知らせで言う（右下の札から）。
    pub fn save_shot_aloud(&mut self, id: u64, cx: &mut Context<Self>) {
        let Some(doc) = self.capture.update(cx, |v, _| Some(v.find(id)?.doc.clone())) else { return };
        self.ask(
            cx,
            move |b| b.save_png(doc.png()?, None, doc.dpi(), Folder::Capture),
            move |me, r, cx| {
                if r.is_ok() {
                    me.capture.update(cx, |v, cx| v.mark_saved(id, cx));
                }
                let said = r.map_or_else(|e| format!("保存できませんでした：{e}"), |_| "「画面キャプチャ」フォルダに保存しました".into());
                api(cx).0.notify(&said);
            },
        );
    }

    /// 書き込んだ画像を保存する。
    pub fn save_shot(&mut self, cx: &mut Context<Self>) {
        let Some(doc) = self.capture.read(cx).doc().cloned() else { return };
        let dpi = doc.dpi();
        self.save_out(move || doc.png(), dpi, None, Folder::Capture, cx);
    }

    pub(crate) fn open_shot(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.capture.update(cx, |v, cx| v.open(i, cx));
        self.go(Page::Capture, window, cx);
    }

    /// 開いている 1 枚を並びから消す（自己診断）。
    pub fn remove_open_shot(&mut self, cx: &mut Context<Self>) {
        self.capture.update(cx, |v, cx| {
            if let Some(id) = v.open_id() {
                v.remove(&[id], cx);
            }
        });
    }

    /// 出ている「元に戻す」を押す（自己診断）。
    pub fn undo_last(&mut self, cx: &mut Context<Self>) {
        if let Some(u) = self.toasts[UNDOABLE].as_ref().and_then(|t| t.undo.clone()) {
            self.undo(u, cx);
        }
    }

    /// 撮った枚数（自己診断）。
    pub fn shot_count(&self, cx: &gpui::App) -> usize {
        self.capture.read(cx).shot_count()
    }

    fn on_capture(&mut self, ev: &capture::Event, cx: &mut Context<Self>) {
        match ev {
            capture::Event::Take(t, delay) => self.take(*t, *delay, cx),
            capture::Event::Copy => self.copy_shot("書き込んだ画像をコピーしました。貼り付け先で Ctrl+V", cx),
            capture::Event::Text(t) => {
                let n = t.chars().filter(|c| !c.is_whitespace()).count();
                if n > 0 {
                    cx.write_to_clipboard(ClipboardItem::new_string(t.clone()));
                }
                self.say(copied_text(n), false, cx);
            }
            capture::Event::Merged(image, scale) => {
                self.put_shot(image.as_ref().clone(), *scale, true, cx);
            }
            capture::Event::Pin(id) => self.pin_shot(*id, cx),
            capture::Event::Save => self.save_shot(cx),
            capture::Event::OpenFolder => self.open_folder(Folder::Capture, cx),
            capture::Event::Removed(n) => self.say_with(format!("撮った画像を {n} 枚消しました"), false, Some(Undo::Shots(*n)), cx),
        }
    }

    /// 名前の付いた印のコピー（知らせに名前を出す）。
    fn copy_named(&mut self, name: &str, s: Settings, aloud: bool, cx: &mut Context<Self>) {
        let dpi = s.dpi;
        self.copy_out(move || export_png(&s), dpi, format!("「{name}」をコピーしました。貼り付け先で Ctrl+V"), aloud, cx);
    }

    /// 登録した印を登録した形のままコピー（呼び出していなくても・変えている途中でも、登録した形）。
    pub(crate) fn copy_preset(&mut self, i: usize, aloud: bool, cx: &mut Context<Self>) {
        let Some(p) = self.presets.get(i).cloned() else { return };
        self.copy_named(&p.name, self.here(p.s), aloud, cx);
    }

    /// 通知領域・右クリックのメニューの「押すとコピー」: which = 登録した印の番号 | "last"（いま作っている印）。
    pub fn copy_for(&mut self, which: &str, cx: &mut Context<Self>) {
        if which == "last" {
            self.copy_named("いま作っている印", self.s.clone(), true, cx);
        } else if let Ok(i) = which.parse() {
            self.copy_preset(i, true, cx);
        }
    }

    // ------------------------------------------------------------ 登録した印

    /// 保存の形（解像度・地は印ごとの物ではない）。
    fn stored(&self) -> Settings {
        Settings { bg: String::new(), ..self.s.clone() }
    }

    /// 登録した印に、画面の側の値（解像度・プレビューの地）を重ねる。
    fn here(&self, s: Settings) -> Settings {
        Settings { dpi: self.s.dpi, bg: self.s.bg.clone(), ..s }
    }

    pub(crate) fn is_changed(&self) -> bool {
        match (&self.loaded, &self.base) {
            (Some(_), Some(b)) => presets::changed(b, &self.s),
            _ => false,
        }
    }

    pub(crate) fn load_preset(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = self.presets.get(i).cloned() else { return };
        self.s = self.here(p.s);
        known_font(&self.fonts, &mut self.s);
        self.loaded = Some(i);
        self.base = Some(self.s.clone());
        self.menu = None;
        self.changed(window, cx);
        self.say(format!("「{}」を呼び出しました", p.name), false, cx);
    }

    /// 並びを書く（失敗すれば知らせる）。done があれば成功の知らせ。
    fn save_presets(&mut self, list: Vec<Preset>, done: Option<String>, undo: Option<Undo>, cx: &mut Context<Self>) {
        self.presets = list;
        let v = presets::to_value(&self.presets);
        self.ask(
            cx,
            move |b| b.save_presets(v),
            |me, r, cx| match (r, done) {
                (Ok(()), Some(d)) => me.say_with(d, false, undo, cx),
                (Ok(()), None) => {}
                (Err(e), _) => me.say(format!("登録した印を書けませんでした：{e}"), true, cx),
            },
        );
        cx.notify();
    }

    pub(crate) fn overwrite_loaded(&mut self, cx: &mut Context<Self>) {
        let Some(i) = self.loaded else { return };
        let name = self.presets[i].name.clone();
        let next = presets::overwrite(&self.presets, i, &self.stored());
        self.base = Some(self.s.clone());
        match next {
            Ok(l) => self.save_presets(l, Some(format!("「{name}」に上書きしました")), None, cx),
            Err(e) => self.say(e, true, cx),
        }
    }

    /// 並びを変えたときに、呼び出した印の番号を追う（同じ印を指し続ける）。
    pub(crate) fn change_list(&mut self, next: Result<Vec<Preset>, String>, done: Option<String>, undoable: bool, cx: &mut Context<Self>) {
        let next = match next {
            Ok(n) => n,
            Err(e) => return self.say(e, true, cx),
        };
        let undo =
            undoable.then(|| Undo::Presets { list: self.presets.clone(), loaded: self.loaded, base: self.base.clone().map(Box::new) });
        if let Some(l) = self.loaded {
            let me = self.presets[l].clone();
            self.loaded = next.iter().position(|p| *p == me);
            if self.loaded.is_none() {
                self.base = None;
            }
        }
        self.save_presets(next, done, undo, cx);
    }

    pub(crate) fn undo(&mut self, u: Undo, cx: &mut Context<Self>) {
        match u {
            Undo::Presets { list, loaded, base } => {
                (self.loaded, self.base) = (loaded, base.map(|b| *b));
                self.set_toast(UNDOABLE, None, cx);
                self.save_presets(list, Some("元に戻しました".into()), None, cx);
            }
            Undo::Shots(_) => {
                self.capture.update(cx, |v, cx| v.restore(cx));
                self.set_toast(UNDOABLE, None, cx);
                self.say("元に戻しました", false, cx);
            }
            Undo::Paper => {
                self.press.update(cx, |v, cx| v.restore(cx));
                self.set_toast(UNDOABLE, None, cx);
            }
        }
    }

    pub(crate) fn open_name_dialog(&mut self, rename: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
        self.renaming = rename;
        let text = match rename {
            Some(i) => self.presets[i].name.clone(),
            None if self.s.kind == Kind::Square => self.s.square.chars().take(8).collect(),
            None => format!("{} {}", self.s.kind.label(), self.s.name).chars().take(presets::NAME_MAX).collect(),
        };
        self.in_pname.update(cx, |st, cx| st.set_value(text, window, cx));
        self.menu = None;
        self.dialog = Dialog::Name;
        let f = self.in_pname.read(cx).focus_handle(cx);
        window.focus(&f, cx);
        cx.notify();
    }

    pub(crate) fn confirm_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.in_pname.read(cx).value().to_string();
        self.dialog = Dialog::None;
        match self.renaming.take() {
            Some(i) => {
                let old = self.presets[i].name.clone();
                match presets::rename(&self.presets, i, &name) {
                    Ok(next) if next[i].name != old => {
                        let done = format!("「{old}」を「{}」にしました", next[i].name);
                        self.save_presets(next, Some(done), None, cx);
                    }
                    Ok(_) => {}
                    Err(e) => self.say(e, true, cx),
                }
            }
            None => match presets::add(&self.presets, &name, &self.stored()) {
                Ok(next) => {
                    self.loaded = Some(next.len() - 1);
                    self.base = Some(self.s.clone());
                    let done = format!("「{}」を登録しました", next[next.len() - 1].name);
                    self.save_presets(next, Some(done), None, cx);
                }
                Err(e) => self.say(e, true, cx),
            },
        }
        window.focus(&self.focus.clone(), cx);
        cx.notify();
    }

    // ------------------------------------------------------------ 窓・キー

    pub(crate) fn close_top(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // 開いている一覧があればそれだけを、無ければ重ねた窓を閉じる
        let list = self.menu.take().is_some() || std::mem::take(&mut self.font_open) || std::mem::take(&mut self.more_open);
        if !list {
            self.dialog = Dialog::None;
            self.renaming = None;
        }
        window.focus(&self.focus.clone(), cx);
        cx.notify();
    }

    pub(crate) fn open_dialog(&mut self, d: Dialog, window: &mut Window, cx: &mut Context<Self>) {
        self.menu = None;
        self.dialog = d;
        match d {
            Dialog::Settings => {
                self.sync_settings_inputs(window, cx);
                self.read_next_name(cx);
            }
            Dialog::Check => self.ruler = imaging::ruler(300),
            _ => {}
        }
        cx.notify();
    }

    fn on_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let m = ev.keystroke.modifiers;
        let k = ev.keystroke.key.as_str();
        if let Some(which) = self.recording {
            self.record_key(which, ev, cx);
            cx.stop_propagation();
            return;
        }
        // 重ねた窓が出ていなければ、画面キャプチャのキー（書き込みの取り消し・コピー・保存など）はその画面が使う
        if self.page == Page::Capture && self.dialog == Dialog::None && self.capture.update(cx, |v, cx| v.key(ev, cx)) {
            cx.stop_propagation();
            return;
        }
        if self.st["me"]["ban"].is_object() {
            return;
        }
        if self.in_press() && self.dialog == Dialog::None && self.press.update(cx, |v, cx| v.key(ev, cx)) {
            cx.stop_propagation();
            return;
        }
        if k == "escape" && self.page == Page::Admin && self.dialog == Dialog::None && self.admin.update(cx, |v, cx| v.escape(cx)) {
            cx.stop_propagation();
            return;
        }
        if k == "escape" {
            self.me_open = false;
            self.close_top(window, cx);
            return;
        }
        if !(m.control || m.platform) {
            return;
        }
        match k {
            "enter" if self.page == Page::Stamp && !self.pressing => self.copy_stamp(cx),
            "s" if self.page == Page::Stamp && !self.pressing => self.save_stamp(cx),
            "0" => self.set_zoom(100, window, cx),
            "=" | "+" | ";" | "-" => {
                if let Some(v) = self.next_zoom(k != "-", window) {
                    self.set_zoom(v, window, cx);
                }
            }
            d => match presets::shortcut_index(d, self.presets.len()) {
                Some(i) => self.copy_preset(i, false, cx),
                None => return,
            },
        }
        cx.stop_propagation();
    }

    // ------------------------------------------------------------ 窓の答え

    /// 起動の知らせ（写せなかった等）。
    pub(crate) fn notes(&self) -> Vec<(String, String)> {
        let mut out = Vec::new();
        let u = &self.st["update"];
        if self.st["me"]["update"].is_object() {
            out.push(("order".to_string(), String::new()));
        } else if u["state"] == "ready" && !self.hidden_notes.contains("update") {
            out.push(("update".to_string(), String::new()));
        }
        if self.st["shortcut"]["ask"] == true && !self.hidden_notes.contains("shortcut") {
            out.push(("shortcut".to_string(), String::new()));
        }
        for (i, t) in self.st["notes"].as_array().into_iter().flatten().enumerate() {
            let id = format!("n{i}");
            if !self.hidden_notes.contains(&id) {
                out.push((id, t.as_str().unwrap_or("").to_string()));
            }
        }
        out
    }

    /// 窓から更新の状態が届いた。
    pub fn set_update(&mut self, u: Value, cx: &mut Context<Self>) {
        self.st["update"] = u;
        cx.notify();
    }

    /// 保存していない物（撮った画像・印を押した PDF）をすべて保存する（更新で開き直す前に。どちらもアプリを終えると消えるため）。
    /// 1 つ失敗しても残りは保存し、始めの失敗を言葉で返す（開き直さずに、これを見せる）。
    pub fn save_unsaved(&mut self, cx: &mut Context<Self>) -> Result<(), String> {
        let backend = api(cx).0;
        let mut all = self.press.update(cx, |v, _| v.save_now(&*backend));
        self.capture.update(cx, |v, _| {
            for s in v.shots.iter_mut().filter(|s| !s.saved) {
                let r = s.doc.png().and_then(|png| backend.save_png(png, None, s.doc.dpi(), Folder::Capture));
                s.saved = r.is_ok();
                all = std::mem::replace(&mut all, Ok(())).and(r.map(|_| ()));
            }
        });
        all.map_err(|e| format!("保存できない物があるので、開き直していません：{e}"))
    }

    /// いまの印の設定（撮影・試験・自己診断が見る）。
    pub fn current_settings(&self) -> &Settings {
        &self.s
    }

    /// プレビューの絵ができているか（自己診断）。
    pub fn has_preview(&self) -> bool {
        self.preview.is_some()
    }

    /// いま出ている知らせの字と、失敗の知らせか（自己診断）。
    pub fn toast_text(&self) -> Option<(String, bool)> {
        self.toasts.iter().flatten().next().map(|t| (t.text.clone(), t.err))
    }

    /// 窓が出た（通知領域から前に出した）: 日付が変わっていれば描き直す。
    pub fn on_shown(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.s.kind == Kind::Date && self.s.date_auto {
            self.changed(window, cx);
        }
    }
}

impl Render for MainView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.ensure_preview(window, cx);
        self.capture.update(cx, |v, _| v.sweep(window));
        self.press.update(cx, |v, _| v.sweep(window));
        let m = self.metrics(window);
        let notes = self.notes();
        div()
            .id("root")
            .key_context("PonMain")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| this.on_key(ev, window, cx)))
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(pal::BG))
            .text_color(rgb(pal::TEXT))
            .text_size(u(fs::MD))
            .font_family(theme::ui_font())
            .on_drop(cx.listener(|this, files: &ExternalPaths, window, cx| {
                if let Some(p) = files.paths().first() {
                    this.open_pdf(p.clone(), window, cx);
                }
            }))
            .child(self.header(window, cx))
            .when(!notes.is_empty(), |d| d.child(self.notices(notes, cx)))
            .child(match self.page {
                Page::Home => self.home(window, cx).into_any_element(),
                Page::Admin => div().flex().flex_1().w_full().min_h_0().child(self.admin.clone()).into_any_element(),
                Page::Capture => {
                    let done = self.toasts[0].as_ref().filter(|_| self.toast_place(0, cx) == ToastPlace::Tools);
                    let done = done.map(|t| t.text.clone().into());
                    self.capture.update(cx, |v, _| v.said = done);
                    let said = self.shot_toast(cx);
                    let view = self.capture.read(cx);
                    let strip = (view.shot_count() > 0).then(|| view.strip(&self.capture, said));
                    let paper = div().flex().flex_1().min_h_0().child(self.capture.clone());
                    div().flex().flex_col().flex_1().min_h_0().child(paper).children(strip).into_any_element()
                }
                Page::Stamp if self.pressing => {
                    let done = self.toasts[0].as_ref().filter(|_| self.toast_place(0, cx) == ToastPlace::Tools);
                    let done = done.map(|t| t.text.clone().into());
                    self.press.update(cx, |v, _| v.said = done);
                    div().flex().flex_1().w_full().min_h_0().child(self.press.clone()).into_any_element()
                }
                Page::Stamp => div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .child(self.rail(&m, window, cx))
                    .child(div().flex().flex_1().min_w_0().child(self.panel(&m, window, cx)).child(self.stage_area(&m, cx)))
                    .into_any_element(),
            })
            .children(self.dialog_overlay(window, cx))
            .children(self.ban_veil(cx))
            .child(self.toast_view(cx))
    }
}

impl MainView {
    // ------------------------------------------------------------ 見出しの帯

    /// 画面の切り替え（ホーム・画面キャプチャ・電子印）。
    fn tabs(&self, cx: &mut Context<Self>) -> impl IntoElement {
        // 「管理」は、管理する人と、いま開いている人にだけ出す
        let admin = self.admin_tab() || self.page == Page::Admin;
        seg().ml(u(10.)).children(Page::TABS.into_iter().filter(|t| t.0 != Page::Admin || admin).map(|(p, name, ic)| {
            let on = self.page == p;
            seg_btn(
                format!("tab-{name}"),
                div().flex().items_center().gap(u(6.)).child(icon(ic, 16.0, if on { pal::ACCENT } else { pal::MUTED })).child(name),
                on,
            )
            .px(u(14.))
            .on_click(cx.listener(move |this, _, window, cx| {
                // PDF に押している所で「電子印」を押したら、印を作る画面へ（開いた PDF は覚えている）
                if p == Page::Stamp && this.in_press() {
                    this.pressing = false;
                }
                if p == Page::Admin {
                    this.open_admin(None, window, cx)
                } else {
                    this.go(p, window, cx)
                }
            }))
        }))
    }

    fn header(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let version =
            self.st["info"]["version"].as_str().filter(|v| !v.is_empty()).map(|v| format!("ver {v}")).unwrap_or_else(|| "ver —".into());
        let (smallest, capped) = (self.next_zoom(false, window).is_none(), self.next_zoom(true, window).is_none());
        let ready = self.st["update"]["state"] == "ready";
        let narrow = self.view_size(window).0 < 1100.0;
        let zb = |id: &'static str, label: &'static str, off: bool| {
            div()
                .id(id)
                .flex()
                .items_center()
                .justify_center()
                .size(u(30.))
                .rounded(u(7.))
                .border_1()
                .border_color(rgb(pal::LINE))
                .bg(rgb(pal::PANEL))
                .text_size(u(16.))
                .when(off, |d| d.opacity(0.4))
                .when(!off, |d| d.cursor_pointer().hover(|s| s.border_color(rgb(pal::MUTED))))
                .child(label)
        };
        div()
            .flex()
            .flex_none()
            .items_center()
            .justify_between()
            .gap(u(12.))
            .px(u(16.))
            .py(u(10.))
            .bg(rgb(pal::PANEL))
            .border_b_1()
            .border_color(rgb(pal::LINE))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(u(8.))
                    .font_weight(FontWeight::BOLD)
                    .when_some(self.logo.clone(), |d, im| d.child(img(im).size(u(28.))))
                    .child(div().text_size(u(fs::LG)).child(brand().name.clone()))
                    .child(self.tabs(cx))
                    .child(
                        div()
                            .id("btnVersion")
                            .flex()
                            .items_center()
                            .gap(u(8.))
                            .h(u(30.))
                            .ml(u(2.))
                            .px(u(12.))
                            .rounded_full()
                            .border_1()
                            .border_color(rgb(pal::CHIP_LINE))
                            .bg(rgb(pal::PANEL))
                            .text_size(u(fs::SM))
                            .cursor_pointer()
                            .hover(|s| s.border_color(rgb(pal::MUTED)))
                            .tooltip(tip("更新履歴を見る"))
                            .on_click(cx.listener(|this, _, window, cx| this.open_dialog(Dialog::History, window, cx)))
                            .child(div().font_weight(FontWeight::BOLD).child(version))
                            .child(div().font_weight(FontWeight::NORMAL).text_color(rgb(pal::FOCUS)).child("更新履歴")),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(u(12.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(u(4.))
                            .text_size(u(fs::SM))
                            .when(!narrow, |d| d.child(div().mr(u(4.)).child("画面の文字")))
                            .child(zb("btnZoomOut", "−", smallest).tooltip(tip("小さく（Ctrl＋−）")).on_click(cx.listener(
                                |this, _, window, cx| {
                                    if let Some(v) = this.next_zoom(false, window) {
                                        this.set_zoom(v, window, cx);
                                    }
                                },
                            )))
                            .child(
                                div()
                                    .id("btnZoomReset")
                                    .min_w(u(50.))
                                    .h(u(30.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded(u(7.))
                                    .font_weight(FontWeight::BOLD)
                                    .cursor_pointer()
                                    .hover(|s| s.bg(rgb(pal::CHIP)))
                                    .tooltip(tip("押すと 100% に戻す（Ctrl＋0）"))
                                    .on_click(cx.listener(|this, _, window, cx| this.set_zoom(100, window, cx)))
                                    .child(format!("{}%", self.zoom)),
                            )
                            .child(
                                zb("btnZoomIn", "＋", capped)
                                    .tooltip(tip(if capped { ZOOM_CAPPED } else { "大きく（Ctrl＋＋）" }))
                                    .on_click(cx.listener(|this, _, window, cx| match this.next_zoom(true, window) {
                                        Some(v) => this.set_zoom(v, window, cx),
                                        None => this.say(ZOOM_CAPPED, false, cx),
                                    })),
                            ),
                    )
                    .children(self.me_chip(window, cx))
                    .child(
                        btn_small("btnSettings", if ready { "設定　● 新しい版" } else { "設定" })
                            .tooltip(tip("保存先・解像度・常駐・更新"))
                            .on_click(cx.listener(|this, _, window, cx| this.open_dialog(Dialog::Settings, window, cx))),
                    ),
            )
    }

    // ------------------------------------------------------------ 起動の知らせ

    /// 管理者が、配っている版をおすすめにしているか。
    fn urged(&self) -> bool {
        self.st["update"]["distributed"]["recommended"].is_object()
    }

    /// 更新の知らせを引っ込める。おすすめの更新は、少ししたらまた出す。
    fn later(&mut self, cx: &mut Context<Self>) {
        self.hidden_notes.insert("update".into());
        if self.urged() {
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(AGAIN).await;
                this.update(cx, |me, cx| {
                    me.hidden_notes.remove("update");
                    cx.notify();
                })
                .ok();
            })
            .detach();
        }
        cx.notify();
    }

    fn notices(&self, notes: Vec<(String, String)>, cx: &mut Context<Self>) -> impl IntoElement {
        let ready = ver_text(self.st["update"]["ready"].as_str().unwrap_or(""));
        let urged = self.urged();
        div().flex().flex_col().flex_none().gap(u(6.)).px(u(16.)).py(u(8.)).children(notes.into_iter().map(|(id, text)| {
            if id == "order" {
                return self.order_notice(cx).unwrap_or_else(|| div().into_any_element());
            }
            let (mark, tone, body): (&str, u32, String) = match id.as_str() {
                "update" if urged => (
                    "★",
                    pal::WARN,
                    format!("管理者のおすすめ: 新しい版 {ready} に更新してください。開き直すと入れ替わります（撮った画像と印を押した PDF は、先に保存します）。"),
                ),
                "update" => (
                    "↑",
                    pal::FOCUS,
                    format!("新しい版 {ready} があります。開き直すと入れ替わります（撮った画像と印を押した PDF は、先に保存します）。"),
                ),
                "shortcut" => ("★", pal::FOCUS, "デスクトップとスタートに PonStamp のショートカットを作りますか？".into()),
                _ => ("!", pal::ACCENT, text),
            };
            let hide = |id: String| {
                cx.listener(move |this, _, _, cx| {
                    this.hidden_notes.insert(id.clone());
                    cx.notify();
                })
            };
            let mut acts = div().flex().items_center().gap(u(6.));
            match id.as_str() {
                "update" => {
                    acts = acts
                        .child(
                            btn_primary_small("noteApply", "開き直して更新する")
                                .on_click(cx.listener(|this, _, _, cx| this.update_apply(cx))),
                        )
                        .child(btn_quiet("noteLater", if urged { "4 時間後にまた知らせる" } else { "あとで" }).on_click(cx.listener(|this, _, _, cx| this.later(cx))));
                }
                "shortcut" => {
                    acts = acts
                        .child(btn_primary_small("noteMake", "作る").on_click(cx.listener(|this, _, _, cx| this.shortcut_make(cx))))
                        .child(btn_quiet("noteSkip", "今回は作らない").on_click(hide(id.clone())))
                        .child(btn_quiet("noteNever", "今後たずねない").on_click(cx.listener(|this, _, _, cx| this.shortcut_decline(cx))));
                }
                _ => acts = acts.child(btn_quiet(format!("noteClose{id}"), "閉じる").on_click(hide(id.clone()))),
            }
            div()
                .flex()
                .items_center()
                .gap(u(10.))
                .px(u(12.))
                .py(u(8.))
                .rounded(u(9.))
                .border_1()
                .border_color(rgb(tone))
                .bg(rgb(pal::PANEL))
                .text_size(u(fs::SM))
                .child(div().font_weight(FontWeight::BOLD).text_color(rgb(tone)).child(mark))
                .child(div().flex_1().child(body))
                .child(acts)
                .into_any_element()
        }))
    }

    // ------------------------------------------------------------ 右下の知らせ

    /// 知らせを出す所。書き込んでいる画像・並びに重ならず、押した物のそばになるように決める。
    fn toast_place(&self, slot: usize, cx: &gpui::App) -> ToastPlace {
        let Some(t) = &self.toasts[slot] else { return ToastPlace::Corner };
        let editing = (self.page == Page::Capture && self.shot_count(cx) > 0) || (self.in_press() && self.press.read(cx).open.is_some());
        match t.undo {
            Some(Undo::Shots(_)) if self.page == Page::Capture && editing || self.page == Page::Home => ToastPlace::Shots,
            // 失敗は全部の字を読めるよう、折り返せる右下に出す
            None if editing && !t.err => ToastPlace::Tools,
            _ => ToastPlace::Corner,
        }
    }

    /// 撮った画像の並びの中に出す、消した知らせ（並びのそばなので、枚数だけを短く言う）。
    pub(crate) fn shot_toast(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let t = self.toasts[UNDOABLE].as_ref().filter(|_| self.toast_place(UNDOABLE, cx) == ToastPlace::Shots)?;
        let text = match t.undo {
            Some(Undo::Shots(n)) => format!("{n} 枚消しました"),
            _ => t.text.clone(),
        };
        Some(self.toast_card(t, text, cx))
    }

    /// 画面の右下に重ねる知らせ。
    fn toast_view(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let mut list = vec![];
        for slot in [UNDOABLE, 0] {
            if self.toast_place(slot, cx) == ToastPlace::Corner {
                list.extend(self.toasts[slot].as_ref().map(|t| self.toast_card(t, t.text.clone(), cx)));
            }
        }
        // 並び（撮った画像は下・PDF のページは右）には重ねない
        let (right, bottom) = match self.page {
            Page::Capture if self.shot_count(cx) > 0 => (0.0, capture::STRIP),
            _ if self.in_press() => (press::PAGES, 0.0),
            _ => (0.0, 0.0),
        };
        div().absolute().bottom(u(14. + bottom)).right(u(24. + right)).flex().flex_col().items_end().gap(u(8.)).children(list)
    }

    fn toast_card(&self, t: &Toast, text: String, cx: &mut Context<Self>) -> AnyElement {
        let card = toast_box(t.err).flex_none().child(div().min_w_0().child(text));
        let Some(undo) = t.undo.clone() else { return card.into_any_element() };
        let back = div()
            .id("toastAct")
            .flex_none()
            .px(u(10.))
            .py(u(3.))
            .rounded(u(6.))
            .border_1()
            .border_color(rgb(pal::TOAST_LINE))
            .font_weight(FontWeight::BOLD)
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, _, cx| this.undo(undo.clone(), cx)))
            .child("元に戻す");
        card.py(u(6.)).child(back).into_any_element()
    }
}

/// 窓へ頼む小さな仕事（結果は知らせで言う）。
impl MainView {
    /// 裏の糸で窓に頼み、結果（失敗も）を画面の糸で受ける。
    pub(crate) fn ask<T: Send + 'static>(
        &mut self,
        cx: &mut Context<Self>,
        work: impl FnOnce(&dyn Backend) -> Res<T> + Send + 'static,
        done: impl FnOnce(&mut Self, Res<T>, &mut Context<Self>) + 'static,
    ) {
        crate::api::ask(cx, work, done);
    }

    /// `ask` のうち、失敗はその文を知らせるだけでよい物。
    pub(crate) fn act<T: Send + 'static>(
        &mut self,
        cx: &mut Context<Self>,
        work: impl FnOnce(&dyn Backend) -> Res<T> + Send + 'static,
        done: impl FnOnce(&mut Self, T, &mut Context<Self>) + 'static,
    ) {
        self.ask(cx, work, |me, r, cx| match r {
            Ok(v) => done(me, v, cx),
            Err(e) => me.say(e, true, cx),
        });
    }

    pub fn open_folder(&mut self, which: Folder, cx: &mut Context<Self>) {
        self.act(cx, move |b| b.open_folder(which), |_, (), _| {});
    }

    pub(crate) fn update_apply(&mut self, cx: &mut Context<Self>) {
        // 保存できない物があれば、開き直さずに言う（黙って消さない）
        if let Err(e) = self.save_unsaved(cx) {
            return self.say(e, true, cx);
        }
        self.act(cx, |b| b.update_apply(), |_, (), _| {});
    }

    pub(crate) fn shortcut_make(&mut self, cx: &mut Context<Self>) {
        self.act(
            cx,
            |b| b.shortcut_make(),
            |me, r, cx| {
                me.st["shortcut"]["ask"] = json!(false);
                me.st["shortcut"]["links"] = r["made"].clone();
                let problems = strings(&r["problems"]);
                if problems.is_empty() {
                    me.say("ショートカットを作りました", false, cx);
                } else {
                    me.say(format!("作れなかった所: {}", problems.join("・")), true, cx);
                }
            },
        );
    }

    pub(crate) fn shortcut_decline(&mut self, cx: &mut Context<Self>) {
        self.st["shortcut"]["ask"] = json!(false);
        self.act(cx, |b| b.shortcut_decline(), |_, _, _| {});
        cx.notify();
    }

    /// 窓の答え（load）を読み直す。
    pub fn refresh(&mut self, st: Value, cx: &mut Context<Self>) {
        self.st = st;
        self.sync_order(cx);
        self.sync_capture(cx);
        cx.notify();
    }
}
