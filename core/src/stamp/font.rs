//! 字体（この PC に入っている字体を名前で探し、字の輪郭と大きさを返す）。
//!
//! 版 1.5 までは WebView の canvas（`ctx.font`・`measureText`）に任せていた所。ここでは字体の名前で探し（fontdb）、
//! 字の輪郭を取り出して（ttf-parser）、tiny-skia の絵の道筋にする。
//!   - 字体の並び: 選んだ書体 → 游明朝 → MS 明朝 → 入っている日本語の字体（前の版の `"書体","Yu Mincho","MS Mincho",serif` と同じ考え）。
//!     字ごとに、並びの中でその字を持つ最初の字体を使う（ブラウザの字ごとの代替と同じ）。
//!   - 字の墨の範囲 `Ink` は canvas の `actualBoundingBox{Left,Right,Ascent,Descent}` と同じ意味（原点から見た墨の端）。

use fontdb::{Database, Family, Query, Stretch, Style, Weight, ID};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};
use tiny_skia::{Path, PathBuilder};
use ttf_parser::{Face, OutlineBuilder};

/// 描くときの基準の字の大きさ（論理単位）。字の大きさは枠に合わせて倍率で決めるので、値そのものに意味は無い。
pub const FS: f32 = 200.0;

/// 選んだ書体の後ろに足す字体（前の版の `"Yu Mincho","MS Mincho",serif` と、Windows 以外で日本語の字が出る字体）。
const FALLBACK_FAMILIES: [&str; 14] = [
    "Yu Mincho",
    "MS Mincho",
    "BIZ UDMincho",
    "IPAexMincho",
    "IPAMincho",
    "IPAPMincho",
    "Noto Serif CJK JP",
    "Noto Sans CJK JP",
    "Source Han Serif",
    "IPAexGothic",
    "IPAGothic",
    "IPAPGothic",
    "DejaVu Serif",
    "DejaVu Sans",
];

/// 字の墨の範囲（原点から見た端。canvas の actualBoundingBox と同じ意味。上向きが正の ascent）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ink {
    pub left: f32,
    pub right: f32,
    pub ascent: f32,
    pub descent: f32,
}

impl Ink {
    pub fn width(&self) -> f32 {
        self.left + self.right
    }
    pub fn height(&self) -> f32 {
        self.ascent + self.descent
    }
}

/// 1 字（FS の大きさ。原点は字の送りの始まり。y は下向き）。
#[derive(Debug)]
pub struct Glyph {
    /// 輪郭（空白など墨の無い字は None）
    pub path: Option<Path>,
    /// 次の字までの送り
    pub advance: f32,
    /// 墨の範囲（輪郭が無ければ None）
    pub ink: Option<Ink>,
}

struct Outline {
    pb: PathBuilder,
    k: f32,
}

impl OutlineBuilder for Outline {
    fn move_to(&mut self, x: f32, y: f32) {
        self.pb.move_to(x * self.k, -y * self.k);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.pb.line_to(x * self.k, -y * self.k);
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        self.pb.quad_to(x1 * self.k, -y1 * self.k, x * self.k, -y * self.k);
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        self.pb.cubic_to(x1 * self.k, -y1 * self.k, x2 * self.k, -y2 * self.k, x * self.k, -y * self.k);
    }
    fn close(&mut self) {
        self.pb.close();
    }
}

/// 字体のその字（覚えた物。字体に無い字は None を覚える）。
type GlyphCache = Mutex<HashMap<(ID, char), Option<Arc<Glyph>>>>;

/// この PC の字体の帳面。
pub struct FontBook {
    db: Database,
    glyphs: GlyphCache,
    any: Mutex<HashMap<char, Option<ID>>>,
}

