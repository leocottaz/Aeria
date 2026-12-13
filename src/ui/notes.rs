//! Écran Notes : grille de cartes et note ouverte en plein panneau.
//! Le contenu et ses modifications sont dans `crate::note`.

use super::*;
use crate::clock::fmt_rel;
use crate::note::{self, Block, Doc, Kind, Pos, MARK};

const RED: Color = Color::hex(0xff7b8a);
const CARD_H: f32 = 148.0;
/// Enregistrement après la dernière frappe (ms).
const SAVE: f64 = 400.0;

/// Thèmes de fond : identifiant, nom, teinte en haut à gauche, teinte en bas à droite, force.
const THEMES: [(&str, &str, u32, u32, f32); 8] = [
    ("verre", "Verre", 0x9a9ab0, 0x6c6c86, 0.0),
    ("aurore", "Aurore", 0x8b7cff, 0x3fd0e0, 0.44),
    ("ocean", "Océan", 0x2f7cff, 0x19c3a6, 0.44),
    ("crepuscule", "Crépuscule", 0xff8a4c, 0xc44dff, 0.42),
    ("rose", "Rose", 0xff6fb1, 0xffb07a, 0.42),
    ("ambre", "Ambre", 0xffb547, 0xff6b5e, 0.40),
    ("foret", "Forêt", 0x3ddc84, 0x1fb5a8, 0.40),
    ("nuit", "Nuit", 0x5b4bd6, 0x0f7fb8, 0.56),
];

fn theme(id: &str) -> usize {
    THEMES.iter().position(|t| t.0 == id).unwrap_or(0)
}

const TOOLS: [Option<(Tool, &str)>; 15] = [
    Some((Tool::Style(BOLD), "bold")),
    Some((Tool::Style(ITALIC), "italic")),
    Some((Tool::Style(UNDER), "underline")),
    Some((Tool::Style(STRIKE), "strike")),
    Some((Tool::Style(MARK), "highlighter")),
    None,
    Some((Tool::H1, "H1")),
    Some((Tool::H2, "H2")),
    None,
    Some((Tool::Ul, "list")),
    Some((Tool::Ol, "listOrdered")),
    Some((Tool::Check, "listChecks")),
    Some((Tool::Quote, "quote")),
    None,
    Some((Tool::Clear, "eraser")),
];

/// Ce qu'une carte montre, calculé une fois par modification.
pub(super) struct Card {
    id: String,
    title: String,
    text: String,
    theme: usize,
    updated: i64,
}

/// Note ouverte.
pub(super) struct Open {
    id: String,
    doc: Doc,
    theme: usize,
    updated: i64,
    dirty: bool,
    save_at: f64,
    scroll: f32,
    scroll_max: f32,
    /// amener le curseur dans la zone visible à la prochaine image
    reveal: bool,
    /// abscisse gardée en passant d'une ligne à l'autre
    goal: Option<f32>,
    /// fin du délai pour confirmer la suppression
    armed: f64,
    themes: bool,
    closing: bool,
    blink: f64,
    /// origine du texte dans la fenêtre, et place de chaque paragraphe par rapport à elle
    origin: (f32, f32),
    place: Vec<(f32, f32)>,
}

