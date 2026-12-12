//! 印の設定（版 1.5 までの app/js/stamp.js の DEFAULTS・merge・TYPES・TEXT_SIZE と同じ決まり）。
//!
//! 保存（state.json の last・登録した印の s）は JSON のまま（キーの名前は前の版と同じ。store.rs）。ここはそれを型にして読み書きする。
//! 読むときは前の版の merge と同じ決まり: 既定の項目のうち、型が合う物だけを採り、足りない物・合わない物は既定のまま。

use super::datefmt::legacy_tpl;
use chrono::{Local, NaiveDate};
use serde_json::{json, Map, Value};

/// 印の種類。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Mitome,
    Date,
    Square,
}

impl Kind {
    pub const ALL: [Kind; 3] = [Kind::Mitome, Kind::Date, Kind::Square];

    /// 保存のキー（state.json の type・size のキー）。
    pub fn key(self) -> &'static str {
        match self {
            Kind::Mitome => "mitome",
            Kind::Date => "date",
            Kind::Square => "square",
        }
    }

    pub fn from_key(k: &str) -> Option<Kind> {
        Kind::ALL.into_iter().find(|t| t.key() == k)
    }

    pub fn label(self) -> &'static str {
        match self {
            Kind::Mitome => "認印",
            Kind::Date => "日付印",
            Kind::Square => "角印",
        }
    }

    /// よく使う大きさ（目盛り。mm）。
    pub fn sizes(self) -> &'static [f64] {
        match self {
            Kind::Mitome => &[9.0, 10.5, 12.0, 13.5, 15.0],
            Kind::Date => &[12.0, 15.0, 18.0, 21.0],
            Kind::Square => &[15.0, 18.0, 21.0, 24.0, 30.0],
        }
    }

    /// スライダーの幅（mm。打ち込めば 5〜60mm）。目盛りの少し外まで（目盛りの無い長い所を作らない）。
    pub fn range(self) -> (f64, f64) {
        match self {
            Kind::Mitome => (7.5, 16.5),
            Kind::Date => (10.5, 22.5),
            Kind::Square => (12.0, 33.0),
        }
    }

    /// 字の大きさ（%）の上限。字どうしは重ならず、字が枠の線に重なってよく、印の外形の外へは枠の太さの半分までしか出ず、
    /// 画像の端で切れない、いちばん大きい所（textsize の試験が見本ごとに測って確かめる）。
    pub fn text_max(self) -> f64 {
        match self {
            Kind::Mitome | Kind::Date => 125.0,
            Kind::Square => 115.0,
        }
    }
}

/// 字の大きさ（%）の下限。
pub const TEXT_MIN: f64 = 60.0;

/// 色の候補（名前・色）。
pub const COLORS: [(&str, &str); 5] = [("朱色", "#d6343a"), ("赤", "#e60012"), ("えんじ", "#9e1f2b"), ("藍", "#1f3a93"), ("黒", "#222222")];

/// 書体の候補（字体の名前・画面に出す名前）。
pub const FONT_CANDIDATES: [(&str, &str); 11] = [
    ("HG正楷書体-PRO", "正楷書体（印鑑風）"),
    ("HG行書体", "行書体"),
    ("HG教科書体", "教科書体"),
    ("HG明朝E", "明朝 極太"),
    ("HG明朝B", "明朝 太"),
    ("Yu Mincho", "游明朝"),
    ("MS Mincho", "MS 明朝"),
    ("BIZ UDMincho", "BIZ UD明朝"),
    ("Yu Gothic", "游ゴシック"),
    ("Meiryo", "メイリオ"),
    ("HG丸ｺﾞｼｯｸM-PRO", "丸ゴシック"),
];

/// 解像度（dpi）の選択肢（名前つき）。この外の値は merge が既定に直す（窓の書き出しは 72〜4800 だけを受ける）。
pub const DPIS: [(u32, &str); 3] = [(300, "軽い"), (600, "標準"), (1200, "高精細")];

