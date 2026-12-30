//! What is written at the top, the languages under it, the translation below.

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY;

use super::{TARGETS, Trouble, fetch, most_bytes, usual_target};
use crate::clipboard::panel::tick_ms;
use crate::clipboard::watch::{self, Captured, Payload};
use crate::config::{TakeCopied, TranslateBy, data_dir};
use crate::events::{AppEvent, EventSender};
use crate::i18n::{current, tr, trf};
use crate::kept;
use crate::layout::RectF;
use crate::log;
use crate::panels::{Ctx, Panel, PanelId, TextMenu};
use crate::ui::confirm::DANGER;
use crate::ui::hit::{Action, HitRegion};
use crate::ui::painter::{Align, Painter, TextStyle};
use crate::ui::textbox::TextBox;

const GAP: f32 = 6.0;
const BAR_H: f32 = 24.0;
const NOTE_H: f32 = 14.0;
const GO_W: f32 = 96.0;
const RADIUS: f32 = 8.0;
const PAD: f32 = 10.0;
const COPY_W: f32 = 26.0;
const TEXT: f32 = 13.5;
/// Typing this long ago, what was typed goes off by itself.
const PAUSE_MS: u64 = 1200;
const PAUSE_TICK_MS: u32 = 200;

const GLYPH_COPY: char = '\u{E8C8}';
const GLYPH_COPIED: char = '\u{E73E}';

#[derive(Clone, Debug, PartialEq)]
pub enum TranslateAction {
    /// Into the language at this place in `TARGETS`.
    Into(usize),
    Go,
    Copy,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum State {
    #[default]
    Idle,
    Waiting,
    Done,
    Trouble(Trouble),
}

pub struct TranslatePanel {
    input: TextBox,
    output: TextBox,
    /// The language chosen; `None` until the tab is first opened.
    to: Option<&'static str>,
    state: State,
    /// Who translates, as set when the tab was opened.
    by: TranslateBy,
    /// Which request is waited for: older answers are dropped.
    run: u64,
    copied: bool,
    over_output: bool,
    /// Where the translation was drawn last.
    result: RectF,
    /// What the translation on show (or waited for) is of.
    sent: String,
    /// Put in from the clipboard by the tab itself, and neither sent nor
    /// changed yet: it goes only when asked to.
    offered: bool,
    /// The clipboard's text last put in (or the translation copied), not to be put in again.
    seen: String,
    /// When what was typed goes off by itself, and the way there.
    due: Option<u64>,
    tx: Option<EventSender>,
}

impl Default for TranslatePanel {
    fn default() -> Self {
        TranslatePanel {
            input: TextBox::default(),
            output: TextBox::reading(),
            to: None,
            state: State::default(),
            by: TranslateBy::default(),
            run: 0,
            copied: false,
            over_output: false,
            result: RectF::default(),
            sent: String::new(),
            offered: false,
            seen: String::new(),
            due: None,
            tx: None,
        }
    }
}

impl TranslatePanel {
    pub fn new() -> Self {
        Self::default()
    }

    fn to(&self) -> &'static str {
        self.to.unwrap_or_else(|| usual_target(current()))
    }

    /// What would be sent; `None` when there is nothing, or too much.
    fn to_send(&self) -> Option<&str> {
        Some(self.input.text().trim()).filter(|t| !t.is_empty() && t.len() <= most_bytes(self.by))
    }

    fn go(&mut self, tx: &EventSender) {
        self.due = None;
        let Some(text) = self.to_send() else { return };
        let text = text.to_string();
        // Asked for: what is changed in it from now on follows by itself.
        self.offered = false;
        self.run += 1;
        self.state = State::Waiting;
        self.copied = false;
        self.output.set("");
        self.sent = text.clone();
        fetch(self.run, self.by, text, self.to(), tx.clone());
    }

    /// What was translated is not what is written now: it goes away, and an
    /// answer still on its way is dropped.
    fn forget(&mut self) {
        self.run += 1;
        self.state = State::Idle;
        self.copied = false;
        self.sent.clear();
        self.output.set("");
    }

