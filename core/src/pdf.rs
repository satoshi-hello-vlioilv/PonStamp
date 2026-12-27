//! PDF に印を押す: ページを描く・印を書き足して保存する。
//!
//! 元の PDF は書き換えない。保存する物は「元の中身そのまま＋後ろに足した印」（PDF の決まりの「増分の更新」）で、
//! 印の外の見た目も、字の選択や検索も元のまま残る。
//! 場所は「見えている向きの紙の左上から何 pt」で扱う（回したページ・切り抜いたページでも同じ。1 pt = 1/72 インチ）。

use crate::stamp::FontBook;
use hayro::hayro_interpret::font::{FallbackFontQuery, FontQuery};
use hayro::hayro_interpret::InterpreterSettings;
use hayro::hayro_syntax::{LoadPdfError, Pdf};
use hayro::vello_cpu::color::palette::css::WHITE;
use hayro::{PixmapSettings, RenderCache, RenderSettings};
use lopdf::content::{Content, Operation};
use lopdf::{dictionary, Dictionary, Document, IncrementalDocument, Object, ObjectId, Stream};
use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, OnceLock};
use tiny_skia::{BlendMode, Pixmap, PixmapPaint, Transform};

/// 1 インチ（25.4 mm）は 72 pt。
pub const PT_PER_MM: f64 = 72.0 / 25.4;

/// 開く大きさの上限（これより大きい物は、開く前に言葉で断る）。
const BYTES_MAX: usize = 300 * 1024 * 1024;

/// 描く絵の一辺の上限（px）。
const SIDE_MAX: f32 = 8000.0;

/// 開いた PDF。
pub struct Paper {
    data: Arc<Vec<u8>>,
    pdf: Pdf,
    /// 電子署名が入っているか（印を足すと「署名の後に変わった」と出るので、先に伝える）。
    pub signed: bool,
}

/// 押す印（紙の上の場所つき）。
#[derive(Clone)]
pub struct Put {
    /// 何ページ目か（0 から）。
    pub page: usize,
    /// 見えている向きの紙の左上から、印の左上まで（pt）。
    pub at: (f64, f64),
    /// 印の幅と高さ（pt）。
    pub size: (f64, f64),
    /// 印の絵（地は透明）。
    pub image: Arc<Pixmap>,
}

impl Paper {
    /// 開く。開けない物は、利用者に見せる言葉で断る。
    pub fn open(data: Vec<u8>) -> Result<Paper, String> {
        if data.len() > BYTES_MAX {
            return Err(format!("PDF が大きすぎます（{} MB。{} MB まで）", data.len() >> 20, BYTES_MAX >> 20));
        }
        let data = Arc::new(data);
        let pdf = Pdf::new(data.clone()).map_err(|e| match e {
            LoadPdfError::Decryption(_) => "開くのにパスワードが要る PDF です。パスワードの無い PDF にしてから開いてください",
            LoadPdfError::Invalid => "PDF として読めませんでした（壊れているか、PDF ではないファイルです）",
        })?;
        if pdf.pages().is_empty() {
            return Err("この PDF にはページがありません".into());
        }
        let signed = data.windows(10).any(|w| w == b"/ByteRange");
        Ok(Paper { data, pdf, signed })
    }

    pub fn pages(&self) -> usize {
        self.pdf.pages().len()
    }

    /// 見えている向きの紙の幅と高さ（pt）。
    pub fn size(&self, page: usize) -> (f64, f64) {
        self.pdf.pages().get(page).map_or((0.0, 0.0), |p| {
            let (w, h) = p.render_dimensions();
            (f64::from(w), f64::from(h))
        })
    }