impl Open {
    /// Le dock est rangé : les mises en page se referont à l'ouverture.
    pub(super) fn rest(&mut self) {
        self.doc.blocks.iter_mut().for_each(|b| b.laid = None);
    }
    fn laid(&self, b: usize) -> Option<&Rc<Layout>> {
        self.doc.blocks[b].laid.as_ref().map(|l| &l.1)
    }
    /// Paragraphe sous une ordonnée de la fenêtre.
    fn block_at(&self, y: f32) -> usize {
        let y = y - self.origin.1;
        self.place.iter().rposition(|p| p.1 <= y).unwrap_or(0).min(self.doc.blocks.len() - 1)
    }
    /// Position du texte sous un point de la fenêtre.
    fn at(&self, x: f32, y: f32) -> Pos {
        let b = self.block_at(y);
        let (Some(l), Some(p)) = (self.laid(b), self.place.get(b)) else { return self.doc.end() };
        let y = y - self.origin.1 - p.1;
        if b + 1 == self.doc.blocks.len() && y > l.h + 4.0 {
            return self.doc.end(); // sous le texte
        }
        (b, l.pick(x - self.origin.0 - p.0, y).min(self.doc.blocks[b].text.len()))
    }
    /// Case à cocher sous un point de la fenêtre.
    fn check_at(&self, x: f32, y: f32) -> Option<usize> {
        let b = self.block_at(y);
        let (l, p) = (self.laid(b)?, self.place.get(b)?);
        let inside = y - self.origin.1 - p.1 <= l.h && x - self.origin.0 < 26.0;
        (inside && matches!(self.doc.blocks[b].kind, Kind::Check(_))).then_some(b)
    }
    /// Ligne du dessus ou du dessous, à la même abscisse.
    fn line(&mut self, down: bool) -> Pos {
        let (b, i) = self.doc.caret;
        let Some(l) = self.laid(b).cloned() else { return (b, i) };
        let (x, y) = l.spot(i);
        let left = |b: usize| self.place.get(b).map_or(0.0, |p| p.0);
        let goal = self.goal.unwrap_or(x + left(b));
        let line = line_height(self.doc.blocks[b].kind);
        let next = if down { y + line * 1.5 } else { y - line * 0.5 };
        let (to, y) = if next > 0.0 && next < l.h {
            (b, next)
        } else if down && b + 1 < self.doc.blocks.len() {
            (b + 1, 1.0)
        } else if !down && b > 0 {
            (b - 1, f32::MAX)
        } else {
            return if down { self.doc.end() } else { (0, 0) };
        };
        let Some(l) = self.laid(to) else { return (b, i) };
        let p = (to, l.pick(goal - left(to), y.min(l.h - 1.0)).min(self.doc.blocks[to].text.len()));
        self.goal = Some(goal);
        p
    }
    /// Début ou fin de la ligne affichée.
    fn edge(&self, end: bool) -> Pos {
        let (b, i) = self.doc.caret;
        let Some(l) = self.laid(b) else { return (b, i) };
        let y = l.spot(i).1 + 2.0;
        let mut p = l.pick(if end { 1e5 } else { 0.0 }, y).min(self.doc.blocks[b].text.len());
        if end && p > 0 && l.spot(p).1 > y {
            p -= 1; // l'espace où la ligne est coupée
        }
        (b, p)
    }
}

fn style(k: Kind) -> Style {
    match k {
        Kind::H1 => display(24.0, 650, 30.0).spaced(-0.4),
        Kind::H2 => display(18.0, 650, 23.4).spaced(-0.2),
        Kind::Check(true) => text(14.5, 400).line(23.2).strike(true),
        _ => text(14.5, 400).line(23.2),
    }
}
fn line_height(k: Kind) -> f32 {
    style(k).line
}
/// Retrait du texte et marge intérieure en haut et en bas.
fn padding(k: Kind) -> (f32, f32) {
    match k {
        Kind::Ul | Kind::Ol => (24.0, 0.0),
        Kind::Check(_) => (28.0, 0.0),
        Kind::Quote => (16.4, 2.0),
        _ => (0.0, 0.0),
    }
}
/// Marge entre deux paragraphes (les marges CSS voisines fusionnent : la plus grande l'emporte).
fn gap(before: Option<Kind>, k: Kind) -> f32 {
    let top = match k {
        Kind::H1 => 10.0,
        Kind::H2 => 8.0,
        _ if k.list() => 2.0,
        _ => 0.0,
    };
    match before {
        None => if k.list() { 2.0 } else { 0.0 },
        Some(b) if k.list() && b.same(k) => 2.0,
        Some(_) => f32::max(7.0, top),
    }
}

impl Ui {
    /// Deux halos elliptiques aux couleurs du thème.
    fn halos(&self, r: &Rect, theme: usize, k: f32, size: [f32; 4], end: f32) -> [Paint; 2] {
        let (_, _, a, b, force) = THEMES[theme];
        let halo = |cx, cy, rx, ry, c: Color| {
            Paint::Ellipse(cx, cy, r.w * rx, r.h * ry, vec![(0.0, c), (end, c.fade(0.0)), (1.0, c.fade(0.0))])
        };
        let (a, b) = (Color::hex(a).fade(force * k), Color::hex(b).fade(force * k));
        [halo(r.x, r.y, size[0], size[1], a), halo(r.right(), r.bottom(), size[2], size[3], b)]
    }

    pub(super) fn notes(&mut self, cv: &mut Canvas, a: &Rect) {
        let open = self.note.as_ref().is_some_and(|n| !n.closing);
        let op = self.on(key("note-op", 0), open, 250.0, Ease::Smooth);
        let tf = self.on(key("note-tf", 0), open, 450.0, Ease::Smooth);
        if op < 1.0 || tf < 1.0 {
            self.grid(cv, a);
        }
        let Some(mut n) = self.note.take() else { return };
        if n.closing && op <= 0.003 {
            return;
        }
        // Tout le panneau, pas seulement la vue.
        let r = Rect::new(a.x - 16.0, a.y - 14.0, a.w + 32.0, a.h + 28.0);
        let g = self.fx(cv, &r, op, lerp(0.97, 1.0, tf), 0.0, lerp(10.0, 0.0, tf));
        let keep = self.hits.len();
        self.editor(cv, &r, &mut n);
        if n.closing {
            self.hits.truncate(keep);
        }
        self.fx_end(cv, g);
        self.note = Some(n);
        if self.note.as_ref().is_some_and(|n| n.dirty) {
            let left = self.note.as_ref().map_or(0.0, |n| n.save_at - self.now);
            if left <= 0.0 { self.save_note() } else { self.soon(left + 1.0) }
        }
    }

