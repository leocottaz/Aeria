//! Lecteur de musique : mini-lecteur de la barre, carte qui descend
//! quand le morceau change, onglet Musique et paroles.

use super::*;
use crate::lyrics::{Line, Lyrics};
use crate::media::{Art, Do, Source, Track};

/// Hauteur de la carte.
pub(super) const CARD_H: f32 = 76.0;
/// Mini-lecteur de la barre.
pub(super) const NP_W: f32 = 182.0;

pub const DEEZER: &str = "https://www.deezer.com/";
pub const SPOTIFY: &str = "https://open.spotify.com/";

const NP_TITLE: Style = text(12.5, 600).line(15.0);
const CARD_TITLE: Style = display(14.0, 650, 18.2).spaced(-0.1);
const CARD_ARTIST: Style = text(12.0, 400);
const SYNCED: Style = display(19.0, 600, 26.6).spaced(-0.2);
const PLAIN: Style = display(15.0, 600, 21.0);

/// Place de chaque ligne de paroles pour une largeur donnée : (haut, hauteur), puis hauteur totale.
struct Rows {
    w: f32,
    at: Vec<(f32, f32)>,
    total: f32,
}

pub(super) struct Music {
    pub track: Option<Track>,
    pub art: Option<Box<Art>>,
    lyrics: Lyrics,
    /// durée avec laquelle les paroles ont été cherchées
    asked: i64,
    /// paroles déjà trouvées, par morceau
    known: HashMap<String, Lyrics>,
    rows: Option<Rows>,
    /// défilement voulu des paroles, son maximum, et la ligne qu'il suit
    off: f32,
    max: f32,
    line: Option<usize>,
    /// largeur de la carte
    pub card_w: f32,
    /// place du mini-lecteur quand il est affiché et qu'il bouge (pochette qui tourne, titre qui défile)
    pub live: Option<Rect>,
    /// accent, second accent, teinte de la pochette, verre : départ et arrivée du fondu, et son début
    from: [Color; 4],
    to: [Color; 4],
    dyed: f64,
}

impl Music {
    pub fn new(t: &Theme) -> Music {
        let c = [t.accent, t.accent2, t.accent, t.fill];
        Music {
            track: None,
            art: None,
            lyrics: Lyrics::Missing,
            asked: 0,
            known: HashMap::new(),
            rows: None,
            off: 0.0,
            max: 0.0,
            line: None,
            card_w: 380.0,
            live: None,
            from: c,
            to: c,
            dyed: -1e9,
        }
    }
    /// Dock caché : la place des lignes se recalcule, la pochette et les paroles restent.
    pub fn rest(&mut self) {
        (self.rows, self.line) = (None, None);
    }
    pub fn playing(&self) -> bool {
        self.track.as_ref().is_some_and(|t| t.playing)
    }
}

/// m:ss
fn clock(ms: i64) -> String {
    let s = ms.max(0) / 1000;
    format!("{}:{:02}", s / 60, s % 60)
}

/// Boîte accrochée au haut de l'écran : seul le bas est arrondi, comme le verre du dock.
fn hung(r: &Rect) -> [Seg; 7] {
    let (b, k) = (r.bottom(), 18.0);
    [
        Seg::Move(r.x, r.y),
        Seg::Line(r.right(), r.y),
        Seg::Line(r.right(), b - k),
        Seg::Arc(k, k, 0.0, false, true, r.right() - k, b),
        Seg::Line(r.x + k, b),
        Seg::Arc(k, k, 0.0, false, true, r.x, b - k),
        Seg::Close,
    ]
}

/// Avance des paroles sur le chant (ms).
const LEAD: i64 = 150;

/// Ligne en cours à la position `pos` : la dernière commencée, à `LEAD` près.
fn line_at(lines: &[Line], pos: i64) -> Option<usize> {
    lines.partition_point(|l| l.at <= pos + LEAD).checked_sub(1)
}

/// Morceaux de ligne à dessiner (début, fin, éclairage) : les mots voisins de même teinte vont ensemble, et ce qui
/// précède le premier instant va avec lui. `end` = fin du texte affiché, parfois coupé avant les derniers mots.
fn runs(words: &[(i64, usize)], ks: impl Iterator<Item = f32>, end: usize) -> Vec<(usize, usize, f32)> {
    let mut out: Vec<(usize, usize, f32)> = Vec::new();
    for (w, k) in words.iter().zip(ks).filter(|(w, _)| w.1 < end) {
        match out.last_mut() {
            None => out.push((0, end, k)),
            Some(p) if p.2 != k => {
                p.1 = w.1;
                out.push((w.1, end, k));
            }
            _ => {}
        }
    }
    out
}

impl Ui {
    // -------------------------------------------------------------- nouvelles

    /// Morceau suivi ; `art` n'est donné que lorsque la pochette change.
    pub fn got_track(&mut self, t: Option<Track>, art: Option<Option<Box<Art>>>, now: f64) {
        self.now = now;
        self.wall = crate::clock::now_ms();
        let changed = t.as_ref().map(Track::key) != self.music.track.as_ref().map(Track::key);
        self.music.track = t;
        let dye = art.is_some() || changed;
        if changed && matches!(self.slide, Some(("seek", ..))) {
            self.slide = None; // la barre tenue était celle du morceau précédent
        }
        if let Some(a) = art {
            self.music.art = a;
        }
        match &self.music.track {
            Some(t) if changed => {
                if t.playing && self.m.settings.music_reveal {
                    self.cmds.push(Cmd::Reveal);
                }
                self.ask_lyrics();
            }
            // Titre et durée ne changent pas au même instant : la recherche est partie avec une durée périmée.
            Some(t) if t.dur > 0 && (t.dur - self.music.asked).abs() > 8000 => {
                self.music.known.remove(&t.key());
                self.ask_lyrics();
            }
            Some(_) => {}
            None => {
                self.cmds.push(Cmd::NoLyrics);
                self.set_lyrics(Lyrics::Missing);
            }
        }
        if dye {
            self.retint(true);
        }
        self.fields[ASK].set_hint(if self.music.track.is_some() { "Demander…" } else { "Demander à Aeria…" });
        self.cmds.push(Cmd::Mini);
        self.next = self.now;
    }