    /// ページを描く（scale: 1 pt を何 px にするか）。
    pub fn draw(&self, page: usize, scale: f32) -> Result<Pixmap, String> {
        let p = self.pdf.pages().get(page).ok_or("そのページはありません")?;
        let (w, h) = p.render_dimensions();
        let k = scale.min(SIDE_MAX / w.max(h).max(1.0));
        if w * k < 1.0 || h * k < 1.0 {
            return Err("ページの大きさが読めません".into());
        }
        let look = PixmapSettings { x_scale: k, y_scale: k, bg_color: WHITE };
        let px = hayro::render(p, &RenderCache::new(), &reader(), &RenderSettings::default(), &look);
        let mut out = Pixmap::new(u32::from(px.width()), u32::from(px.height())).ok_or("ページを描けませんでした")?;
        for (to, c) in out.data_mut().as_chunks_mut::<4>().0.iter_mut().zip(px.data()) {
            *to = [c.r, c.g, c.b, c.a];
        }
        Ok(out)
    }

    /// 印を書き足した PDF を作る。
    pub fn stamped(&self, puts: &[Put]) -> Result<Vec<u8>, String> {
        let why = |e: lopdf::Error| format!("この PDF には印を書き足せませんでした（{e}）");
        let doc = Document::load_mem(&self.data).map_err(why)?;
        let ids: Vec<ObjectId> = doc.get_pages().into_values().collect();
        if ids.len() != self.pages() {
            return Err("この PDF には印を書き足せませんでした（ページの並びを読み取れません）".into());
        }
        let mut by_page: BTreeMap<usize, Vec<&Put>> = BTreeMap::new();
        for p in puts {
            by_page.entry(p.page).or_default().push(p);
        }
        let mut inc = IncrementalDocument::create_from(self.data.to_vec(), doc);
        // 朱肉と同じ重なり方（下の黒い字が読める）。画面の見え方（`ink`）と同じ
        let blend = inc.new_document.add_object(dictionary! { "Type" => "ExtGState", "BM" => "Multiply" });
        let look_name = format!("PonStampInk{}", blend.0);
        // 同じ印は、何か所に押しても絵を 1 つだけ入れる
        let mut images: HashMap<*const Pixmap, ObjectId> = HashMap::new();
        for (page, puts) in by_page {
            let (id, look) = ids.get(page).zip(self.pdf.pages().get(page)).ok_or("そのページはありません")?;
            let to_paper = inverse(look.initial_transform(true).as_coeffs()).ok_or("ページの向きを読めませんでした")?;
            inc.add_graphics_state(*id, look_name.as_str(), blend).map_err(why)?;
            let mut ops = vec![];
            for put in puts {
                let image = match images.get(&Arc::as_ptr(&put.image)) {
                    Some(i) => *i,
                    None => {
                        let i = add_image(&mut inc.new_document, &put.image).map_err(why)?;
                        images.insert(Arc::as_ptr(&put.image), i);
                        i
                    }
                };
                // 番号は文書の中で 1 つだけなので、前に押した印や元の絵と名前が重ならない
                let name = format!("PonStamp{}", image.0);
                inc.add_xobject(*id, name.as_str(), image).map_err(why)?;
                let ((x, y), (w, h)) = (put.at, put.size);
                let (o, r, u) = (to_paper(x, y + h), to_paper(x + w, y + h), to_paper(x, y));
                let place = [r.0 - o.0, r.1 - o.1, u.0 - o.0, u.1 - o.1, o.0, o.1];
                ops.push(Operation::new("q", vec![]));
                ops.push(Operation::new("gs", vec![Object::Name(look_name.clone().into_bytes())]));
                ops.push(Operation::new("cm", place.into_iter().map(|v| Object::Real(v as _)).collect()));
                ops.push(Operation::new("Do", vec![Object::Name(name.into_bytes())]));
                ops.push(Operation::new("Q", vec![]));
            }
            add_ops(&mut inc, *id, ops).map_err(why)?;
        }
        let mut out = vec![];
        inc.save_to(&mut out).map_err(|e| why(e.into()))?;
        Ok(out)
    }
}

/// 画面のページの絵に、印を重ねる（左上が at。保存した PDF と同じく、下の字が透けて読める）。
pub fn ink(page: &mut Pixmap, stamp: &Pixmap, at: (i32, i32)) {
    let look = PixmapPaint { blend_mode: BlendMode::Multiply, ..Default::default() };
    page.draw_pixmap(at.0, at.1, stamp.as_ref(), &look, Transform::identity(), None);
}

