//! Unfolding a notification to read all of it, the same in the tab's rows and
//! in the popup: how much there is to unfold, the arrow, and the text as it
//! unfolds.

use windows::Foundation::Numerics::Vector2;

use crate::layout::RectF;
use crate::ui::motion;
use crate::ui::painter::{Painter, TextStyle};

/// How much of a notification is unfolded.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Fold {
    /// What the rest of its title and of its text add to its height; both 0
    /// when it all shows as it is.
    pub more: (f32, f32),
    /// From 0, folded, to 1.
    pub open: f32,
}

impl Fold {
    pub fn can(&self) -> bool {
        self.more.0 + self.more.1 > 0.0
    }

    /// What it adds to the height now.
    pub fn h(&self) -> f32 {
        (self.more.0 + self.more.1) * self.open
    }
}

/// How far the notification `id` of `list` is unfolded now, on its way there.
pub fn open(list: &'static str, id: u32, unfolded: bool) -> f32 {
    let target = if unfolded { 1.0 } else { 0.0 };
    let v = motion::value(list, id.into(), target, motion::now());
    // The last of the way is too little to be drawn for.
    if (v - target).abs() <= 0.005 { target } else { v.clamp(0.0, 1.0) }
}

/// What the lines of `s` after its first one take, `w` wide.
pub fn more_lines(p: &Painter, s: &str, w: f32, st: &TextStyle) -> f32 {
    if s.is_empty() || !s.contains('\n') && p.text_width(s, st) <= w {
        return 0.0;
    }
    p.lines_height(s, w, st).map_or(0.0, |(all, line)| (all - line).max(0.0).ceil())
}

/// `line` in `r`, or, once `more` of its height is unfolded, what fits in
/// there of all the lines of `s`.
pub fn draw_text(p: &mut Painter, line: &str, s: &str, r: RectF, more: f32, st: &TextStyle) {
    let all = if more > 0.0 { p.lines(s, r.w, st).zip(p.lines_height(s, r.w, st)) } else { None };
    let Some((lines, (_, line_h))) = all else { return p.text(line, r, st) };
    p.push_clip(RectF { h: r.h + more, ..r });
    p.draw_lines(&lines, r.x, r.y + (r.h - line_h) / 2.0, st.color);
    p.pop_clip();
}

/// An arrow that points down, and up once `open` is 1.
pub fn draw_arrow(p: &mut Painter, r: RectF, open: f32) {
    let (x, y) = (r.x + r.w / 2.0, r.y + r.h / 2.0);
    let dy = 2.0 * (1.0 - 2.0 * open);
    let color = p.theme.subtext;
    p.stroke(&[Vector2 { x: x - 4.0, y: y - dy }, Vector2 { x, y: y + dy }, Vector2 { x: x + 4.0, y: y - dy }], 1.2, color);
}
