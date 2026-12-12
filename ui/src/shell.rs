//! 画面の枠組みと状態（版 1.5 までの app/js/app.js と index.html の骨組み）。
//!
//! 画面は 1 つの `MainView` が持つ。見出しの帯・左の帯（登録した印）・入力の列・印と「大きさと風合い」・重ねて出す窓（設定・更新履歴・
//! 大きさの確かめ・登録名）・右下の知らせ。描く部分は panel.rs・stage.rs・rail.rs・dialogs.rs・settings.rs に分けてある。

use crate::api::{api, run};
use crate::imaging::{self, Ground};
use crate::theme::{self, fs, pal, u};
use crate::widgets::{btn_primary_small, btn_quiet, btn_small, tip};
use gpui::prelude::*;
use gpui::Focusable;
use gpui::{
    div, rgb, App, ClipboardItem, Context, Entity, FocusHandle, FontWeight, Image, ImageFormat, IntoElement, KeyDownEvent, RenderImage,
    Task, Window,
};
use gpui_component::color_picker::{ColorPickerEvent, ColorPickerState};
use gpui_component::input::{InputEvent, InputState};
use gpui_component::slider::{SliderEvent, SliderState, SliderValue};
use ps_core::presets::{self, Preset};
use ps_core::stamp::settings::{FONT_CANDIDATES, KASURE_DEFAULT};
use ps_core::stamp::{export_png, FontBook, Kind, Settings};
use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

/// 画面の文字の大きさの段（%）。
pub const ZOOM_STEPS: [u32; 5] = [90, 100, 110, 125, 140];
/// 窓の最小の大きさ（exe の min_inner_size と同じ）。画面の倍率で拡大した後がこれを下回らない所までが上限。
const MIN_VIEW: (f32, f32) = (900.0, 620.0);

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

/// 元に戻すための控え（登録した印の並び・呼び出した印・その控え）。
#[derive(Clone)]
pub struct Undo {
    list: Vec<Preset>,
    loaded: Option<usize>,
    base: Option<Settings>,
}

/// 右下の知らせ。
pub struct Toast {
    pub text: String,
    pub err: bool,
    pub undo: Option<Undo>,
}

pub struct MainView {
    pub(crate) focus: FocusHandle,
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
    pub(crate) toast: Option<Toast>,
    toast_task: Option<Task<()>>,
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
    pub(crate) in_source: Entity<InputState>,
    pub(crate) in_relf: Entity<InputState>,
    pub(crate) in_verf: Entity<InputState>,
    pub(crate) in_color: Entity<ColorPickerState>,
    // つまみ（印の大きさ・字の大きさ・枠の太さ・字の太さ・かすれ・傾き）
    pub(crate) sl: [Entity<SliderState>; 6],
    // 絵
    pub(crate) preview: Option<Arc<RenderImage>>,
    preview_side: u32,
    want_side: u32,
    preview_task: Option<Task<()>>,
    pub(crate) thumbs: HashMap<String, Arc<RenderImage>>,
    save_task: Option<Task<()>>,
    // 設定の窓
    pub(crate) release: Option<Value>,
    pub(crate) release_busy: bool,
    pub(crate) probe_msg: Option<(bool, String)>,
    pub(crate) armed_remove: Option<String>,
    pub(crate) dist_open: bool,
    pub(crate) ruler: Option<Arc<RenderImage>>,
    pub(crate) changelog: Vec<Value>,
}

/// 画面の寸法（窓の大きさと画面の倍率で決まる。論理 px・倍率を割った後）。
pub struct Metrics {
    pub w: f32,
    pub h: f32,
    pub rail: f32,
    pub panel: f32,
    /// 印の並び（印・寸法・コピー）の幅 = 印の舞台の一辺
    pub stage: f32,
    pub wide_rail: bool,
}

const SL_SIZE: usize = 0;
const SL_TEXT: usize = 1;
const SL_BORDER: usize = 2;
const SL_BOLD: usize = 3;
const SL_KASURE: usize = 4;
#[allow(dead_code)]
const SL_TILT: usize = 5;