/// ページの絵の (x, y) を囲む、線で囲まれた枠（承認・担当 などの欄）の内側 → (左, 上, 右, 下)。
/// 枠の幅と高さが、どちらも least〜most（px）のときだけ。囲まれていない所・四角でない所は None。
pub fn frame_at(page: &Pixmap, (x, y): (i32, i32), least: f32, most: f32) -> Option<(i32, i32, i32, i32)> {
    let (w, h) = (page.width() as i32, page.height() as i32);
    let light = |x: i32, y: i32| {
        let p = page.pixels()[(y * w + x) as usize];
        (i32::from(p.red()) * 3 + i32::from(p.green()) * 6 + i32::from(p.blue())) / 10
    };
    if !(0..w).contains(&x) || !(0..h).contains(&y) {
        return None;
    }
    let ground = light(x, y);
    let most = most.ceil() as i32;
    // 押した所から、同じ明るさの続く所を広げる（most より広がったら、囲まれていない）
    let side = most * 2 + 3; // 隣を見る 1 px ずつを足す
    let (left, top) = (x - most - 1, y - most - 1);
    let mut seen = vec![false; (side * side) as usize];
    let (mut stack, mut area) = (vec![(x, y)], 0);
    let (mut x0, mut y0, mut x1, mut y1) = (x, y, x, y);
    seen[((most + 1) * side + most + 1) as usize] = true;
    while let Some((cx, cy)) = stack.pop() {
        area += 1;
        (x0, y0, x1, y1) = (x0.min(cx), y0.min(cy), x1.max(cx), y1.max(cy));
        if x1 - x0 > most || y1 - y0 > most {
            return None;
        }
        for (nx, ny) in [(cx - 1, cy), (cx + 1, cy), (cx, cy - 1), (cx, cy + 1)] {
            if !(0..w).contains(&nx) || !(0..h).contains(&ny) {
                return None;
            }
            let i = ((ny - top) * side + (nx - left)) as usize;
            if !seen[i] && (light(nx, ny) - ground).abs() < 24 {
                seen[i] = true;
                stack.push((nx, ny));
            }
        }
    }
    let (bw, bh) = (x1 - x0 + 1, y1 - y0 + 1);
    let square = area as f32 >= (bw * bh) as f32 * 0.9;
    (square && bw as f32 >= least && bh as f32 >= least).then_some((x0, y0, x1 + 1, y1 + 1))
}

/// 元の絵の後ろに、描く物を足す。元の中身は q … Q で包み、元が座標や切り抜きを変えたまま終わっていても、印に響かせない。
fn add_ops(inc: &mut IncrementalDocument, page: ObjectId, ops: Vec<Operation>) -> lopdf::Result<()> {
    let old = inc.get_prev_documents();
    let parts = match old.get_dictionary(page)?.get(b"Contents") {
        Ok(Object::Reference(r)) => match old.get_object(*r)? {
            Object::Array(a) => a.clone(),
            _ => vec![Object::Reference(*r)],
        },
        Ok(Object::Array(a)) => a.clone(),
        _ => vec![],
    };
    let (before, after) = unclosed(&old.get_page_content(page));
    let many = |op: &str, n: usize| vec![Operation::new(op, vec![]); n];
    let mut add = |ops: Vec<Operation>| -> lopdf::Result<Object> {
        let body = Content { operations: ops }.encode()?;
        Ok(Object::Reference(inc.new_document.add_object(Stream::new(Dictionary::new(), body))))
    };
    let head = add(many("q", 1 + before))?;
    let tail = add([many("Q", 1 + after), ops].concat())?;
    let all: Vec<Object> = [head].into_iter().chain(parts).chain([tail]).collect();
    inc.opt_clone_object_to_new_document(page)?;
    inc.new_document.get_object_mut(page)?.as_dict_mut()?.set("Contents", all);
    Ok(())
}

