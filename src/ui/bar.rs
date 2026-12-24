//! Verre du dock, languette, barre de progression et barre.

use super::*;
use crate::clock::{fmt_date, fmt_time, DAY_MS};

const RED: Color = Color::hex(0xff5a6e);
use super::tokens::{HALO_PINK as PINK, ORB_IDLE, ORB_MORPH as K, SHELL_RADIUS};
const CLOCK: Style = display(17.0, 600, 19.55).spaced(-0.2).tabular();
const SUB: Style = text(11.5, 400);

fn ellipse(r: &Rect) -> [Seg; 4] {
    let (rx, ry) = (r.w / 2.0, r.h / 2.0);
    [
        Seg::Move(r.x, r.cy()),
        Seg::Arc(rx, ry, 0.0, false, true, r.right(), r.cy()),
        Seg::Arc(rx, ry, 0.0, false, true, r.x, r.cy()),
        Seg::Close,
    ]
}

/// Boîte aux huit rayons, en % (`border-radius: a b c d / e f g h`).
fn blob_path(r: &Rect, k: &[f32; 8]) -> Vec<Seg> {
    let (w, h) = (|i: usize| k[i] / 100.0 * r.w, |i: usize| k[i] / 100.0 * r.h);
    let (x, y, x2, y2) = (r.x, r.y, r.right(), r.bottom());
    let arc = |i: usize, ax: f32, ay: f32| Seg::Arc(w(i), h(i + 4), 0.0, false, true, ax, ay);
    vec![
        Seg::Move(x, y + h(4)),
        arc(0, x + w(0), y),
        Seg::Line(x2 - w(1), y),
        arc(1, x2, y + h(5)),
        Seg::Line(x2, y2 - h(6)),
        arc(2, x2 - w(2), y2),
        Seg::Line(x + w(3), y2),
        arc(3, x, y2 - h(7)),
        Seg::Close,
    ]
}

/// Épaisseur de la barre de progression, et rayon de ses coins bas.
const STRIP_H: f32 = 6.0;

impl Ui {
    /// Taille du verre par état, sans les évasements (`--shell-w`, `--shell-h`).
    pub fn shell(&self, s: State) -> (f32, f32) {
        let c = &self.m.settings;
        match s {
            State::Hidden => (0.0, 0.0),
            State::Progress => (300.0, STRIP_H),
            State::Peek => (150.0, 7.0),
            State::Mini => (self.mini_w, self.mini_h),
            State::Music => (self.music.card_w, music::CARD_H),
            State::Listen => self.vpill.size,
            State::Bar => (c.width, BAR_H),
            State::Panel => (c.width, BAR_H + c.panel_h),
        }
    }