    pub fn got_lyrics(&mut self, key: &str, l: Lyrics) {
        if self.music.track.as_ref().is_none_or(|t| t.key() != key) {
            return;
        }
        if l != Lyrics::Error {
            if self.music.known.len() >= 30 {
                self.music.known.clear();
            }
            self.music.known.insert(key.into(), l.clone());
        }
        self.set_lyrics(l);
        self.cmds.push(Cmd::Mini);
        self.next = self.now;
    }

    fn ask_lyrics(&mut self) {
        let Some(t) = self.music.track.clone() else { return };
        self.music.asked = t.dur;
        if let Some(l) = self.music.known.get(&t.key()).cloned() {
            self.cmds.push(Cmd::NoLyrics);
            return self.set_lyrics(l);
        }
        self.set_lyrics(Lyrics::Loading);
        self.cmds.push(Cmd::Lyrics(t));
    }

    fn set_lyrics(&mut self, l: Lyrics) {
        let m = &mut self.music;
        (m.lyrics, m.rows, m.off, m.max, m.line) = (l, None, 0.0, 0.0, None);
        self.trs.remove(&key("lyr", 0)); // les nouvelles paroles s'affichent d'emblée à la bonne ligne
    }

    // -------------------------------------------------------------- couleurs

    /// Teintes voulues : celles de la pochette si on écoute et que le réglage est actif, sinon celles des réglages.
    fn colors(&self) -> [Color; 4] {
        let base = Theme::new(&self.m.settings);
        let art = self.music.art.as_ref().filter(|_| self.music.track.is_some());
        let tint = art.map_or(base.accent, |a| a.tint);
        if !self.m.settings.music_tint || self.music.track.is_none() {
            return [base.accent, base.accent2, tint, base.fill];
        }
        let (a, b) = art.map_or((base.accent, base.accent2), |a| (a.accent, a.accent2));
        [a, b, tint, tint.mix(0.16, base.fill)]
    }

    /// Les couleurs ont changé : `fade` = en fondu (nouveau morceau), sinon d'un coup (réglage).
    pub(super) fn retint(&mut self, fade: bool) {
        let to = self.colors();
        if to != self.music.to || !fade {
            self.music.from = [self.t.accent, self.t.accent2, self.t.tint, self.t.fill];
            self.music.dyed = if fade { self.now } else { -1e9 };
            self.music.to = to;
        }
    }

    /// Applique les teintes à l'image qui vient.
    pub(super) fn dye(&mut self) {
        let p = Ease::Css.at(self.anim(self.music.dyed, 0.0, 800.0));
        let (from, to) = (self.music.from, self.music.to);
        let c = |i: usize| to[i].mix(p, from[i]);
        (self.t.accent, self.t.accent2, self.t.tint, self.t.fill) = (c(0), c(1), c(2), c(3));
    }

    // -------------------------------------------------------------- lecture

    /// Position dans le morceau (ms) : celle que montre la barre quand on la tient à la souris.
    fn position(&self) -> i64 {
        let Some(t) = &self.music.track else { return 0 };
        match self.slide {
            Some(("seek", _, p)) => (p * t.dur as f32) as i64,
            _ => t.position(self.wall),
        }
    }
    fn fraction(&self) -> f32 {
        let dur = self.music.track.as_ref().map_or(0, |t| t.dur);
        if dur > 0 { (self.position() as f32 / dur as f32).clamp(0.0, 1.0) } else { 0.0 }
    }

    /// Ligne de paroles du mini-dock ; texte vide = silence.
    pub(super) fn lyric(&self) -> Option<&Line> {
        let s = &self.m.settings;
        let Lyrics::Ready { synced: true, lines } = &self.music.lyrics else { return None };
        if !self.music.playing() || !s.lyrics_open || !s.mini_lyrics {
            return None;
        }
        const SILENCE: &Line = &Line { at: 0, text: String::new(), words: Vec::new() };
        Some(line_at(lines, self.position()).map_or(SILENCE, |i| &lines[i]))
    }

    /// Réveille le dessin à la prochaine ligne : entre deux, rien ne change.
    pub(super) fn wake_line(&mut self) {
        let Lyrics::Ready { synced: true, lines } = &self.music.lyrics else { return };
        if !self.music.playing() {
            return;
        }
        let pos = self.position();
        if let Some(l) = lines.get(line_at(lines, pos).map_or(0, |i| i + 1)) {
            let ms = (l.at - LEAD - pos).max(16) as f64;
            self.soon(ms);
        }
    }

    pub(super) fn music_do(&mut self, d: Do) {
        let (pos, wall) = (self.position(), self.wall);
        let Some(t) = &mut self.music.track else { return };
        // Effet immédiat à l'écran ; l'état réel arrive dans la foulée.
        match d {
            Do::Toggle => (t.pos, t.at, t.playing) = (pos, wall, !t.playing),
            Do::Seek(_) if !t.can_seek => return,
            Do::Seek(ms) => (t.pos, t.at) = (ms.clamp(0, if t.dur > 0 { t.dur } else { i64::MAX }), wall),
            _ => {}
        }
        self.cmds.push(Cmd::Media(d));
    }

    /// Clic sur une ligne de paroles : la lecture y va.
    pub(super) fn to_line(&mut self, i: usize) {
        let Lyrics::Ready { synced: true, lines } = &self.music.lyrics else { return };
        if let Some(l) = lines.get(i) {
            self.music_do(Do::Seek(l.at));
        }
    }

    pub(super) fn toggle_lyrics(&mut self) {
        self.m.set("lyricsOpen", !self.m.settings.lyrics_open);
        self.music.line = None;
        self.trs.remove(&key("lyr", 0));
        self.marks.insert(key("lyr-in", 0), self.now);
    }

    /// Molette : les paroles seules défilent.
    pub(super) fn music_wheel(&mut self, dy: f32) {
        if self.is_hover(&Act::Lyrics) {
            self.music.off = (self.music.off - dy * 100.0).clamp(0.0, self.music.max);
        }
    }