/// 元の中身の q と Q の余り（前に足す q の数・後ろに足す Q の数）。揃っていない PDF でも、印の座標がずれないように。
fn unclosed(content: &[u8]) -> (usize, usize) {
    let (mut depth, mut low) = (0i64, 0i64);
    for op in Content::decode(content).map(|c| c.operations).unwrap_or_default() {
        match op.operator.as_str() {
            "q" => depth += 1,
            "Q" => depth -= 1,
            _ => {}
        }
        low = low.min(depth);
    }
    (-low as usize, (depth - low) as usize)
}

/// 絵を文書に足す（色と、透け具合の面に分ける）。
fn add_image(doc: &mut Document, image: &Pixmap) -> lopdf::Result<ObjectId> {
    let (mut rgb, mut alpha) = (Vec::with_capacity(image.pixels().len() * 3), Vec::with_capacity(image.pixels().len()));
    for p in image.pixels() {
        let c = p.demultiply();
        rgb.extend([c.red(), c.green(), c.blue()]);
        alpha.push(c.alpha());
    }
    let plane = |space: &str, body: Vec<u8>| -> lopdf::Result<Stream> {
        let mut s = Stream::new(
            dictionary! {
                "Type" => "XObject",
                "Subtype" => "Image",
                "Width" => i64::from(image.width()),
                "Height" => i64::from(image.height()),
                "ColorSpace" => space,
                "BitsPerComponent" => 8,
            },
            body,
        );
        s.compress()?;
        Ok(s)
    };
    let mask = doc.add_object(plane("DeviceGray", alpha)?);
    let mut color = plane("DeviceRGB", rgb)?;
    color.dict.set("SMask", mask);
    Ok(doc.add_object(color))
}

/// 2 次元の変換の逆（つぶれていれば None）。
fn inverse([a, b, c, d, e, f]: [f64; 6]) -> Option<impl Fn(f64, f64) -> (f64, f64)> {
    let det = a * d - b * c;
    (det.abs() > 1e-9).then_some(move |x: f64, y: f64| (((x - e) * d - (y - f) * c) / det, ((y - f) * a - (x - e) * b) / det))
}

/// PDF の読み方。字体が PDF に入っていない日本語の字は、この PC の字体で描く。
fn reader() -> InterpreterSettings {
    let mut s = InterpreterSettings::default();
    let base = s.font_resolver.clone();
    s.font_resolver = Arc::new(move |q| match q {
        FontQuery::Fallback(f) if f.character_collection.is_some() => japanese(f).map(|(d, i)| (d as _, i)).or_else(|| base(q)),
        q => base(q),
    });
    s
}

/// 字体のファイルの中身と、その中の番号。
type Face = (Arc<Vec<u8>>, u32);

/// 代わりに使う日本語の字体（明朝とゴシックで 1 つずつ。初めて要るときに 1 度だけ読む）。
/// 知っている限界: 半角の空きを番号 231 で書いた古い作りの PDF では、描く部品がその番号を字体の番号と取り違え、
/// 画面では空きに別の字が見えることがある。保存する PDF は元の中身のままなので、影響しない。
fn japanese(q: &FallbackFontQuery) -> Option<Face> {
    type Kept = Mutex<HashMap<bool, Option<Face>>>;
    static KEPT: OnceLock<Kept> = OnceLock::new();
    const MINCHO: [&str; 5] = ["MS Mincho", "Yu Mincho", "BIZ UDMincho", "IPAMincho", "IPAexMincho"];
    const GOTHIC: [&str; 6] = ["MS Gothic", "Yu Gothic", "BIZ UDGothic", "Meiryo", "IPAGothic", "IPAexGothic"];
    let name = [&q.font_name, &q.post_script_name].into_iter().flatten().next().cloned().unwrap_or_default();
    let mincho = q.is_serif || ["Min", "明朝", "Ryumin"].iter().any(|k| name.contains(k));
    let mut kept = KEPT.get_or_init(Mutex::default).lock().unwrap_or_else(|e| e.into_inner());
    kept.entry(mincho)
        .or_insert_with(|| {
            let (first, second) = if mincho { (&MINCHO[..], &GOTHIC[..]) } else { (&GOTHIC[..], &MINCHO[..]) };
            let (data, index) = FontBook::system().file_of(&[first, second].concat())?;
            Some((Arc::new(data), index))
        })
        .clone()
}