    // -------------------------------------------------------------- grille

    fn cards(&mut self) -> Rc<Vec<Card>> {
        if let Some((_, c)) = self.cards.as_ref().filter(|c| c.0 == self.m.notes_rev) {
            return c.clone();
        }
        let card = |i: usize| {
            let n = &self.m.notes[i];
            let mut lines = note::lines(&note::parse(n.s("html"))).into_iter();
            let title = if n.s("title").is_empty() { lines.next().unwrap_or_default() } else { n.s("title").into() };
            // Une carte montre cinq lignes : inutile de garder toute la note.
            let mut text = String::new();
            for l in lines {
                if text.len() > 600 {
                    break;
                }
                if !text.is_empty() {
                    text.push('\n');
                }
                text.extend(l.chars().take(400));
            }
            Card { id: n.s("id").into(), title, text, theme: theme(n.s("theme")), updated: n.i("updated") }
        };
        let cards = Rc::new(self.m.notes_by_recent().into_iter().map(card).collect::<Vec<_>>());
        self.cards = Some((self.m.notes_rev, cards.clone()));
        cards
    }

    fn grid(&mut self, cv: &mut Canvas, a: &Rect) {
        let cards = self.cards();
        let sub = match cards.len() {
            0 => "Ton carnet rapide".to_string(),
            n => format!("{n} note{}", if n > 1 { "s" } else { "" }),
        };
        let y = self.view_head(cv, a, "Notes", &sub, false);
        let st = text(12.5, 600);
        let w = 46.0 + cv.width("Nouvelle note", &st);
        self.primary(cv, Act::NoteNew, "plus", "Nouvelle note", &Rect::new(a.right() - w, a.y + 10.2, w, 32.0), &st);
        self.scroller(cv, a, y, |ui, cv, r| {
            if cards.is_empty() {
                let body = "Garde ici tes idées, listes et bouts de texte à portée de souris.";
                ui.empty(cv, r, r.y - 6.0, "note", "Aucune note", body);
                return 180.0;
            }
            let cols = ((r.w + 10.0) / 206.0).floor().max(1.0);
            let w = (r.w + 10.0) / cols - 10.0;
            for (i, c) in cards.iter().enumerate() {
                let (col, row) = ((i as f32) % cols, (i as f32 / cols).floor());
                let b = Rect::new(r.x + col * (w + 10.0), r.y + row * (CARD_H + 10.0), w, CARD_H);
                let v = cv.to_view(&b);
                if ui.hit_clip.is_none_or(|clip| v.bottom() > clip.y - 40.0 && v.y < clip.bottom() + 40.0) {
                    ui.card_note(cv, c, &b);
                }
            }
            (cards.len() as f32 / cols).ceil() * (CARD_H + 10.0) - 10.0
        });
    }