    // -------------------------------------------------------------- éléments

    /// Pochette arrondie ; un dégradé d'accent tant qu'il n'y en a pas.
    pub(super) fn cover(&self, cv: &mut Canvas, r: &Rect, radius: f32) -> bool {
        match &self.music.art {
            Some(a) => cv.fill(r, radius, Paint::Image(a.small.clone(), *r, 1.0)),
            None => cv.fill(r, radius, linear(*r, 135.0, self.t.accent, self.t.accent2)),
        }
        self.music.art.is_some()
    }

    /// Icône lecture ou pause : l'une s'efface pendant que l'autre arrive.
    fn play_icon(&mut self, cv: &mut Canvas, r: &Rect, size: f32, c: Color) {
        let on = self.music.playing();
        let id = (size * 10.0) as u32;
        let op = self.on(key("play-op", id), on, 200.0, Ease::Css);
        let k = self.on(key("play-k", id), on, 400.0, Ease::Spring);
        for (name, op, k) in [("pause", op, k), ("play", 1.0 - op, 1.0 - k)] {
            if op > 0.003 {
                let s = size * lerp(0.4, 1.0, k);
                cv.icon(name, &Rect::centered(r.cx(), r.cy(), s, s), c.fade(op), 2.0, false);
            }
        }
    }

    /// Bouton rond de lecture, blanc sur noir ou l'inverse.
    fn big_play(&mut self, cv: &mut Canvas, r: &Rect, size: f32, grow: f32, list: &[Shadow]) {
        let act = Act::MusicToggle;
        let h = if self.is_hover(&act) { grow } else { 1.0 };
        let k = self.tr(key("play-h", size as u32), h, 300.0, Ease::Spring) * self.press(&act);
        self.button(cv, act, r);
        let (bg, ink) = if self.t.dark { (Color::WHITE, Color::hex(0x15151c)) } else { (Color::hex(0x1d1d26), Color::WHITE) };
        cv.save();
        cv.scale_at(k, k, r.cx(), r.cy());
        let rad = r.w / 2.0;
        cv.shadow(r, rad, list);
        cv.fill(r, rad, bg);
        cv.shadow(r, rad, &list.iter().filter(|s| s.inset).copied().collect::<Vec<_>>());
        self.play_icon(cv, r, size, ink);
        cv.restore();
    }

    /// Morceau précédent ou suivant ; grisé si l'appli ne le permet pas.
    fn skip(&mut self, cv: &mut Canvas, next: bool, r: &Rect, size: f32, radius: f32, idle: Color) {
        let act = if next { Act::MusicNext } else { Act::MusicPrev };
        let can = self.music.track.as_ref().is_some_and(|t| if next { t.can_next } else { t.can_prev });
        let (h, p) = if can { (self.hover(&act), self.press(&act)) } else { (0.0, 1.0) };
        if can {
            self.button(cv, act, r);
        }
        let c = self.t.fg.mix(h, idle).fade(if can { 1.0 } else { 0.3 });
        cv.save();
        cv.scale_at(p, p, r.cx(), r.cy());
        cv.fill(r, radius, self.t.hover.fade(h));
        cv.icon(if next { "next" } else { "prev" }, &Rect::centered(r.cx(), r.cy(), size, size), c, 2.0, false);
        cv.restore();
    }

    /// Filet de progression de 2 px, au bas du mini-lecteur et de la carte.
    fn thread(&mut self, cv: &mut Canvas, r: &Rect) {
        cv.fill(r, 1.0, self.t.press);
        let full = Rect { w: r.w * self.fraction(), ..*r };
        if full.w > 0.5 {
            cv.fill(&full, 1.0, linear(full, 90.0, self.t.accent, self.t.tint));
        }
    }

    // -------------------------------------------------------------- mini-lecteur

    pub(super) fn now_playing(&mut self, cv: &mut Canvas, r: &Rect) {
        let Some(t) = self.music.track.clone() else { return };
        let on = t.playing;
        let h = {
            let v = cv.to_view(r);
            self.on(key("np", 0), v.contains(self.mouse.0, self.mouse.1), 300.0, Ease::Css)
        };
        let fill = vec![(0.0, self.t.tint.fade(0.3)), (0.7, self.t.glass_b), (1.0, self.t.glass_b)];
        cv.fill(r, 20.0, Paint::Linear(*r, 110.0, fill));
        cv.border(r, 20.0, 1.0, self.t.stroke_hi.mix(h, self.t.stroke));
        cv.shadow(&r.inset(1.0), 19.0, &[inset(1.0, 0.0, self.t.stroke_hi)]);

        // Pochette : tourne pendant la lecture, avec un petit égaliseur.
        let art = Rect::new(r.x + 5.0, r.y + 4.0, 32.0, 32.0);
        // Toute la pilule ouvre l'onglet ; le bouton lecture, ajouté après, garde son clic.
        self.button(cv, Act::Open(Tab::Music), r);
        cv.shadow(&art, 16.0, &[shadow(2.0, 10.0, -3.0, self.t.tint)]);
        let turn = if on { self.phase(14_000.0) * 360.0 } else { 0.0 };
        cv.save();
        cv.rotate_at(turn, art.cx(), art.cy());
        self.cover(cv, &art, 16.0);
        cv.restore();
        let eq = self.on(key("eq", 0), on, 300.0, Ease::Css);
        if eq > 0.003 {
            let k = Color::rgba(0, 0, 0, 0.45 * eq);
            cv.fill(&art, 16.0, Paint::Linear(art, 180.0, vec![(0.0, k.fade(0.0)), (0.4, k.fade(0.0)), (1.0, k)]));
            let p = self.phase(900.0);
            for i in 0..3 {
                let q = (p + i as f32 / 3.0).fract() * 2.0;
                let up = if on { Ease::InOut.at(if q > 1.0 { 2.0 - q } else { q }) } else { 0.0 };
                let bar = 4.0 + 9.0 * up;
                let b = Rect::new(art.cx() - 6.5 + 5.0 * i as f32, art.bottom() - 7.0 - bar, 3.0, bar);
                cv.fill(&b, 1.5, Color::WHITE.fade(eq));
            }
        }

        let play = Rect::new(r.right() - 34.0, r.cy() - 14.0, 28.0, 28.0);
        let (x, w) = (art.right() + 8.0, play.x - 8.0 - art.right() - 8.0);
        let scrolls = self.title(cv, &t.title, &Rect::new(x, r.y + 5.5, w, 15.0));
        cv.text(&t.artist, &text(11.0, 400).line(14.0), x, r.y + 20.5, w, self.t.fg2);

        let act = Act::MusicToggle;
        let (hb, p) = (self.hover(&act), self.press(&act));
        self.button(cv, act, &play);
        cv.save();
        cv.scale_at(p, p, play.cx(), play.cy());
        cv.fill(&play, 14.0, self.t.hover.fade(hb));
        self.play_icon(cv, &play, 14.0, self.t.fg);
        cv.restore();
        self.thread(cv, &Rect::new(r.x + 15.0, r.bottom() - 3.0, r.w - 30.0, 2.0));
        self.music.live = ((on || scrolls) && !self.m.settings.reduce).then_some(*r);
    }