impl FontBook {
    /// この PC に入っている字体（初めて呼んだときに 1 度だけ読む）。
    pub fn system() -> &'static FontBook {
        static BOOK: OnceLock<FontBook> = OnceLock::new();
        BOOK.get_or_init(|| {
            let mut db = Database::new();
            db.load_system_fonts();
            FontBook { db, glyphs: Mutex::default(), any: Mutex::default() }
        })
    }

    fn face_id(&self, family: &str) -> Option<ID> {
        self.db.query(&Query { families: &[Family::Name(family)], weight: Weight::NORMAL, stretch: Stretch::Normal, style: Style::Normal })
    }

    /// その名前の字体が入っているか（画面の書体の一覧は、入っている物だけを出す）。
    pub fn has_family(&self, family: &str) -> bool {
        !family.is_empty() && self.face_id(family).is_some()
    }

    /// 日本語の字を描ける字体が 1 つでもあるか（試験・自己診断が、字体の無い PC を見分ける）。
    pub fn can_draw_japanese(&self) -> bool {
        let c = self.chain("");
        c.glyph('国').is_some_and(|g| g.path.is_some())
    }

    /// 選んだ書体を先頭にした字体の並び（入っていない名前は飛ばす）。
    pub fn chain(&self, family: &str) -> Chain<'_> {
        self.chain_of(&[family])
    }

    /// 名前の並び（先頭ほど優先）の後ろに、日本語の字を描ける字体を足した並び。
    pub fn chain_of(&self, families: &[&str]) -> Chain<'_> {
        let mut ids = Vec::new();
        for name in families.iter().copied().chain(FALLBACK_FAMILIES) {
            if name.is_empty() {
                continue;
            }
            if let Some(id) = self.face_id(name) {
                if !ids.contains(&id) {
                    ids.push(id);
                }
            }
        }
        Chain { book: self, ids }
    }

    /// 並びのどれにも無い字のために、入っている字体を順に当たる（字ごとに 1 度だけ。結果は覚える）。
    fn any_face_for(&self, ch: char) -> Option<ID> {
        if let Some(r) = self.any.lock().unwrap_or_else(|e| e.into_inner()).get(&ch) {
            return *r;
        }
        let found = self.db.faces().find_map(|f| {
            let has = self
                .db
                .with_face_data(f.id, |data, index| Face::parse(data, index).ok().is_some_and(|face| face.glyph_index(ch).is_some()));
            has.unwrap_or(false).then_some(f.id)
        });
        self.any.lock().unwrap_or_else(|e| e.into_inner()).insert(ch, found);
        found
    }

    /// その字体のその字（無ければ None）。
    fn glyph_in(&self, id: ID, ch: char) -> Option<Arc<Glyph>> {
        if let Some(g) = self.glyphs.lock().unwrap_or_else(|e| e.into_inner()).get(&(id, ch)) {
            return g.clone();
        }
        let g = self
            .db
            .with_face_data(id, |data, index| {
                let face = Face::parse(data, index).ok()?;
                let gid = face.glyph_index(ch)?;
                let k = FS / f32::from(face.units_per_em().max(1));
                let mut o = Outline { pb: PathBuilder::new(), k };
                let rect = face.outline_glyph(gid, &mut o);
                let advance = face.glyph_hor_advance(gid).map_or(FS * 0.5, |a| f32::from(a) * k);
                let ink = rect.map(|r| Ink {
                    left: -f32::from(r.x_min) * k,
                    right: f32::from(r.x_max) * k,
                    ascent: f32::from(r.y_max) * k,
                    descent: -f32::from(r.y_min) * k,
                });
                let path = if rect.is_some() { o.pb.finish() } else { None };
                Some(Arc::new(Glyph { path, advance, ink }))
            })
            .flatten();
        self.glyphs.lock().unwrap_or_else(|e| e.into_inner()).insert((id, ch), g.clone());
        g
    }
}

/// 字体の並び（字ごとに、その字を持つ最初の字体を使う）。
pub struct Chain<'a> {
    book: &'a FontBook,
    ids: Vec<ID>,
}