    fn card_note(&mut self, cv: &mut Canvas, c: &Card, r: &Rect) {
        let left = self.leaving.iter().find(|l| l.0 == c.id).map(|l| l.1);
        let out = left.map_or(0.0, |s| Ease::Smooth.at(self.anim(s, 0.0, 300.0)));
        let pop = self.anim(self.mark(key("pop", &c.id)), 0.0, 500.0);
        let enter = Ease::Smooth.at(pop);
        let act = Act::NoteOpen(c.id.clone());
        let del = Act::NoteDel(c.id.clone());
        let over = self.is_hover(&act);
        let lift = self.tr(key("lift", &c.id), if over { -2.0 } else { 0.0 }, 400.0, Ease::Spring);
        let held = self.pressed.as_ref() == Some(&act) && over;
        let down = self.tr(key("card-down", &c.id), if held { 0.97 } else { 1.0 }, 400.0, Ease::Spring);
        let edge = self.on(key("card-edge", &c.id), over, 200.0, Ease::Css);

        let scale = down * lerp(1.0, 0.88, out) * lerp(0.9, 1.0, enter);
        let g = self.fx(cv, r, (1.0 - out) * enter, scale, 0.0, lift);
        self.button(cv, act, r);
        let border = self.t.stroke_hi.mix(edge, self.t.stroke);
        self.glass(cv, r, 15.0, key("note", &c.id), None, Some(border));
        if c.theme > 0 {
            for p in self.halos(r, c.theme, 0.8, [1.3, 0.9, 1.2, 1.0], 0.7) {
                cv.fill(r, 15.0, p);
            }
        }
        let (x, w) = (r.x + 14.8, r.w - 27.6);
        if c.title.is_empty() {
            cv.text("Sans titre", &display(14.0, 500, 18.2).spaced(-0.1), x, r.y + 12.8, w, self.t.fg3);
        } else {
            cv.text(&c.title, &display(14.0, 650, 18.2).spaced(-0.1), x, r.y + 12.8, w, self.t.fg);
        }
        if let Some(l) = cv.layout(&c.text, &text(12.0, 400), w, true).filter(|_| !c.text.is_empty()) {
            let b = Rect::new(x, r.y + 35.0, w, 74.2);
            // `mask-image` de la page : la fin de l'extrait s'efface.
            let c = self.t.fg2;
            if l.h > b.h * 0.6 {
                cv.clip(&b);
                cv.draw(&l, x, b.y, Paint::Linear(b, 180.0, vec![(0.6, c), (1.0, c.fade(0.0))]));
                cv.pop();
            } else {
                cv.draw(&l, x, b.y, c);
            }
        }
        let when = fmt_rel(c.updated, self.wall);
        cv.text(&when, &text(11.0, 400), x, r.y + 118.2, w - 32.0, self.t.fg3);
        let b = Rect::new(r.right() - 38.8, r.y + 113.2, 26.0, 26.0);
        self.button(cv, del.clone(), &b);
        if edge > 0.003 {
            let h = self.hover(&del);
            self.icon_button_in(cv, del, &b, "trash", 0.0, RED.mix(h, self.t.fg2).fade(edge), h * edge);
        }
        self.fx_end(cv, g);
    }

    // -------------------------------------------------------------- note ouverte