/// 「大きさと風合い」の初めの値（すべて初期値に戻す）。
pub const BORDER_DEFAULT: f64 = 4.0;
pub const BOLD_DEFAULT: f64 = 2.0;
pub const KASURE_DEFAULT: f64 = 10.0;
pub const TILT_DEFAULT: f64 = 0.0;
pub const TEXT_SIZE_DEFAULT: f64 = 100.0;

#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    pub kind: Kind,
    pub name: String,
    pub dept: String,
    pub date_auto: bool,
    /// 日付を指定するとき（"2026-11-04"）。
    pub date: String,
    /// 日付の書式（datefmt）。
    pub date_tpl: String,
    pub square: String,
    /// 角印の列数（"auto" か "1"〜"5"）。
    pub sq_cols: String,
    /// "#rrggbb"
    pub color: String,
    pub font: String,
    pub border: f64,
    pub bold: f64,
    pub kasure: f64,
    pub tilt: f64,
    pub text_size: f64,
    pub seed: u32,
    pub dpi: u32,
    /// プレビューの地（"checker" 透明・"paper" 白紙）。
    pub bg: String,
    pub size_mitome: f64,
    pub size_date: f64,
    pub size_square: f64,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            kind: Kind::Mitome,
            name: "山田".into(),
            dept: "総務課".into(),
            date_auto: true,
            date: String::new(),
            date_tpl: "'yy.m.d".into(),
            square: "株式会社見本之印".into(),
            sq_cols: "auto".into(),
            color: "#d6343a".into(),
            font: String::new(),
            border: BORDER_DEFAULT,
            bold: BOLD_DEFAULT,
            kasure: KASURE_DEFAULT,
            tilt: TILT_DEFAULT,
            text_size: TEXT_SIZE_DEFAULT,
            seed: 1,
            dpi: 600,
            bg: "checker".into(),
            size_mitome: 10.5,
            size_date: 15.0,
            size_square: 21.0,
        }
    }
}

/// JSON の項目のうち、既定と同じ型の物だけを採る（前の版の merge と同じ）。
fn take_str(o: &Map<String, Value>, k: &str, to: &mut String) {
    if let Some(v) = o.get(k).and_then(Value::as_str) {
        *to = v.to_string();
    }
}
fn take_num(o: &Map<String, Value>, k: &str, to: &mut f64) {
    if let Some(v) = o.get(k).and_then(Value::as_f64) {
        *to = v;
    }
}
fn take_bool(o: &Map<String, Value>, k: &str, to: &mut bool) {
    if let Some(v) = o.get(k).and_then(Value::as_bool) {
        *to = v;
    }
}