impl Chain<'_> {
    /// 字。並びのどこにも無ければ、入っている字体から探す。それでも無ければ None。
    pub fn glyph(&self, ch: char) -> Option<Arc<Glyph>> {
        for &id in &self.ids {
            if let Some(g) = self.book.glyph_in(id, ch) {
                return Some(g);
            }
        }
        let id = self.book.any_face_for(ch)?;
        self.book.glyph_in(id, ch)
    }

    /// 文字列の墨の範囲（canvas の measureText の actualBoundingBox と同じ。字を送りどおりに並べた墨の外枠。墨が無ければ None）。
    pub fn ink_of(&self, s: &str) -> Option<Ink> {
        let (mut x0, mut x1, mut up, mut down): (f32, f32, f32, f32) = (f32::MAX, f32::MIN, f32::MIN, f32::MIN);
        let mut pen = 0.0_f32;
        let mut any = false;
        for ch in s.chars() {
            let Some(g) = self.glyph(ch) else {
                pen += FS * 0.5;
                continue;
            };
            if let Some(i) = g.ink {
                any = true;
                x0 = x0.min(pen - i.left);
                x1 = x1.max(pen + i.right);
                up = up.max(i.ascent);
                down = down.max(i.descent);
            }
            pen += g.advance;
        }
        any.then_some(Ink { left: -x0, right: x1, ascent: up, descent: down })
    }

    /// 文字列の送りの合計（原点から次の字の始まりまで。canvas の textAlign=center は、この中心に合わせる）。
    pub fn advance_of(&self, s: &str) -> f32 {
        s.chars().map(|ch| self.glyph(ch).map_or(FS * 0.5, |g| g.advance)).sum()
    }

    /// 文字列の輪郭（送りどおりに並べた 1 つの道筋。原点は先頭の字の送りの始まり）。墨が無ければ None。
    pub fn path_of(&self, s: &str) -> Option<Path> {
        let mut pb = PathBuilder::new();
        let mut pen = 0.0_f32;
        for ch in s.chars() {
            let Some(g) = self.glyph(ch) else {
                pen += FS * 0.5;
                continue;
            };
            if let Some(p) = &g.path {
                pb.push_path(&p.clone().transform(tiny_skia::Transform::from_translate(pen, 0.0))?);
            }
            pen += g.advance;
        }
        pb.finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 字体の無い PC（日本語の字を描けない）では確かめられない。CI は字体を入れ、PS_REQUIRE_FONTS=1 で「無いと失敗」にする。
    pub(crate) fn fonts_or_skip() -> bool {
        let ok = FontBook::system().can_draw_japanese();
        if !ok {
            assert!(std::env::var_os("PS_REQUIRE_FONTS").is_none(), "日本語の字体がこの PC に入っていません（PS_REQUIRE_FONTS）");
            eprintln!("（日本語の字体が無いので、この試験は飛ばします）");
        }
        ok
    }

    #[test]
    fn a_kanji_has_a_sensible_ink_box() {
        if !fonts_or_skip() {
            return;
        }
        let book = FontBook::system();
        let chain = book.chain("");
        let ink = chain.ink_of("国").expect("国の墨");
        // 字の大きさ（200）に対して、幅も高さも 6〜10 割に収まる（基準字として使えるだけの大きさ）
        assert!((0.6 * FS..1.05 * FS).contains(&ink.width()), "幅 {}", ink.width());
        assert!((0.6 * FS..1.05 * FS).contains(&ink.height()), "高さ {}", ink.height());
        assert!(chain.path_of("国").is_some());
        assert!(chain.ink_of("   ").is_none(), "空白に墨は無い");
    }

    #[test]
    fn a_string_is_laid_out_by_advances() {
        if !fonts_or_skip() {
            return;
        }
        let chain = FontBook::system().chain("");
        let one = chain.ink_of("山").unwrap();
        let two = chain.ink_of("山山").unwrap();
        assert!(two.width() > one.width() * 1.5, "2 字は 1 字よりずっと広い");
        assert!((two.ascent - one.ascent).abs() < 0.01, "高さは変わらない");
    }

    #[test]
    fn an_unknown_family_falls_back() {
        if !fonts_or_skip() {
            return;
        }
        let book = FontBook::system();
        assert!(!book.has_family("この名前の字体はありません"));
        assert!(book.chain("この名前の字体はありません").ink_of("印").is_some(), "入っていない書体でも並びの後ろの字体で描ける");
    }
}