fn text_input(window: &mut Window, cx: &mut Context<MainView>, placeholder: &str) -> Entity<InputState> {
    cx.new(|cx| InputState::new(window, cx).placeholder(placeholder.to_string()))
}

fn slider(min: f32, max: f32, step: f32, v: f64, cx: &mut Context<MainView>) -> Entity<SliderState> {
    cx.new(|_| SliderState::new().min(min).max(max).step(step).default_value(v as f32))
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
        if !fonts.iter().any(|(f, _)| *f == s.font) {
            s.font = fonts[0].0.clone();
        }
        let zoom = st["zoom"].as_str().and_then(|v| v.parse::<u32>().ok()).filter(|v| ZOOM_STEPS.contains(v)).unwrap_or(100);
        theme::set_zoom(zoom);
        theme::apply(cx);
        let (lo, hi) = s.kind.range();
        let cur = s.size();
        let sl = [
            slider(lo.min(cur) as f32, hi.max(cur) as f32, 0.5, cur, cx),
            slider(60.0, s.kind.text_max() as f32, 5.0, s.text_size, cx),
            slider(1.5, 9.0, 0.5, s.border, cx),
            slider(0.0, 10.0, 1.0, s.bold, cx),
            slider(0.0, 100.0, 5.0, s.kasure, cx),
            slider(-15.0, 15.0, 1.0, s.tilt, cx),
        ];
        let changelog = serde_json::from_str::<Value>(include_str!("../../app/version.json"))
            .ok()
            .and_then(|v| v["changelog"].as_array().cloned())
            .unwrap_or_default();
        let mut me = MainView {
            focus: cx.focus_handle(),
            in_dept: text_input(window, cx, "例：総務課"),
            in_name: text_input(window, cx, "例：山田"),
            in_square: text_input(window, cx, "例：株式会社見本之印"),
            in_date: text_input(window, cx, "2026-11-04"),
            in_tpl: text_input(window, cx, "例：yyyy/m/d"),
            in_size: text_input(window, cx, "mm"),
            in_pname: text_input(window, cx, ""),
            in_out: text_input(window, cx, "PNG の保存先フォルダ"),
            in_source: text_input(window, cx, "例: \\\\server\\共有\\Releases"),
            in_relf: text_input(window, cx, "PonStamp"),
            in_verf: text_input(window, cx, "versions"),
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
            toast: None,
            toast_task: None,
            hidden_notes: HashSet::new(),
            own_date: false,
            preview: None,
            preview_side: 0,
            want_side: 0,
            preview_task: None,
            thumbs: HashMap::new(),
            save_task: None,
            release: None,
            release_busy: false,
            probe_msg: None,
            armed_remove: None,
            dist_open: false,
            ruler: None,
            changelog,
        };
        me.bind(window, cx);
        me.bind_settings(window, cx);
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
        let date = if s.date_auto || s.date.is_empty() { chrono::Local::now().format("%Y-%m-%d").to_string() } else { s.date.clone() };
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
        let (lo, hi) = s.kind.range();
        let cur = s.size();
        let vals = [s.size(), s.text_size.min(s.kind.text_max()), s.border, s.bold, s.kasure, s.tilt];
        for (i, v) in vals.into_iter().enumerate() {
            let sl = self.sl[i].clone();
            sl.update(cx, |st, cx| {
                if i == SL_SIZE {
                    st.set_min(lo.min(cur) as f32, window, cx);
                    st.set_max(hi.max(cur) as f32, window, cx);
                }
                if i == SL_TEXT {
                    st.set_max(s.kind.text_max() as f32, window, cx);
                }
                if (f64::from(st.value().start()) - v).abs() > 1e-6 {
                    st.set_value(SliderValue::Single(v as f32), window, cx);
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

    pub(crate) fn metrics(&self, window: &Window) -> Metrics {
        let z = self.zoom as f32 / 100.0;
        let vs = window.viewport_size();
        let (w, h) = (f32::from(vs.width) / z, f32::from(vs.height) / z);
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
        Metrics { w, h, rail, panel, stage, wide_rail }
    }

    /// 画面の倍率の段のうち、いまの窓で使える物（100 は必ず入る）。
    pub(crate) fn zoom_steps(&self, window: &Window) -> Vec<u32> {
        let vs = window.viewport_size();
        let z = self.zoom as f32 / 100.0;
        let (w, h) = (f32::from(vs.width) / z, f32::from(vs.height) / z);
        let max = ((w / MIN_VIEW.0).min(h / MIN_VIEW.1) * self.zoom as f32).floor() as u32;
        ZOOM_STEPS.into_iter().filter(|&v| v <= max.max(100)).collect()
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
        let ground = if s.bg == "paper" { Ground::Flat(0xffffff) } else { Ground::Checker { a: pal::CK1, b: pal::CK2, cell } };
        self.preview_task = Some(cx.spawn_in(window, async move |this, cx| {
            let img = cx.background_executor().spawn(async move { imaging::preview(&s, side, ground) }).await;
            this.update_in(cx, |me, window, cx| {
                if let (Some(old), Some(_)) = (me.preview.take(), img.as_ref()) {
                    let _ = window.drop_image(old);
                }
                me.preview = img;
                me.preview_side = side;
                cx.notify();
            })
            .ok();
        }));
    }

    /// 登録した印の見本（札の地の色で描いた小さな絵。設定ごとに覚える）。
    pub(crate) fn thumb(&mut self, p: &Preset) -> Option<Arc<RenderImage>> {
        let key = p.s.to_value().to_string();
        if let Some(i) = self.thumbs.get(&key) {
            return Some(i.clone());
        }
        let img = imaging::thumb(&Settings { kasure: p.s.kasure, ..p.s.clone() }, 144, pal::PANEL)?;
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
        let long = undo.is_some();
        self.toast = Some(Toast { text: text.into(), err, undo });
        let secs = if long {
            8000
        } else if err {
            5000
        } else {
            2600
        };
        self.toast_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(secs)).await;
            this.update(cx, |me, cx| {
                me.toast = None;
                cx.notify();
            })
            .ok();
        }));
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

    /// PNG をクリップボードへ（窓が置けなければ、画面の仕組みで置く）。
    pub(crate) fn put_clipboard(png: Vec<u8>, dpi: u32, cx: &mut Context<Self>) -> Task<Result<(), String>> {
        let bytes = png.clone();
        let task = run(cx, move |b| b.copy_png(png, dpi));
        cx.spawn(async move |this, cx| {
            let native = task.await?;
            if !native {
                this.update(cx, |_, cx| cx.write_to_clipboard(ClipboardItem::new_image(&Image::from_bytes(ImageFormat::Png, bytes))))
                    .map_err(|e| e.to_string())?;
            }
            Ok(())
        })
    }

    pub fn copy_stamp(&mut self, cx: &mut Context<Self>) {
        let s = self.s.clone();
        cx.spawn(async move |this, cx| {
            let r = async {
                let png = cx.background_executor().spawn(async move { export_png(&s) }).await?;
                let dpi = this.read_with(cx, |me, _| me.s.dpi).map_err(|e| e.to_string())?;
                this.update(cx, |_, cx| Self::put_clipboard(png, dpi, cx)).map_err(|e| e.to_string())?.await
            }
            .await;
            this.update(cx, |me, cx| match r {
                Ok(()) => me.say("コピーしました。貼り付け先で Ctrl+V", false, cx),
                Err(e) => me.say(format!("コピーできませんでした：{e}"), true, cx),
            })
            .ok();
        })
        .detach();
    }

    pub(crate) fn save_stamp(&mut self, cx: &mut Context<Self>) {
        let (s, name) = (self.s.clone(), self.file_base());
        let dpi = s.dpi;
        cx.spawn(async move |this, cx| {
            let r: Result<String, String> = async {
                let png = cx.background_executor().spawn(async move { export_png(&s) }).await?;
                this.update(cx, |_, cx| run(cx, move |b| b.save_png(png, &name, dpi))).map_err(|e| e.to_string())?.await
            }
            .await;
            this.update(cx, |me, cx| match r {
                Ok(path) => me.say(format!("保存しました：{path}"), false, cx),
                Err(e) => me.say(format!("保存できませんでした：{e}"), true, cx),
            })
            .ok();
        })
        .detach();
    }

    /// 登録した印を登録した形のままコピー（呼び出していなくても・変えている途中でも、登録した形）。
    pub(crate) fn copy_preset(&mut self, i: usize, cx: &mut Context<Self>) {
        let Some(p) = self.presets.get(i).cloned() else { return };
        let s = Settings { dpi: self.s.dpi, bg: self.s.bg.clone(), ..p.s };
        cx.spawn(async move |this, cx| {
            let r = async {
                let png = cx.background_executor().spawn(async move { export_png(&s) }).await?;
                let dpi = this.read_with(cx, |me, _| me.s.dpi).map_err(|e| e.to_string())?;
                this.update(cx, |_, cx| Self::put_clipboard(png, dpi, cx)).map_err(|e| e.to_string())?.await
            }
            .await;
            this.update(cx, |me, cx| match r {
                Ok(()) => me.say(format!("「{}」をコピーしました。貼り付け先で Ctrl+V", p.name), false, cx),
                Err(e) => me.say(format!("コピーできませんでした：{e}"), true, cx),
            })
            .ok();
        })
        .detach();
    }

    // ------------------------------------------------------------ 登録した印

    /// 保存の形（解像度・地は印ごとの物ではない）。
    fn stored(&self) -> Settings {
        Settings { bg: String::new(), ..self.s.clone() }
    }

    pub(crate) fn is_changed(&self) -> bool {
        match (&self.loaded, &self.base) {
            (Some(_), Some(b)) => presets::changed(b, &self.s),
            _ => false,
        }
    }

    pub(crate) fn load_preset(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = self.presets.get(i).cloned() else { return };
        let mut s = Settings { bg: self.s.bg.clone(), dpi: self.s.dpi, ..p.s.clone() };
        if !self.fonts.iter().any(|(f, _)| *f == s.font) {
            s.font = self.fonts[0].0.clone();
        }
        self.s = s;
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
        cx.spawn(async move |this, cx| {
            let r = this.update(cx, |_, cx| run(cx, move |b| b.save_presets(v))).ok();
            let r = match r {
                Some(t) => t.await,
                None => return,
            };
            this.update(cx, |me, cx| match r {
                Ok(()) => {
                    if let Some(d) = done {
                        me.say_with(d, false, undo, cx);
                    }
                }
                Err(e) => me.say(format!("登録した印を書けませんでした：{e}"), true, cx),
            })
            .ok();
        })
        .detach();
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
        let undo = undoable.then(|| Undo { list: self.presets.clone(), loaded: self.loaded, base: self.base.clone() });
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
        self.loaded = u.loaded;
        self.base = u.base;
        self.toast = None;
        self.save_presets(u.list, Some("元に戻しました".into()), None, cx);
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
        if self.menu.take().is_some() || std::mem::take(&mut self.font_open) || std::mem::take(&mut self.more_open) {
        } else if self.dialog != Dialog::None {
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
            Dialog::Settings => self.sync_settings_inputs(window, cx),
            Dialog::Check => self.ruler = imaging::ruler(300),
            _ => {}
        }
        cx.notify();
    }

    fn on_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let m = ev.keystroke.modifiers;
        let k = ev.keystroke.key.as_str();
        if k == "escape" {
            self.close_top(window, cx);
            return;
        }
        if !(m.control || m.platform) {
            return;
        }
        let steps = self.zoom_steps(window);
        let pos = steps.iter().position(|&v| v == self.zoom).unwrap_or(0);
        match k {
            "enter" => self.copy_stamp(cx),
            "s" => self.save_stamp(cx),
            "0" => self.set_zoom(100, window, cx),
            "=" | "+" | ";" => {
                if let Some(&v) = steps.get(pos + 1) {
                    self.set_zoom(v, window, cx);
                }
            }
            "-" => {
                if pos > 0 {
                    self.set_zoom(steps[pos - 1], window, cx);
                }
            }
            d => match presets::shortcut_index(d, self.presets.len()) {
                Some(i) => self.copy_preset(i, cx),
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
        if u["state"] == "ready" && !self.hidden_notes.contains("update") {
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

    pub(crate) fn kasure_default() -> f64 {
        KASURE_DEFAULT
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
        self.toast.as_ref().map(|t| (t.text.clone(), t.err))
    }

    /// 窓が出た（通知領域から前に出した）: 日付が変わっていれば描き直す。
    pub fn on_shown(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.s.kind == Kind::Date && self.s.date_auto {
            self.changed(window, cx);
        }
    }

    /// 通知領域・右クリックのメニューの「押すとコピー」: which = 登録した印の番号 | "last"（いま作っている印）。
    /// 窓が隠れていても分かるよう、結果は窓の知らせにも出す。
    pub fn copy_for(&mut self, which: &str, cx: &mut Context<Self>) {
        let (name, s) = if which == "last" {
            ("いま作っている印".to_string(), self.s.clone())
        } else {
            match which.parse::<usize>().ok().and_then(|i| self.presets.get(i)) {
                Some(p) => (p.name.clone(), Settings { dpi: self.s.dpi, bg: self.s.bg.clone(), ..p.s.clone() }),
                None => return,
            }
        };
        cx.spawn(async move |this, cx| {
            let r = async {
                let png = cx.background_executor().spawn(async move { export_png(&s) }).await?;
                let dpi = this.read_with(cx, |me, _| me.s.dpi).map_err(|e| e.to_string())?;
                this.update(cx, |_, cx| Self::put_clipboard(png, dpi, cx)).map_err(|e| e.to_string())?.await
            }
            .await;
            this.update(cx, |me, cx| {
                let (text, err) = match r {
                    Ok(()) => (format!("「{name}」をコピーしました。貼り付け先で Ctrl+V"), false),
                    Err(e) => (format!("コピーできませんでした：{e}"), true),
                };
                api(cx).0.notify(&text);
                me.say(text, err, cx);
            })
            .ok();
        })
        .detach();
    }
}

impl Render for MainView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.ensure_preview(window, cx);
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
            .child(self.header(window, cx))
            .when(!notes.is_empty(), |d| d.child(self.notices(notes, cx)))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .child(self.rail(&m, window, cx))
                    .child(div().flex().flex_1().min_w_0().child(self.panel(&m, window, cx)).child(self.stage_area(&m, window, cx))),
            )
            .children(self.dialog_overlay(window, cx))
            .children(self.toast_view(cx))
    }
}

impl MainView {
    // ------------------------------------------------------------ 見出しの帯

    fn header(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let version =
            self.st["info"]["version"].as_str().filter(|v| !v.is_empty()).map(|v| format!("ver {v}")).unwrap_or_else(|| "ver —".into());
        let steps = self.zoom_steps(window);
        let pos = steps.iter().position(|&v| v == self.zoom).unwrap_or(0);
        let capped = pos + 1 >= steps.len();
        let ready = self.st["update"]["state"] == "ready";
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
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_center()
                            .size(u(26.))
                            .rounded_full()
                            .border_2()
                            .border_color(rgb(pal::ACCENT))
                            .text_color(rgb(pal::ACCENT))
                            .text_size(u(13.))
                            .child("印"),
                    )
                    .child("電子印メーカー")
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
                            .child(div().mr(u(4.)).child("画面の文字"))
                            .child(zb("btnZoomOut", "−", pos == 0).tooltip(tip("小さく（Ctrl＋−）")).on_click(cx.listener(
                                move |this, _, window, cx| {
                                    let st = this.zoom_steps(window);
                                    let p = st.iter().position(|&v| v == this.zoom).unwrap_or(0);
                                    if p > 0 {
                                        this.set_zoom(st[p - 1], window, cx);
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
                                    .tooltip(tip(if capped {
                                        "この窓の大きさでは、これより大きくできません（窓を広げると大きくできます）"
                                    } else {
                                        "大きく（Ctrl＋＋）"
                                    }))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        let st = this.zoom_steps(window);
                                        let p = st.iter().position(|&v| v == this.zoom).unwrap_or(0);
                                        match st.get(p + 1) {
                                            Some(&v) => this.set_zoom(v, window, cx),
                                            None => this.say(
                                                "この窓の大きさでは、これより大きくできません（窓を広げると大きくできます）",
                                                false,
                                                cx,
                                            ),
                                        }
                                    })),
                            ),
                    )
                    .child(
                        btn_small("btnSettings", if ready { "設定　● 新しい版" } else { "設定" })
                            .tooltip(tip("保存先・解像度・常駐・更新・配布"))
                            .on_click(cx.listener(|this, _, window, cx| this.open_dialog(Dialog::Settings, window, cx))),
                    ),
            )
    }

    // ------------------------------------------------------------ 起動の知らせ

    fn notices(&self, notes: Vec<(String, String)>, cx: &mut Context<Self>) -> impl IntoElement {
        let ready = self.st["update"]["ready"].as_str().map(|v| format!("ver {v}")).unwrap_or_default();
        div().flex().flex_col().flex_none().gap(u(6.)).px(u(16.)).py(u(8.)).children(notes.into_iter().map(|(id, text)| {
            let (mark, tone, body): (&str, u32, String) = match id.as_str() {
                "update" => (
                    "↑",
                    pal::FOCUS,
                    format!("新しい版 {ready} があります。開き直すと入れ替わります（いまの作業はそのまま覚えています）。"),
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
                        .child(btn_quiet("noteLater", "あとで").on_click(hide(id.clone())));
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
        }))
    }

    // ------------------------------------------------------------ 右下の知らせ

    fn toast_view(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let t = self.toast.as_ref()?;
        let undo = t.undo.clone();
        Some(
            div().absolute().bottom(u(24.)).right(u(24.)).child(
                div()
                    .id("toast")
                    .flex()
                    .items_center()
                    .gap(u(12.))
                    .max_w(u(520.))
                    .px(u(16.))
                    .py(u(10.))
                    .rounded(u(10.))
                    .bg(rgb(if t.err { 0x8a1c22 } else { 0x1d2330 }))
                    .text_color(rgb(0xffffff))
                    .text_size(u(fs::SM))
                    .shadow_lg()
                    .child(div().child(t.text.clone()))
                    .when_some(undo, |d, u_| {
                        d.child(
                            div()
                                .id("toastAct")
                                .px(u(10.))
                                .py(u(3.))
                                .rounded(u(6.))
                                .border_1()
                                .border_color(rgb(0xaab1bf))
                                .font_weight(FontWeight::BOLD)
                                .cursor_pointer()
                                .on_click(cx.listener(move |this, _, _, cx| this.undo(u_.clone(), cx)))
                                .child("元に戻す"),
                        )
                    }),
            ),
        )
    }
}

/// 窓へ頼む小さな仕事（結果は知らせで言う）。
impl MainView {
    pub(crate) fn act<T: Send + 'static>(
        &mut self,
        cx: &mut Context<Self>,
        work: impl FnOnce(&dyn crate::api::Backend) -> Result<T, String> + Send + 'static,
        done: impl FnOnce(&mut Self, T, &mut Context<Self>) + 'static,
    ) {
        let t = run(cx, work);
        cx.spawn(async move |this, cx| {
            let r = t.await;
            this.update(cx, |me, cx| match r {
                Ok(v) => done(me, v, cx),
                Err(e) => me.say(e, true, cx),
            })
            .ok();
        })
        .detach();
    }

    pub(crate) fn update_apply(&mut self, cx: &mut Context<Self>) {
        self.act(cx, |b| b.update_apply(), |_, (), _| {});
    }

    pub(crate) fn shortcut_make(&mut self, cx: &mut Context<Self>) {
        self.act(
            cx,
            |b| b.shortcut_make(),
            |me, r, cx| {
                me.st["shortcut"]["ask"] = json!(false);
                me.st["shortcut"]["links"] = r["made"].clone();
                let problems: Vec<String> =
                    r["problems"].as_array().into_iter().flatten().filter_map(|v| v.as_str().map(str::to_string)).collect();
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
        cx.notify();
    }
}

/// App から作るときの入口（lib.rs）。
pub fn new_view(window: &mut Window, cx: &mut App) -> Entity<MainView> {
    cx.new(|cx| MainView::new(window, cx))
}