    /// The input may have changed.
    fn edited(&mut self, now: u64) {
        // Changed by hand: it is one's own now.
        if self.input.text().trim() != self.seen {
            self.offered = false;
        }
        if self.input.text().trim() == self.sent {
            return;
        }
        if self.state != State::Idle {
            self.forget();
        }
        self.wait(now);
    }

    /// What is written goes off after a pause, unless it was only offered.
    fn wait(&mut self, now: u64) {
        self.due = (!self.offered && self.to_send().is_some()).then_some(now + PAUSE_MS);
    }

    /// The tab opens, with this on the clipboard; `at_once`: it is sent too.
    fn opened(&mut self, clip: Option<&str>, at_once: bool, now: u64) {
        if clip.is_some_and(|c| self.offer(c)) {
            self.due = (at_once && self.to_send().is_some()).then_some(now);
        } else if self.state == State::Idle {
            // Closed before its pause was over.
            self.wait(now);
        }
    }

    /// The clipboard's text, put in ready to be sent (but not sent), unless
    /// something of one's own is written and not translated yet; whether it was.
    fn offer(&mut self, clip: &str) -> bool {
        let text = clip.replace("\r\n", "\n");
        let text = text.trim();
        let own = !self.input.text().is_empty() && self.input.text() != self.seen && self.state != State::Done;
        if own || text.is_empty() || text.len() > most_bytes(self.by) || text == self.seen {
            return false;
        }
        self.seen = text.to_string();
        // Pasted by hand before: it is there, with its translation.
        if self.input.text().trim() == text {
            return false;
        }
        self.input.set(text);
        self.offered = true;
        self.due = None;
        self.forget();
        true
    }

    fn answered(&mut self, run: u64, answer: &Result<String, Trouble>) -> bool {
        if run != self.run {
            return false;
        }
        match answer {
            Ok(text) => {
                self.output.set(text);
                self.output.to_start();
                self.state = State::Done;
            }
            Err(t) => self.state = State::Trouble(*t),
        }
        true
    }

    fn copy(&mut self, hwnd: HWND) {
        if self.state != State::Done {
            return;
        }
        match watch::write(hwnd, Payload::Text(&self.output.text().replace('\n', "\r\n"))) {
            Ok(()) => {
                self.copied = true;
                // Not to come back in as something to translate.
                self.seen = self.output.text().trim().to_string();
            }
            Err(e) => log::debug(&format!("copying the translation failed: {e}")),
        }
    }

    fn card(p: &mut Painter, r: RectF, active: bool) -> RectF {
        p.card(r, RADIUS);
        if active {
            let t = p.theme.text;
            p.round_rect(r, RADIUS, crate::config::Rgba(t.0, t.1, t.2, 0x0A));
        }
        RectF { x: r.x + PAD, y: r.y + PAD - 3.0, w: r.w - 2.0 * PAD, h: r.h - PAD - 1.0 }
    }

    fn draw_bar(&mut self, p: &mut Painter, r: RectF, hits: &mut Vec<HitRegion>) {
        let theme = p.theme.clone();
        let w = (r.w - GO_W - GAP) / TARGETS.len() as f32;
        for (i, (code, shown)) in TARGETS.into_iter().enumerate() {
            let b = RectF { x: r.x + i as f32 * w, w, ..r };
            let on = code == self.to();
            if on {
                p.chosen(b.inset(1.0));
            }
            let color = if on { theme.accent } else { theme.subtext };
            p.text(shown, b, &TextStyle { size: 10.5, color, align: Align::Center, ..TextStyle::default() });
            hits.push(HitRegion { rect: b, action: Action::Translate(TranslateAction::Into(i)), drag: false });
        }
        let go = RectF { x: r.x + r.w - GO_W, w: GO_W, ..r };
        p.button(go);
        let color = if self.to_send().is_some() { theme.text } else { theme.subtext };
        p.text(tr("Translate"), go, &TextStyle { size: 12.0, color, align: Align::Center, ..TextStyle::default() });
        hits.push(HitRegion { rect: go, action: Action::Translate(TranslateAction::Go), drag: false });
    }