    fn editor(&mut self, cv: &mut Canvas, r: &Rect, n: &mut Open) {
        self.hit(cv, Act::NoteBg, r, Cursor::Arrow);
        let (_, _, a, b, force) = THEMES[n.theme];
        let (n1, n2) = (Color::hex(a), Color::hex(b));
        // Bas arrondi comme le verre du panneau.
        let (x, y, x2, y2, rad) = (r.x, r.y, r.right(), r.bottom(), 18.0);
        let shape = [
            Seg::Move(x, y),
            Seg::Line(x2, y),
            Seg::Line(x2, y2 - rad),
            Seg::Arc(rad, rad, 0.0, false, true, x2 - rad, y2),
            Seg::Line(x + rad, y2),
            Seg::Arc(rad, rad, 0.0, false, true, x, y2 - rad),
            Seg::Close,
        ];
        cv.fill_path(&shape, self.t.fill);
        if force > 0.0 {
            cv.fill_path(&shape, linear(*r, 155.0, n1.fade(force * 0.55), n2.fade(force * 0.55)));
            for p in self.halos(r, n.theme, 1.15, [1.2, 0.9, 1.2, 0.95], 0.72) {
                cv.fill_path(&shape, p);
            }
        }

        // Titre, date, thème, corbeille.
        let top = r.y + 13.1;
        self.icon_button(cv, Act::NoteBack, &Rect::new(r.x + 22.0, top, 32.0, 32.0), "chevron", 90.0);
        let mut right = r.right() - 22.0;
        let armed = self.now < n.armed;
        let sure = text(12.0, 600);
        let w = if armed { 43.0 + cv.width("Supprimer ?", &sure) } else { 32.0 };
        let del = Rect::new(right - w, top, w, 32.0);
        if armed {
            self.soon(n.armed - self.now + 1.0);
            let p = self.press(&Act::NoteTrash);
            self.button(cv, Act::NoteTrash, &del);
            cv.save();
            cv.scale_at(p, p, del.cx(), del.cy());
            cv.fill(&del, 10.0, Color::rgba(255, 90, 110, 0.18));
            cv.icon("trash", &Rect::new(del.x + 10.0, del.cy() - 8.5, 17.0, 17.0), RED, 2.0, false);
            cv.text("Supprimer ?", &sure, del.x + 33.0, del.cy() - sure.line / 2.0, 120.0, RED);
            cv.restore();
        } else {
            self.icon_button(cv, Act::NoteTrash, &del, "trash", 0.0);
        }
        right = del.x - 4.0;
        self.icon_button(cv, Act::NoteThemes, &Rect::new(right - 32.0, top, 32.0, 32.0), "palette", 0.0);
        right -= 42.0;
        let (when, st) = (format!("Modifiée {}", fmt_rel(n.updated, self.wall)), text(11.5, 400));
        let w = cv.width(&when, &st);
        cv.text(&when, &st, right - w, r.y + 29.1 - st.line / 2.0, w + 2.0, self.t.fg3);
        let title = Rect::new(r.x + 66.0, r.y + 12.0, right - w - 12.0 - r.x - 66.0, 34.3);
        self.input(cv, TITLE, &title, &display(21.0, 650, 26.25).spaced(-0.3));

        // Choix du thème, qui se déplie.
        let y = r.y + 54.3;
        let unfold = self.on(key("note-themes", 0), n.themes, 350.0, Ease::Smooth);
        let seen = self.on(key("note-themes-op", 0), n.themes, 250.0, Ease::Css);
        if unfold > 0.003 {
            let b = Rect::new(r.x + 22.0, y, r.w - 44.0, 36.0 * unfold.min(1.0));
            cv.clip(&b);
            let g = self.fx(cv, &b, seen, 1.0, 0.0, 0.0);
            for i in 0..THEMES.len() {
                self.theme_dot(cv, i, &Rect::new(b.x + 6.0 + 32.0 * i as f32, y + 6.0 * unfold, 24.0, 24.0), i == n.theme);
            }
            let st = text(12.0, 400);
            let x = b.x + 6.0 + 32.0 * THEMES.len() as f32 + 4.0;
            cv.text(THEMES[n.theme].1, &st, x, y + 6.0 * unfold + 12.0 - st.line / 2.0, 120.0, self.t.fg2);
            self.fx_end(cv, g);
            cv.pop();
        }
        let y = y + 40.0 * unfold;

        // Mise en forme.
        let bar = Rect::new(r.x + 22.0, y, 416.6, 35.6);
        cv.fill(&bar, 12.0, self.t.field);
        cv.border(&bar, 12.0, 1.0, self.t.stroke);
        let mut x = bar.x + 3.8;
        for item in TOOLS {
            let Some((tool, icon)) = item else {
                cv.fill(&Rect::new(x + 3.0, y + 9.8, 1.0, 16.0), 0.0, self.t.stroke);
                x += 9.0;
                continue;
            };
            let act = Act::Tool(tool);
            let b = Rect::new(x, y + 3.8, 30.0, 28.0);
            let on = self.on(key("tool", tool), n.doc.active(tool), 200.0, Ease::Css);
            let (h, p) = (self.hover(&act), self.press(&act));
            self.button(cv, act, &b);
            cv.save();
            cv.scale_at(p, p, b.cx(), b.cy());
            let t = &self.t;
            cv.fill(&b, 8.0, t.accent.fade(0.28).mix(on, t.hover.fade(h)));
            let c = t.fg.mix(h.max(on), t.fg2);
            if icon.starts_with('H') {
                cv.text_in(icon, &display(12.0, 700, 17.4).spaced(-0.2), &b, c);
            } else {
                cv.icon(icon, &Rect::centered(b.cx(), b.cy(), 16.0, 16.0), c, 2.0, false);
            }
            cv.restore();
            x += 32.0;
        }

        let y = y + 43.6;
        self.page_text(cv, &Rect::new(r.x + 22.0, y, r.w - 44.0, r.bottom() - 16.0 - y), n);
    }

    /// Pastille d'un thème de fond.
    fn theme_dot(&mut self, cv: &mut Canvas, i: usize, r: &Rect, on: bool) {
        let act = Act::NoteTheme(i);
        let over = if self.is_hover(&act) { 1.15 } else { 1.0 };
        let k = self.tr(key("dot", i), over, 350.0, Ease::Spring) * self.press(&act);
        self.button(cv, act, r);
        cv.save();
        cv.scale_at(k, k, r.cx(), r.cy());
        let t = &self.t;
        if on {
            cv.ring(r.cx(), r.cy(), 15.0, 2.0, 1.0, t.fg2);
            cv.ring(r.cx(), r.cy(), 13.0, 2.0, 1.0, t.fill);
        }
        if i == 0 {
            cv.fill(r, 12.0, linear(*r, 135.0, t.glass_a, t.stroke_hi));
            cv.border(r, 12.0, 1.0, t.stroke_hi);
        } else {
            let (_, _, a, b, _) = THEMES[i];
            cv.fill(r, 12.0, linear(*r, 135.0, Color::hex(a), Color::hex(b)));
        }
        if !on {
            cv.shadow(r, 12.0, &[inset(1.0, 0.0, Color::WHITE.fade(0.4))]);
        }
        cv.restore();
    }