    /// `.ambient` : le verre (bas arrondi, bords évasés vers l'écran) et ses trois halos de couleur.
    pub(super) fn glass_shell(&mut self, cv: &mut Canvas) {
        let slim = matches!(self.state, State::Hidden | State::Progress | State::Peek);
        let fl = if slim { 0.0 } else { self.m.settings.flare };
        let (sw, sh) = self.shell(self.state);
        let w = self.tr(key("shell-w", 0), sw + 2.0 * fl, 380.0, Ease::Smooth);
        let h = self.tr(key("shell-h", 0), INSET + sh, 380.0, Ease::Smooth);
        if w < 2.0 || h < INSET + 0.5 {
            return;
        }
        let x = (self.full_w() - w) / 2.0;
        let r = match self.state {
            State::Progress => STRIP_H,
            _ if slim => 4.0f32,
            _ => SHELL_RADIUS,
        };
        let r = r.min((w - 2.0 * fl) / 2.0).min(h - INSET).max(0.0);
        let fv = fl.min((h - INSET - r).max(0.0)); // évasement réduit tant que le verre est trop bas
        let (a, b) = (x + fl, x + w - fl);
        let mut shape = vec![Seg::Move(a, 0.0), Seg::Line(b, 0.0), Seg::Line(b, INSET)];
        if fv > 0.1 {
            shape.extend([Seg::Line(x + w, INSET), Seg::Arc(fl, fv, 0.0, false, false, b, INSET + fv)]);
        }
        shape.extend([
            Seg::Line(b, h - r),
            Seg::Arc(r, r, 0.0, false, true, b - r, h),
            Seg::Line(a + r, h),
            Seg::Arc(r, r, 0.0, false, true, a, h - r),
        ]);
        if fv > 0.1 {
            shape.extend([Seg::Line(a, INSET + fv), Seg::Arc(fl, fv, 0.0, false, false, x, INSET), Seg::Line(a, INSET)]);
        }
        shape.push(Seg::Close);
        cv.fill_path(&shape, self.t.fill);

        let halos = !slim && self.state != State::Music; // la carte a son propre dégradé
        let op = self.on(key("blobs", 0), halos, 600.0, Ease::Css) * self.t.blob;
        if op <= 0.003 {
            return;
        }
        let low = INSET + BAR_H + self.m.settings.panel_h;
        let (p1, p2, p3) = (self.swing(22_000.0), self.swing(26_000.0), self.swing(30_000.0));
        // centre de départ, déplacement, agrandissement, avancement, couleur, opacité
        let halos = [
            ((x + 80.0, -30.0), (140.0, 40.0), 0.2, p1, self.t.accent, op),
            ((x + w - 100.0, -10.0), (-160.0, 30.0), -0.1, p2, self.t.accent2, op),
            ((x + w * 0.35 + 210.0, low), (-200.0, -60.0), 0.25, p3, PINK, op * 0.6),
        ];
        for ((cx, cy), (dx, dy), grow, p, c, op) in halos {
            let radius = 210.0 * (1.0 + grow * p);
            let (cx, cy) = (cx + dx * p, cy + dy * p);
            if cy - radius > h {
                continue;
            }
            let stops = vec![(0.0, c.fade(op)), (0.45, c.fade(op * 0.45)), (1.0, c.fade(0.0))];
            cv.fill_path(&shape, Paint::Radial(cx, cy, radius, stops));
        }
    }

    pub(super) fn peek(&mut self, cv: &mut Canvas) {
        let op = self.on(key("peek", 0), self.state == State::Peek, 250.0, Ease::Css);
        if op <= 0.003 {
            return;
        }
        let p = self.swing(1400.0);
        let r = Rect::centered(self.full_w() / 2.0, INSET + 3.5, lerp(46.0, 64.0, p), 3.0);
        let (a, b) = (self.t.accent, self.t.accent2);
        cv.shadow(&r, 3.0, &[shadow(0.0, 13.0, 0.0, a.fade(op))]);
        cv.fill(&r, 3.0, linear(r, 90.0, a.fade(op), b.fade(op)));
    }

    pub(super) fn strip(&mut self, cv: &mut Canvas) {
        let on = self.state == State::Progress;
        let op = self.on(key("strip", 0), on, 250.0, Ease::Css);
        if op <= 0.003 {
            return;
        }
        self.soon(16.0);
        let delay = self.m.settings.reveal_delay as f64;
        let p = if delay <= 0.0 { 1.0 } else { ((self.now - self.strip_at) / delay).min(1.0) as f32 };
        let w = 300.0 * Ease::Strip.at(p);
        // Bas arrondi comme le verre : la moitié haute du rectangle est hors de l'écran.
        let r = Rect::new(self.full_w() / 2.0 - 150.0, INSET - STRIP_H, w, 2.0 * STRIP_H);
        // background-size: 300% ; de 0 à 300 %, le motif glisse de deux fois sa largeur vers la gauche, en boucle.
        let shift = (self.now / 1400.0).fract() as f32 * 2.0 * w;
        let band = Rect::new(r.x - shift, r.y, w * 3.0, r.h);
        let (a, b, c) = (self.t.accent.fade(op), self.t.accent2.fade(op), PINK.fade(op));
        cv.fill(&r, STRIP_H, Paint::Linear(band, 90.0, vec![(0.0, a), (0.333, b), (0.667, c), (1.0, a)]));
    }

    /// Cloche qui sonne (`@keyframes ring`, `ms` par tour) ; `turns` = nombre de tours depuis la dernière alerte.
    pub(super) fn bell(&mut self, cv: &mut Canvas, r: &Rect, turns: f64, ms: f64, c: Color) {
        const K: [(f32, f32); 6] = [(0.0, 0.0), (0.15, 16.0), (0.30, -14.0), (0.45, 9.0), (0.60, -5.0), (1.0, 0.0)];
        let laps = ((self.now - self.mark(key("alert", 0))) / ms).max(0.0);
        let mut deg = 0.0;
        if laps < turns && !self.m.settings.reduce {
            self.soon(if turns.is_finite() { 16.0 } else { 33.0 });
            let p = laps.fract() as f32;
            let i = K.iter().rposition(|s| s.0 <= p).unwrap_or(0).min(4);
            deg = lerp(K[i].1, K[i + 1].1, Ease::InOut.at((p - K[i].0) / (K[i + 1].0 - K[i].0)));
        }
        cv.save();
        cv.rotate_at(deg, r.cx(), r.y + r.h * 0.1);
        cv.icon("bell", r, c, 2.0, false);
        cv.restore();
    }

