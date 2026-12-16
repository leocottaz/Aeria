//! Champ de texte, sur une ou plusieurs lignes : curseur, sélection, presse-papiers. Le texte est en UTF-16, comme DirectWrite.

use super::Key;
use crate::gfx::{Canvas, Color, Layout, Rect, Style};
use crate::note::word_edge;
use std::rc::Rc;

/// Durée d'une phase du curseur clignotant (ms).
pub const BLINK: f64 = 530.0;
/// Le curseur ne clignote que ce temps après la dernière action, puis reste allumé (comme Windows) : chaque
/// clignotement redessine tout le panneau (~30 ms), deux fois par seconde.
pub const BLINK_FOR: f64 = 10_000.0;

/// Curseur visible, `since` ms après la dernière action.
pub fn caret_on(since: f64) -> bool {
    let s = since.max(0.0);
    s >= BLINK_FOR || (s / BLINK) as i64 % 2 == 0
}

/// Délai avant le prochain changement du curseur, `None` une fois qu'il ne clignote plus.
pub fn next_blink(since: f64) -> Option<f64> {
    let s = since.max(0.0);
    (s < BLINK_FOR).then(|| (BLINK - s % BLINK + 1.0).min(BLINK_FOR - s + 1.0))
}

pub struct Field {
    buf: Vec<u16>,
    caret: usize,
    anchor: usize,
    /// défilement (px) : horizontal, ou vertical sur plusieurs lignes
    off: f32,
    /// plusieurs lignes
    area: bool,
    /// clé : des points à la place du texte, jamais copiée
    secret: bool,
    /// curseur au dernier dessin
    drawn: usize,
    pub blink: f64,
    hint: &'static str,
    /// dernière mise en page, et place du texte dans la fenêtre : sert à placer le curseur à la souris
    seen: Option<(Rc<Layout>, f32, f32)>,
}

impl Field {
    pub fn new(hint: &'static str) -> Field {
        Field { buf: Vec::new(), caret: 0, anchor: 0, off: 0.0, area: false, secret: false, drawn: 0, blink: 0.0, hint, seen: None }
    }
    pub fn area(hint: &'static str) -> Field {
        Field { area: true, ..Field::new(hint) }
    }
    pub fn secret(hint: &'static str) -> Field {
        Field { secret: true, ..Field::new(hint) }
    }
    pub fn blank(&self) -> bool {
        String::from_utf16_lossy(&self.buf).trim().is_empty()
    }
    pub fn set_hint(&mut self, hint: &'static str) {
        self.hint = hint;
    }
    pub fn text(&self) -> String {
        String::from_utf16_lossy(&self.buf)
    }
    /// Remplace tout ; le curseur va à la fin.
    pub fn set_text(&mut self, t: &str) {
        self.buf = t.encode_utf16().collect();
        (self.caret, self.anchor, self.off) = (self.buf.len(), self.buf.len(), 0.0);
    }
    /// Coupe le texte à `max` caractères UTF-16.
    pub fn limit(&mut self, max: usize) {
        self.buf.truncate(max);
        (self.caret, self.anchor) = (self.caret.min(self.buf.len()), self.anchor.min(self.buf.len()));
    }
    pub fn clear(&mut self) {
        self.buf.clear();
        (self.caret, self.anchor, self.off) = (0, 0, 0.0);
    }
    pub fn collapse(&mut self) {
        self.anchor = self.caret;
    }
    pub fn select_all(&mut self) {
        (self.anchor, self.caret) = (0, self.buf.len());
    }
    fn range(&self) -> (usize, usize) {
        (self.caret.min(self.anchor), self.caret.max(self.anchor))
    }

    pub fn insert(&mut self, t: &[u16]) {
        let (a, b) = self.range();
        self.buf.splice(a..b, t.iter().copied());
        self.caret = a + t.len();
        self.anchor = self.caret;
    }

    /// Caractère voisin, sans couper une paire UTF-16 (émojis).
    fn step(&self, i: usize, right: bool) -> usize {
        let go = |i: usize| if right { (i + 1).min(self.buf.len()) } else { i.saturating_sub(1) };
        let j = go(i);
        if self.buf.get(j).is_some_and(|c| (0xDC00..0xE000).contains(c)) { go(j) } else { j }
    }

