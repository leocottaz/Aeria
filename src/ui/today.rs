//! Vue Aujourd'hui : rappels, tâches et minuteur.

use super::*;
use crate::clock::{end_of_day, fmt_date, fmt_in, fmt_time, fmt_when, local};

const MAX_ROWS: usize = 4;
const HEAD: Style = text(11.0, 700).spaced(0.6);
const NAME: Style = text(13.0, 550);
const SMALL: Style = text(11.5, 400);
const SMALL_IN: Style = text(11.5, 600);
const EMPTY: Style = text(12.5, 400);
/// hauteur d'une ligne de rappel (deux textes) et d'une ligne de tâche
const REM_H: f32 = 43.5;
const TODO_H: f32 = 42.0;

impl Ui {
    pub(super) fn today(&mut self, cv: &mut Canvas, a: &Rect) {
        let hello = match local(self.wall).hour {
            0..=4 => "Bonne nuit",
            5..=11 => "Bonjour",
            12..=17 => "Bon après-midi",
            _ => "Bonsoir",
        };
        let sub = format!("{hello} · {}", fmt_date(self.wall));
        let y = self.view_head(cv, a, "Aujourd'hui", &sub, false);
        self.scroller(cv, a, y, |ui, cv, r| {
            // grid-template-columns: 1.4fr 1fr ; gap: 10px (une seule colonne sous 600 px)
            let two = ui.full_w() > 600.0;
            let w = if two { (r.w - 10.0) * 1.4 / 2.4 } else { r.w };
            let h1 = ui.reminders_card(cv, r.x, r.y, w);
            let h2 = ui.todos_card(cv, r.x, r.y + h1 + 10.0, w);
            let left = h1 + 10.0 + h2;
            // Minuteur et étagère : à droite, ou en dessous.
            let (x, y, w) = if two { (r.x + w + 10.0, r.y, r.w - 10.0 - w) } else { (r.x, r.y + left + 10.0, w) };
            let mut h = ui.timer_card(cv, x, y, w);
            if crate::shelf::ON {
                h += 10.0 + ui.shelf_card(cv, x, y + h + 10.0, w);
            }
            if let Some(f) = ui.friends_card(cv, x, y + h + 10.0, w) {
                h += 10.0 + f;
            }
            if two { left.max(h) } else { left + 10.0 + h }
        });
    }