    /// Texte de la note : mise en page, sélection, curseur, défilement.
    fn page_text(&mut self, cv: &mut Canvas, r: &Rect, n: &mut Open) {
        self.hit(cv, Act::Body, r, Cursor::Text);
        let v = cv.to_view(r);
        self.hit_clip = Some(v);
        let bar = if n.scroll_max > 0.5 { 9.6 } else { 0.0 };
        let w = r.w - 16.0 - bar;

        // Place de chaque paragraphe ; seuls ceux qui ont changé sont remis en page.
        n.place.clear();
        let (mut h, mut before) = (0.0, None);
        for b in &mut n.doc.blocks {
            let (left, pad) = padding(b.kind);
            let max = (w - left).max(40.0);
            let id = key("laid", (cv.scale().to_bits(), max.to_bits(), style(b.kind).strike));
            if b.laid.as_ref().is_none_or(|l| l.0 != id) {
                b.laid = cv.rich(&b.text, &b.style, &style(b.kind), max).map(|l| (id, Rc::new(l)));
            }
            h += gap(before, b.kind) + pad;
            n.place.push((left, h));
            h += b.laid.as_ref().map_or(line_height(b.kind), |l| l.1.h) + pad;
            before = Some(b.kind);
        }
        if n.doc.blocks.last().is_some_and(|b| b.kind.list()) {
            h += 2.0;
        }
        let max = (h + 10.0 - r.h).max(0.0);
        if (max > 0.5) != (n.scroll_max > 0.5) {
            self.soon(1.0); // la barre apparaît ou disparaît : refaire la mise en page
        }
        n.scroll_max = max;

        let caret = n.doc.caret;
        let spot = n.laid(caret.0).map(|l| l.spot(caret.1)).unwrap_or_default();
        let at = (n.place[caret.0].0 + spot.0, n.place[caret.0].1 + spot.1);
        let line = line_height(n.doc.blocks[caret.0].kind);
        if std::mem::take(&mut n.reveal) {
            n.scroll = n.scroll.min(at.1).max(at.1 + line + 10.0 - r.h);
        }
        n.scroll = n.scroll.clamp(0.0, max);
        let off = self.tr(key("note-scroll", &n.id), n.scroll, 140.0, Ease::Smooth);
        let (ox, oy) = (r.x + 8.0, r.y + 2.0 - off);
        n.origin = (v.x + 8.0, v.y + 2.0 - off);

        cv.clip(r);
        let focused = self.focus == Some(NOTE) && !n.closing;
        let (from, to) = n.doc.range();
        let mut number = 0;
        for (i, b) in n.doc.blocks.iter().enumerate() {
            number = if b.kind == Kind::Ol { number + 1 } else { 0 };
            let Some((_, l)) = &b.laid else { continue };
            let (x, y) = (ox + n.place[i].0, oy + n.place[i].1);
            if y + l.h < r.y - 4.0 || y > r.bottom() + 4.0 {
                continue;
            }
            self.marker(cv, b, number, n.theme, &Rect::new(ox, y, w, l.h));
            let mut s = 0;
            while let Some(a) = (s..b.style.len()).find(|&j| b.style[j] & MARK != 0) {
                s = (a..b.style.len()).find(|&j| b.style[j] & MARK == 0).unwrap_or(b.style.len());
                for m in l.boxes(a, s) {
                    let m = Rect::new(x + m.x, y + m.y + (m.h - l.glyph) / 2.0, m.w, l.glyph);
                    cv.fill(&m, 4.0, Color::rgba(255, 214, 90, 0.38));
                }
            }
            if focused && from != to && i >= from.0 && i <= to.0 {
                let a = if i == from.0 { from.1 } else { 0 };
                let z = if i == to.0 { to.1 } else { b.text.len() };
                let mut boxes = if a < z { l.boxes(a, z) } else { Vec::new() };
                if i < to.0 {
                    // Le retour à la ligne est choisi aussi : un petit bout après le texte.
                    let (ex, ey) = l.spot(b.text.len());
                    boxes.push(Rect::new(ex, ey, 4.0, line_height(b.kind)));
                }
                for s in boxes {
                    cv.fill(&Rect::new(x + s.x, y + s.y, s.w, s.h), 0.0, self.t.accent.fade(0.45));
                }
            }
            let c = match b.kind {
                Kind::Quote => self.t.fg2,
                Kind::Check(true) => self.t.fg3,
                _ => self.t.fg,
            };
            cv.draw(l, x, y, c);
        }
        if n.doc.blank() {
            cv.text("Écris ta note…", &text(14.5, 400).line(23.2), ox, r.y + 2.0, w, self.t.fg3);
        }
        if focused {
            let since = (self.now - n.blink).max(0.0);
            self.soon(field::BLINK - since % field::BLINK + 1.0);
            if (since / field::BLINK) as i64 % 2 == 0 {
                let g = n.laid(caret.0).map_or(line, |l| l.glyph);
                cv.fill(&Rect::new(ox + at.0, oy + at.1 + (line - g) / 2.0, 1.2, g), 0.0, self.t.accent);
            }
        }
        cv.pop();
        self.hit_clip = None;
        if max > 0.5 {
            let len = (r.h * r.h / (h + 10.0)).max(24.0);
            let top = r.y + (r.h - len) * (off / max).clamp(0.0, 1.0);
            cv.fill(&Rect::new(r.right() - 7.0, top + 3.0, 4.0, len - 6.0), 2.0, self.t.press);
        }
    }

