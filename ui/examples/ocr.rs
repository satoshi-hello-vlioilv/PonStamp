//! 文字の読み取りの精度を測る（評価関数。Windows の CI が流す）。
//!
//!     cargo run -p ponstamp-ui --example ocr -- [出力フォルダ]
//!
//! 事務でよく撮る文を、Windows の画面の字体・大きさ・色で描き、読み取った字の誤りの率を倍率ごとに出す。
//! アプリが使う倍率（ocr::ZOOM）での誤りの率が上限を超えたら、失敗で終わる。

use ps_core::shot::text::{error_rate, paste, spans};
use ps_core::stamp::FontBook;
use std::time::Instant;
use tiny_skia::{Color, FillRule, Paint, Pixmap, Transform};

const LINES: [&str; 10] = [
    "見積の確認をお願いします。納期は1月15日(金)です。",
    "株式会社見本商事 営業部 山田太郎 様",
    "ご注文番号: A-20261226-0042 合計 2,889,600円(税込)",
    "お問い合わせは support@example.co.jp または 03-1234-5678 まで",
    "ファイルを保存できませんでした。もう一度お試しください。",
    "C:\\Users\\yamada\\Documents\\手順書_第3版.xlsx",
    "サーバーに接続できません (エラー コード 0x80070035)",
    "設定 → 時刻と言語 → 言語と地域 を開く",
    "Windows 11 Pro 64ビット バージョン 24H2",
    "請求書の発行日と支払期限をご確認のうえ、ご返信ください",
];
/// 読み違いの直し方（core の tidy.rs）を決めるのに**使っていない**文。直しが見本にだけ効く物になっていないかを確かめる。
const FRESH: [&str; 10] = [
    "会議の資料を共有フォルダーに置きました。ご確認ください。",
    "お客様番号 K-3051-7788 / 担当 鈴木花子",
    "D:\\Projects\\report\\月次報告_12月.docx",
    "メール tanaka@mail.example.jp 携帯 090-8765-4321",
    "アップデートの後に、パソコンを再起動してください",
    "在庫数 1,250 個、単価 3,980円、値引き 10%",
    "エラーが発生したため、処理を中止しました (0xC0000005)",
    "納品先の住所と電話番号をもう一度お知らせください",
    "Microsoft Excel で開くと、文字が崩れることがあります",
    "ネットワークの設定を変更する権限がありません",
];
/// 字体・字の大きさ（画素。100% の表示で 12、125% で 15、150% で 18 くらい）・字と地の色。
const LOOKS: [(&str, f32, u32, u32); 7] = [
    ("Yu Gothic UI", 12.0, 0x1d2330, 0xffffff),
    ("Yu Gothic UI", 15.0, 0x1d2330, 0xffffff),
    ("Meiryo", 15.0, 0x1d2330, 0xffffff),
    ("Yu Gothic", 18.0, 0x333333, 0xffffff),
    ("MS Gothic", 15.0, 0x000000, 0xffffff),
    ("Meiryo", 15.0, 0xffffff, 0x1f6f43),
    ("Meiryo", 15.0, 0x5f6b7a, 0xf6f7fb),
];
const ZOOMS: [f32; 5] = [1.0, 1.5, 2.0, 2.5, 3.0];
/// 誤りの率の上限（すべての見た目をならして）。
const LIMIT: f32 = 0.05;

fn color(c: u32) -> Color {
    Color::from_rgba8((c >> 16) as u8, (c >> 8) as u8, c as u8, 255)
}

fn draw(lines: &[&str], (font, size, fg, bg): (&str, f32, u32, u32)) -> Pixmap {
    let step = (size * 2.0).ceil();
    let mut pm = Pixmap::new((size * 44.0) as u32, (step * (lines.len() as f32 + 1.0)) as u32).expect("画像の大きさ");
    pm.fill(color(bg));
    let chain = FontBook::system().chain_of(&[font, "Yu Gothic", "Meiryo", "MS Gothic", "IPAexGothic", "IPAPGothic"]);
    let mut paint = Paint { anti_alias: true, ..Default::default() };
    paint.set_color(color(fg));
    let s = size / ps_core::stamp::font::FS;
    for (i, t) in lines.iter().enumerate() {
        if let Some(p) = chain.path_of(t) {
            let at = Transform::from_translate(size, step * (i as f32 + 1.0)).pre_scale(s, s);
            pm.fill_path(&p, &paint, FillRule::Winding, at, None);
        }
    }
    pm
}

/// 1 組の文を、見た目と倍率ごとに読む → 倍率ごとの誤りの率（見た目をならした物）。
fn measure(name: &str, lines: &[&str], out: Option<&str>) -> [f32; ZOOMS.len()] {
    let want = lines.join("\n");
    let mut total = [0.0f32; ZOOMS.len()];
    println!("== {name}");
    for (i, look) in LOOKS.into_iter().enumerate() {
        let pm = draw(lines, look);
        if let Some(d) = out {
            std::fs::create_dir_all(d).expect("出力フォルダ");
            pm.save_png(format!("{d}/{name}-{i}.png")).expect("画像を書く");
        }
        for (z, zoom) in ZOOMS.into_iter().enumerate() {
            let from = Instant::now();
            let words = match ps_ui::ocr::read_at(&pm, zoom) {
                Ok(w) => w,
                Err(e) => {
                    println!("FAIL {e}");
                    std::process::exit(1);
                }
            };
            let ms = from.elapsed().as_millis();
            let tall = words.iter().map(|w| w.area.h).max().unwrap_or(0);
            let got = paste(&spans(words));
            let e = error_rate(&want, &got);
            total[z] += e / LOOKS.len() as f32;
            println!("{} {}px 倍率 {zoom}: 誤り {:.1}%（{ms} ms・字の高さ {tall}）", look.0, look.1, e * 100.0);
            if zoom == ps_ui::ocr::ZOOM {
                println!("{got}\n");
            }
        }
    }
    for (z, e) in ZOOMS.iter().zip(total) {
        println!("平均 {name} 倍率 {z}: 誤り {:.1}%", e * 100.0);
    }
    total
}

fn main() {
    let out = std::env::args().nth(1);
    let sets = [("見本の文", &LINES), ("直しに使っていない文", &FRESH)];
    let mine = ZOOMS.iter().position(|z| *z == ps_ui::ocr::ZOOM).expect("アプリの倍率も測る");
    let mut ok = true;
    for (name, lines) in sets {
        let e = measure(name, lines, out.as_deref())[mine];
        ok &= e <= LIMIT;
        println!("{} {name}: 誤りの率 {:.1}%（上限 {:.0}%）", if e <= LIMIT { "OK" } else { "FAIL" }, e * 100.0, LIMIT * 100.0);
    }
    std::process::exit(i32::from(!ok));
}