impl Settings {
    /// 前の版と同じ決まりで読む（`add` は保存の中身。オブジェクトでなければ既定のまま）。
    pub fn from_value(add: &Value) -> Settings {
        let mut s = Settings::default();
        let Some(o) = add.as_object() else { return s };
        take_str(o, "name", &mut s.name);
        take_str(o, "dept", &mut s.dept);
        take_bool(o, "dateAuto", &mut s.date_auto);
        take_str(o, "date", &mut s.date);
        take_str(o, "dateTpl", &mut s.date_tpl);
        take_str(o, "square", &mut s.square);
        take_str(o, "sqCols", &mut s.sq_cols);
        take_str(o, "color", &mut s.color);
        take_str(o, "font", &mut s.font);
        take_num(o, "border", &mut s.border);
        take_num(o, "bold", &mut s.bold);
        take_num(o, "kasure", &mut s.kasure);
        take_num(o, "tilt", &mut s.tilt);
        take_num(o, "textSize", &mut s.text_size);
        take_str(o, "bg", &mut s.bg);
        if let Some(v) = o.get("seed").and_then(Value::as_f64) {
            s.seed = v.max(0.0) as u32;
        }
        if let Some(v) = o.get("dpi").and_then(Value::as_f64) {
            s.dpi = v as u32;
        }
        if let Some(k) = o.get("type").and_then(Value::as_str).and_then(Kind::from_key) {
            s.kind = k;
        }
        if let Some(z) = o.get("size").and_then(Value::as_object) {
            take_num(z, "mitome", &mut s.size_mitome);
            take_num(z, "date", &mut s.size_date);
            take_num(z, "square", &mut s.size_square);
        }
        // 1.4 までの日付の形（年の書き方・区切り・2 桁）は書式に直す（登録した印・前に使った設定を引き継ぐ）
        if !o.get("dateTpl").is_some_and(Value::is_string) {
            if let Some(fmt) = o.get("dateFmt").and_then(Value::as_str) {
                let sep = o.get("dateSep").and_then(Value::as_str).unwrap_or("");
                let pad = o.get("pad").and_then(Value::as_bool).unwrap_or(false);
                s.date_tpl = legacy_tpl(fmt, sep, pad);
            }
        }
        if s.date_tpl.trim().is_empty() {
            s.date_tpl = Settings::default().date_tpl;
        }
        // 前の形から引き継いだ覚えなどに選択肢の外の解像度があると、窓が断る。既定に直す
        if !DPIS.iter().any(|(v, _)| *v == s.dpi) {
            s.dpi = Settings::default().dpi;
        }
        s
    }

    /// 保存の形（キーの名前は前の版と同じ）。
    pub fn to_value(&self) -> Value {
        json!({
            "type": self.kind.key(), "name": self.name, "dept": self.dept, "dateAuto": self.date_auto, "date": self.date,
            "dateTpl": self.date_tpl, "square": self.square, "sqCols": self.sq_cols, "color": self.color, "font": self.font,
            "border": self.border, "bold": self.bold, "kasure": self.kasure, "tilt": self.tilt, "textSize": self.text_size,
            "seed": self.seed, "dpi": self.dpi, "bg": self.bg,
            "size": {"mitome": self.size_mitome, "date": self.size_date, "square": self.size_square},
        })
    }

    /// いまの種類の印の大きさ（mm）。
    pub fn size(&self) -> f64 {
        self.size_of(self.kind)
    }

    pub fn size_of(&self, k: Kind) -> f64 {
        match k {
            Kind::Mitome => self.size_mitome,
            Kind::Date => self.size_date,
            Kind::Square => self.size_square,
        }
    }

    pub fn set_size(&mut self, mm: f64) {
        let mm = mm.clamp(5.0, 60.0);
        match self.kind {
            Kind::Mitome => self.size_mitome = mm,
            Kind::Date => self.size_date = mm,
            Kind::Square => self.size_square = mm,
        }
    }

    /// 書き出す画像の一辺（px）。
    pub fn export_px(&self) -> u32 {
        ((self.size() / 25.4 * f64::from(self.dpi)).round() as u32).max(32)
    }

    /// 字の大きさの倍率（種類ごとの上限と下限の中）。
    pub fn text_scale(&self) -> f64 {
        self.text_scale_capped(None)
    }

    /// 上限を替えた倍率（試験が上限を外して測るときだけ cap を渡す）。
    pub fn text_scale_capped(&self, cap: Option<f64>) -> f64 {
        let v = if self.text_size == 0.0 { 100.0 } else { self.text_size };
        v.clamp(TEXT_MIN, cap.unwrap_or_else(|| self.kind.text_max())) / 100.0
    }

    /// 「大きさと風合い」の札の 6 つ（いまの種類の印の大きさ・字の大きさ・枠・字の太さ・かすれ・傾き）を初めの値に。
    pub fn reset_tune(&mut self) {
        self.border = BORDER_DEFAULT;
        self.bold = BOLD_DEFAULT;
        self.kasure = KASURE_DEFAULT;
        self.tilt = TILT_DEFAULT;
        self.text_size = TEXT_SIZE_DEFAULT;
        let d = Settings::default();
        self.set_size(d.size_of(self.kind));
    }