    pub fn key(&mut self, k: Key, shift: bool) {
        let (a, b) = self.range();
        let sel = a != b;
        match k {
            Key::Left if sel && !shift => self.caret = a,
            Key::Right if sel && !shift => self.caret = b,
            Key::Left => self.caret = self.step(self.caret, false),
            Key::Right => self.caret = self.step(self.caret, true),
            Key::WordLeft | Key::WordRight => self.caret = word_edge(&self.buf, self.caret, matches!(k, Key::WordRight)),
            Key::Up | Key::Down | Key::Home | Key::End if self.area => self.caret = self.beside(k),
            Key::Home | Key::Top => self.caret = 0,
            Key::End | Key::Bottom => self.caret = self.buf.len(),
            Key::Enter if self.area => return self.insert(&[10]),
            Key::Back | Key::Delete | Key::WordBack | Key::WordDelete => {
                if !sel {
                    let right = matches!(k, Key::Delete | Key::WordDelete);
                    self.anchor = match k {
                        Key::Back | Key::Delete => self.step(self.caret, right),
                        _ => word_edge(&self.buf, self.caret, right),
                    };
                }
                return self.insert(&[]);
            }
            Key::All => return self.select_all(),
            Key::Copy | Key::Cut => {
                if sel && !self.secret {
                    crate::platform::set_clipboard(&self.buf[a..b]);
                    if matches!(k, Key::Cut) {
                        self.insert(&[]);
                    }
                }
                return;
            }
            Key::Paste => {
                let t = crate::platform::clipboard().unwrap_or_default();
                let keep = self.area;
                let plain = |c: u16| if c < 32 && !(keep && c == 10) { 32 } else { c };
                let line: Vec<u16> = t.into_iter().filter(|c| *c != 13).map(plain).collect();
                return self.insert(&line);
            }
            _ => return,
        }
        if !shift {
            self.anchor = self.caret;
        }
    }

    /// Position au-dessus, au-dessous, ou au bout de la ligne du curseur.
    fn beside(&self, k: Key) -> usize {
        let Some((l, ..)) = &self.seen else { return self.caret };
        let (x, y) = l.spot(self.caret);
        let (x, y) = match k {
            Key::Up if y < 1.0 => return 0,
            Key::Down if y + l.line() * 1.5 > l.h => return self.buf.len(),
            Key::Up => (x, y - l.line() / 2.0),
            Key::Down => (x, y + l.line() * 1.5),
            Key::Home => (0.0, y + 1.0),
            _ => (1e5, y + 1.0),
        };
        l.pick(x, y).min(self.buf.len())
    }

    fn at(&self, (x, y): (f32, f32)) -> usize {
        let Some((l, left, top)) = &self.seen else { return 0 };
        let i = if self.area { l.pick(x - left, y - top) } else { l.hit(x - left) as usize };
        i.min(self.buf.len())
    }
    pub fn click(&mut self, at: (f32, f32)) {
        self.caret = self.at(at);
        self.anchor = self.caret;
    }
    pub fn drag_to(&mut self, at: (f32, f32)) {
        self.caret = self.at(at);
    }
    /// Molette sur un champ de plusieurs lignes.
    pub fn roll(&mut self, dy: f32) {
        self.off -= dy;
    }

    fn shown(&self) -> String {
        if self.secret { "•".repeat(self.buf.len()) } else { self.text() }
    }
    /// Hauteur du texte replié sur `w` px.
    pub fn height(&self, cv: &mut Canvas, w: f32, st: &Style) -> f32 {
        cv.layout(&self.text(), st, w, true).map_or(st.line, |l| l.h.max(st.line))
    }

