//! 画像の字を読み取る（Windows に入っている読み取り。画像を PC の外へ出さない）。
//!
//! 画面の字は小さく（12〜16 画素）、そのままでは日本語を読み違えやすいので、大きくしてから渡す（倍率は `cargo run --example ocr` で測って決めた）。
//! ほかの OS では読めない（Err）。字の並べ方は `ps_core::shot::text`。

use ps_core::shot::text::Word;
use tiny_skia::Pixmap;

/// 渡す前に大きくする倍率。
pub const ZOOM: f32 = 2.0;

/// 画像の字を読む → 語（字と、画像の中の場所）。
pub fn read(image: &Pixmap) -> Result<Vec<Word>, String> {
    read_at(image, ZOOM)
}

/// 倍率を決めて読む（測る道具も使う）。
pub fn read_at(image: &Pixmap, zoom: f32) -> Result<Vec<Word>, String> {
    imp::read(image, zoom)
}

#[cfg(windows)]
mod imp {
    use super::*;
    use ps_core::shot::Area;
    use tiny_skia::{FilterQuality, PixmapPaint, Transform};
    use windows::core::{Result as Win, HSTRING};
    use windows::Globalization::Language;
    use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
    use windows::Media::Ocr::OcrEngine;
    use windows::Storage::Streams::DataWriter;

    const NO_LANGUAGE: &str = "この PC の Windows に、日本語の文字の読み取りが入っていません。Windows の設定 → 時刻と言語 → 言語と地域 → 日本語の「言語のオプション」で、光学式文字認識を入れてください";

    pub fn read(image: &Pixmap, zoom: f32) -> Result<Vec<Word>, String> {
        let engine =
            OcrEngine::TryCreateFromLanguage(&Language::CreateLanguage(&HSTRING::from("ja")).map_err(said)?).map_err(|_| NO_LANGUAGE)?;
        // 渡せる大きさに限りがある。超えるなら倍率を下げる
        let limit = OcrEngine::MaxImageDimension().unwrap_or(2600) as f32;
        let zoom = zoom.min(limit / image.width().max(image.height()) as f32);
        let words = recognize(&engine, image, zoom).map_err(said)?;
        Ok(words)
    }

    fn said(e: windows::core::Error) -> String {
        format!("文字を読み取れませんでした（{e}）")
    }

    fn recognize(engine: &OcrEngine, image: &Pixmap, zoom: f32) -> Win<Vec<Word>> {
        let (w, h) = ((image.width() as f32 * zoom).max(1.0) as u32, (image.height() as f32 * zoom).max(1.0) as u32);
        let mut big = Pixmap::new(w, h).ok_or_else(windows::core::Error::empty)?;
        big.fill(tiny_skia::Color::WHITE);
        let paint = PixmapPaint { quality: FilterQuality::Bicubic, ..Default::default() };
        big.draw_pixmap(0, 0, image.as_ref(), &paint, Transform::from_scale(zoom, zoom), None);
        // RGBA → BGRA（透けた所は白に乗せたので、残りは不透明）
        let bytes: Vec<u8> = big.data().as_chunks::<4>().0.iter().flat_map(|p| [p[2], p[1], p[0], p[3]]).collect();
        let writer = DataWriter::new()?;
        writer.WriteBytes(&bytes)?;
        let bitmap = SoftwareBitmap::CreateCopyFromBuffer(&writer.DetachBuffer()?, BitmapPixelFormat::Bgra8, w as i32, h as i32)?;
        let result = engine.RecognizeAsync(&bitmap)?.join()?;
        let mut out = vec![];
        for line in result.Lines()? {
            for word in line.Words()? {
                let r = word.BoundingRect()?;
                let px = |v: f32| (v / zoom).round() as i32;
                let area = Area { x: px(r.X), y: px(r.Y), w: px(r.Width).max(1), h: px(r.Height).max(1) };
                out.push(Word { text: word.Text()?.to_string(), area });
            }
        }
        Ok(out)
    }
}

#[cfg(not(windows))]
mod imp {
    use super::*;

    pub fn read(_: &Pixmap, _: f32) -> Result<Vec<Word>, String> {
        Err("文字の読み取りは Windows だけで使えます".into())
    }
}
