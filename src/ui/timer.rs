//! Écran Minuteur : compte à rebours ou chronomètre.

use super::*;
use crate::clock::{fmt_time, DAY_MS};
use crate::model::fmt_duration;
use crate::when::parse_duration;

const PRESETS: [i64; 9] = [1, 3, 5, 10, 15, 25, 30, 45, 60]; // minutes
const BODY: Style = text(13.0, 400);

fn preset_label(m: i64) -> String {
    if m < 60 { format!("{m} min") } else { format!("{} h", m / 60) }
}

impl Ui {
    pub(super) fn timer(&mut self, cv: &mut Canvas, a: &Rect) {
        let (now, state, down) = (self.wall, self.m.timer.state(), self.m.timer.down);
        let (total, left) = (self.m.timer.duration, self.m.timer.remaining(now));
        let (sub, summary) = match state {
            TimerState::Ringing => ("Temps écoulé".to_string(), "Terminé".to_string()),
            TimerState::Running if down => {
                (format!("Fin à {}", fmt_time(now + left)), format!("Compte à rebours de {}", fmt_duration(total)))
            }
            TimerState::Running => ("En cours".into(), "Chronomètre en cours".into()),
            TimerState::Paused => ("En pause".into(), "En pause".into()),
            TimerState::Idle if down => (fmt_duration(total), "Temps limité : choisis une durée".into()),
            TimerState::Idle => ("Prêt".into(), "Illimité : tourne jusqu’à l’arrêt".into()),
        };
        let y = self.view_head(cv, a, "Minuteur", &summary, true);
        let modes = vec![("Temps limité", Act::TimerMode(true)), ("Illimité", Act::TimerMode(false))];
        self.seg(cv, &Rect::new(a.right() - 230.0, a.y + 6.6, 230.0, 35.6), !self.m.timer.down as usize, modes);

        // Réglage de la durée : durées toutes faites, sur autant de lignes qu'il faut, puis saisie libre.
        let setup = down && state == TimerState::Idle;
        let mut rows: Vec<(f32, Vec<i64>)> = Vec::new();
        for m in PRESETS {
            let w = cv.width(&preset_label(m), &text(12.0, 400)) + 21.6;
            match rows.last_mut() {
                Some(row) if row.0 + 6.0 + w <= a.w.min(470.0) => {
                    row.0 += 6.0 + w;
                    row.1.push(m);
                }
                _ => rows.push((w, vec![m])),
            }
        }
        let setup_h = rows.len() as f32 * 32.0 - 6.0 + 9.0 + 30.0;

        let bottom = a.bottom() - 24.0; // la ligne de l'option occupe le bas
        let size = (self.m.settings.panel_h - 290.0).clamp(110.0, 210.0);
        let h = size + 12.0 + 56.0 + if setup { 12.0 + setup_h } else { 0.0 };
        let mut top = (y + bottom - 6.0 - h) / 2.0;
        self.dial(cv, &Rect::new(a.cx() - size / 2.0, top, size, size), &sub);
        top += size + 12.0;
        self.timer_controls(cv, a.cx(), top, state, down);
        top += 68.0;
        if setup {
            for (w, row) in rows {
                let mut x = a.cx() - w / 2.0;
                for m in row {
                    x += self.chip(cv, Act::Preset(m), &preset_label(m), x, top, m * 60_000 == total) + 6.0;
                }
                top += 32.0;
            }
            top += 3.0;
            let w = a.w.min(300.0);
            let bw = cv.width("Lancer", &BODY) + 23.6;
            let f = Rect::new(a.cx() - w / 2.0, top, w - 6.0 - bw, 30.0);
            self.field_box(cv, &f, DUR, self.focus == Some(DUR));
            self.input(cv, DUR, &Rect::new(f.x + 11.8, f.y, f.w - 23.6, f.h), &text(12.5, 400));
            self.ghost(cv, Act::TimerGo, "Lancer", &Rect::new(f.right() + 6.0, top, bw, 30.0));
        }

        // Temps dans le mini-dock : toute la ligne est cliquable.
        let (label, st) = ("Afficher le temps en haut de l’écran quand le dock est rangé", text(12.5, 400));
        let line = Rect::new(a.x, bottom, a.w, 24.0);
        let hover = self.hover(&Act::PillOption);
        self.button(cv, Act::PillOption, &line);
        let w = cv.width(label, &st);
        let x = line.cx() - (w + 50.0) / 2.0;
        cv.text(label, &st, x, line.cy() - st.line / 2.0, w + 2.0, self.t.fg.mix(hover, self.t.fg2));
        self.toggle(cv, &Act::PillOption, &Rect::new(x + w + 10.0, line.y, 40.0, 24.0), self.m.settings.timer_pill);
    }