    /// Cadre d'une carte : fond, titre, compteur.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn card(&mut self, cv: &mut Canvas, tab: Tab, r: &Rect, icon: &'static str, title: &str, count: usize, lit: bool) {
        let act = Act::Card(tab);
        let h = self.hover(&act);
        self.hit(cv, act, r, Cursor::Hand);
        let a = self.t.accent;
        let (fill, border) = if lit {
            (Some(linear(*r, 90.0, a.fade(0.2), self.t.glass_b)), a.fade(0.6))
        } else {
            (None, self.t.stroke_hi.mix(h, self.t.stroke))
        };
        self.glass(cv, r, 16.0, key("card", tab), fill, Some(border));
        let open = Act::Open(tab);
        let h = self.hover(&open);
        let c = self.t.fg.mix(h, self.t.fg3);
        let (x, cy) = (r.x + 13.0, r.y + 23.0);
        cv.icon(icon, &Rect::new(x, cy - 7.0, 14.0, 14.0), c, 2.0, false);
        let w = cv.text(&title.to_uppercase(), &HEAD, x + 21.0, cy - 8.0, 300.0, c);
        let chev = Rect::new(x + 28.0 + w, cy - 6.0, 12.0, 12.0);
        cv.save();
        cv.rotate_at(-90.0, chev.cx(), chev.cy());
        cv.icon("chevron", &chev, c, 2.0, false);
        cv.restore();
        self.button(cv, open, &Rect::new(x, r.y + 11.0, w + 44.0, 24.0));
        if count > 0 {
            let (t, st) = (count.to_string(), text(11.0, 700).line(20.0));
            let w = (cv.width(&t, &st) + 12.0).max(20.0);
            let b = Rect::new(r.right() - 13.0 - w, cy - 10.0, w, 20.0);
            cv.fill(&b, 10.0, self.t.field);
            cv.text_in(&t, &st, &b, self.t.fg2);
        }
    }

    pub(super) fn more(&mut self, cv: &mut Canvas, tab: Tab, n: usize, x: f32, y: f32) {
        let t = format!("+ {n} autre{}", if n > 1 { "s" } else { "" });
        let act = Act::Open(tab);
        let h = self.hover(&act);
        let w = cv.text(&t, &SMALL_IN, x + 2.0, y + 3.7, 200.0, self.t.fg.mix(h, self.t.fg3));
        self.button(cv, act, &Rect::new(x, y, w + 4.0, 24.0));
    }

    /// Accent lisible sur fond clair (`filter: brightness(.8)`).
    pub(super) fn lead_color(&self) -> Color {
        if self.t.dark { self.t.accent } else { bright(self.t.accent, 0.8) }
    }

    /// Rappels : ceux qui ont sonné d'abord, puis ceux du jour (à défaut, le prochain). Renvoie la hauteur.
    fn reminders_card(&mut self, cv: &mut Canvas, x: f32, y: f32, w: f32) -> f32 {
        let pending = self.m.pending();
        let (next, n_today) = self.m.today(self.wall);
        let rows: Vec<(String, String, i64, bool)> = pending
            .iter()
            .chain(&next)
            .map(|&i| &self.m.reminders[i])
            .map(|r| (r.s("id").into(), r.s("text").into(), r.i("due"), r.i("firedAt") > 0))
            .collect();
        let shown = rows.len().min(MAX_ROWS);
        let extra = rows.len() - shown;
        let more = if extra > 0 { 24.0 } else { 0.0 };
        let body = if shown == 0 { 34.1 } else { shown as f32 * (REM_H + 1.0) - 1.0 + more };
        let h = 41.0 + body + 13.0;
        self.card(cv, Tab::Reminders, &Rect::new(x, y, w, h), "bell", "Rappels", pending.len() + n_today, false);
        let (ix, iw) = (x + 13.0, w - 26.0);
        let mut top = y + 41.0;
        if shown == 0 {
            cv.text("Rien de prévu aujourd’hui", &EMPTY, ix + 2.0, top + 8.0, iw, self.t.fg3);
        }
        let midnight = end_of_day(self.wall);
        for (n, (id, name, due, fired)) in rows.into_iter().take(MAX_ROWS).enumerate() {
            if n > 0 {
                cv.rule(ix, top, iw, self.t.stroke);
                top += 1.0;
            }
            let cy = top + REM_H / 2.0;
            self.hit(cv, Act::Row(id.clone()), &Rect::new(ix, top, iw, REM_H), Cursor::Arrow);
            let ico = Rect::new(ix + 2.0, cy - 14.0, 28.0, 28.0);
            let (bg, fg, icon) = if fired { (self.t.accent, Color::WHITE, "bell") } else { (self.t.field, self.t.fg2, "clock") };
            cv.fill(&ico, 14.0, bg);
            cv.icon(icon, &Rect::centered(ico.cx(), ico.cy(), 14.0, 14.0), fg, 2.0, false);

            let ok = Rect::new(ix + iw - 30.0, cy - 14.0, 28.0, 28.0);
            let act = Act::RemDone(id.clone());
            let hv = self.hover(&act);
            let c = Color::hex(0x3ddc84).mix(hv, self.t.fg2);
            self.icon_button_in(cv, act, &ok, "check", 0.0, c, hv);
            let mut right = ok.x;
            if fired {
                let act = Act::RemSnooze(id);
                let tw = cv.width("+10 min", &SMALL_IN) + 18.0;
                let b = Rect::new(right - 2.0 - tw, cy - 14.0, tw, 28.0);
                let hv = self.hover(&act);
                self.button(cv, act, &b);
                cv.fill(&b, 10.0, self.t.hover.fade(hv));
                cv.text_in("+10 min", &SMALL_IN, &b, self.t.fg.mix(hv, self.t.fg2));
                right = b.x;
            }
            let bx = ico.right() + 10.0;
            let bw = right - 10.0 - bx;
            cv.text(&name, &NAME, bx, top + 4.0, bw, self.t.fg);
            let lead = if fired { "C'est l'heure".to_string() } else { fmt_in(due - self.wall) };
            let when = if fired || due < midnight { fmt_time(due) } else { fmt_when(due, self.wall) };
            let lw = cv.text(&lead, &SMALL_IN, bx, top + 22.85, bw, self.lead_color());
            cv.text(&format!(" · {when}"), &SMALL, bx + lw, top + 22.85, bw - lw, self.t.fg2);
            top += REM_H;
        }
        if extra > 0 {
            self.more(cv, Tab::Reminders, extra, ix, top);
        }
        h
    }

    /// Tâches : les importantes d'abord, avec un champ pour en ajouter une. Renvoie la hauteur.
    fn todos_card(&mut self, cv: &mut Canvas, x: f32, y: f32, w: f32) -> f32 {
        let open = self.m.open_todos();
        let shown = open.len().min(MAX_ROWS);
        let extra = open.len() - shown;
        let body = if shown == 0 { 34.1 } else { shown as f32 * TODO_H + if extra > 0 { 24.0 } else { 0.0 } };
        let h = 41.0 + body + 40.0 + 13.0;
        self.card(cv, Tab::Todo, &Rect::new(x, y, w, h), "todo", "À faire", open.len(), false);
        let (ix, iw) = (x + 13.0, w - 26.0);
        let mut top = y + 41.0;
        if shown == 0 {
            cv.text("Tout est fait ✨", &EMPTY, ix + 2.0, top + 8.0, iw, self.t.fg3);
            top += 34.1;
        }
        for (n, &i) in open.iter().take(MAX_ROWS).enumerate() {
            let t = &self.m.todos[i];
            let (id, name, star) = (t.s("id").to_string(), t.s("text").to_string(), t.b("star"));
            let since = self.leaving.iter().find(|l| l.0 == id && l.2 == Out::Check).map(|l| l.1);
            let mut cy = top + TODO_H / 2.0;
            if n > 0 {
                cv.rule(ix, top, iw, self.t.stroke);
                cy += 0.5;
            }
            self.hit(cv, Act::Row(id.clone()), &Rect::new(ix, top, iw, TODO_H), Cursor::Arrow);
            self.check(cv, &id, &Rect::new(ix + 2.0, cy - 10.0, 20.0, 20.0), false, since);
            let dim = self.on(key("todo-dim", &id), since.is_some(), 300.0, Ease::Css);
            let bx = ix + 32.0;
            let right = ix + iw - if star { 26.0 } else { 2.0 };
            cv.text(&name, &NAME.strike(since.is_some()), bx, cy - 9.4, right - bx, self.t.fg3.mix(dim, self.t.fg));
            if star {
                cv.icon("star", &Rect::new(ix + iw - 16.0, cy - 7.0, 14.0, 14.0), Color::hex(0xffb547), 2.0, true);
            }
            top += TODO_H;
        }
        if extra > 0 {
            self.more(cv, Tab::Todo, extra, ix, top);
            top += 24.0;
        }
        let f = Rect::new(ix, top + 6.0, iw, 34.0);
        cv.fill(&f, 11.0, self.t.field);
        cv.icon("plus", &Rect::new(f.x + 10.0, f.y, 14.0, f.h), self.t.ink(), 2.0, false);
        self.input(cv, ADD, &Rect::new(f.x + 32.0, f.y, f.w - 42.0, f.h), &text(13.0, 400));
        h
    }

    fn timer_card(&mut self, cv: &mut Canvas, x: f32, y: f32, w: f32) -> f32 {
        let h = 41.0 + 50.7 + 16.0 + 13.0;
        let state = self.m.timer.state();
        self.card(cv, Tab::Timer, &Rect::new(x, y, w, h), "timer", "Minuteur", 0, state == TimerState::Ringing);
        let (clock, p) = self.m.timer.card(self.wall);
        if state == TimerState::Running {
            // Prochain changement de seconde.
            let t = &self.m.timer;
            let left = if t.down { t.remaining(self.wall) % 1000 } else { 1000 - t.elapsed(self.wall) % 1000 };
            self.soon(left as f64 + 5.0);
        }
        let (ix, right, top) = (x + 13.0, x + w - 13.0, y + 41.0);
        cv.text(&clock, &display(30.0, 650, 30.0).spaced(-0.5).tabular(), ix, top, 200.0, self.t.fg);
        let label = match state {
            TimerState::Idle => "Prêt",
            TimerState::Running => "En cours",
            TimerState::Paused => "En pause",
            TimerState::Ringing => "Temps écoulé",
        };
        cv.text(label, &SMALL, ix, top + 34.0, 200.0, self.t.fg2);

        let b = Rect::new(right - 40.0, top + 5.35, 40.0, 40.0);
        let act = if state == TimerState::Ringing { Act::TimerOk } else { Act::TimerToggle };
        let grow = if self.is_hover(&act) { 1.08 } else { 1.0 };
        let k = self.tr(key("round", 0), grow, 300.0, Ease::Spring) * self.press(&act);
        self.button(cv, act, &b);
        cv.save();
        cv.scale_at(k, k, b.cx(), b.cy());
        cv.shadow(&b, 20.0, &[shadow(6.0, 16.0, -6.0, self.t.accent)]);
        cv.fill(&b, 20.0, self.t.accent);
        if state == TimerState::Ringing {
            cv.text_in("OK", &text(12.0, 700), &b, Color::WHITE);
        } else {
            let icon = if state == TimerState::Running { "pause" } else { "play" };
            cv.icon(icon, &Rect::centered(b.cx(), b.cy(), 16.0, 16.0), Color::WHITE, 2.0, false);
        }
        cv.restore();
        if state == TimerState::Paused {
            self.icon_button(cv, Act::TimerReset, &Rect::new(b.x - 40.0, b.cy() - 16.0, 32.0, 32.0), "reset", 0.0);
        }
        let bar = Rect::new(ix, top + 62.7, right - ix, 4.0);
        cv.fill(&bar, 2.0, self.t.press);
        // Avance à la seconde ; un pas invisible (moins de 2 px) n'est pas animé, sinon la carte serait sans cesse
        // redessinée pour rien.
        let steps = (self.m.timer.duration as f32 / 1000.0).max(60.0);
        let (p, k) = ((p * steps).round() / steps, key("timer-bar", 0));
        let far = self.trs.get(&k).is_some_and(|t| (t.to - p).abs() * bar.w > 2.0);
        let p = self.tr(k, p, if far { 1000.0 } else { 0.0 }, Ease::Linear);
        if p > 0.0 {
            cv.fill(&Rect::new(bar.x, bar.y, bar.w * p, 4.0), 2.0, self.t.accent);
        }
        h
    }
}