    /// 印の日付（指定が無い・読めないときは今日）。
    pub fn stamp_date(&self, today: NaiveDate) -> NaiveDate {
        if !self.date_auto {
            if let Ok(d) = NaiveDate::parse_from_str(&self.date, "%Y-%m-%d") {
                return d;
            }
        }
        today
    }

    /// 印に書く日付の字（今日は実際の今日）。
    pub fn date_text(&self) -> String {
        self.date_text_on(Local::now().date_naive())
    }

    pub fn date_text_on(&self, today: NaiveDate) -> String {
        super::datefmt::format_date(&self.date_tpl, self.stamp_date(today))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_survive_a_round_trip() {
        let s = Settings::default();
        assert_eq!(Settings::from_value(&s.to_value()), s);
        assert_eq!(s.export_px(), 248, "10.5mm・600dpi は 248px（画面の撮影と同じ）");
    }

    #[test]
    fn only_fields_of_the_same_type_are_taken() {
        let v = json!({"name": 5, "dept": "経理", "kasure": "強い", "tilt": 3, "type": "nothing", "dpi": 123, "seed": 7});
        let s = Settings::from_value(&v);
        assert_eq!(s.name, "山田", "型が違うので既定のまま");
        assert_eq!(s.dept, "経理");
        assert_eq!(s.kasure, 10.0);
        assert_eq!(s.tilt, 3.0);
        assert_eq!(s.kind, Kind::Mitome);
        assert_eq!(s.dpi, 600, "選択肢の外の解像度は既定に");
        assert_eq!(s.seed, 7);
    }

    #[test]
    fn the_old_date_form_becomes_a_template() {
        let v = json!({"type": "date", "dateFmt": "rk", "dateSep": "kanji", "pad": true});
        assert_eq!(Settings::from_value(&v).date_tpl, "ggge年mm月dd日");
        // 書式があればそちらを使う・空の書式は既定に
        let v = json!({"dateTpl": "yy/m/d", "dateFmt": "y4"});
        assert_eq!(Settings::from_value(&v).date_tpl, "yy/m/d");
        assert_eq!(Settings::from_value(&json!({"dateTpl": "  "})).date_tpl, "'yy.m.d");
        // 1.4 が書いた保存（dateFmt などだけ）
        let v = json!({"dateFmt": "y4", "dateSep": "/", "pad": false});
        assert_eq!(Settings::from_value(&v).date_tpl, "yyyy/m/d");
    }

    #[test]
    fn sizes_text_scale_and_reset() {
        let mut s = Settings::from_value(&json!({"type": "square", "textSize": 200, "size": {"square": 30}}));
        assert_eq!(s.size(), 30.0);
        assert_eq!(s.text_scale(), 1.15, "角印は 115% まで");
        s.set_size(100.0);
        assert_eq!(s.size(), 60.0, "5〜60mm の中");
        s.reset_tune();
        assert_eq!((s.size(), s.text_size, s.kasure, s.border), (21.0, 100.0, 10.0, 4.0));
        assert_eq!(Settings { text_size: 10.0, ..Settings::default() }.text_scale(), 0.6);
    }

    #[test]
    fn the_stamp_date_is_today_unless_one_is_given() {
        let today = NaiveDate::from_ymd_opt(2026, 11, 4).unwrap();
        let mut s = Settings { date: "2025-01-02".into(), ..Settings::default() };
        assert_eq!(s.date_text_on(today), "'26.11.4", "常に今日");
        s.date_auto = false;
        assert_eq!(s.date_text_on(today), "'25.1.2");
        s.date = "2025-13-99".into();
        assert_eq!(s.date_text_on(today), "'26.11.4", "読めない日付は今日");
    }
}