    /// Cadran : anneau (part restante, ou minute en cours du chronomètre), temps et sous-titre.
    fn dial(&mut self, cv: &mut Canvas, r: &Rect, sub: &str) {
        let (state, down) = (self.m.timer.state(), self.m.timer.down);
        let (clock, p) = self.m.timer.card(self.wall);
        let e = self.m.timer.elapsed(self.wall);
        if state == TimerState::Running {
            // Prochaine image utile : le bout de l'anneau a bougé d'un demi-pixel, ou le texte change.
            let lap = if down { self.m.timer.duration } else { 60_000 };
            let step = (lap as f64 / (r.w as f64 * std::f64::consts::PI) / 2.0).max(33.0);
            let digit = if down { self.m.timer.remaining(self.wall) % 1000 } else { 100 - e % 100 };
            self.soon(step.min(digit as f64 + 5.0));
        }
        let g = self.fx(cv, r, if state == TimerState::Paused { 0.7 } else { 1.0 }, 1.0, 0.0, 0.0);
        let (a, a2) = (self.t.accent, self.t.accent2);
        let ringing = state == TimerState::Ringing;
        if ringing {
            let glow = self.swing(900.0);
            cv.shadow(r, r.w / 2.0, &[shadow(0.0, 26.0, -2.0, a.fade(0.8 * glow))]);
        }
        let (ga, gb) = (self.t.glass_a, self.t.glass_b);
        let far = r.w / 2.0 * std::f32::consts::SQRT_2;
        cv.fill(r, r.w / 2.0, Paint::Radial(r.cx(), r.cy(), far, vec![(0.0, ga), (0.7, gb), (1.0, gb)]));
        let (radius, width) = (r.w / 2.0 - 3.4, 6.8);
        cv.ring(r.cx(), r.cy(), radius, width, 1.0, self.t.press);
        cv.sweep(r.cx(), r.cy(), radius, width, p, a2, a);

        let (big, half) = (r.w * 0.22, r.w * 0.11);
        let st = display(big, 600, big).spaced(-1.0).tabular();
        let small = display(half, 600, half).tabular();
        let tenth = if down { String::new() } else { format!(",{}", e / 100 % 10) };
        let (w, w2) = (cv.width(&clock, &st), cv.width(&tenth, &small));
        let top = r.cy() - (big + 23.4) / 2.0;
        let x = r.cx() - (w + w2) / 2.0;
        let c = self.t.fg.fade(if ringing { 1.0 - 0.65 * self.swing(550.0) } else { 1.0 });
        cv.text(&clock, &st, x, top, 400.0, c);
        if let (false, Some(l), Some(l2)) =
            (down, cv.layout(&clock, &st, 400.0, false), cv.layout(&tenth, &small, 400.0, false))
        {
            cv.draw(&l2, x + w, top + l.base - l2.base, self.t.fg3); // même ligne de base
        }
        cv.text_in(sub, &text(12.0, 600), &Rect::new(r.x, top + big + 6.0, r.w, 17.4), self.t.fg2);
        self.fx_end(cv, g);
    }

    /// Remise à zéro, départ ou pause, une minute de plus.
    fn timer_controls(&mut self, cv: &mut Canvas, cx: f32, y: f32, state: TimerState, down: bool) {
        let b = Rect::new(cx - 118.0, y + 12.0, 72.0, 32.0);
        if state == TimerState::Idle {
            cv.icon("reset", &Rect::centered(b.cx(), b.cy(), 18.0, 18.0), self.t.fg2.fade(0.3), 2.0, false);
        } else {
            self.icon_button(cv, Act::TimerReset, &b, "reset", 0.0);
            let w = cv.width("+1 min", &BODY) + 23.6;
            if down {
                self.ghost(cv, Act::TimerPlus, "+1 min", &Rect::centered(cx + 82.0, y + 28.0, w, 30.0));
            }
        }

        let b = Rect::new(cx - 28.0, y, 56.0, 56.0);
        let act = Act::TimerToggle;
        let held = self.pressed.as_ref() == Some(&act) && self.is_hover(&act);
        let grow = if held { 0.95 } else if self.is_hover(&act) { 1.06 } else { 1.0 };
        let k = self.tr(key("play", 0), grow, 350.0, Ease::Spring);
        let h = self.hover(&act);
        self.button(cv, act, &b);
        let run = state == TimerState::Running;
        let show = self.on(key("play-op", 0), run, 200.0, Ease::Css);
        let size = self.on(key("play-k", 0), run, 400.0, Ease::Spring);
        let a = self.t.accent;
        cv.save();
        cv.scale_at(k, k, b.cx(), b.cy());
        cv.shadow(&b, 28.0, &[shadow(10.0, 26.0, -8.0, a)]);
        cv.fill(&b, 28.0, bright(a, lerp(1.0, 1.08, h)));
        cv.shadow(&b, 28.0, &[inset(1.0, 0.0, Color::WHITE.fade(0.4))]);
        for (icon, op, on) in [("play", 1.0 - show, 1.0 - size), ("pause", show, size)] {
            if op > 0.003 {
                let s = 22.0 * lerp(0.4, 1.0, on);
                cv.icon(icon, &Rect::centered(b.cx(), b.cy(), s, s), Color::WHITE.fade(op), 2.0, false);
            }
        }
        cv.restore();
    }

    pub(super) fn submit_duration(&mut self) {
        match parse_duration(&self.fields[DUR].text()) {
            0 => self.say("Durée non comprise : ex. 7, 1:30, 1h20"),
            ms if ms > DAY_MS => self.say("24 h au maximum"),
            ms => {
                self.fields[DUR].clear();
                self.set_focus(None);
                self.m.timer_countdown(ms.max(1000));
            }
        }
    }
}