    /// `view` = coin du champ dans la fenêtre ; `c` = couleurs du texte, de l'indication, de la sélection.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &mut self, cv: &mut Canvas, r: &Rect, st: &Style, focused: bool, view: (f32, f32), now: f64, c: (Color, Color, Color),
    ) {
        if self.area {
            return self.draw_area(cv, r, st, focused, view, now, c);
        }
        let y = r.cy() - st.line / 2.0;
        let caret_h = st.size * 1.33;
        let mut x = r.x;
        self.seen = None;
        if self.buf.is_empty() {
            cv.text(self.hint, st, r.x, y, r.w, c.1);
        } else {
            let Some(l) = cv.layout(&self.shown(), st, 20000.0, false) else { return };
            let at = l.caret(self.caret as u32);
            // Le curseur reste visible dans un texte plus long que le champ.
            self.off = self.off.max(at - r.w + 2.0).min(at).min((l.w - r.w + 2.0).max(0.0)).max(0.0);
            cv.clip(&Rect::new(r.x - 1.0, r.y, r.w + 2.0, r.h));
            let (a, b) = self.range();
            if focused && a != b {
                let (xa, xb) = (l.caret(a as u32), l.caret(b as u32));
                cv.fill(&Rect::new(r.x - self.off + xa, r.cy() - caret_h / 2.0, xb - xa, caret_h), 2.0, c.2);
            }
            cv.draw(&l, r.x - self.off, y, c.0);
            cv.pop();
            x = r.x - self.off + at;
            self.seen = Some((l, view.0 - self.off, view.1));
        }
        if focused && caret_on(now - self.blink) {
            cv.fill(&Rect::new(x, r.cy() - caret_h / 2.0, 1.2, caret_h), 0.0, c.0);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_area(
        &mut self, cv: &mut Canvas, r: &Rect, st: &Style, focused: bool, view: (f32, f32), now: f64, c: (Color, Color, Color),
    ) {
        let Some(l) = cv.layout(&self.text(), st, r.w, true) else { return };
        let (x, y) = l.spot(self.caret);
        if self.caret != self.drawn {
            // Le curseur vient de bouger : sa ligne doit être visible.
            self.off = self.off.max(y + st.line - r.h).min(y);
            self.drawn = self.caret;
        }
        self.off = self.off.clamp(0.0, (l.h - r.h).max(0.0));
        cv.clip(&Rect::new(r.x - 1.0, r.y, r.w + 2.0, r.h));
        let top = r.y - self.off;
        if self.buf.is_empty() {
            if let Some(h) = cv.layout(self.hint, st, r.w, true) {
                cv.draw(&h, r.x, top, c.1);
            }
        }
        let (a, b) = self.range();
        if focused && a != b {
            for s in l.boxes(a, b) {
                cv.fill(&Rect::new(r.x + s.x, top + s.y, s.w.max(3.0), s.h), 2.0, c.2);
            }
        }
        cv.draw(&l, r.x, top, c.0);
        if focused && caret_on(now - self.blink) {
            let h = st.size * 1.33;
            cv.fill(&Rect::new(r.x + x, top + y + (st.line - h) / 2.0, 1.2, h), 0.0, c.0);
        }
        cv.pop();
        self.seen = Some((l, view.0, view.1 - self.off));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with(t: &str) -> Field {
        let mut f = Field::new("");
        f.insert(&t.encode_utf16().collect::<Vec<_>>());
        f
    }

    #[test]
    fn effacer_un_emoji_entier() {
        let mut f = with("a✨🎉");
        f.key(Key::Back, false);
        assert_eq!(f.text(), "a✨");
        f.key(Key::Left, false);
        f.key(Key::Delete, false);
        assert_eq!(f.text(), "a");
    }

    #[test]
    fn mot_par_mot() {
        let mut f = with("un deux trois");
        f.key(Key::WordBack, false);
        assert_eq!(f.text(), "un deux ");
        f.key(Key::WordLeft, false);
        f.key(Key::WordDelete, false);
        assert_eq!(f.text(), "un ");
    }

    #[test]
    fn remplacer_la_selection() {
        let mut f = with("bonjour");
        f.key(Key::All, false);
        f.insert(&[b'x' as u16]);
        assert_eq!(f.text(), "x");
        f.key(Key::Home, true);
        f.key(Key::Right, false); // va au bout de la sélection, sans avancer d'un caractère de plus
        assert_eq!((f.caret, f.anchor), (1, 1));
    }
}

#[cfg(test)]
mod blink_tests {
    use super::*;

    #[test]
    fn curseur_fixe_apres_un_moment() {
        assert!(caret_on(0.0) && !caret_on(BLINK + 1.0));
        assert!(next_blink(0.0).is_some());
        assert!(caret_on(BLINK_FOR) && caret_on(BLINK_FOR + BLINK));
        assert_eq!(next_blink(BLINK_FOR), None);
        // Le dernier réveil tombe sur la fin du clignotement, pour rallumer le curseur.
        let s = BLINK_FOR - 10.0;
        assert!(next_blink(s).unwrap() <= 11.0);
    }
}
