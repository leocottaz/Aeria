//! Nouveautés en animation : une grosse version a son film, joué dans la carte des nouveautés à la place du texte.
//! Un film est dessiné en direct, dans une scène de 1280 × 720, et ne dépend que du temps écoulé.
//! On ne garde que le dernier : le nouveau (un module dans `film/`, sa fonction `draw`, son entrée dans `FILMS`) remplace
//! l'ancien, qui reste dans l'historique Git. Ses 2 à 3 premières secondes montrent le nom de la fonctionnalité (`card`).

mod notifications;

use super::*;
use crate::updater;

pub(super) struct Film {
    /// version finale qui l'annonce (« 2.4.2 »)
    pub version: &'static str,
    pub title: &'static str,
    /// durée (s) ; la dernière image reste affichée
    pub secs: f64,
    draw: fn(&mut Canvas, &Scene, f64),
}

/// Le plus récent d'abord.
pub(super) const FILMS: &[Film] = &[
    Film { version: "2.7.0", title: "Notifications du téléphone", secs: notifications::SECS, draw: notifications::draw },
];

/// Ce qu'un film emprunte à l'utilisateur : ses couleurs.
pub(super) struct Scene {
    pub accent: Color,
    pub accent2: Color,
    pub fg: Color,
    pub fg2: Color,
    /// fond du dock
    pub glass: Color,
}

pub(super) const W: f32 = 1280.0;
pub(super) const H: f32 = 720.0;
const ALL: Rect = Rect::new(0.0, 0.0, W, H);
/// Arrondi de l'image, dans la carte.
const RADIUS: f32 = 12.0;
/// Un trou plus long entre deux images (dock rangé) met le film en pause.
const GAP: f64 = 500.0;

/// Film à montrer après la mise à jour de `seen` (vide : inconnue) vers `current` : le plus récent de ceux qu'elle
/// apporte. Jamais dans une préversion ; la version finale le montre, même à qui avait la préversion.
pub(super) fn pick(seen: &str, current: &str) -> Option<&'static Film> {
    pick_in(FILMS, seen, current)
}

fn pick_in(films: &'static [Film], seen: &str, current: &str) -> Option<&'static Film> {
    if updater::is_prerelease(current) {
        return None;
    }
    films.iter().find(|f| if seen.is_empty() { f.version == current } else { updater::is_newer(f.version, seen) && !updater::is_newer(f.version, current) })
}

/// Film que l'on peut revoir dans les réglages : le dernier déjà sorti (tous, sur un build de développement).
pub(super) fn latest() -> Option<&'static Film> {
    FILMS.iter().find(|f| updater::is_dev() || !updater::is_newer(f.version, updater::version()))
}

/// Texte de la version du film, pour « Lire le détail » sans passer par GitHub : sa section de CHANGELOG.md.
pub(super) fn notes(film: &Film) -> Option<(String, String)> {
    updater::embedded().into_iter().find(|r| r.version == film.version && !r.notes.is_empty()).map(|r| (r.version, r.notes))
}

/// Lecture en cours.
pub(super) struct Player {
    film: &'static Film,
    /// temps joué (ms)
    at: f64,
    seen: Option<f64>,
    /// la carte montre le texte ; le film attend
    pub text: bool,
    /// carte et image, quand l'image peut être redessinée seule
    pub live: Option<(Rect, Rect)>,
}

impl Player {
    pub fn new(film: &'static Film, text: bool) -> Player {
        Player { film, at: 0.0, seen: None, text, live: None }
    }
    pub fn replay(&mut self) {
        *self = Player::new(self.film, false);
    }
    pub fn version(&self) -> &'static str {
        self.film.version
    }
    pub fn done(&self) -> bool {
        self.at >= self.film.secs * 1000.0
    }
    /// Temps restant (ms).
    pub fn left(&self) -> f64 {
        self.film.secs * 1000.0 - self.at
    }
    fn advance(&mut self, now: f64) {
        let gap = now - self.seen.replace(now).unwrap_or(now);
        if (0.0..GAP).contains(&gap) {
            self.at = (self.at + gap).min(self.film.secs * 1000.0);
        }
    }
    #[cfg(any(test, feature = "shot"))]
    pub fn seek(&mut self, secs: f64) {
        (self.at, self.seen) = (secs * 1000.0, None);
    }
}