    // -------------------------------------------------------------- barre

    /// Apparition d'un élément (`rise`), décalée de `delay` ms.
    fn rise(&mut self, cv: &mut Canvas, r: &Rect, delay: f64) -> bool {
        let p = Ease::Smooth.at(self.anim(self.entered, delay, 600.0));
        self.fx(cv, r, p, lerp(0.96, 1.0, p), 0.0, lerp(-10.0, 0.0, p))
    }

    pub(super) fn bar(&mut self, cv: &mut Canvas) {
        let on = self.state.open();
        let op = self.on(key("bar", 0), on, 250.0, Ease::Smooth);
        if op <= 0.003 {
            return;
        }
        let keep = self.hits.len();
        let b = Rect::new(PAD, INSET, self.m.settings.width, BAR_H);
        let g = self.fx(cv, &b, op, 1.0, 0.0, 0.0);
        let cy = b.cy();

        // Orbe et horloge
        let time = fmt_time(self.wall);
        // Avec de la musique, le lecteur prend la place de la ligne sous l'heure.
        let music = self.music.track.is_some();
        let (sub, hot) = if music { (String::new(), false) } else { self.subtitle() };
        let max = if self.full_w() <= 640.0 { 130.0 } else { 190.0 };
        let mut clock_w = cv.width(&time, &CLOCK).max(cv.width(&sub, &SUB).min(max));
        // Mode en cours : pilule à droite de l'heure, ou dessous avec le mini-lecteur.
        let pill_w = self.pill_w(cv, if music { 62.0 } else { 92.0 });
        if pill_w > 0.0 {
            clock_w = clock_w.max(50.0);
        }
        let side = if pill_w > 0.0 && !music { pill_w + 10.0 } else { 0.0 };
        if music && pill_w > 0.0 {
            clock_w = clock_w.max(pill_w);
        }
        let left = Rect::new(b.x + 13.0, b.y, 40.0 + clock_w + side, BAR_H);
        let e = self.rise(cv, &left, 0.0);
        self.orb(cv, &self.orb_rect());
        let top = cy - if music && pill_w > 0.0 { 20.275 } else if music { 9.775 } else { 18.1 };
        cv.text(&time, &CLOCK, left.x + 40.0, top, 100.0, self.t.fg);
        if pill_w > 0.0 {
            let r = if music {
                Rect::new(left.x + 40.0, top + 20.55, pill_w, 20.0)
            } else {
                Rect::new(left.x + 40.0 + clock_w + 10.0, cy - 12.0, pill_w, 24.0)
            };
            self.mode_pill(cv, &r, if music { 62.0 } else { 92.0 });
        }
        if !music {
            cv.text(&sub, &SUB, left.x + 40.0, top + 19.55, max, if hot { self.t.fg } else { self.t.fg2 });
        }
        self.fx_end(cv, e);

        let pin = Rect::new(b.right() - 42.0, cy - 16.0, 32.0, 32.0);
        let nav = Rect::new(pin.x - 130.0, cy - 19.0, 120.0, 38.0);
        let mut ask_x = left.right() + 10.0;
        if music {
            // Le champ « Demander » garde au moins 96 px.
            let np = Rect::new(ask_x, cy - 20.0, music::NP_W.min(nav.x - 10.0 - ask_x - 106.0), 40.0);
            let e = self.rise(cv, &np, 40.0);
            self.now_playing(cv, &np);
            self.fx_end(cv, e);
            ask_x = np.right() + 10.0;
        }
        let ask = Rect::new(ask_x, cy - 18.0, nav.x - 10.0 - ask_x, 36.0);
        if self.m.alerts.is_empty() {
            let e = self.rise(cv, &ask, 60.0);
            self.ask(cv, &ask);
            self.fx_end(cv, e);
        } else {
            self.alert(cv, &Rect::new(ask.x, cy - 19.0, ask.w, 38.0));
        }
        let e = self.rise(cv, &nav, 120.0);
        self.nav(cv, &nav);
        self.fx_end(cv, e);

        let e = self.rise(cv, &pin, 170.0);
        let h = self.hover(&Act::Pin);
        let turn = self.tr(key("pin", 0), if self.pinned { 45.0 } else { 0.0 }, 450.0, Ease::Spring);
        let lit = self.on(key("pin-c", 0), self.pinned, 200.0, Ease::Css);
        let c = self.t.ink().mix(lit, self.t.fg.mix(h, self.t.fg2));
        self.icon_button_in(cv, Act::Pin, &pin, "pin", turn, c, h);
        self.fx_end(cv, e);

        self.fx_end(cv, g);
        if !on {
            self.hits.truncate(keep);
        }
    }

