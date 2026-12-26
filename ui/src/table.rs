//! 表の共通の部品（見出し・並べ替え・行）。列の幅は `Col` の 1 か所で決め、見出しと行が同じ幅で並ぶ。行は見えている分だけ描く。

use crate::theme::{fs, pal, u};
use crate::widgets::tip;
use gpui::prelude::*;
use gpui::{div, rgb, uniform_list, AnyElement, Context, Div, FontWeight, SharedString, Stateful, UniformListScrollHandle, Window};
use gpui_component::scroll::ScrollableElement;
use std::ops::Range;

/// 行の高さ（px）。
pub const ROW: f32 = 42.0;

/// 列 1 つ。
#[derive(Clone, Copy)]
pub struct Col {
    pub title: &'static str,
    /// 幅（px）と、余った幅を分け合う割合
    pub w: f32,
    pub grow: f32,
    /// 右へそろえる（数）
    pub end: bool,
}

pub const fn col(title: &'static str, w: f32, grow: f32) -> Col {
    Col { title, w, grow, end: false }
}

pub const fn num(title: &'static str, w: f32) -> Col {
    Col { title, w, grow: 0.0, end: true }
}

impl Col {
    /// この列の幅の入れ物（見出しも行もこれに入れる）。
    pub fn cell(&self) -> Div {
        let d = div().flex().items_center().flex_basis(u(self.w)).flex_grow(self.grow).flex_shrink(1.).min_w_0().px(u(8.)).gap(u(6.));
        d.overflow_hidden().whitespace_nowrap().when(self.end, |d| d.justify_end())
    }

    /// 出すかを選ぶ入れ物（狭いときに外す列。見出しも行も同じ決め方で外す）。
    pub fn cell_if(&self, show: bool) -> Div {
        self.cell().when(!show, |d| d.hidden())
    }

    /// 並べ替えの見出し（sorted: この列で並べていれば、下へ大きくなるか。押したときの動きは呼ぶ側が足す）。
    pub fn sortable(&self, sorted: Option<bool>) -> Stateful<Div> {
        let mark = match sorted {
            None => "↕",
            Some(true) => "▲",
            Some(false) => "▼",
        };
        self.cell()
            .id(SharedString::from(format!("th-{}", self.title)))
            .h_full()
            .cursor_pointer()
            .hover(|s| s.bg(rgb(pal::LINE)))
            .tooltip(tip(format!("「{}」で並べ替える", self.title)))
            .when(sorted.is_some(), |d| d.text_color(rgb(pal::FOCUS)))
            .child(self.title)
            .child(div().text_size(u(11.)).child(mark))
    }
}

/// 見出しの行。
pub fn head(cells: Vec<AnyElement>) -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .h(u(36.))
        .px(u(8.))
        .bg(rgb(pal::CHIP))
        .border_b_1()
        .border_color(rgb(pal::LINE))
        .text_size(u(fs::SM))
        .text_color(rgb(pal::MUTED))
        .font_weight(FontWeight::BOLD)
        .children(cells)
}

/// 並べ替えの無い見出し。
pub fn plain_head(cols: &[Col]) -> Div {
    head(cols.iter().map(|c| c.cell().child(c.title).into_any_element()).collect())
}

/// 行の入れ物（tone: 地の色）。
pub fn row(id: impl Into<gpui::ElementId>, tone: u32) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .w_full()
        .items_center()
        .h(u(ROW))
        .px(u(8.))
        .border_b_1()
        .border_color(rgb(pal::LINE))
        .bg(rgb(tone))
        .text_size(u(fs::SM))
}

/// 表の枠（見出しと行の並び。行が無ければ empty の文）。
pub fn frame(head: Div, body: impl IntoElement) -> Div {
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .rounded(u(9.))
        .border_1()
        .border_color(rgb(pal::LINE))
        .bg(rgb(pal::PANEL))
        .overflow_hidden()
        .child(head)
        .child(body)
}

/// 行の並び（見えている分だけ描く。n 行）。
pub fn rows<V: 'static>(
    id: &'static str,
    n: usize,
    empty: String,
    scroll: &UniformListScrollHandle,
    cx: &mut Context<V>,
    one: impl Fn(&mut V, usize, &mut Window, &mut Context<V>) -> AnyElement + 'static,
) -> Div {
    let list = cx.processor(move |me: &mut V, r: Range<usize>, window, cx| r.map(|i| one(me, i, window, cx)).collect::<Vec<_>>());
    let area = div().relative().flex().flex_col().flex_1().min_h_0();
    if n == 0 {
        return area.items_center().justify_center().p(u(24.)).text_size(u(fs::SM)).text_color(rgb(pal::MUTED)).child(empty);
    }
    area.child(uniform_list(id, n, list).track_scroll(scroll).size_full()).vertical_scrollbar(scroll)
}