    /// Titre du mini-lecteur ; trop long, il défile doucement d'un bout à l'autre. Vrai s'il défile.
    fn title(&mut self, cv: &mut Canvas, t: &str, r: &Rect) -> bool {
        let over = cv.width(t, &NP_TITLE) - r.w;
        if over <= 4.0 || self.m.settings.reduce {
            cv.text(t, &NP_TITLE, r.x, r.y, r.w + 4.0, self.t.fg);
            return false;
        }
        let Some(l) = cv.layout(t, &NP_TITLE, 4000.0, false) else { return false };
        let ms = (over / 18.0).max(6.0) as f64 * 1000.0;
        let p = (self.now / ms % 2.0) as f32;
        let p = if p > 1.0 { 2.0 - p } else { p };
        let x = over * Ease::InOut.at((p - 0.15) / 0.7);
        let c = self.t.fg;
        cv.clip(r);
        cv.draw(&l, r.x - x, r.y, Paint::Linear(*r, 90.0, vec![(0.0, c), (0.85, c), (1.0, c.fade(0.0))]));
        cv.pop();
        true
    }

    // -------------------------------------------------------------- carte

    /// Largeur de la carte : juste assez pour le titre, entre 280 et 380.
    pub fn measure_card(&mut self, cv: &mut Canvas) {
        let Some(t) = &self.music.track else { return };
        let w = cv.width(&t.title, &CARD_TITLE).max(cv.width(&t.artist, &CARD_ARTIST));
        self.music.card_w = (((207.0 + w) / 4.0).ceil() * 4.0).clamp(280.0, 380.0);
    }

    pub(super) fn music_card(&mut self, cv: &mut Canvas) {
        let on = self.state == State::Music;
        let op = self.on(key("mcard", 0), on, 300.0, Ease::Smooth);
        let Some(t) = self.music.track.clone() else { return };
        if op <= 0.003 || self.state.open() {
            return;
        }
        let keep = self.hits.len();
        let w = self.music.card_w;
        let r = Rect::new((self.full_w() - w) / 2.0, INSET, w, CARD_H);
        let g = self.fx(cv, &r, op, 1.0, 0.0, 0.0);
        let c = self.t.tint.fade(0.34);
        cv.fill_path(&hung(&r), Paint::Linear(r, 110.0, vec![(0.0, c), (0.75, c.fade(0.0)), (1.0, c.fade(0.0))]));
        self.thread(cv, &Rect::new(r.x + 16.0, r.bottom() - 8.0, r.w - 32.0, 2.0));

        let since = self.mark(key("mcard-in", 0));
        self.button(cv, Act::Open(Tab::Music), &r);
        let p = Ease::Smooth.at(self.anim(since, 0.0, 500.0));
        let e = self.fx(cv, &Rect::new(r.x, r.y, r.w - 126.0, r.h), p, lerp(0.96, 1.0, p), 0.0, lerp(-10.0, 0.0, p));
        let art = Rect::new(r.x + 10.0, r.cy() - 27.0, 54.0, 54.0);
        cv.shadow(&art, 12.0, &[shadow(6.0, 18.0, -6.0, self.t.tint)]);
        if !self.cover(cv, &art, 12.0) {
            cv.icon("music", &Rect::centered(art.cx(), art.cy(), 22.0, 22.0), Color::WHITE, 2.0, false);
        }
        let ctl = r.right() - 120.0;
        let (x, top) = (art.right() + 11.0, r.cy() - (CARD_TITLE.line + CARD_ARTIST.line) / 2.0);
        cv.text(&t.title, &CARD_TITLE, x, top, ctl - 6.0 - x, self.t.fg);
        cv.text(&t.artist, &CARD_ARTIST, x, top + CARD_TITLE.line, ctl - 6.0 - x, self.t.fg2);
        self.fx_end(cv, e);

        let p = Ease::Smooth.at(self.anim(since, 60.0, 500.0));
        let e = self.fx(cv, &Rect::new(ctl, r.y, 108.0, r.h), p, lerp(0.96, 1.0, p), 0.0, lerp(-10.0, 0.0, p));
        self.skip(cv, false, &Rect::new(ctl, r.cy() - 16.0, 32.0, 32.0), 16.0, 10.0, self.t.fg2);
        self.big_play(cv, &Rect::new(ctl + 34.0, r.cy() - 20.0, 40.0, 40.0), 17.0, 1.07, &[]);
        self.skip(cv, true, &Rect::new(ctl + 76.0, r.cy() - 16.0, 32.0, 32.0), 16.0, 10.0, self.t.fg2);
        self.fx_end(cv, e);
        self.fx_end(cv, g);
        if on {
            self.wake_thread(w - 32.0);
        } else {
            self.hits.truncate(keep);
        }
    }