    /// Ligne sous l'heure : rappels en attente, minuteur, prochain rappel, sinon la date.
    fn subtitle(&self) -> (String, bool) {
        let m = &self.m;
        match m.pending()[..] {
            [] => {}
            [i] => return (format!("⏰ {}", m.reminders[i].s("text")), true),
            ref p => return (format!("⏰ {} rappels en attente", p.len()), true),
        }
        match m.timer.state() {
            TimerState::Ringing => return ("⏱ Minuteur terminé".into(), true),
            TimerState::Running => return (format!("⏱ {}", m.timer.card(self.wall).0), false),
            TimerState::Paused => return (format!("⏱ {} · en pause", m.timer.card(self.wall).0), false),
            TimerState::Idle => {}
        }
        if let Some(r) = m.upcoming().first().map(|&i| &m.reminders[i]) {
            if r.i("due") - self.wall < DAY_MS {
                return (format!("⏰ {} · {}", fmt_time(r.i("due")), r.s("text")), false);
            }
        }
        let d = fmt_date(self.wall);
        let mut c = d.chars();
        (c.next().map_or(String::new(), |f| f.to_uppercase().chain(c).collect()), false)
    }

    pub(super) fn orb_rect(&self) -> Rect {
        Rect::new(PAD + 13.0, INSET + BAR_H / 2.0 - 15.0, 30.0, 30.0)
    }

    pub(super) fn orb(&mut self, cv: &mut Canvas, r: &Rect) {
        self.button(cv, Act::Orb, r);
        // .orb.thinking : plus vite pendant une réponse
        let fast = self.chat.busy();
        if self.state.open() && !self.m.settings.reduce {
            // Au repos, l'orbe tourne en 7 s : à 20 images par seconde, elle avance de moins d'un pixel par image.
            self.orb_next = self.now + if fast { 33.0 } else { 50.0 };
        }
        self.orb_body(cv, r, (6.0, 18.0, -3.0), if fast { (2200.0, 1400.0) } else { ORB_IDLE });
        let n = self.m.pending().len();
        if n > 0 {
            let (t, st) = (n.to_string(), text(9.5, 700).line(15.0));
            let w = (cv.width(&t, &st) + 8.0).max(15.0);
            let c = Rect::new(r.right() + 4.0 - w, r.y - 3.0, w, 15.0);
            cv.shadow(&c, 8.0, &[shadow(0.0, 0.0, 2.0, Color::rgba(0, 0, 0, 0.25)), shadow(0.0, 10.0, 0.0, RED)]);
            cv.fill(&c, 8.0, RED);
            cv.text_in(&t, &st, &c, Color::WHITE);
        }
    }

