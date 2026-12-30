//! Settings' "Your key": the user's own key for Google or DeepL, and where
//! to get one.

use super::widgets::{self, Pointer, faint};
use crate::config::{Rgba, TranslateBy};
use crate::i18n::tr;
use crate::layout::RectF;
use crate::translate::keys;
use crate::ui::confirm::DANGER;
use crate::ui::painter::{Painter, TextStyle};

const GOOD: Rgba = Rgba(0x5E, 0xD6, 0x7E, 0xFF);
const TROUBLE: Rgba = Rgba(0xFF, 0xC4, 0x4D, 0xFF);
const LINE_H: f32 = 20.0;
/// From the row's top to the first line under its label.
const FIRST: f32 = 60.0;

/// What a press does here.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum KeyHit {
    Open(TranslateBy),
    Paste(TranslateBy),
    Remove(TranslateBy),
}

/// Where a key is made, and how.
pub fn page(by: TranslateBy) -> &'static str {
    match by {
        TranslateBy::Google => "https://console.cloud.google.com/apis/library/translate.googleapis.com",
        _ => "https://www.deepl.com/your-account/keys",
    }
}

fn steps(by: TranslateBy) -> &'static str {
    match by {
        TranslateBy::Google => tr("In Google Cloud, turn on the Cloud Translation API, create an API key and copy it."),
        _ => tr("With a DeepL API account, free or paid, create a key and copy it."),
    }
}

pub fn height(by: TranslateBy) -> f32 {
    if by.needs_key() { 162.0 } else { 92.0 }
}

/// Draws the part below the row's label; `asked`: the first click on the ×
/// was made; `said`: what the last paste found wrong.
pub fn draw(p: &mut Painter, ptr: &Pointer, r: RectF, by: TranslateBy, asked: bool, said: Option<&str>, hits: &mut Vec<(RectF, KeyHit)>) {
    let line = RectF { x: r.x + widgets::INSET, y: r.y + FIRST, w: r.w - 2.0 * widgets::INSET, h: LINE_H };
    let st = TextStyle { size: 12.0, color: faint(0xD8), ellipsis: true, ..TextStyle::default() };
    if !by.needs_key() {
        p.text(tr("MyMemory needs no key."), line, &st);
        return;
    }
    p.text(steps(by), line, &st);
    let y = line.y + LINE_H + 8.0;
    let open = widgets::button(p, ptr, line.x, y, tr("Get a key"));
    hits.push((open, KeyHit::Open(by)));
    let paste = widgets::button(p, ptr, open.x + open.w + 10.0, y, tr("Paste key"));
    hits.push((paste, KeyHit::Paste(by)));
    let kept = keys::has(by);
    let state = RectF { y: paste.y + paste.h + 10.0, ..line };
    let strong = TextStyle { weight: 600, ..st.clone() };
    let (words, how) = match said {
        _ if asked => (tr("Remove?"), TextStyle { color: DANGER, ..strong }),
        Some(s) => (s, TextStyle { color: TROUBLE, ..strong }),
        None if kept => (tr("Key saved, encrypted for your Windows account"), TextStyle { color: GOOD, ..strong }),
        None => (tr("No key yet"), TextStyle { color: faint(0x88), ..st }),
    };
    let x = RectF { x: line.x + p.text_width(words, &how).ceil().min(line.w - 28.0) + 6.0, y: state.y - 2.0, w: 24.0, h: 24.0 };
    p.text(words, RectF { w: x.x - line.x, ..state }, &how);
    if kept {
        widgets::cross(p, ptr, x, 10.0);
        hits.push((x, KeyHit::Remove(by)));
    }
}