    /// Prochaine image quand la barre de lecture, longue de `w`, aura avancé d'un demi-pixel (une seconde au plus).
    fn wake_thread(&mut self, w: f32) {
        if let Some(t) = self.music.track.as_ref().filter(|t| t.playing && t.dur > 0) {
            let ms = t.dur as f64 / w as f64 / 2.0;
            self.soon(ms.clamp(33.0, 1000.0));
        }
    }

    // -------------------------------------------------------------- onglet

    pub(super) fn music(&mut self, cv: &mut Canvas, a: &Rect) {
        let source = self.m.settings.music_source;
        let Some(t) = self.music.track.clone() else {
            self.view_head(cv, a, "Musique", "En attente de musique", true);
            self.silence(cv, a, source);
            return;
        };
        if let Some(art) = &self.music.art {
            // `.music-bg` : la pochette floutée, agrandie pour couvrir le panneau.
            let view = Rect::new(a.x - 16.0, a.y - 14.0, a.w + 32.0, a.h + 28.0);
            let bg = view.inset(-40.0);
            let side = bg.w.max(bg.h);
            let soft = Paint::Image(art.soft.clone(), Rect::centered(bg.cx(), bg.cy(), side, side), if self.t.dark { 0.32 } else { 0.45 });
            cv.fade_mask(&view, &[(bg.y + bg.h * 0.3, 1.0), (bg.bottom(), 0.0)]);
            cv.fill_path(&hung(&view), soft);
            cv.pop();
        }
        let y = self.view_head(cv, a, "Musique", &format!("En lecture sur {}", t.source()), true);
        let open = self.m.settings.lyrics_open;
        self.lyrics_button(cv, a, open);
        let body = Rect::new(a.x, y, a.w, a.bottom() - y);
        let w = if open { 228.0 } else { body.w.min(300.0) };
        let x = if open { body.x } else { body.cx() - w / 2.0 };
        self.player(cv, &Rect::new(x, body.y, w, body.h), &t, open);
        if open {
            self.lyrics(cv, &Rect::new(body.x + 248.0, body.y, body.w - 248.0, body.h));
        } else {
            self.music.line = None;
        }
        if t.playing {
            self.soon((1000 - self.position() % 1000) as f64 + 5.0);
        }
    }

    fn lyrics_button(&mut self, cv: &mut Canvas, a: &Rect, on: bool) {
        let (act, st) = (Act::LyricsOpen, text(13.0, 400));
        let w = cv.width("Paroles", &st) + 44.6;
        let r = Rect::new(a.right() - w, a.y + 6.1, w, 30.0);
        let (h, p) = (self.hover(&act), self.press(&act));
        let on = self.on(key("lyr-btn", 0), on, 200.0, Ease::Css);
        self.button(cv, act, &r);
        cv.save();
        cv.scale_at(p, p, r.cx(), r.cy());
        let t = &self.t;
        cv.fill(&r, 10.0, t.accent.fade(0.18).mix(on, t.hover.mix(h, t.glass_b)));
        cv.border(&r, 10.0, 1.0, t.accent.fade(0.6).mix(on, t.stroke_hi.mix(h, t.stroke)));
        let c = t.fg.mix(h.max(on), t.fg2);
        cv.icon("lyrics", &Rect::new(r.x + 11.8, r.cy() - 7.5, 15.0, 15.0), c, 2.0, false);
        cv.text("Paroles", &st, r.x + 32.8, r.cy() - st.line / 2.0, 100.0, c);
        cv.restore();
    }

    /// Rien ne joue : où lancer de la musique, et les applis suivies.
    fn silence(&mut self, cv: &mut Canvas, a: &Rect, source: Source) {
        let (apps, body): (&[(&str, &str)], _) = match source {
            Source::Deezer => (&[("Ouvrir Deezer", DEEZER)], "Lance un titre sur Deezer"),
            Source::Spotify => (&[("Ouvrir Spotify", SPOTIFY)], "Lance un titre sur Spotify"),
            Source::All => {
                (&[("Ouvrir Deezer", DEEZER), ("Ouvrir Spotify", SPOTIFY)], "Lance de la musique dans n'importe quelle appli")
            }
        };
        let body = format!("{body} : le lecteur apparaîtra ici et dans la barre.");
        // Centré dans ce que l'en-tête laisse : icône, titre, deux ou trois lignes, boutons.
        let y = a.y + 54.2;
        let h = 52.0 + 44.0 + 24.3 + 37.7 + 30.0;
        let end = self.empty(cv, a, y + ((a.bottom() - y - h) / 2.0 - 6.0).max(0.0), "music", "Aucune musique en cours", &body);
        let st = text(13.0, 400);
        let widths: Vec<f32> = apps.iter().map(|b| cv.width(b.0, &st) + 24.0).collect();
        let mut x = a.cx() - (widths.iter().sum::<f32>() + 8.0 * (apps.len() - 1) as f32) / 2.0;
        for (&(label, url), w) in apps.iter().zip(widths) {
            self.ghost(cv, Act::Link(url), label, &Rect::new(x, end, w, 30.0));
            x += w + 8.0;
        }
    }

