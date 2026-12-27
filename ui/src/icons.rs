//! 線の絵（Lucide）。画面のコードは `icon(Ic::Camera, 16.0, pal::TEXT)` のように名前で使う。

use crate::theme::u;
use gpui::{prelude::*, rgb, svg, AssetSource, SharedString, Svg};
use gpui_kit_assets::{icon_assets, Assets as Base};
use std::borrow::Cow;

pub use gpui_kit_assets::IconName as Ic;

// 部品集の既定に無い絵だけを、名前を挙げて exe に入れる（すべて入れると exe が大きくなる）
icon_assets!(
    Extra,
    [
        ArrowLeft,
        ArrowRight,
        Ban,
        Camera,
        Check,
        Copy,
        Crop,
        Grid3x3,
        Highlighter,
        Clock,
        Columns3,
        FolderOpen,
        FileText,
        House,
        Images,
        LayoutGrid,
        ListOrdered,
        Monitor,
        MonitorCheck,
        MousePointer2,
        MoveUpRight,
        PackageOpen,
        Pencil,
        Pin,
        Plus,
        Minus,
        Redo2,
        Repeat,
        Rows3,
        Save,
        Scan,
        ScanText,
        ShieldCheck,
        Square,
        Stamp,
        Trash,
        Type,
        Undo2,
        X
    ]
);

/// 絵の置き場（部品集の既定＋この画面で使う物）。
pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> gpui::Result<Option<Cow<'static, [u8]>>> {
        match Extra.load(path)? {
            Some(b) => Ok(Some(b)),
            None => Base.load(path),
        }
    }

    fn list(&self, path: &str) -> gpui::Result<Vec<SharedString>> {
        let mut all = Base.list(path)?;
        all.extend(Extra.list(path)?);
        Ok(all)
    }
}

/// 絵 1 つ（大きさは画面の倍率に従う）。
pub fn icon(name: Ic, size: f32, color: u32) -> Svg {
    svg().path(name.path()).flex_none().size(u(size)).text_color(rgb(color))
}