impl Ui {
    /// Image courante du film dans `r` (16:9), avec sa barre de progression.
    pub fn film_frame(&mut self, cv: &mut Canvas, r: &Rect) {
        let scene = Scene {
            accent: self.t.accent,
            accent2: self.t.accent2,
            fg: self.t.fg,
            fg2: self.t.fg2,
            glass: Color { a: 1.0, ..self.t.fill },
        };
        let now = self.now;
        let Some(p) = &mut self.update.film else { return };
        p.advance(now);
        let (film, t) = (p.film, p.at / 1000.0);
        let k = r.w / W;
        cv.save();
        cv.clip(r);
        cv.translate(r.x, r.y);
        cv.scale_at(k, k, 0.0, 0.0);
        (film.draw)(cv, &scene, t);
        cv.restore();
        cv.pop();
        let bar = Rect::new(r.x + RADIUS, r.bottom() - 9.0, r.w - 2.0 * RADIUS, 3.0);
        cv.fill(&bar, 1.5, Color::WHITE.fade(0.22));
        let w = bar.w * (t / film.secs) as f32;
        if w > 0.5 {
            cv.fill(&Rect { w, ..bar }, 1.5, Color::WHITE.fade(0.9));
        }
    }

    /// L'image seule, entre deux dessins complets. À la fin, un dessin complet remet tout au repos.
    pub(super) fn film_live(&mut self, cv: &mut Canvas) {
        let Some((card, r)) = self.update.film.as_ref().and_then(|p| p.live) else { return };
        self.film_card(cv, &card); // visible aux coins de l'image
        self.film_frame(cv, &r);
        if self.update.film.as_ref().is_some_and(|p| p.done()) {
            self.next = self.now;
        } else {
            // Une valeur passée ne compte pas : l'orbe ne la renouvelle pas si les animations sont réduites.
            let other = if self.orb_next > self.now { self.orb_next } else { f64::INFINITY };
            self.orb_next = other.min(self.now + 33.0);
        }
    }
}

// ------------------------------------------------------------------ briques communes aux films

const INK: Color = Color::hex(0x22222e);
const INK2: Color = Color::hex(0x7a7a8c);
const VIOLET: Color = Color::hex(0x8b7cff);
const BLUE: Color = Color::hex(0x5ac8fa);

/// 0 avant `from`, 1 après `from + dur` (s), en douceur.
fn at(t: f64, from: f64, dur: f64) -> f32 {
    Ease::InOut.at(((t - from) / dur).clamp(0.0, 1.0) as f32)
}

/// Fond opaque, aux coins arrondis (la scène est réduite d'environ 1,7 fois dans la carte).
fn backdrop(cv: &mut Canvas, t: f64) {
    let radius = RADIUS * 1.7;
    cv.fill(&ALL, radius, linear(ALL, 135.0, Color::hex(0x2b2857), Color::hex(0x12324a)));
    let d = (t * 0.25).sin() as f32 * 60.0;
    for (x, y, r, c) in [(260.0 + d, 130.0, 460.0, VIOLET.fade(0.40)), (1050.0 - d, 600.0, 480.0, BLUE.fade(0.26)), (720.0, 760.0 + d, 380.0, Color::hex(0xff7ad9).fade(0.20))] {
        cv.fill(&ALL, radius, Paint::Radial(x, y, r, vec![(0.0, c), (1.0, c.fade(0.0))]));
    }
}

/// Carton de titre : icône, grand titre, lignes.
fn card(cv: &mut Canvas, p: f32, icon: &'static str, title: &str, lines: &[&str]) {
    if p <= 0.0 {
        return;
    }
    cv.group(&ALL, p);
    let y = 262.0 + 16.0 * (1.0 - p);
    let o = Rect::centered(W / 2.0, y - 44.0, 88.0, 88.0);
    cv.shadow(&o, 44.0, &[glow(44.0, VIOLET.fade(0.7))]);
    cv.fill(&o, 44.0, linear(o, 135.0, VIOLET, BLUE));
    cv.icon(icon, &Rect::centered(o.cx(), o.cy(), 38.0, 38.0), Color::WHITE, 2.0, false);
    cv.text_in(title, &display(72.0, 700, 86.0).spaced(-1.4), &Rect::new(0.0, y + 26.0, W, 90.0), Color::WHITE);
    for (i, l) in lines.iter().enumerate() {
        let (size, a) = if i == 0 { (32.0, 0.9) } else { (24.0, 0.66) };
        cv.text_in(l, &text(size, 400), &Rect::new(0.0, y + 134.0 + 54.0 * i as f32, W, 46.0), Color::WHITE.fade(a));
    }
    cv.pop();
}