    fn player(&mut self, cv: &mut Canvas, a: &Rect, t: &Track, slim: bool) {
        let (side, gap) = if slim { (196.0, 11.0) } else { (216.0, 14.0) };
        let title = display(17.0, 650, 21.25).spaced(-0.2);
        let (artist, album, times) = (text(13.0, 400), text(11.5, 400), text(11.5, 400).tabular());
        // Une ligne vide (pas d'album, ou pas d'artiste) ne prend pas de place.
        let lines = [(&t.title, &title, self.t.fg, 0.0), (&t.artist, &artist, self.t.fg2, 2.0), (&t.album, &album, self.t.fg3, 0.0)];
        let lines = lines.into_iter().filter(|l| !l.0.is_empty());
        let meta: f32 = lines.clone().map(|l| l.1.line + l.3).sum();
        let h = side + meta + 18.0 + times.line + 54.0 + 3.0 * gap;
        let mut y = a.y + (a.h - h) / 2.0;

        // Pochette : un peu en retrait quand la lecture est en pause.
        let on = self.on(key("cover-sh", 0), t.playing, 800.0, Ease::Css);
        let k = self.tr(key("cover", 0), if t.playing { 1.0 } else { 0.9 }, 700.0, Ease::Spring);
        let r = Rect::new(a.cx() - side / 2.0, y, side, side);
        cv.save();
        cv.scale_at(k, k, r.cx(), r.cy());
        let halo = shadow(lerp(22.0, 26.0, on), lerp(44.0, 56.0, on), lerp(-20.0, -18.0, on), self.t.tint);
        cv.shadow(&r, 20.0, &[halo]);
        cv.border(&r.inset(-1.0), 21.0, 1.0, self.t.stroke);
        let black = Color::hex(0);
        match &self.music.art {
            Some(art) => cv.fill(&r, 20.0, Paint::Image(art.big.clone(), r, 1.0)),
            None => {
                cv.fill(&r, 20.0, linear(r, 135.0, self.t.accent.mix(0.7, black), self.t.accent2.mix(0.6, black)));
                cv.shadow(&r, 20.0, &[inset(1.0, 0.0, self.t.stroke_hi)]);
                cv.icon("music", &Rect::centered(r.cx(), r.cy(), 54.0, 54.0), Color::WHITE.fade(0.7), 2.0, false);
            }
        }
        let w = Color::WHITE;
        cv.fill(&r, 20.0, Paint::Linear(r, 155.0, vec![(0.0, w.fade(0.28)), (0.38, w.fade(0.0)), (1.0, w.fade(0.0))]));
        cv.restore();
        y += side + gap;

        for (s, st, c, above) in lines {
            let w = cv.width(s, st).min(a.w);
            cv.text(s, st, a.cx() - w / 2.0, y + above, a.w + 1.0, c);
            y += st.line + above;
        }
        y += gap;
        self.seek_bar(cv, &Rect::new(a.x, y, a.w, 18.0), t.can_seek && t.dur > 0);
        y += 18.0;
        let total = if t.dur > 0 { clock(t.dur) } else { "–:––".into() };
        cv.text(&clock(self.position()), &times, a.x, y, 80.0, self.t.fg3);
        let w = cv.width(&total, &times);
        cv.text(&total, &times, a.right() - w, y, w + 2.0, self.t.fg3);
        y += times.line + gap;

        let cx = a.cx();
        self.skip(cv, false, &Rect::new(cx - 89.0, y + 7.0, 40.0, 40.0), 20.0, 20.0, self.t.fg);
        let list = [shadow(10.0, 26.0, -10.0, self.t.tint), inset(1.0, 0.0, Color::WHITE.fade(0.5))];
        self.big_play(cv, &Rect::new(cx - 27.0, y, 54.0, 54.0), 22.0, 1.06, &list);
        self.skip(cv, true, &Rect::new(cx + 49.0, y + 7.0, 40.0, 40.0), 20.0, 20.0, self.t.fg);
    }

    fn seek_bar(&mut self, cv: &mut Canvas, r: &Rect, can: bool) {
        let act = Act::Slider("seek");
        let held = matches!(self.slide, Some(("seek", ..)));
        let hot = can && (held || self.is_hover(&act));
        if can {
            self.button(cv, act, r);
        }
        let h = self.tr(key("seek-h", 0), if hot { 7.0 } else { 5.0 }, 200.0, Ease::Css);
        let knob = self.on(key("seek-k", 0), hot, 350.0, Ease::Spring);
        let track = Rect::new(r.x, r.cy() - h / 2.0, r.w, h);
        cv.fill(&track, 3.0, self.t.press);
        let full = Rect { w: r.w * self.fraction(), ..track };
        if full.w > 0.5 {
            cv.shadow(&full, 3.0, &[shadow(0.0, 10.0, -2.0, self.t.tint)]);
            cv.fill(&full, 3.0, linear(full, 90.0, self.t.accent, self.t.tint));
        }
        if knob > 0.01 {
            let b = Rect::centered(full.right(), r.cy(), 14.0 * knob, 14.0 * knob);
            cv.shadow(&b, b.w / 2.0, &[shadow(2.0, 8.0, 0.0, Color::rgba(0, 0, 0, 0.35))]);
            cv.fill(&b, b.w / 2.0, Color::WHITE);
        }
    }

    // -------------------------------------------------------------- paroles

    fn lyrics(&mut self, cv: &mut Canvas, a: &Rect) {
        let p = Ease::Smooth.at(self.anim(self.mark(key("lyr-in", 0)), 0.0, 500.0));
        let g = self.fx(cv, a, p, lerp(0.9, 1.0, p), 0.0, 0.0);
        self.credit(cv, a);
        let r = Rect::new(a.x, a.y, a.w, a.h - 4.0 - 15.225);
        cv.fade_mask(&r, &[(r.y, 0.0), (r.y + r.h * 0.18, 1.0), (r.y + r.h * 0.78, 1.0), (r.bottom(), 0.0)]);
        let msg = |ui: &Ui, cv: &mut Canvas, title: &str, body: &str| {
            let (b, t) = (text(19.0, 400).centered(), text(15.0, 700));
            let l = (!body.is_empty()).then(|| cv.layout(body, &b, r.w - 12.0, true)).flatten();
            let h = t.line + l.as_ref().map_or(0.0, |l| 4.0 + l.h);
            let y = r.cy() - h / 2.0;
            cv.text_in(title, &t, &Rect::new(r.x, y, r.w, t.line), ui.t.fg);
            if let Some(l) = l {
                cv.draw(&l, r.x + 6.0, y + t.line + 4.0, ui.t.fg3);
            }
        };
        match self.music.lyrics.clone() {
            Lyrics::Loading => self.skeleton(cv, &r),
            Lyrics::Missing => msg(self, cv, "Paroles introuvables", "Aucune source ne connaît encore ce titre."),
            Lyrics::Instrumental => msg(self, cv, "♪ Instrumental", ""),
            Lyrics::Error => {
                msg(self, cv, "Paroles indisponibles", "Impossible de joindre les sources de paroles pour le moment.")
            }
            Lyrics::Ready { synced, lines } => {
                self.hit(cv, Act::Lyrics, &r, Cursor::Arrow);
                self.hit_clip = Some(cv.to_view(&r));
                self.verses(cv, &r, synced, &lines);
                self.hit_clip = None;
            }
        }
        cv.pop();
        self.fx_end(cv, g);
    }