    /// Puce, numéro, case à cocher ou barre d'un paragraphe ; `r` part du bord gauche du texte.
    fn marker(&mut self, cv: &mut Canvas, b: &Block, number: usize, theme: usize, r: &Rect) {
        let accent = self.t.accent;
        match b.kind {
            Kind::Ul => cv.fill(&Rect::new(r.x + 9.6, r.y + 9.6, 5.6, 5.6), 2.8, accent),
            Kind::Ol => {
                let (t, st) = (format!("{number}."), text(14.5, 400).line(23.2));
                let w = cv.width(&t, &st);
                cv.text(&t, &st, r.x + 20.0 - w, r.y, w + 2.0, accent);
            }
            Kind::Quote => {
                let c = Color::hex(THEMES[theme].2).mix(0.7, accent);
                cv.fill(&Rect::new(r.x, r.y - 2.0, 2.4, r.h + 4.0), 0.0, c);
            }
            Kind::Check(done) => {
                let c = Rect::new(r.x + 3.0, r.y + 4.35, 16.0, 16.0);
                let row = cv.to_view(&Rect::new(r.x, r.y, r.w, r.h));
                let over = self.is_hover(&Act::Body) && row.contains(self.mouse.0, self.mouse.1);
                self.hit(cv, Act::Body, &c, Cursor::Hand);
                if done {
                    cv.fill(&c, 5.0, accent);
                    let tick = [Seg::Move(20.0, 6.0), Seg::Line(9.0, 17.0), Seg::Line(4.0, 12.0)];
                    cv.save();
                    cv.translate(c.cx() - 5.5, c.cy() - 5.5);
                    cv.scale_at(11.0 / 24.0, 11.0 / 24.0, 0.0, 0.0);
                    cv.stroke_path(&tick, 3.4, Color::WHITE);
                    cv.restore();
                } else {
                    cv.border(&c, 5.0, 1.5, if over { accent } else { self.t.fg3 });
                }
            }
            _ => {}
        }
    }

    // -------------------------------------------------------------- ouvrir, enregistrer, fermer

    pub(super) fn open_note(&mut self, id: &str) {
        let Some(n) = self.m.note(id) else { return };
        let title = n.s("title").to_string();
        self.note = Some(Open {
            id: id.into(),
            doc: Doc::new(n.s("html")),
            theme: theme(n.s("theme")),
            updated: n.i("updated"),
            dirty: false,
            save_at: 0.0,
            scroll: 0.0,
            scroll_max: 0.0,
            reveal: true,
            goal: None,
            armed: 0.0,
            themes: false,
            closing: false,
            blink: self.now,
            origin: (0.0, 0.0),
            place: Vec::new(),
        });
        self.fields[TITLE].set_text(&title);
        self.set_focus(Some(NOTE));
    }

    pub(super) fn new_note(&mut self) {
        let id = self.m.add_note();
        self.marks.insert(key("pop", &id), self.now);
        self.open_note(&id);
        self.set_focus(Some(TITLE));
    }

    pub(super) fn save_note(&mut self) {
        let Some(n) = self.note.as_mut().filter(|n| n.dirty) else { return };
        n.dirty = false;
        let title = self.fields[TITLE].text();
        self.m.edit_note(&n.id, title.trim(), &n.doc.html());
        n.updated = self.m.note(&n.id).map_or(n.updated, |m| m.i("updated"));
    }

    pub(super) fn close_note(&mut self) {
        self.set_focus(None);
        self.save_note();
        let Some(n) = &mut self.note else { return };
        n.closing = true;
        if n.doc.blank() && self.fields[TITLE].text().trim().is_empty() {
            self.m.delete_note(&n.id); // rien d'écrit : la note ne reste pas
        }
    }

    /// Échap dans une note ouverte : replie les thèmes, puis ferme la note.
    pub(super) fn note_escape(&mut self) -> bool {
        match &mut self.note {
            Some(n) if self.tab == Tab::Notes && !n.closing => {
                if n.themes { n.themes = false } else { self.close_note() }
                true
            }
            _ => false,
        }
    }

    pub(super) fn trash_note(&mut self) {
        let now = self.now;
        let Some(n) = &mut self.note else { return };
        if now >= n.armed {
            n.armed = now + 2500.0;
            return;
        }
        (n.dirty, n.closing) = (false, true);
        self.m.delete_note(&n.id);
    }