/// La pastille d'Aeria (`Ui::pill_ask`) à un instant donné.
struct Pill<'a> {
    icon: &'static str,
    title: &'a str,
    detail: &'a str,
    /// de droite à gauche
    buttons: &'a [&'static str],
    /// code à copier : `title` en grand, sous `detail`
    big: bool,
    /// notification du téléphone : initiale et couleur de l'appli, à la place de l'icône
    app: Option<(&'a str, Color)>,
    /// part du temps restant
    left: Option<f32>,
}

/// La pastille est grossie : la scène, elle, est réduite dans la carte.
const PILL: f32 = 1.5;
const PILL_H: f32 = 56.0;
const PILL_TITLE: Style = display(13.5, 650, 17.0).spaced(-0.1);
const PILL_CODE: Style = display(21.0, 700, 25.0).spaced(0.4);
const PILL_TEXT: Style = text(12.5, 500).line(16.0);
const PILL_BTN: Style = text(12.0, 600);

impl Pill<'_> {
    fn width(&self, cv: &mut Canvas) -> f32 {
        let buttons: f32 = self.buttons.iter().map(|t| cv.width(t, &PILL_BTN) + 30.0).sum();
        let text = cv.width(self.title, if self.big { &PILL_CODE } else { &PILL_TITLE }).max(cv.width(self.detail, &PILL_TEXT));
        (84.0 + text + buttons).clamp(200.0, 520.0)
    }

    /// Collée en haut de la scène, large de `w` ; `show` = part descendue, `fresh` = arrivée du contenu.
    fn draw(&self, cv: &mut Canvas, s: &Scene, w: f32, show: f32, fresh: f32) {
        if show <= 0.0 {
            return;
        }
        cv.save();
        cv.translate(W / 2.0, -(PILL_H + 8.0) * PILL * (1.0 - show));
        cv.scale_at(PILL, PILL, 0.0, 0.0);
        let (a, b, fl, r) = (-w / 2.0, w / 2.0, 12.0, 20.0);
        let shape = [
            Seg::Move(a - fl, 0.0),
            Seg::Line(b + fl, 0.0),
            Seg::Arc(fl, fl, 0.0, false, false, b, fl),
            Seg::Line(b, PILL_H - r),
            Seg::Arc(r, r, 0.0, false, true, b - r, PILL_H),
            Seg::Line(a + r, PILL_H),
            Seg::Arc(r, r, 0.0, false, true, a, PILL_H - r),
            Seg::Line(a, fl),
            Seg::Arc(fl, fl, 0.0, false, false, a - fl, 0.0),
            Seg::Close,
        ];
        // Prolongée vers le haut : le bord de l'écran reste couvert pendant la descente.
        cv.fill(&Rect::new(a - fl, -PILL_H, w + 2.0 * fl, PILL_H + 0.5), 0.0, s.glass);
        cv.fill_path(&shape, s.glass);
        let all = Rect::new(a, 0.0, w, PILL_H);
        let group = fresh < 0.995;
        if group {
            cv.group(&all, fresh);
        }
        let c = Rect::new(a + 12.0, PILL_H / 2.0 - 17.0, 34.0, 34.0);
        if let Some((letter, color)) = self.app {
            cv.fill(&c, 9.5, color);
            cv.text_in(letter, &display(18.0, 700, 24.0), &c, Color::WHITE);
            let b = Rect::centered(c.right() - 1.0, c.bottom() - 1.0, 16.0, 16.0);
            cv.fill(&b, 8.0, s.glass);
            cv.icon("phone", &Rect::centered(b.cx(), b.cy(), 11.0, 11.0), s.fg, 2.4, false);
        } else {
            cv.shadow(&c, 17.0, &[shadow(0.0, 12.0, -2.0, s.accent)]);
            cv.fill(&c, 17.0, linear(c, 135.0, s.accent, s.accent2));
            cv.icon(self.icon, &Rect::centered(c.cx(), c.cy(), 18.0, 18.0), Color::WHITE, 2.0, false);
        }
        if let Some(left) = self.left {
            let l = Rect::new(a + r, PILL_H - 2.5, (w - 2.0 * r) * left, 2.5);
            cv.fill(&l, 1.25, linear(l, 90.0, s.accent, s.accent2));
        }
        let mut x = b - 12.0;
        for (i, label) in self.buttons.iter().enumerate() {
            let bw = cv.width(label, &PILL_BTN) + 24.0;
            let r = Rect::new(x - bw, PILL_H / 2.0 - 14.0, bw, 28.0);
            let fg = if i == 0 {
                cv.fill(&r, 14.0, linear(r, 135.0, s.accent, s.accent2));
                Color::WHITE
            } else {
                cv.fill(&r, 14.0, s.fg.fade(0.12));
                s.fg
            };
            cv.text_in(label, &PILL_BTN, &r, fg);
            x = r.x - 6.0;
        }
        let left = a + 58.0;
        let room = (x - 8.0 - left).max(1.0);
        if self.big {
            cv.text(self.detail, &PILL_TEXT, left, PILL_H / 2.0 - 20.0, room, s.fg2);
            cv.text(self.title, &PILL_CODE, left, PILL_H / 2.0 - 4.5, room, s.fg);
        } else {
            cv.text(self.title, &PILL_TITLE, left, PILL_H / 2.0 - 17.5, room, s.fg);
            cv.text(self.detail, &PILL_TEXT, left, PILL_H / 2.0 + 1.5, room, s.fg2);
        }
        if group {
            cv.pop();
        }
        cv.restore();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn film_des_grosses_versions_finales() {
        // Catalogue inventé : le vrai n'a qu'un film.
        const LIST: &[Film] = &[Film { version: "2.5.0", title: "B", secs: 1.0, draw: |_, _, _| {} }, Film { version: "2.4.2", title: "A", secs: 1.0, draw: |_, _, _| {} }];
        let get = |seen: &str, current: &str| pick_in(LIST, seen, current).map(|f| f.version);
        assert_eq!(get("2.3.0", "2.4.3"), Some("2.4.2")); // plusieurs versions d'un coup
        assert_eq!(get("2.4.1", "2.4.2"), Some("2.4.2"));
        assert_eq!(get("2.4.1", "2.4.2-dev2"), None); // jamais dans une préversion
        assert_eq!(get("2.4.2-dev2", "2.4.2"), Some("2.4.2")); // mais bien à la version finale
        assert_eq!(get("2.4.2", "2.4.3"), None);
        assert_eq!(get("2.4.0", "2.4.1"), None);
        assert_eq!(get("", "2.4.2"), Some("2.4.2"));
        assert_eq!(get("", "2.4.3"), None);
        assert_eq!(get("2.3.0", "2.5.0"), Some("2.5.0")); // le plus récent des deux
        assert_eq!(pick("", FILMS[0].version).map(|f| f.title), Some(FILMS[0].title));
    }

    #[test]
    fn chaque_film_a_son_texte() {
        for f in FILMS {
            let (v, text) = notes(f).unwrap_or_else(|| panic!("section ## {} absente de CHANGELOG.md", f.version));
            assert!(v == f.version && text.contains("- ") && !text.contains("\n## "));
        }
    }

    #[test]
    fn lecture_pause_et_revoir() {
        let mut p = Player::new(&FILMS[0], false);
        for now in [1000.0, 1100.0, 1200.0, 90_000.0, 90_100.0] {
            p.advance(now); // dock rangé entre 1200 et 90 000 : en pause
        }
        assert_eq!(p.at, 300.0);
        p.seek(FILMS[0].secs - 0.05);
        p.advance(0.0);
        assert!(!p.done());
        p.advance(400.0);
        assert!(p.done() && p.at == FILMS[0].secs * 1000.0);
        p.text = true;
        p.replay();
        assert!(!p.done() && !p.text);
    }

    /// Chaque film se dessine en entier, et couvre toute son image.
    #[test]
    fn films_dessines_et_opaques() {
        let mut ui = Ui::new(Model::load(crate::store::Store::at(std::env::temp_dir().join(format!("aeria-film-{}", std::process::id())))));
        let s = Surface::new(320, 180).unwrap();
        let mut cv = Canvas::new(1.0).unwrap();
        for f in FILMS {
            for i in 0..=60 {
                let mut p = Player::new(f, false);
                p.seek(f.secs * i as f64 / 60.0);
                ui.update.film = Some(p);
                cv.begin(&s, &Px { left: 0, top: 0, right: 320, bottom: 180 }).unwrap();
                ui.film_frame(&mut cv, &Rect::new(0.0, 0.0, 320.0, 180.0));
                cv.end().unwrap();
                let (w, px) = (s.w as usize, s.pixels());
                for (x, y) in [(160, 3), (160, 90), (3, 90), (316, 90), (160, 177)] {
                    assert_eq!(px[(y * w + x) * 4 + 3], 255, "{} : {i}/60, {x} {y}", f.title);
                }
            }
        }
    }
}