    fn draw_result(&mut self, p: &mut Painter, r: RectF, hits: &mut Vec<HitRegion>) {
        let theme = p.theme.clone();
        let mut inner = Self::card(p, r, false);
        self.result = r;
        let faint = TextStyle { size: 12.0, color: theme.subtext, ..TextStyle::default() };
        let words = match self.state {
            State::Idle => Some((tr("The translation shows here"), theme.subtext)),
            State::Waiting => Some((tr("Translating…"), theme.subtext)),
            State::Trouble(Trouble::Limit) => Some((tr("Today's free limit is used up"), DANGER)),
            State::Trouble(Trouble::KeyLimit) => Some((tr("The provider's limit is reached"), DANGER)),
            State::Trouble(Trouble::NoKey) => Some((tr("Add your key in Settings > Translator"), DANGER)),
            State::Trouble(Trouble::Refused) => Some((tr("The provider refused your key"), DANGER)),
            State::Trouble(Trouble::Failed) => Some((tr("Couldn't translate"), DANGER)),
            State::Done => None,
        };
        if let Some((words, color)) = words {
            p.text(words, RectF { h: 18.0, ..inner }, &TextStyle { color, ..faint });
            return;
        }
        inner.w -= COPY_W;
        self.output.draw(p, inner, "", TEXT);
        let b = RectF { x: r.x + r.w - COPY_W - 4.0, y: r.y + 4.0, w: COPY_W, h: 22.0 };
        p.icon(if self.copied { GLYPH_COPIED } else { GLYPH_COPY }, b, 12.0, theme.subtext);
        hits.push(HitRegion { rect: b, action: Action::Translate(TranslateAction::Copy), drag: false });
    }
}

impl Panel for TranslatePanel {
    fn id(&self) -> PanelId {
        PanelId::Translate
    }

    fn on_open(&mut self, ctx: &mut Ctx) {
        self.tx = Some(ctx.tx.clone());
        if self.to.is_none() {
            let kept = kept::load::<String>(&data_dir().join("translate.json"));
            self.to = TARGETS.iter().map(|t| t.0).find(|c| *c == kept);
        }
        if self.by != ctx.cfg.translate.provider {
            self.by = ctx.cfg.translate.provider;
            // The other one's trouble; its translations stay.
            if matches!(self.state, State::Trouble(_)) {
                self.forget();
            }
        }
        // Never what a password manager marked as private.
        let take = ctx.cfg.translate.clipboard;
        let clip = match take {
            TakeCopied::Off => None,
            _ => watch::read(ctx.hwnd, false, false, &ctx.cfg.clipboard.skip_apps),
        };
        let clip = match clip {
            Some((Captured::Text(clip), false, _)) => Some(clip),
            _ => None,
        };
        self.opened(clip.as_deref(), take == TakeCopied::Translate, tick_ms());
    }

    fn on_close(&mut self, _ctx: &mut Ctx) {
        self.input.keys.release();
        self.due = None;
    }

    fn draw(&mut self, p: &mut Painter, area: RectF, hits: &mut Vec<HitRegion>) {
        if self.due.is_some_and(|at| tick_ms() >= at) {
            if let Some(tx) = self.tx.clone() {
                self.go(&tx);
            }
        }
        let theme = p.theme.clone();
        let h = ((area.h - BAR_H - NOTE_H - 3.0 * GAP) / 2.0).max(0.0);
        let top = RectF { h, ..area };
        let inner = Self::card(p, top, self.input.keys.active());
        self.input.draw(p, inner, tr("Write or paste a short text, then Enter"), TEXT);
        let bar = RectF { y: top.y + h + GAP, h: BAR_H, ..area };
        self.draw_bar(p, bar, hits);
        self.draw_result(p, RectF { y: bar.y + BAR_H + GAP, h, ..area }, hits);
        // Always on show: what is written here leaves this PC.
        let note = RectF { y: area.y + area.h - NOTE_H, h: NOTE_H, ..area };
        let small = TextStyle { size: 10.5, color: theme.subtext, ..TextStyle::default() };
        let whom = match self.by {
            TranslateBy::MyMemory => tr("Sent to MyMemory, which keeps it: write nothing private").to_string(),
            by => trf("Sent to {}: write nothing private", &[&by.shown()]),
        };
        p.text(&whom, RectF { w: note.w - 70.0, ..note }, &small);
        let bytes = self.input.text().trim().len();
        if bytes > 0 {
            let most = most_bytes(self.by);
            let color = if bytes > most { DANGER } else { theme.subtext };
            p.text(&format!("{bytes} / {most}"), note, &TextStyle { color, align: Align::Right, ..small });
        }
    }

