//! Écran Rappels : saisie en français courant, date choisie
//! à la main, liste. Les menus (calendrier, répétition) remplacent ceux que fournissait le navigateur.

use super::*;
use crate::clock::{civil, day_number, fmt_in, fmt_month, fmt_when, from_local, local, month_days};
use crate::when::parse_when;

/// valeur enregistrée, choix du menu, texte de la liste
const REPEATS: [(&str, &str, &str); 4] = [
    ("none", "Une fois", ""),
    ("daily", "Chaque jour", "chaque jour"),
    ("weekdays", "Jours ouvrés", "jours ouvrés"),
    ("weekly", "Chaque semaine", "chaque semaine"),
];
const CHIPS: [&str; 5] = ["5 min", "15 min", "1 h", "Ce soir 18:00", "Demain 9:00"];
const SECTION: Style = text(11.0, 700).spaced(0.6);
const NAME: Style = text(13.5, 550);
const META: Style = text(11.5, 400);
const META_IN: Style = text(11.5, 600);
const BODY: Style = text(13.0, 400);
const ROW_H: f32 = 55.85;
/// taille d'un jour du calendrier
const DAY: (f32, f32) = (30.0, 26.0);

impl Ui {
    pub(super) fn reminders(&mut self, cv: &mut Canvas, a: &Rect) {
        let (pending, upcoming, done) = (self.m.pending(), self.m.upcoming(), self.m.finished());
        let sub = match (pending.len(), upcoming.len()) {
            (0, 0) => "Rien de prévu".to_string(),
            (0, n) => format!("{n} rappel{} à venir", if n > 1 { "s" } else { "" }),
            (p, n) => format!("{p} en attente · {n} à venir"),
        };
        let y = self.view_head(cv, a, "Rappels", &sub, true);
        self.rem_composer(cv, &Rect::new(a.x, y, a.w, 136.05));
        self.scroller(cv, a, y + 144.05, |ui, cv, r| {
            if pending.is_empty() && upcoming.is_empty() && done.is_empty() {
                let body = "Écris ce dont tu veux te souvenir, ou demande à Aeria : « rappelle-moi de… ».";
                ui.empty(cv, r, r.y - 6.0, "bell", "Aucun rappel", body);
                return 180.0;
            }
            let mut top = r.y;
            for (title, rows) in [("MAINTENANT", pending), ("À VENIR", upcoming), ("TERMINÉS", done)] {
                if rows.is_empty() {
                    continue;
                }
                if top > r.y {
                    top -= 7.0; // marges CSS fusionnées
                }
                cv.text(title, &SECTION, r.x + 2.0, top + 10.0, 300.0, ui.t.fg3);
                if title == "TERMINÉS" {
                    let st = text(11.0, 600);
                    let w = cv.width("Tout effacer", &st);
                    let b = Rect::new(r.right() - 2.0 - w, top + 10.0, w, 15.95);
                    let h = ui.hover(&Act::ClearRems);
                    ui.button(cv, Act::ClearRems, &b);
                    cv.text("Tout effacer", &st, b.x, b.y, w + 2.0, ui.t.fg.mix(h, ui.t.fg3));
                }
                top += 32.95;
                for i in rows {
                    top += ui.rem_row(cv, i, r.x, top, r.w);
                }
            }
            top - r.y
        });
    }

    // -------------------------------------------------------------- liste