    /// Paroles en cours de recherche : six barres chatoyantes.
    fn skeleton(&mut self, cv: &mut Canvas, r: &Rect) {
        let p = self.cycle(1400.0);
        let (c, hi) = (self.t.press, self.t.hover);
        let mut y = r.cy() - 83.0;
        for k in [0.72, 0.54, 0.81, 0.46, 0.66, 0.38] {
            let b = Rect::new(r.x + 6.0, y, (r.w - 12.0) * k, 16.0);
            let band = Rect::new(b.x + b.w * lerp(-1.5, 0.5, p), y, 2.0 * b.w, 16.0);
            cv.fill(&b, 8.0, Paint::Linear(band, 90.0, vec![(0.2, c), (0.5, hi), (0.8, c)]));
            y += 30.0;
        }
    }

    fn verses(&mut self, cv: &mut Canvas, r: &Rect, synced: bool, lines: &[Line]) {
        let st = if synced { SYNCED } else { PLAIN };
        let (w, pad) = (r.w - 12.0, 0.42 * r.h);
        let shown = |i: usize| if lines[i].text.is_empty() { "♪" } else { &lines[i].text };
        if self.music.rows.as_ref().is_none_or(|x| x.w != w) {
            let mut y = 0.0;
            let mut at = Vec::with_capacity(lines.len());
            for i in 0..lines.len() {
                let h = cv.layout(shown(i), &st, w, true).map_or(st.line, |l| l.h);
                at.push((y, h));
                y += h + 12.0;
            }
            self.music.rows = Some(Rows { w, at, total: y });
            self.music.line = None;
        }
        let Some(rows) = self.music.rows.take() else { return };
        self.music.max = (rows.total + 2.0 * pad - r.h).max(0.0);
        let cur = if synced { line_at(lines, self.position()) } else { None };
        // La ligne en cours reste au milieu, sauf si la souris est là pour lire ailleurs.
        let first = !self.trs.contains_key(&key("lyr", 0));
        if cur.is_some() && cur != self.music.line {
            if first || self.music.line.is_none() || !self.is_hover(&Act::Lyrics) {
                let (top, h) = rows.at[cur.unwrap_or(0)];
                self.music.off = pad + top + h / 2.0 - r.h / 2.0;
            }
            self.music.line = cur;
        }
        self.music.off = self.music.off.clamp(0.0, self.music.max);
        let off = self.tr(key("lyr", 0), self.music.off, 450.0, Ease::Smooth);
        for (i, (top, h)) in rows.at.iter().enumerate() {
            let y = r.y + pad + top - off;
            if y + h < r.y || y > r.bottom() {
                continue;
            }
            let line = Rect::new(r.x + 6.0, y, w, *h);
            let Some(l) = cv.layout(shown(i), &st, w, true) else { continue };
            if !synced {
                cv.draw(&l, line.x, y, if lines[i].text.is_empty() { self.t.fg3 } else { self.t.fg2 });
                continue;
            }
            let act = Act::Line(i);
            let over = self.is_hover(&act);
            self.button(cv, act, &line);
            let lit = self.on(key("lit", i), cur == Some(i), 400.0, Ease::Css);
            let k = self.on(key("big", i), cur == Some(i), 500.0, Ease::Spring);
            let h = self.on(key("lyr-h", i), over, 400.0, Ease::Css);
            let past = self.tr(key("past", i), if cur.is_some_and(|c| i < c) { 0.55 } else { 1.0 }, 400.0, Ease::Css);
            let (fg, idle) = (self.t.fg, self.t.fg2.mix(h, self.t.fg3));
            let c = fg.mix(lit, idle).fade(past);
            cv.save();
            let s = lerp(1.0, 1.045, k);
            cv.scale_at(s, s, line.x, line.cy());
            if lit > 0.003 {
                self.text_glow(cv, &Rect { w: l.w, ..line }, st.line, 22.0, 0.7 * lit);
            }
            if lit > 0.003 && !lines[i].words.is_empty() {
                let end = lines[i].text.encode_utf16().count();
                self.sung(cv, &l, (line.x, y), end, &lines[i].words, |k| fg.mix(lit * lerp(0.3, 1.0, k), idle).fade(past));
            } else {
                cv.draw(&l, line.x, y, c);
            }
            cv.restore();
        }
        self.music.rows = Some(rows);
        self.wake_line();
    }

    /// Ligne en cours, mot par mot : chacun s'éclaire quand il est chanté, et le dessin se réveille au suivant.
    /// `words` = instant et place de chacun, `color` = teinte d'un mot éclairé à `k`.
    pub(super) fn sung(&mut self, cv: &mut Canvas, l: &Layout, (x, y): (f32, f32), end: usize, words: &[(i64, usize)], color: impl Fn(f32) -> Color) {
        let (pos, fade) = (self.position() + LEAD, self.dur(220.0) as i64);
        let ks = words.iter().map(|w| match pos - w.0 {
            t if t < 0 => 0.0,
            t if t >= fade => 1.0,
            t => Ease::Css.at(t as f32 / fade as f32),
        });
        for (a, b, k) in runs(words, ks, end) {
            for w in l.boxes(a, b) {
                // Les lettres dépassent un peu de leur ligne (« g », « p ») : pas de coupe aux bords du texte. Entre
                // deux lignes ou deux mots, le morceau voisin dessine ce qui dépasse.
                let over = |edge: bool| if edge { 6.0 } else { 0.0 };
                let (left, right) = (over(a == 0), over(b == end));
                let (up, down) = (over(w.y < 0.5), over(w.bottom() > l.h - 0.5));
                cv.clip(&Rect::new(x + w.x - left, y + w.y - up, w.w + left + right, w.h + up + down));
                cv.draw(l, x, y, color(k));
                cv.pop();
            }
        }
        if self.music.playing() {
            if words.iter().any(|w| (0..fade).contains(&(pos - w.0))) {
                self.soon(16.0);
            } else if let Some(t) = words.iter().map(|w| w.0 - pos).filter(|t| *t > 0).min() {
                self.soon(t.max(16) as f64);
            }
        }
    }