    fn on_action(&mut self, a: &Action, ctx: &mut Ctx) -> bool {
        let Action::Translate(a) = a else { return false };
        match a {
            TranslateAction::Into(i) => {
                let Some((code, _)) = TARGETS.get(*i) else { return false };
                self.to = Some(code);
                // Already sent: the same again, into this one.
                if self.state != State::Idle {
                    self.go(ctx.tx);
                }
                if let Err(e) = kept::save(&data_dir().join("translate.json"), &code.to_string()) {
                    log::debug(&format!("keeping the language failed: {e}"));
                }
            }
            TranslateAction::Go => self.go(ctx.tx),
            TranslateAction::Copy => self.copy(ctx.hwnd),
        }
        true
    }

    fn on_event(&mut self, e: &AppEvent, _ctx: &mut Ctx) -> bool {
        match e {
            AppEvent::Translated { run, answer } => self.answered(*run, answer),
            _ => false,
        }
    }

    fn on_char(&mut self, c: char, ctx: &mut Ctx) -> bool {
        if !self.input.keys.active() {
            return false;
        }
        match c {
            '\u{1b}' => self.input.keys.release(),
            '\r' => self.go(ctx.tx),
            c => {
                self.input.on_char(c, ctx.hwnd);
                self.edited(tick_ms());
            }
        }
        true
    }

    fn on_key(&mut self, key: VIRTUAL_KEY, _ctx: &mut Ctx) -> bool {
        let meant = self.input.keys.active() && self.input.on_key(key);
        self.edited(tick_ms());
        meant
    }

    fn menu_at(&mut self, x: f32, y: f32, ctx: &mut Ctx) -> Option<TextMenu> {
        if self.result.contains(x, y) && self.state == State::Done {
            return Some(TextMenu::Copy(Action::Translate(TranslateAction::Copy)));
        }
        if !self.input.contains(x, y) {
            return None;
        }
        self.input.keys.focus(ctx.hwnd);
        Some(TextMenu::Edit)
    }

    fn tick_ms(&self) -> Option<u32> {
        self.due.map(|_| PAUSE_TICK_MS)
    }

    fn on_press(&mut self, x: f32, y: f32, ctx: &mut Ctx) -> bool {
        if !self.input.press(x, y) {
            return false;
        }
        self.input.keys.focus(ctx.hwnd);
        true
    }

    fn on_press_move(&mut self, x: f32, y: f32) {
        self.input.drag(x, y);
    }

    fn over_text(&self, x: f32, y: f32) -> bool {
        self.input.contains(x, y)
    }

    fn on_hover(&mut self, x: f32, y: f32) {
        self.over_output = self.result.contains(x, y);
    }

    fn holds_open(&self) -> bool {
        self.input.keys.has_keyboard()
    }