    pub(super) fn note_themes(&mut self) {
        if let Some(n) = &mut self.note {
            n.themes = !n.themes;
        }
    }
    pub(super) fn note_theme(&mut self, i: usize) {
        if let Some(n) = &mut self.note {
            n.theme = i;
            self.m.theme_note(&n.id, THEMES[i].0);
        }
    }

    // -------------------------------------------------------------- souris et clavier

    /// Le texte a changé, ou le curseur a bougé (`edited` faux).
    fn touched(&mut self, edited: bool) {
        let now = self.now;
        if let Some(n) = &mut self.note {
            (n.reveal, n.blink) = (true, now);
            if edited {
                (n.dirty, n.save_at, n.goal) = (true, now + SAVE, None);
            }
        }
    }
    pub(super) fn title_typed(&mut self) {
        self.fields[TITLE].limit(120);
        self.touched(true);
        if let Some(n) = &mut self.note {
            n.reveal = false;
        }
    }

    pub(super) fn note_wheel(&mut self, dy: f32) -> bool {
        let Some(n) = self.note.as_mut().filter(|n| !n.closing) else { return false };
        n.scroll = (n.scroll - dy * 100.0).clamp(0.0, n.scroll_max);
        true
    }

    pub(super) fn note_down(&mut self, double: bool) {
        let (x, y) = self.mouse;
        let Some(n) = &mut self.note else { return };
        if let Some(b) = n.check_at(x, y) {
            n.doc.toggle_check(b);
            (n.dirty, n.save_at) = (true, self.now + SAVE);
            return;
        }
        let p = n.at(x, y);
        if double { n.doc.select_word(p) } else { n.doc.go(p, false) }
        (n.goal, n.blink) = (None, self.now);
        self.selecting = !double;
        self.set_focus(Some(NOTE));
    }
    pub(super) fn note_drag(&mut self, x: f32, y: f32) {
        if let Some(n) = &mut self.note {
            let p = n.at(x, y);
            n.doc.go(p, true);
            n.reveal = true;
        }
    }

    pub(super) fn note_char(&mut self, c: u16) {
        if let Some(n) = &mut self.note {
            n.doc.insert(c);
            self.touched(true);
        }
    }

    pub(super) fn note_tool(&mut self, t: Tool) {
        if let Some(n) = &mut self.note {
            n.doc.apply(t);
            self.touched(true);
            if self.focus != Some(NOTE) {
                self.set_focus(Some(NOTE));
            }
        }
    }

    pub(super) fn note_key(&mut self, k: Key, shift: bool) {
        let Some(n) = &mut self.note else { return };
        let (a, z) = n.doc.range();
        let (sel, caret) = (a != z, n.doc.caret);
        let vertical = matches!(k, Key::Up | Key::Down);
        let to = match k {
            Key::Left if sel && !shift => a,
            Key::Right if sel && !shift => z,
            Key::Left | Key::Right => n.doc.step(caret, matches!(k, Key::Right)),
            Key::WordLeft | Key::WordRight => n.doc.word(caret, matches!(k, Key::WordRight)),
            Key::Up | Key::Down => n.line(matches!(k, Key::Down)),
            Key::Home | Key::End => n.edge(matches!(k, Key::End)),
            Key::Top => (0, 0),
            Key::Bottom => n.doc.end(),
            Key::All => {
                n.doc.select_all();
                return;
            }
            Key::Copy | Key::Cut => {
                if sel {
                    // Le presse-papiers de Windows attend des fins de ligne « \r\n ».
                    let mut t = Vec::new();
                    for c in n.doc.selection() {
                        if c == 10 {
                            t.push(13);
                        }
                        t.push(c);
                    }
                    crate::platform::set_clipboard(&t);
                    if matches!(k, Key::Cut) {
                        n.doc.delete(false, false);
                        self.touched(true);
                    }
                }
                return;
            }
            _ => {
                match k {
                    Key::Back | Key::Delete => n.doc.delete(matches!(k, Key::Delete), false),
                    Key::WordBack | Key::WordDelete => n.doc.delete(matches!(k, Key::WordDelete), true),
                    Key::Enter => n.doc.enter(shift),
                    Key::Paste => n.doc.paste(&crate::platform::clipboard().unwrap_or_default()),
                    Key::Style(f) => n.doc.apply(Tool::Style(f)),
                    Key::Undo | Key::Redo => n.doc.undo(matches!(k, Key::Redo)),
                    _ => return,
                }
                return self.touched(true);
            }
        };
        n.doc.go(to, shift);
        if !vertical {
            n.goal = None;
        }
        self.touched(false);
    }
}