    /// `.orb-core` : forme qui ondule, dégradé qui tourne. `halo` = flou intérieur, flou et étendue du halo ;
    /// `periods` = durées de l'ondulation et du tour (ms), zéro = immobile.
    pub(super) fn orb_body(&mut self, cv: &mut Canvas, r: &Rect, halo: (f32, f32, f32), periods: (f64, f64)) {
        let alive = periods.0 > 0.0;
        let p = if alive { self.phase(periods.0) } else { 0.0 };
        let (i, q) = if p < 0.33 { (0, p / 0.33) } else if p < 0.66 { (1, (p - 0.33) / 0.33) } else { (2, (p - 0.66) / 0.34) };
        let q = Ease::InOut.at(q);
        let k: [f32; 8] = std::array::from_fn(|n| lerp(K[i][n], K[(i + 1) % 3][n], q));
        let shape = blob_path(r, &k);
        let spin = if alive { self.phase(periods.1) * 360.0 } else { 0.0 };
        let (a, b) = (self.t.accent, self.t.accent2);
        let rad = r.w / 2.0;
        cv.shadow(&r.inset(0.4), rad, &[shadow(0.0, halo.1, halo.2, a)]);
        cv.clip_path(r, &shape);
        cv.save();
        cv.rotate_at(spin, r.cx(), r.cy());
        cv.conic(&r.inset(-r.w * 0.3), [a, b, PINK]);
        cv.restore();
        let shine = Rect::new(r.x + r.w * 0.18, r.y + r.h * 0.1, r.w * 0.52, r.h * 0.34);
        cv.fill_path(&ellipse(&shine), linear(shine, 180.0, Color::WHITE.fade(0.75), Color::WHITE.fade(0.0)));
        cv.shadow(r, rad, &[inset(0.0, halo.0, Color::WHITE.fade(0.55))]);
        cv.pop();
    }

    fn ask(&mut self, cv: &mut Canvas, r: &Rect) {
        let a = self.t.accent;
        // Commande vocale : lueur fixe pendant l'écoute (pas d'animation continue).
        let f = self.on(key("ask-f", 0), self.focus == Some(ASK) || self.voice.listening(), 300.0, Ease::Smooth);
        let v = cv.to_view(r);
        let h = self.on(key("ask-h", 0), v.contains(self.mouse.0, self.mouse.1), 250.0, Ease::Css);
        if f > 0.003 {
            cv.shadow(r, 18.0, &[shadow(0.0, 0.0, 4.0, a.fade(0.2 * f)), shadow(0.0, 24.0, -6.0, a.fade(f))]);
        }
        cv.fill(r, 18.0, self.t.field);
        if f < 0.997 {
            cv.shadow(&r.inset(1.0), 17.0, &[inset(1.0, 3.0, Color::rgba(0, 0, 0, 0.14 * (1.0 - f)))]);
        }
        cv.border(r, 18.0, 1.0, a.fade(0.65).mix(f, self.t.stroke_hi.mix(h, self.t.stroke)));
        cv.icon("sparkles", &Rect::new(r.x + 13.0, r.y, 16.0, r.h), self.t.ink(), 2.0, false);

        let mut right = r.right() - 9.0;
        if self.full_w() > 640.0 && self.music.track.is_none() {
            let st = text(11.0, 400).line(14.6);
            let w = cv.width("↵", &st) + 14.0;
            let k = Rect::new(right - w, r.cy() - 9.3, w, 18.6);
            cv.fill(&k, 6.0, self.t.glass_b);
            cv.border(&k, 6.0, 1.0, self.t.stroke);
            cv.text_in("↵", &st, &k, self.t.fg3);
            right = k.x - 8.0;
        }
        let mic = Rect::new(right - 26.0, r.cy() - 13.0, 26.0, 26.0);
        let x = r.x + 39.0;
        self.input(cv, ASK, &Rect::new(x, r.y + 1.0, mic.x - 10.0 - x, r.h - 2.0), &text(13.5, 400).line(20.0));
        self.mic_button(cv, ASK, &mic, 15.0);
    }

    /// Rappel ou minuteur qui vient de sonner, à la place du champ « Demander ».
    fn alert(&mut self, cv: &mut Canvas, r: &Rect) {
        let Some(a) = self.m.alerts.last().cloned() else { return };
        let p = self.anim(self.mark(key("alert", 0)), 0.0, 550.0);
        let g = self.fx(cv, r, Ease::Smooth.at(p), lerp(0.9, 1.0, Ease::Spring.at(p)), 0.0, 0.0);
        let (c, c2) = (self.t.accent, self.t.accent2);
        let glow = self.swing(900.0);
        cv.shadow(r, 19.0, &[shadow(0.0, 26.0, -2.0, c.fade(0.8 * glow))]);
        cv.fill(r, 19.0, linear(*r, 90.0, c.fade(0.42), c2.fade(0.26)));
        cv.border(r, 19.0, 1.0, c.fade(0.7));
        self.bell(cv, &Rect::new(r.x + 13.0, r.cy() - 8.5, 17.0, 17.0), f64::INFINITY, 1100.0, Color::WHITE);
        let st = text(12.0, 600);
        let labels = if a.id == "timer" { ["OK", "+1 min"] } else { ["Fait", "+10 min"] };
        let mut x = r.right() - 6.0;
        for (t, act) in labels.into_iter().zip([Act::AlertDone, Act::AlertSnooze]) {
            let w = cv.width(t, &st) + 22.0;
            let b = Rect::new(x - w, r.cy() - 14.0, w, 28.0);
            let (h, p) = (self.hover(&act), self.press(&act));
            self.button(cv, act, &b);
            cv.save();
            cv.scale_at(p, p, b.cx(), b.cy());
            cv.fill(&b, 14.0, Color::WHITE.fade(lerp(0.18, 0.3, h)));
            cv.text_in(t, &st, &b, Color::WHITE);
            cv.restore();
            x = b.x - 8.0;
        }
        cv.text(&a.text, &text(13.0, 600), r.x + 38.0, r.cy() - 9.4, x - r.x - 38.0, Color::WHITE);
        self.fx_end(cv, g);
    }