    fn on_wheel(&mut self, delta: i32) -> bool {
        if self.over_output {
            self.output.on_wheel(delta);
        } else {
            self.input.on_wheel(delta);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_and_too_much_are_not_sent() {
        let mut t = TranslatePanel::new();
        assert_eq!(t.to_send(), None);
        t.input.set("  hello  ");
        assert_eq!(t.to_send(), Some("hello"));
        t.input.set(&"ż".repeat(500 / 2 + 1));
        assert_eq!(t.to_send(), None);
    }

    #[test]
    fn only_the_last_requests_answer_is_shown() {
        let mut t = TranslatePanel::new();
        t.run = 2;
        assert!(!t.answered(1, &Ok("old".into())));
        assert!(t.answered(2, &Ok("new".into())));
        assert_eq!((t.output.text(), t.state), ("new", State::Done));
    }

    #[test]
    fn a_changed_text_loses_its_translation_and_goes_again_after_a_pause() {
        let mut t = TranslatePanel::new();
        t.input.set("hello");
        t.sent = "hello".into();
        t.run = 1;
        t.answered(1, &Ok("cześć".into()));
        t.edited(1000);
        assert_eq!((t.output.text(), t.due), ("cześć", None), "nothing changed");
        t.input.set("hello!");
        t.edited(1000);
        assert_eq!((t.output.text(), t.state, t.due), ("", State::Idle, Some(1000 + PAUSE_MS)));
        assert!(!t.answered(1, &Ok("late".into())));
    }

    #[test]
    fn what_came_from_the_clipboard_waits_to_be_asked() {
        let mut t = TranslatePanel::new();
        t.offer(" copied words\r\n");
        assert_eq!((t.input.text(), t.due), ("copied words", None));
        t.edited(0);
        assert_eq!(t.due, None, "a key that changes nothing");
        t.input.set("pasted over it");
        t.edited(0);
        assert_eq!(t.due, Some(PAUSE_MS), "never empty in between");
        t.input.set("copied words and typed ones");
        t.edited(0);
        assert_eq!(t.due, Some(PAUSE_MS));
        t.offer("something else");
        assert_eq!(t.input.text(), "copied words and typed ones", "one's own writing stays");
        t.input.set("");
        t.edited(0);
        t.offer("copied words");
        assert_eq!(t.input.text(), "", "emptied by hand: not put back");
        t.input.set("typed");
        t.edited(0);
        assert_eq!(t.due, Some(PAUSE_MS));
    }

    #[test]
    fn once_asked_for_what_changes_follows_by_itself() {
        let mut t = TranslatePanel::new();
        t.offer("copied words");
        // As `go` leaves it.
        (t.offered, t.sent, t.state) = (false, "copied words".into(), State::Waiting);
        t.answered(t.run, &Ok("skopiowane słowa".into()));
        t.input.set("copied word");
        t.edited(0);
        assert_eq!((t.output.text(), t.due), ("", Some(PAUSE_MS)));
    }

    #[test]
    fn opening_offers_the_clipboard_and_sends_it_only_when_set_to() {
        let mut t = TranslatePanel::new();
        t.opened(Some("first"), false, 5);
        assert_eq!((t.input.text(), t.due), ("first", None));
        t.opened(Some("first"), false, 5);
        assert_eq!(t.due, None, "still only offered");
        t.opened(Some("second"), true, 5);
        assert_eq!((t.input.text(), t.due), ("second", Some(5)));
        let long = "x".repeat(501);
        t.opened(Some(&long), true, 5);
        assert_eq!(t.input.text(), "second", "too long to send");
    }

    #[test]
    fn a_translated_text_makes_room_and_an_unsent_one_goes_on() {
        let mut t = TranslatePanel::new();
        t.input.set("by hand");
        t.opened(Some("copied"), false, 5);
        assert_eq!((t.input.text(), t.due), ("by hand", Some(5 + PAUSE_MS)), "closed before the pause was over");
        (t.sent, t.state) = ("by hand".into(), State::Waiting);
        t.answered(t.run, &Ok("ręcznie".into()));
        t.opened(Some("by hand"), true, 5);
        assert_eq!((t.output.text(), t.state), ("ręcznie", State::Done), "the same text keeps its translation");
        t.opened(Some("copied"), false, 5);
        assert_eq!((t.input.text(), t.output.text(), t.state), ("copied", "", State::Idle));
    }

    #[test]
    #[ignore = "a picture"]
    fn picture_translate() {
        let mut t = TranslatePanel::new();
        t.to = Some("fr");
        t.input.set("Where is the nearest train station? I will be there in ten minutes.");
        t.run = 1;
        t.answered(1, &Ok("Où se trouve la gare la plus proche ? Je serai là dans dix minutes.".into()));
        crate::ui::painter::shot::tab_as("translate", PanelId::Translate, |p, area, hits| t.draw(p, area, hits));
    }
}
