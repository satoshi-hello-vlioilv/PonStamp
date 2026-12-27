//! 印を画面の絵にする（市松の地に重ね、GPUI の絵の並び BGRA にする）。

use gpui::RenderImage;
use ps_core::stamp::{render, Opts, Settings};
use std::sync::Arc;
use tiny_skia::Pixmap;

/// 地の色（透明を示す市松と、白紙）。0xRRGGBB。
#[derive(Clone, Copy)]
pub enum Ground {
    /// 市松（2 色。1 辺 cell 画素）
    Checker { a: u32, b: u32, cell: u32 },
    /// 1 色
    Flat(u32),
}

fn rgb(c: u32) -> [u8; 3] {
    [(c >> 16) as u8, (c >> 8) as u8, c as u8]
}

/// premultiplied の RGBA の絵を、地に重ねた不透明な BGRA の絵にする（stamp は中央に stamp_px、全体は side 画素の正方形）。
fn compose(stamp: &Pixmap, side: u32, ground: Ground) -> Vec<u8> {
    let mut out = vec![0_u8; (side * side * 4) as usize];
    let off = (side.saturating_sub(stamp.width())) / 2;
    let sw = stamp.width();
    for y in 0..side {
        for x in 0..side {
            let g = match ground {
                Ground::Flat(c) => rgb(c),
                Ground::Checker { a, b, cell } => rgb(if (x / cell + y / cell) % 2 == 0 { a } else { b }),
            };
            let (mut r, mut gg, mut b) = (u32::from(g[0]), u32::from(g[1]), u32::from(g[2]));
            if x >= off && y >= off && x - off < sw && y - off < stamp.height() {
                let i = (((y - off) * sw + (x - off)) * 4) as usize;
                let p = &stamp.data()[i..i + 4];
                let inv = 255 - u32::from(p[3]);
                r = u32::from(p[0]) + (r * inv + 127) / 255;
                gg = u32::from(p[1]) + (gg * inv + 127) / 255;
                b = u32::from(p[2]) + (b * inv + 127) / 255;
            }
            let o = ((y * side + x) * 4) as usize;
            out[o..o + 4].copy_from_slice(&[b.min(255) as u8, gg.min(255) as u8, r.min(255) as u8, 255]);
        }
    }
    out
}

/// BGRA の並びを GPUI の絵にする。
fn to_image(bgra: Vec<u8>, w: u32, h: u32) -> Option<Arc<RenderImage>> {
    let img = image::RgbaImage::from_raw(w, h, bgra)?;
    Some(Arc::new(RenderImage::new(vec![image::Frame::new(img)])))
}

/// プレビュー: 地（市松か白紙）の中央に、印を 84% の大きさで置く。side は絵の一辺（画素）。
pub fn preview(s: &Settings, side: u32, ground: Ground) -> Option<Arc<RenderImage>> {
    let stamp_px = ((side as f32) * 0.84).round() as u32;
    let pm = render(s, stamp_px, Opts::default(), None);
    to_image(compose(&pm, side, ground), side, side)
}

/// 登録した印の見本: 札の地に重ねた小さな絵。
pub fn thumb(s: &Settings, side: u32, flat: u32) -> Option<Arc<RenderImage>> {
    let pm = render(s, side, Opts::default(), None);
    to_image(compose(&pm, side, Ground::Flat(flat)), side, side)
}

/// 印を side（px）で描く。小さいときは、大きく描いて縮める（そのまま描くと、輪や字がかすれで途切れて見える）。
pub fn stamp_at(s: &Settings, side: u32) -> Pixmap {
    let side = side.max(1);
    let big = side * 400u32.div_ceil(side);
    let pm = render(s, big, Opts::default(), None);
    ps_core::shot::shrink(&pm, ps_core::shot::Area { x: 0, y: 0, w: big as i32, h: big as i32 }, side, side)
}

/// 地の透けた絵を、そのまま GPUI の絵にする。
pub fn clear(pm: &Pixmap) -> Option<Arc<RenderImage>> {
    let bgra = pm.pixels().iter().map(|p| p.demultiply()).flat_map(|c| [c.blue(), c.green(), c.red(), c.alpha()]).collect();
    to_image(bgra, pm.width(), pm.height())
}

/// ものさしの絵（白地・不透明）。
pub fn ruler(dpi: u32) -> Option<Arc<RenderImage>> {
    opaque(&ps_core::ruler::draw_ruler(dpi))
}

/// 不透明な絵（撮った画面・ものさし）を、そのまま GPUI の絵にする。
pub fn opaque(pm: &Pixmap) -> Option<Arc<RenderImage>> {
    let mut bgra = pm.data().to_vec();
    bgra.as_chunks_mut::<4>().0.iter_mut().for_each(|p| *p = [p[2], p[1], p[0], 255]);
    to_image(bgra, pm.width(), pm.height())
}

/// 撮った画像の見本（max_w×max_h に収まる大きさ）。
pub fn shot_thumb(pm: &Pixmap, area: ps_core::shot::Area, max_w: f32, max_h: f32) -> Option<Arc<RenderImage>> {
    let k = (max_w / area.w as f32).min(max_h / area.h as f32).min(1.0);
    opaque(&ps_core::shot::shrink(pm, area, (area.w as f32 * k).round() as u32, (area.h as f32 * k).round() as u32))
}

/// アプリの絵（見出しの帯。app/stamp.ico と同じ絵。作るとき build.rs が 256px の PNG を取り出す）。
pub fn logo() -> Option<Arc<RenderImage>> {
    let px = ps_core::pngx::decode(ICON_PNG).ok()?;
    let mut bgra = px.rgba;
    bgra.as_chunks_mut::<4>().0.iter_mut().for_each(|p| p.swap(0, 2));
    to_image(bgra, px.width, px.height)
}

/// 窓・通知領域・見出しの帯のアプリの絵。
pub const ICON_PNG: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/icon.png"));