    /// `text-shadow` : une tache de la couleur de la pochette derrière chaque ligne du texte, aussi diffuse que
    /// l'ombre de ses lettres (elles couvrent à peu près un tiers de la bande qu'elles occupent).
    pub(super) fn text_glow(&self, cv: &mut Canvas, r: &Rect, line: f32, blur: f32, op: f32) {
        let mut y = r.y;
        while y + line <= r.bottom() + 1.0 {
            let b = Rect::new(r.x, y + line * 0.24, r.w, line * 0.54);
            cv.shadow(&b, 4.0, &[glow(blur, self.t.tint.fade(op * 0.32))]);
            y += line;
        }
    }

    /// « Paroles fournies par LRCLIB et lrcmux », à droite sous les paroles.
    fn credit(&mut self, cv: &mut Canvas, a: &Rect) {
        let st = text(10.5, 400);
        let parts = [
            ("Paroles fournies par ", None),
            ("LRCLIB", Some("https://lrclib.net")),
            (" et ", None),
            ("lrcmux", Some("https://lrcmux.dev")),
        ];
        let y = a.bottom() - st.line;
        let mut x = a.right() - parts.iter().map(|p| cv.width(p.0, &st)).sum::<f32>();
        for (t, url) in parts {
            let w = cv.width(t, &st);
            let c = match url {
                Some(u) => {
                    let h = self.hover(&Act::Link(u));
                    self.button(cv, Act::Link(u), &Rect::new(x, y, w, st.line));
                    self.t.fg.mix(h, self.t.fg2)
                }
                None => self.t.fg3,
            };
            cv.text(t, &st, x, y, w + 2.0, c);
            x += w;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mots_regroupes() {
        let w = [(0, 2), (0, 5), (0, 9), (0, 14)];
        assert_eq!(runs(&w, [1.0, 1.0, 0.5, 0.0].into_iter(), 20), [(0, 9, 1.0), (9, 14, 0.5), (14, 20, 0.0)]);
        // Texte coupé par « … » : les mots qui n'y sont plus ne comptent pas.
        assert_eq!(runs(&w, [1.0, 1.0, 0.5, 0.0].into_iter(), 9), [(0, 9, 1.0)]);
        assert!(runs(&[], [].into_iter(), 4).is_empty());
    }

    #[test]
    fn ligne_en_cours() {
        let lines = [1000, 5000, 5000, 9000].map(|at| Line { at, ..Default::default() });
        assert_eq!(line_at(&lines, 0), None);
        assert_eq!(line_at(&lines, 850), Some(0), "150 ms d'avance");
        assert_eq!(line_at(&lines, 5000), Some(2), "la dernière des lignes de même instant");
        assert_eq!(line_at(&lines, 99_000), Some(3));
        assert_eq!(line_at(&[], 10), None);
    }

    /// Accent des réglages ou teinte d'une pochette : en texte, il se lit sur le verre, survolé ou non.
    #[test]
    fn accent_lisible_en_texte() {
        let mut dyes: Vec<_> = crate::model::ACCENTS.iter().map(|a| (Color::hex(a.1), None)).collect();
        for px in [[200u8, 40, 80, 255], [40, 40, 220, 255], [40, 200, 40, 255], [10, 10, 10, 255], [250, 250, 250, 255]] {
            let art = Art::new(Image::new(40, 40, px.repeat(1600)));
            dyes.push((art.accent, Some(art.tint)));
        }
        for theme in ["dark", "light"] {
            let v = serde_json::json!({"theme": theme});
            let s = crate::model::Settings::read(v.as_object().unwrap());
            for (accent, tint) in &dyes {
                let mut t = Theme::new(&s);
                t.accent = *accent;
                t.fill = tint.map_or(t.fill, |c| c.mix(0.16, t.fill));
                let rest = t.glass_a.over(Color { a: 1.0, ..t.fill });
                for back in [rest, t.hover.over(rest)] {
                    let k = t.ink().contrast(back);
                    assert!(k >= 4.5, "{theme} {accent:?} : {k}");
                }
            }
        }
    }

    #[test]
    fn durees() {
        assert_eq!((clock(0), clock(61_999), clock(-5)), ("0:00".into(), "1:01".into(), "0:00".into()));
    }

    /// Cliquer sur le titre du mini-lecteur ouvre l'onglet, sans gêner le bouton lecture.
    #[test]
    fn titre_ouvre_la_musique() {
        use crate::gfx::{Px, Surface};
        use crate::store::Store;
        let dir = std::env::temp_dir().join(format!("aeria-mini-lecteur-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut ui = Ui::new(Model::load(Store::at(dir.clone())));
        ui.open_tab(Tab::Today);
        ui.set_state(State::Panel, 0.0);
        ui.got_track(Some(crate::media::demo_track(1)), None, 1e5);
        let (mut cv, s) = (Canvas::new(1.0).unwrap(), Surface::new(1000, 900).unwrap());
        for i in 0..8 {
            cv.begin(&s, &Px { left: 0, top: 0, right: 1000, bottom: 900 }).unwrap();
            ui.draw(&mut cv, 0.0, 0.0, 1e5 + 200.0 * i as f64);
            cv.end().unwrap();
        }
        let np = ui.hits.iter().find(|h| h.act == Act::Open(Tab::Music)).expect("mini-lecteur absent").rect;
        ui.mouse_move(np.right() - 20.0, np.cy());
        assert!(ui.top_hit().is_some_and(|h| h.act == Act::MusicToggle));
        ui.mouse_move(np.x + 70.0, np.y + 12.0);
        ui.mouse_down(false);
        ui.mouse_up();
        assert!(ui.tab == Tab::Music);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