    /// Un rappel. Renvoie la hauteur occupée, marge comprise.
    fn rem_row(&mut self, cv: &mut Canvas, i: usize, x: f32, y: f32, w: f32) -> f32 {
        let m = &self.m.reminders[i];
        let (id, name, due, created) = (m.s("id").to_string(), m.s("text").to_string(), m.i("due"), m.i("created"));
        let (done, fired, done_at) = (m.b("done"), m.i("firedAt") > 0, m.i("doneAt"));
        let repeat = REPEATS.iter().find(|r| r.0 == m.s("repeat")).map_or("", |r| r.2);
        let left = self.leaving.iter().find(|l| l.0 == id).map(|l| l.1);
        let leave = left.map_or(0.0, |at| Ease::Smooth.at(self.anim(at, 0.0, 340.0)));
        let slot = (ROW_H + 7.0) * (1.0 - leave);
        let r = Rect::new(x, y, w, ROW_H);
        if let Some(clip) = self.hit_clip {
            let v = cv.to_view(&r);
            if v.bottom() < clip.y - 40.0 || v.y > clip.bottom() + 40.0 {
                return slot;
            }
        }
        let pending = fired && !done;
        let editing = self.draft.editing.as_ref().is_some_and(|e| e.0 == id);
        let row = Act::Row(id.clone());
        let hover = self.is_hover(&row) || pending || editing;
        let hv = self.on(key("row", &id), hover, 250.0, Ease::Css);
        let slide = self.on(key("row-x", &id), hover, 350.0, Ease::Smooth);
        self.hit(cv, row, &r, Cursor::Arrow);

        let g = self.row_fx(cv, &id, &r, leave, if done { 0.55 } else { 1.0 });
        let a = self.t.accent;
        if pending {
            let glow = self.swing(1100.0);
            cv.shadow(&r, 14.0, &[shadow(0.0, 26.0, -2.0, a.fade(0.8 * glow))]);
        }
        let fill = pending.then(|| linear(r, 90.0, a.fade(0.22), self.t.glass_b));
        let edge = (pending || editing).then_some(a.fade(0.55));
        self.glass(cv, &r, 14.0, key("rem", &id), fill, edge);

        // Anneau : part du temps écoulée depuis la création du rappel.
        let (cx, cy) = (r.x + 28.8, r.cy());
        let total = (due - if created > 0 { created } else { self.wall }).max(1) as f32;
        let p = match (done, pending) {
            (true, _) => 0.0,
            (_, true) => 1.0,
            _ => (1.0 - (due - self.wall) as f32 / total).clamp(0.0, 1.0),
        };
        cv.ring(cx, cy, 15.6, 2.75, 1.0, self.t.press);
        cv.ring(cx, cy, 15.6, 2.75, p, a);
        let ico = Rect::centered(cx, cy, 15.0, 15.0);
        if pending {
            self.bell(cv, &ico, f64::INFINITY, 1300.0, self.t.fg);
        } else {
            cv.icon(if done { "check" } else { "clock" }, &ico, self.t.fg2, 2.0, false);
        }

        // Boutons : visibles au survol, mais toujours cliquables (un clic rapide ne doit pas tomber à côté).
        let dx = lerp(6.0, 0.0, slide);
        let mut right = r.right() - 9.8;
        let (green, red) = (Color::hex(0x3ddc84), Color::hex(0xff7b8a));
        let buttons: &[(&'static str, Color)] = match (done, pending) {
            (true, _) => &[("trash", red)],
            (_, true) => &[("check", green), ("pen", a)],
            _ => &[("trash", red), ("check", green), ("pen", a)],
        };
        for &(icon, tint) in buttons {
            let b = Rect::new(right - 30.0 + dx, cy - 15.0, 30.0, 30.0);
            let act = match icon {
                "trash" => Act::RemDel(id.clone()),
                "pen" => Act::RemEdit(id.clone()),
                _ => Act::RemDone(id.clone()),
            };
            let h = self.hover(&act);
            self.icon_button_in(cv, act, &b, icon, 0.0, tint.mix(h, self.t.fg2).fade(hv), h * hv);
            right -= 32.0;
        }
        if pending {
            let act = Act::RemSnooze(id.clone());
            let w = cv.width("+10 min", &META_IN) + 18.0;
            let b = Rect::new(right - w, cy - 15.0, w, 30.0);
            let (h, p) = (self.hover(&act), self.press(&act));
            self.button(cv, act, &b);
            cv.save();
            cv.scale_at(p, p, b.cx(), b.cy());
            cv.fill(&b, 10.0, self.t.hover.fade(h));
            cv.text_in("+10 min", &META_IN, &b, self.t.fg.mix(h, self.t.fg2));
            cv.restore();
            right = b.x - 2.0;
        }

        let (tx, tw) = (r.x + 57.8, right - 10.0 - r.x - 57.8);
        cv.text(&name, &NAME.strike(done), tx, r.y + 9.8, tw, self.t.fg);
        let (my, fg2) = (r.y + 29.4, self.t.fg2);
        if done {
            let at = if done_at > 0 { done_at } else { due };
            cv.text(&fmt_when(at, self.wall), &META, tx, my, tw, fg2);
        } else {
            let lead = if pending { "C'est l'heure".into() } else { fmt_in(due - self.wall) };
            let mut mx = tx + cv.text(&lead, &META_IN, tx, my, tw, self.lead_color()) + 5.0;
            let dot = if repeat.is_empty() || pending { "" } else { " ·" };
            mx += cv.text(&format!("· {}{dot}", fmt_when(due, self.wall)), &META, mx, my, tx + tw - mx, fg2) + 5.0;
            if !dot.is_empty() {
                cv.icon("repeat", &Rect::new(mx, my + 2.35, 12.0, 12.0), fg2, 2.0, false);
                cv.text(repeat, &META, mx + 17.0, my, tx + tw - mx - 17.0, fg2);
            }
        }
        self.fx_end(cv, g);
        slot
    }

    // -------------------------------------------------------------- saisie

    fn rem_composer(&mut self, cv: &mut Canvas, c: &Rect) {
        self.glass(cv, c, 16.0, key("rem-form", 0), None, None);
        let (x, w) = (c.x + 11.8, c.w - 23.6);
        let f = Rect::new(x, c.y + 11.8, w, 36.45);
        self.field_box(cv, &f, REM, self.focus == Some(REM));
        self.input(cv, REM, &Rect::new(f.x + 11.8, f.y, f.w - 23.6, f.h), &text(13.5, 400));

        let mut cx = x;
        for (i, label) in CHIPS.into_iter().enumerate() {
            cx += self.chip(cv, Act::Chip(i), label, cx, c.y + 57.25, self.draft.chip == Some(i)) + 6.0;
        }

        let y = c.y + 92.25;
        let when = Rect::new(x, y, 192.8, 32.0);
        self.when_field(cv, &when);

        let sel = Rect::new(when.right() + 8.0, y, 138.8, 32.0);
        self.field_box(cv, &sel, WHEN + 1, self.popup == Some(Popup::Repeat));
        self.button(cv, Act::Repeat, &sel);
        cv.text(REPEATS[self.draft.repeat].1, &BODY, sel.x + 15.6, sel.cy() - 9.4, 106.0, self.t.fg);
        cv.icon("chevron", &Rect::centered(sel.x + 128.9, sel.cy() + 0.3, 14.0, 14.0), self.t.fg, 3.0, false);
        if self.popup == Some(Popup::Repeat) {
            self.anchor = sel;
        }

        let st = text(13.0, 600);
        let editing = self.draft.editing.is_some();
        let (icon, label) = if editing { ("check", "Enregistrer") } else { ("plus", "Ajouter") };
        let bw = cv.width(label, &st) + 49.0;
        let b = Rect::new(c.right() - 11.8 - bw, y, bw, 32.0);
        self.primary(cv, Act::RemAdd, icon, label, &b, &st);
        let mut end = b.x;
        if editing {
            // Abandonner la modification (comme Échap).
            let x = Rect::new(b.x - 4.0 - 32.0, y, 32.0, 32.0);
            self.icon_button(cv, Act::RemCancel, &x, "x", 0.0);
            end = x.x;
        }

        if let Some(due) = self.draft.due {
            let t = format!("→ {} · {}", fmt_when(due, self.wall), fmt_in(due - self.wall));
            let dx = sel.right() + 8.0;
            cv.text(&t, &text(12.0, 600), dx, y + 7.3, end - 8.0 - dx, self.lead_color());
        }
    }

    /// `.primary` : bouton plein, avec une icône.
    pub(super) fn primary(&mut self, cv: &mut Canvas, act: Act, icon: &'static str, label: &str, r: &Rect, st: &Style) {
        let (h, p) = (self.hover(&act), self.press(&act));
        self.button(cv, act, r);
        cv.save();
        cv.scale_at(p, p, r.cx(), r.cy());
        let (a, k) = (self.t.accent, lerp(1.0, 1.08, h));
        cv.shadow(r, 10.0, &[shadow(6.0, 16.0, -7.0, a)]);
        cv.fill(r, 10.0, linear(*r, 180.0, bright(a.mix(0.88, Color::WHITE), k), bright(a, k)));
        cv.shadow(r, 10.0, &[inset(1.0, 0.0, Color::WHITE.fade(0.35))]);
        cv.icon(icon, &Rect::new(r.x + 14.0, r.cy() - 7.5, 15.0, 15.0), Color::WHITE, 2.0, false);
        cv.text(label, st, r.x + 35.0, r.cy() - st.line / 2.0, 200.0, Color::WHITE);
        cv.restore();
    }

    /// Champ date et heure : cinq parties cliquables et un bouton qui ouvre le calendrier.
    fn when_field(&mut self, cv: &mut Canvas, r: &Rect) {
        let focused = self.focus == Some(WHEN);
        let open = matches!(self.popup, Some(Popup::Calendar(..)));
        self.field_box(cv, r, WHEN, focused || open);
        self.hit(cv, Act::When(0), r, Cursor::Text);
        cv.icon("clock", &Rect::new(r.x + 10.0, r.cy() - 7.5, 15.0, 15.0), self.t.fg3, 2.0, false);
        let (st, fg) = (BODY.tabular(), self.t.fg);
        let mut x = r.x + 33.8;
        for (i, sep) in moment::AFTER.into_iter().enumerate() {
            let t = self.draft.when.text(i);
            let w = cv.width(&t, &st);
            self.hit(cv, Act::When(i), &Rect::new(x - 2.0, r.y, w + 4.0, r.h), Cursor::Text);
            let on = focused && self.draft.when.cur == i;
            if on {
                cv.fill(&Rect::new(x - 1.0, r.cy() - 9.0, w + 2.0, 18.0), 3.0, self.t.accent);
            }
            cv.text(&t, &st, x, r.cy() - 9.4, 60.0, if on { Color::WHITE } else { fg });
            x += w;
            x += if sep == " " { 5.5 } else { cv.text(sep, &st, x, r.cy() - 9.4, 20.0, fg) };
        }
        let b = Rect::new(r.x + 161.6, r.y + 5.0, 22.0, 22.0);
        let h = self.hover(&Act::Calendar);
        self.button(cv, Act::Calendar, &b);
        cv.fill(&b, 6.0, self.t.hover.fade(h));
        // Petit calendrier du navigateur : cadre, bandeau plein, deux anneaux.
        let i = Rect::new(b.cx() - 5.0, r.cy() - 4.8, 10.0, 9.8);
        cv.border(&i, 1.0, 1.0, fg);
        cv.fill(&Rect::new(i.x, i.y, i.w, 2.8), 0.0, fg);
        cv.fill(&Rect::new(i.x + 1.6, i.y - 1.2, 1.2, 1.6), 0.0, fg);
        cv.fill(&Rect::new(i.right() - 2.8, i.y - 1.2, 1.2, 1.6), 0.0, fg);
        if open {
            self.anchor = *r;
        }
    }

    /// Le texte a changé : date reconnue, sauf si une heure a été choisie à la main.
    pub(super) fn reminder_typed(&mut self) {
        self.draft.chip = None;
        if self.draft.manual {
            return;
        }
        if let Some((due, _)) = parse_when(&self.fields[REM].text(), self.wall) {
            self.draft.when.set(due);
            self.draft.due = Some(due);
        }
    }

    /// Le champ date et heure a changé.
    pub(super) fn when_typed(&mut self) {
        self.draft.due = self.draft.when.value();
        self.draft.manual = self.draft.due.is_some();
        self.draft.chip = None;
    }

    pub(super) fn when_key(&mut self, k: Key, shift: bool) {
        let w = &mut self.draft.when;
        match k {
            Key::Left => _ = w.shift(false),
            Key::Right => _ = w.shift(true),
            Key::Home => w.go(0),
            Key::End => w.go(4),
            Key::Tab => {
                if !w.shift(!shift) {
                    self.set_focus(Some(REM));
                }
            }
            Key::Up | Key::Down => {
                w.step(matches!(k, Key::Up));
                self.when_typed();
            }
            Key::Back | Key::Delete => {
                w.erase();
                self.when_typed();
            }
            _ => {}
        }
    }

    pub(super) fn chip_time(&mut self, i: usize) {
        let today = day_number(&local(self.wall));
        let at = |day: i64, h: u32| {
            let (y, m, d) = civil(day);
            from_local(y, m, d, h, 0)
        };
        let due = match i {
            0..=2 => Some(self.wall + [5, 15, 60][i] * 60_000),
            3 => at(today, 18).filter(|&t| t > self.wall).or_else(|| at(today + 1, 18)),
            _ => at(today + 1, 9),
        };
        if let Some(due) = due {
            self.draft.when.set(due);
            (self.draft.due, self.draft.manual, self.draft.chip) = (Some(due), true, Some(i));
        }
        self.set_focus(Some(REM));
    }

    /// Charge un rappel dans la saisie : texte, date et répétition se modifient comme à l'ajout.
    pub(super) fn edit_reminder(&mut self, id: &str) {
        let Some(r) = self.m.reminders.iter().find(|r| r.s("id") == id) else { return };
        let (text, due) = (r.s("text").to_string(), r.i("due"));
        let repeat = REPEATS.iter().position(|p| p.0 == r.s("repeat")).unwrap_or(0);
        let mut draft = Draft { due: Some(due), repeat, editing: Some((id.to_string(), text.clone())), ..Draft::default() };
        draft.when.set(due);
        self.draft = draft;
        self.fields[REM].set_text(&text);
        self.popup = None;
        self.set_focus(Some(REM));
    }

    pub(super) fn cancel_reminder_edit(&mut self) {
        self.fields[REM].clear();
        self.draft = Draft::default();
        self.popup = None;
        self.set_focus(None);
    }

    pub(super) fn submit_reminder(&mut self) {
        let typed = self.fields[REM].text();
        let parsed = parse_when(&typed, self.wall);
        // Texte inchangé à la modification : gardé tel quel (« Sport demain » ne perd pas son « demain »).
        let kept = self.draft.editing.as_ref().is_some_and(|e| e.1 == typed);
        let label = match &parsed {
            Some((_, t)) if !t.is_empty() && !kept => t.clone(),
            _ => typed.trim().to_string(),
        };
        if label.is_empty() {
            return self.set_focus(Some(REM));
        }
        let Some(due) = self.draft.due.or(parsed.map(|p| p.0)) else {
            self.say("Choisis une heure pour ce rappel");
            self.set_focus(Some(WHEN));
            return self.draft.when.go(0);
        };
        let repeat = REPEATS[self.draft.repeat].0;
        match self.draft.editing.take() {
            Some((id, _)) if self.m.update_reminder(&id, &label, due, repeat) => {
                self.say(&format!("Rappel modifié · {}", fmt_when(due, self.wall)));
            }
            _ => {
                let id = self.m.add_reminder(&label, due, repeat);
                self.marks.insert(key("pop", &id), self.now);
                self.say(&format!("Rappel {}", fmt_when(due, self.wall)));
            }
        }
        self.fields[REM].clear();
        self.draft = Draft::default();
        if self.focus == Some(WHEN) {
            self.set_focus(Some(REM));
        }
    }

    // -------------------------------------------------------------- menus

    pub(super) fn open_popup(&mut self, p: Popup) {
        self.popup = Some(p);
        self.marks.insert(key("popup", 0), self.now);
    }

    pub(super) fn open_calendar(&mut self) {
        let l = local(self.wall);
        let seen = self.draft.when.day().filter(|d| d.0 >= 1970 && month_days(d.0, d.1) > 0);
        let (y, m) = seen.map_or((l.year, l.month), |d| (d.0, d.1));
        self.open_popup(Popup::Calendar(y, m));
    }

    pub(super) fn month(&mut self, by: i32) {
        if let Some(Popup::Calendar(y, m)) = self.popup {
            let n = (y * 12 + m as i32 - 1 + by).clamp(1970 * 12, 9999 * 12 + 11);
            self.popup = Some(Popup::Calendar(n / 12, (n % 12) as u32 + 1));
        }
    }

    pub(super) fn pick_day(&mut self, day: i64) {
        let l = local(self.wall);
        // Aujourd'hui : la prochaine heure ronde ; un autre jour : 9 h.
        let hour = if day == day_number(&l) { (l.hour + 1).min(23) } else { 9 };
        self.draft.when.set_day(civil(day), hour);
        self.when_typed();
        self.popup = None;
        self.set_focus(Some(WHEN));
    }

    /// Clavier d'un menu ouvert. Vrai si la touche a servi.
    pub(super) fn popup_key(&mut self, k: Key) -> bool {
        let Some(p) = self.popup else { return false };
        match (k, p) {
            (Key::Escape | Key::Enter | Key::Tab, _) => self.popup = None,
            (Key::Left, Popup::Calendar(..)) => self.month(-1),
            (Key::Right, Popup::Calendar(..)) => self.month(1),
            (Key::Up, Popup::Repeat) => self.draft.repeat = self.draft.repeat.saturating_sub(1),
            (Key::Down, Popup::Repeat) => self.draft.repeat = (self.draft.repeat + 1).min(REPEATS.len() - 1),
            _ => return !matches!(k, Key::Digit(_)),
        }
        true
    }

    pub(super) fn draw_popup(&mut self, cv: &mut Canvas) {
        let Some(p) = self.popup else { return };
        let (w, h) = match p {
            Popup::Calendar(..) => (DAY.0 * 7.0 + 20.0, DAY.1 * 6.0 + 72.0),
            Popup::Repeat => (self.anchor.w, REPEATS.len() as f32 * 30.0 + 10.0),
            Popup::Menu => (self.anchor.w.max(150.0), self.menu.len() as f32 * 30.0 + 10.0),
        };
        let bottom = INSET + BAR_H + self.m.settings.panel_h - 8.0;
        let r = Rect::new(self.anchor.x, (self.anchor.bottom() + 6.0).min(bottom - h), w, h);
        self.hit(cv, Act::Shield, &Rect::new(-1e4, -1e4, 2e4, 2e4), Cursor::Arrow);
        let t = Ease::Smooth.at(self.anim(self.mark(key("popup", 0)), 0.0, 250.0));
        let g = self.fx(cv, &r, t, lerp(0.97, 1.0, t), 0.0, lerp(-6.0, 0.0, t));
        self.hit(cv, Act::Row("popup".into()), &r, Cursor::Arrow); // un clic entre deux choix ne ferme pas
        cv.shadow(&r, 12.0, &[shadow(12.0, 30.0, -8.0, self.t.shadow)]);
        cv.fill(&r, 12.0, if self.t.dark { Color::hex(0x24242e) } else { Color::WHITE });
        cv.border(&r, 12.0, 1.0, if self.t.dark { self.t.stroke_hi } else { self.t.press });
        match p {
            Popup::Calendar(y, m) => self.calendar(cv, &r.inset(10.0), y, m),
            Popup::Repeat => {
                for (i, c) in REPEATS.iter().enumerate() {
                    let b = Rect::new(r.x + 5.0, r.y + 5.0 + i as f32 * 30.0, r.w - 10.0, 30.0);
                    let act = Act::Choose(i);
                    let h = self.hover(&act);
                    self.button(cv, act, &b);
                    let on = self.draft.repeat == i;
                    cv.fill(&b, 8.0, self.t.hover.fade(h));
                    let st = text(13.0, if on { 600 } else { 400 });
                    let c2 = if on { self.lead_color() } else { self.t.fg };
                    cv.text(c.1, &st, b.x + 10.0, b.cy() - 9.4, b.w - 12.0, c2);
                }
            }
            Popup::Menu => {
                for i in 0..self.menu.len() {
                    let b = Rect::new(r.x + 5.0, r.y + 5.0 + i as f32 * 30.0, r.w - 10.0, 30.0);
                    let act = Act::MenuPick(i);
                    let h = self.hover(&act);
                    self.button(cv, act, &b);
                    cv.fill(&b, 8.0, self.t.hover.fade(h));
                    let label = self.menu[i].0.clone();
                    cv.text(&label, &text(13.0, 400), b.x + 10.0, b.cy() - 9.4, b.w - 12.0, self.t.fg);
                }
            }
        }
        self.fx_end(cv, g);
    }

    fn calendar(&mut self, cv: &mut Canvas, r: &Rect, y: i32, m: u32) {
        let (fg, fg3) = (self.t.fg, self.t.fg3);
        let name = fmt_month(y, m);
        let mut c = name.chars();
        let name: String = c.next().into_iter().flat_map(char::to_uppercase).chain(c).collect();
        cv.text(&name, &text(13.0, 600), r.x + 8.0, r.y + 4.6, 150.0, fg);
        self.icon_button(cv, Act::Month(-1), &Rect::new(r.right() - 58.0, r.y, 28.0, 28.0), "chevron", 90.0);
        self.icon_button(cv, Act::Month(1), &Rect::new(r.right() - 28.0, r.y, 28.0, 28.0), "chevron", -90.0);
        for (i, d) in ["L", "M", "M", "J", "V", "S", "D"].into_iter().enumerate() {
            cv.text_in(d, &text(11.0, 600), &Rect::new(r.x + i as f32 * DAY.0, r.y + 32.0, DAY.0, 18.0), fg3);
        }
        let first = day_number(&crate::clock::Local { year: y, month: m, day: 1, weekday: 0, hour: 0, min: 0 });
        let lead = (first + 3).rem_euclid(7); // le 1/1/1970 était un jeudi ; la semaine commence le lundi
        let today = day_number(&local(self.wall));
        let chosen = self.draft.when.day();
        for n in 0..month_days(y, m) as i64 {
            let (col, line) = ((lead + n) % 7, (lead + n) / 7);
            let (bx, by) = (r.x + col as f32 * DAY.0, r.y + 52.0 + line as f32 * DAY.1);
            let b = Rect::new(bx + 1.0, by, DAY.0 - 2.0, DAY.1 - 1.0);
            let act = Act::Day(first + n);
            let h = self.hover(&act);
            self.button(cv, act, &b);
            let on = chosen == Some((y, m, n as u32 + 1));
            cv.fill(&b, 8.0, if on { self.t.accent } else { self.t.hover.fade(h) });
            let c = match first + n {
                _ if on => Color::WHITE,
                d if d == today => self.lead_color(),
                d if d < today => fg3,
                _ => fg,
            };
            let st = text(12.5, if first + n == today { 700 } else { 400 }).tabular();
            cv.text_in(&(n + 1).to_string(), &st, &b, c);
        }
    }
}