/// 見本の PDF（2 ページの見積書。字体は PDF に入れない）。撮影・試験・自己診断が使う。
pub fn sample() -> Vec<u8> {
    build_sample(|_, _| {})
}

fn build_sample(change: impl Fn(usize, &mut Dictionary)) -> Vec<u8> {
    let mut doc = Document::with_version("1.5");
    let descriptor = doc.add_object(dictionary! {
        "Type" => "FontDescriptor", "FontName" => "HeiseiKakuGo-W5", "Flags" => 4, "ItalicAngle" => 0, "Ascent" => 752, "Descent" => -271,
        "CapHeight" => 737, "StemV" => 114, "FontBBox" => vec![(-92).into(), (-250).into(), 1010.into(), 922.into()],
    });
    let face = doc.add_object(dictionary! {
        "Type" => "Font", "Subtype" => "CIDFontType0", "BaseFont" => "HeiseiKakuGo-W5", "FontDescriptor" => descriptor, "DW" => 1000,
        "CIDSystemInfo" => dictionary! {
            "Registry" => Object::string_literal("Adobe"), "Ordering" => Object::string_literal("Japan1"), "Supplement" => 2,
        },
        "W" => vec![1.into(), 632.into(), 500.into()], // 欧文と半角の字
    });
    let font = doc.add_object(dictionary! {
        "Type" => "Font", "Subtype" => "Type0", "BaseFont" => "HeiseiKakuGo-W5-UniJIS-UCS2-H", "Encoding" => "UniJIS-UCS2-H",
        "DescendantFonts" => vec![face.into()],
    });
    let text = |x: f64, y: f64, pt: f64, s: &str| {
        let code: String = s.encode_utf16().map(|u| format!("{u:04X}")).collect();
        format!("BT /F1 {pt} Tf {x} {y} Td <{code}> Tj ET\n")
    };
    let wide = |s: &str, pt: f64| s.chars().map(|c| if c.is_ascii() { 0.5 } else { 1.0 }).sum::<f64>() * pt;
    let mut first = String::from("0.13 0.15 0.2 rg 0.75 0.78 0.84 RG 0.8 w\n");
    first += &text(297.5 - wide("御 見 積 書", 22.0) / 2.0, 760.0, 22.0, "御 見 積 書");
    first += &text(56.0, 700.0, 13.0, "見本商事株式会社 御中");
    first += &text(400.0, 700.0, 11.0, "2026年12月26日");
    for (i, s) in ["株式会社みほん製作所", "東京都見本区見本町 1-2-3", "電話 03-0000-0000"].iter().enumerate() {
        first += &text(400.0, 672.0 - i as f64 * 17.0, 10.0, s);
    }
    first += &text(56.0, 640.0, 12.0, "下記のとおり、お見積りいたします。");
    let rows = [
        ["品名", "数量", "単価", "金額"],
        ["ノートパソコン", "12", "148,000", "1,776,000"],
        ["モニター", "24", "32,500", "780,000"],
        ["キーボード", "24", "8,900", "213,600"],
        ["設置作業", "1", "120,000", "120,000"],
        ["合計", "", "", "2,889,600"],
    ];
    first += "0.93 0.95 0.97 rg 56 566 483 26 re f 0.13 0.15 0.2 rg\n";
    for (i, row) in rows.iter().enumerate() {
        let y = 574.0 - i as f64 * 26.0;
        first += &text(64.0, y, 11.0, row[0]);
        for (s, right) in row[1..].iter().zip([330.0, 430.0, 531.0]) {
            first += &text(right - wide(s, 11.0), y, 11.0, s);
        }
        first += &format!("56 {0} m 539 {0} l S\n", y - 8.0);
    }
    for (i, s) in ["承認", "確認", "担当"].iter().enumerate() {
        let x = 350.0 + i as f64 * 63.0;
        first += &format!("{x} 300 63 63 re S {x} 363 63 18 re S\n");
        first += &text(x + 21.5, 368.0, 10.0, s);
    }
    let second =
        String::from("0.13 0.15 0.2 rg\n") + &text(56.0, 760.0, 16.0, "備考") + &text(56.0, 725.0, 11.0, "納期は、ご注文から 3 週間です。");
    let tree = doc.new_object_id();
    let mut kids: Vec<Object> = vec![];
    for (i, body) in [first, second].into_iter().enumerate() {
        let body = doc.add_object(Stream::new(Dictionary::new(), body.into_bytes()));
        let mut page = dictionary! { "Type" => "Page", "Parent" => tree, "Contents" => body };
        change(i, &mut page);
        kids.push(doc.add_object(page).into());
    }
    // 字体と紙の大きさは、ページではなくその親に書く（受け継ぐ形。よくある作り）
    doc.set_object(
        tree,
        dictionary! {
            "Type" => "Pages", "Count" => kids.len() as i64, "Kids" => kids,
            "MediaBox" => vec![0.into(), 0.into(), 595.into(), 842.into()],
            "Resources" => dictionary! { "Font" => dictionary! { "F1" => font } },
        },
    );
    let root = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => tree });
    doc.trailer.set("Root", root);
    let mut out = vec![];
    doc.save_modern(&mut out).expect("見本の PDF を作れます");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 印の代わりの、赤い四角（左上の 1/4 は濃い青。向きが分かるように）。
    fn mark() -> Arc<Pixmap> {
        let mut p = Pixmap::new(40, 40).unwrap();
        p.fill(tiny_skia::Color::from_rgba8(220, 40, 40, 255));
        let mut paint = tiny_skia::Paint::default();
        paint.set_color_rgba8(20, 40, 200, 255);
        p.fill_rect(tiny_skia::Rect::from_xywh(0.0, 0.0, 20.0, 20.0).unwrap(), &paint, Default::default(), None);
        Arc::new(p)
    }

    fn put(page: usize, at: (f64, f64), image: &Arc<Pixmap>) -> Put {
        Put { page, at, size: (40.0, 40.0), image: image.clone() }
    }

    fn at(p: &Pixmap, x: u32, y: u32) -> (u8, u8, u8) {
        let c = p.pixel(x, y).unwrap();
        (c.red(), c.green(), c.blue())
    }

    /// 変わった画素の数（印を置いた四角の外だけ）。明るさ 255 段のうち 1 段の差は、重ね方を使うページで描く部品が行う丸めなので数えない。
    fn changed_outside(a: &Pixmap, b: &Pixmap, (x, y): (u32, u32)) -> usize {
        assert_eq!((a.width(), a.height()), (b.width(), b.height()));
        let differs = |p: &tiny_skia::PremultipliedColorU8, q: &tiny_skia::PremultipliedColorU8| {
            [(p.red(), q.red()), (p.green(), q.green()), (p.blue(), q.blue()), (p.alpha(), q.alpha())]
                .iter()
                .any(|(a, b)| a.abs_diff(*b) > 1)
        };
        let inside =
            |i: u32| (x.saturating_sub(1)..=x + 41).contains(&(i % a.width())) && (y.saturating_sub(1)..=y + 41).contains(&(i / a.width()));
        a.pixels().iter().zip(b.pixels()).enumerate().filter(|(i, (p, q))| differs(p, q) && !inside(*i as u32)).count()
    }

    /// どの作りのページでも、見えている向きの狙った所に、正しい向きで押され、ほかは 1 画素も変わらない。
    #[test]
    fn a_stamp_lands_where_it_was_put_and_nothing_else_changes() {
        let turned = |deg: i64| move |_: usize, d: &mut Dictionary| d.set("Rotate", deg);
        let cropped = |_: usize, d: &mut Dictionary| d.set("CropBox", vec![40.into(), 250.into(), 560.into(), 800.into()]);
        let shifted = |_: usize, d: &mut Dictionary| d.set("MediaBox", vec![(-100).into(), 50.into(), 495.into(), 892.into()]);
        let image = mark();
        for (name, data) in [
            ("そのまま", sample()),
            ("右へ 90 度", build_sample(turned(90))),
            ("180 度", build_sample(turned(180))),
            ("270 度", build_sample(turned(270))),
            ("切り抜き", build_sample(cropped)),
            ("原点が違う", build_sample(shifted)),
        ] {
            let paper = Paper::open(data.clone()).unwrap();
            let before = paper.draw(0, 1.0).unwrap();
            let new = paper.stamped(&[put(0, (300.0, 200.0), &image)]).unwrap();
            assert!(new.starts_with(&data), "{name}: 元の中身はそのまま");
            let paper = Paper::open(new).unwrap();
            let after = paper.draw(0, 1.0).unwrap();
            assert_eq!(changed_outside(&before, &after, (300, 200)), 0, "{name}");
            // 印の左上の青・右上と左下の朱が、下の色に重なって見える（朱肉と同じく、下の色との掛け算）
            for (x, y, ink) in [(308, 208, (20, 40, 200)), (330, 208, (220, 40, 40)), (308, 230, (220, 40, 40))] {
                let (under, seen) = (at(&before, x, y), at(&after, x, y));
                let near = |a: u8, b: i32, c: u8| (i32::from(a) * b / 255 - i32::from(c)).abs() <= 2;
                assert!(
                    near(under.0, ink.0, seen.0) && near(under.1, ink.1, seen.1) && near(under.2, ink.2, seen.2),
                    "{name} ({x}, {y}): {under:?} → {seen:?}"
                );
            }
        }
    }

    /// 何か所にも・何ページにも押せて、押した PDF にもう 1 度押しても、前の印は残る。同じ印の絵は 1 つだけ入る。
    #[test]
    fn stamps_add_up() {
        let image = mark();
        let paper = Paper::open(sample()).unwrap();
        assert_eq!((paper.pages(), paper.size(0), paper.signed), (2, (595.0, 842.0), false));
        let new = paper.stamped(&[put(0, (50.0, 50.0), &image), put(0, (450.0, 50.0), &image), put(1, (50.0, 400.0), &image)]).unwrap();
        let doc = Document::load_mem(&new).unwrap();
        let images = doc.objects.values().filter(|o| o.as_stream().is_ok_and(|s| s.dict.has(b"SMask"))).count();
        assert_eq!(images, 1);
        let twice = Paper::open(new).unwrap().stamped(&[put(0, (250.0, 750.0), &mark())]).unwrap();
        let paper = Paper::open(twice).unwrap();
        let (a, b) = (paper.draw(0, 1.0).unwrap(), paper.draw(1, 1.0).unwrap());
        for (p, x, y) in [(&a, 80, 80), (&a, 480, 80), (&a, 280, 780), (&b, 80, 430)] {
            assert_eq!(at(p, x, y), (220, 40, 40), "{x},{y}");
        }
    }

    /// 印の下の黒い字は、画面でも保存した PDF でも読める（朱肉と同じ重なり方）。
    #[test]
    fn letters_under_a_stamp_stay_readable() {
        let image = mark();
        let paper = Paper::open(sample()).unwrap();
        let mut shown = paper.draw(0, 1.0).unwrap();
        let spot = (278, 60); // 題の「見」の上
        let black: Vec<u32> = (spot.1..spot.1 + 40)
            .flat_map(|y| (spot.0..spot.0 + 40).map(move |x| (x, y)))
            .filter(|(x, y)| at(&shown, *x, *y).0 < 60)
            .map(|(x, y)| y * shown.width() + x)
            .collect();
        assert!(black.len() > 20, "題の字の上に押す（{}）", black.len());
        let new = paper.stamped(&[put(0, (278.0, 60.0), &image)]).unwrap();
        let saved = Paper::open(new).unwrap().draw(0, 1.0).unwrap();
        ink(&mut shown, &image, (278, 60));
        for p in [&shown, &saved] {
            assert!(black.iter().all(|i| p.pixels()[*i as usize].red() < 62));
        }
        let far = shown.pixels().iter().zip(saved.pixels()).filter(|(a, b)| a.red().abs_diff(b.red()) > 3).count();
        assert_eq!(far, 0, "画面で見た物と、保存した物が同じ");
    }

    /// 元の中身の q と Q が揃っていなくても、座標がずれない。
    #[test]
    fn unbalanced_pages_do_not_move_the_stamp() {
        assert_eq!(
            [unclosed(b"q 2 0 0 2 0 0 cm"), unclosed(b"Q 1 w"), unclosed(b"Q q q"), unclosed(b"q Q")],
            [(0, 1), (1, 0), (1, 2), (0, 0)]
        );
        let image = mark();
        let mut doc = Document::load_mem(&sample()).unwrap();
        let page = doc.get_pages()[&1];
        doc.change_page_content(page, b"q 2 0 0 2 30 30 cm 0 0 10 10 re f".to_vec()).unwrap();
        let mut data = vec![];
        doc.save_to(&mut data).unwrap();
        let new = Paper::open(data).unwrap().stamped(&[put(0, (100.0, 100.0), &image)]).unwrap();
        let after = Paper::open(new).unwrap().draw(0, 1.0).unwrap();
        assert_eq!([at(&after, 130, 130), at(&after, 150, 150), at(&after, 35, 805)], [(220, 40, 40), (255, 255, 255), (0, 0, 0)]);
    }

    #[test]
    fn what_cannot_be_opened_is_told_in_words() {
        for data in [vec![], b"not a pdf".to_vec(), sample()[..200].to_vec()] {
            let e = Paper::open(data).err().expect("開けない");
            assert!(e.contains("PDF"), "{e}");
        }
    }

    /// 字体の入っていない PDF の日本語も、この PC の字体で見える。
    #[test]
    fn japanese_without_embedded_fonts_is_visible() {
        if !FontBook::system().can_draw_japanese() {
            assert!(std::env::var("PS_REQUIRE_FONTS").is_err(), "日本語の字体がありません");
            return;
        }
        let p = Paper::open(sample()).unwrap().draw(0, 2.0).unwrap();
        // 題（御 見 積 書）の所の、黒い画素
        let dark = (110..170).flat_map(|y| (460..740).map(move |x| (x, y))).filter(|(x, y)| at(&p, *x, *y).0 < 100).count();
        assert!(dark > 1200, "字が見えない（黒い画素 {dark}）");
    }

    /// 線で囲まれた枠（承認・確認・担当の欄）の内側が分かる。欄の見出し・紙の余白・大きすぎる枠は、枠としない。
    #[test]
    fn frames_are_found_only_where_a_stamp_fits() {
        let paper = Paper::open(sample()).unwrap();
        for k in [1.0f32, 2.0, 3.0] {
            let page = paper.draw(0, k).unwrap();
            // 認印（10.5 mm）・日付印（15 mm）・社印（21 mm）
            for mm in [10.5, 15.0, 21.0] {
                let side = (mm * PT_PER_MM) as f32 * k;
                let at = |x: f32, y: f32| frame_at(&page, ((x * k) as i32, (y * k) as i32), side * 0.8, side * 2.8);
                for (x, y) in [(444.0, 510.0), (418.0, 484.0), (470.0, 536.0)] {
                    let f = at(x, y).unwrap_or_else(|| panic!("{k} 倍・{mm} mm・({x}, {y}): 枠が見つからない"));
                    let mid = ((f.0 + f.2) as f32 / 2.0 / k, (f.1 + f.3) as f32 / 2.0 / k);
                    assert!((mid.0 - 444.5).abs() < 1.5 && (mid.1 - 510.5).abs() < 1.5, "{k} 倍・{mm} mm: {mid:?}");
                }
                assert_eq!(
                    (at(420.0, 472.0), at(300.0, 700.0), at(1.0, 1.0), at(-5.0, 9000.0)),
                    (None, None, None, None),
                    "{k} 倍・{mm} mm"
                );
            }
        }
    }
}