    fn nav(&mut self, cv: &mut Canvas, r: &Rect) {
        cv.fill(r, 14.0, self.t.field);
        cv.border(r, 14.0, 1.0, self.t.stroke);
        // Les écrans ouverts depuis Aujourd'hui gardent son bouton allumé.
        let home = match self.tab {
            Tab::Reminders | Tab::Todo | Tab::Music | Tab::Timer | Tab::Shelf => Tab::Today,
            t => t,
        };
        let items = [(Tab::Today, "sun"), (Tab::Notes, "note"), (Tab::Settings, "sliders")];
        let at = items.iter().position(|i| i.0 == home);
        let op = self.on(key("ind-op", 0), self.state == State::Panel && at.is_some(), 300.0, Ease::Css);
        let last = self.trs.get(&key("ind", 0)).map_or(0.0, |t| t.to);
        let x = self.tr(key("ind", 0), at.map_or(last, |i| i as f32 * 38.0), 550.0, Ease::Spring);
        if op > 0.003 {
            let i = Rect::new(r.x + 4.0 + x, r.y + 4.0, 36.0, 30.0);
            let p = self.anim(self.mark(key("stretch", 0)), 0.0, 500.0);
            let k = if p < 0.35 { Ease::Smooth.at(p / 0.35) } else { 1.0 - Ease::Smooth.at((p - 0.35) / 0.65) };
            cv.save();
            cv.scale_at(lerp(1.0, 1.4, k), lerp(1.0, 0.82, k), i.cx(), i.cy());
            let g = self.fx(cv, &i, op, 1.0, 0.0, 0.0);
            let w = Color::WHITE;
            cv.shadow(&i, 11.0, &[shadow(3.0, 12.0, -3.0, self.t.accent.fade(0.7))]);
            let (a, b) = if self.t.dark { (w.fade(0.22), w.fade(0.07)) } else { (w, w.fade(0.7)) };
            cv.fill(&i, 11.0, linear(i, 180.0, a, b));
            cv.border(&i, 11.0, 1.0, self.t.stroke_hi);
            cv.shadow(&i.inset(1.0), 10.0, &[inset(1.0, 0.0, w.fade(0.35))]);
            self.fx_end(cv, g);
            cv.restore();
        }
        for (n, (tab, icon)) in items.into_iter().enumerate() {
            let b = Rect::new(r.x + 4.0 + n as f32 * 38.0, r.y + 4.0, 36.0, 30.0);
            let act = Act::Nav(tab);
            let (h, p) = (self.hover(&act), self.press(&act));
            let lit = self.on(key("nav", tab), home == tab, 200.0, Ease::Css);
            self.button(cv, act, &b);
            cv.save();
            cv.scale_at(p, p, b.cx(), b.cy());
            cv.fill(&b, 11.0, self.t.hover.fade(h * (1.0 - lit)));
            cv.icon(icon, &Rect::centered(b.cx(), b.cy(), 17.0, 17.0), self.t.fg.mix(h.max(lit), self.t.fg2), 2.0, false);
            if tab == Tab::Today && self.m.alert_count() > 0 {
                let d = Rect::new(b.right() - 14.0, b.y + 5.0, 7.0, 7.0);
                cv.shadow(&d, 3.5, &[shadow(0.0, 8.0, 0.0, RED)]);
                cv.fill(&d, 3.5, RED);
            }
            cv.restore();
        }
    }
}
