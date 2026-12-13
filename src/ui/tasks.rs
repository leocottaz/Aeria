//! Écran To-do.

use super::*;

const GOLD: Color = Color::hex(0xffb547);
const ITEM: Style = text(13.5, 550).line(18.225);

impl Ui {
    pub(super) fn tasks(&mut self, cv: &mut Canvas, a: &Rect) {
        let (open, done) = (self.m.open_todos(), self.m.done_todos());
        let total = open.len() + done.len();
        let sub = match (total, done.len()) {
            (0, _) => "Ta liste de tâches".to_string(),
            (_, 0) => format!("{} à faire", open.len()),
            (_, d) => format!("{} à faire · {d} faite{}", open.len(), if d > 1 { "s" } else { "" }),
        };
        let mut y = self.view_head(cv, a, "To-do", &sub, true);
        if total > 0 {
            let p = self.tr(key("todo-ring", 0), done.len() as f32 / total as f32, 600.0, Ease::Smooth);
            let (cx, cy) = (a.right() - 15.0, a.y + 25.2);
            cv.ring(cx, cy, 13.0, 4.0, 1.0, self.t.press);
            cv.ring(cx, cy, 13.0, 4.0, p, Color::hex(0x3ddc84));
        }
        let c = Rect::new(a.x, y, a.w, 44.0);
        self.glass(cv, &c, 14.0, key("composer", 0), None, None);
        cv.icon("plus", &Rect::new(c.x + 13.0, c.y, 17.0, c.h), self.t.accent, 2.0, false);
        self.input(cv, NEW, &Rect::new(c.x + 39.0, c.y + 1.0, c.w - 52.0, 42.0), &text(13.5, 400));
        y += 52.0;

        self.scroller(cv, a, y, |ui, cv, r| {
            if total == 0 {
                let body = "Ajoute ce que tu as à faire : coche-le quand c'est fait, mets une étoile à ce qui compte.";
                ui.empty(cv, r, r.y - 6.0, "todo", "Aucune tâche", body);
                return 180.0;
            }
            let mut top = r.y;
            for &i in &open {
                top += ui.task(cv, i, r.x, top, r.w);
            }
            if open.is_empty() {
                cv.text_in("Tout est fait ✨", &text(13.0, 400), &Rect::new(r.x, top + 18.0, r.w, 18.85), ui.t.fg2);
                top += 42.85;
            }
            if !done.is_empty() {
                if !open.is_empty() {
                    top -= 6.0; // marges CSS fusionnées
                }
                let title = format!("FAITES · {}", done.len());
                cv.text(&title, &text(11.0, 700).spaced(0.6), r.x + 2.0, top + 10.0, 300.0, ui.t.fg3);
                let st = text(11.0, 600);
                let w = cv.width("Effacer", &st);
                let b = Rect::new(r.right() - 2.0 - w, top + 10.0, w, 15.95);
                let h = ui.hover(&Act::ClearDone);
                ui.button(cv, Act::ClearDone, &b);
                cv.text("Effacer", &st, b.x, b.y, w + 2.0, ui.t.fg.mix(h, ui.t.fg3));
                top += 32.95;
                for &i in &done {
                    top += ui.task(cv, i, r.x, top, r.w);
                }
            }
            top - r.y
        });
    }

    /// Double-clic sur une tâche : son texte devient un champ.
    pub(super) fn edit_todo(&mut self, id: String) {
        let Some(t) = self.m.todos.iter().find(|t| t.s("id") == id).map(|t| t.s("text").to_string()) else { return };
        self.set_focus(Some(EDIT));
        self.fields[EDIT].set_text(&t);
        self.editing = Some(id);
    }

    /// Fin de la modification ; un texte vide supprime la tâche.
    pub(super) fn end_edit(&mut self, keep: bool) {
        let Some(id) = self.editing.take().filter(|_| keep) else { return };
        let t = self.fields[EDIT].text();
        if t.trim().is_empty() { self.m.delete_todo(&id) } else { self.m.set_todo_text(&id, &t) }
    }

    /// Une tâche. Renvoie la hauteur occupée, marge comprise.
    fn task(&mut self, cv: &mut Canvas, i: usize, x: f32, y: f32, w: f32) -> f32 {
        let t = &self.m.todos[i];
        let (id, name, done, star) = (t.s("id").to_string(), t.s("text").to_string(), t.b("done"), t.b("star"));
        let left = self.leaving.iter().find(|l| l.0 == id).map(|l| (l.1, l.2));
        let checking = left.filter(|l| l.1 == Out::Check).map(|l| l.0);
        let leave = left.filter(|l| l.1 != Out::Check).map_or(0.0, |l| Ease::Smooth.at(self.anim(l.0, 0.0, 340.0)));

        // Case 22, espaces de 11, boutons de 28 à droite (étoile et corbeille, ou corbeille seule).
        let tx = x + 45.0;
        let tw = w - 65.0 - if done { 28.0 } else { 58.0 };
        let Some(l) = cv.layout(&name, &ITEM.strike(done || checking.is_some()), tw, true) else { return 0.0 };
        let h = (l.h + 16.0).max(44.0);
        let slot = (h + 6.0) * (1.0 - leave);
        let r = Rect::new(x, y, w, h);
        if let Some(clip) = self.hit_clip {
            let v = cv.to_view(&r);
            if v.bottom() < clip.y - 40.0 || v.y > clip.bottom() + 40.0 {
                return slot; // hors de la zone visible
            }
        }

        let row = Act::Row(id.clone());
        let hover = self.is_hover(&row);
        let hv = self.on(key("row", &id), hover, 250.0, Ease::Css);
        let slide = self.on(key("row-x", &id), hover || star, 350.0, Ease::Smooth);
        self.hit(cv, row, &r, Cursor::Arrow);

        let g = self.row_fx(cv, &id, &r, leave, if done { 0.55 } else { 1.0 });
        let gold = star && !done;
        let fill = gold.then(|| linear(r, 90.0, GOLD.fade(0.14), self.t.glass_b));
        self.glass(cv, &r, 13.0, key("todo", &id), fill, gold.then_some(GOLD.fade(0.45)));
        self.check(cv, &id, &Rect::new(x + 12.0, r.cy() - 11.0, 22.0, 22.0), done, checking);
        let c = match (done, checking) {
            (true, _) => self.t.fg2,
            (_, Some(_)) => self.t.fg3,
            _ => self.t.fg,
        };
        let area = Rect::new(tx, r.cy() - l.h / 2.0, tw, l.h);
        if self.editing.as_ref() == Some(&id) {
            // Modification sur place : marge de 2 px en haut et en bas, 6 sur les côtés.
            let b = Rect::new(tx - 6.0, r.cy() - ITEM.line / 2.0 - 2.0, tw + 12.0, ITEM.line + 4.0);
            cv.border(&b.inset(-2.0), 9.0, 2.0, self.t.accent.fade(0.45));
            cv.fill(&b, 7.0, self.t.field);
            self.input(cv, EDIT, &Rect::new(tx, b.y, tw, b.h), &ITEM);
        } else {
            self.hit(cv, Act::TodoText(id.clone()), &area, Cursor::Arrow);
            cv.draw(&l, tx, area.y, c);
        }

        let del = Rect::new(r.right() - 37.0 + lerp(6.0, 0.0, slide), r.cy() - 14.0, 28.0, 28.0);
        let star_at = Rect::new(del.x - 30.0, del.y, 28.0, 28.0);
        // Cliquables même avant d'apparaître : un clic rapide ne doit pas tomber à côté.
        self.button(cv, Act::TodoDel(id.clone()), &del);
        if !done {
            self.button(cv, Act::TodoStar(id.clone()), &star_at);
        }
        if hv > 0.003 {
            let act = Act::TodoDel(id.clone());
            let h2 = self.hover(&act);
            let c = Color::hex(0xff7b8a).mix(h2, self.t.fg2).fade(hv);
            self.icon_button_in(cv, act, &del, "trash", 0.0, c, h2 * hv);
        }
        let seen = if star { 1.0 } else { hv };
        if !done && seen > 0.003 {
            let act = Act::TodoStar(id);
            let (h2, p) = (self.hover(&act), self.press(&act));
            let b = star_at;
            cv.save();
            cv.scale_at(p, p, b.cx(), b.cy());
            cv.fill(&b, 10.0, self.t.hover.fade(h2 * seen));
            let c = if star { GOLD } else { GOLD.mix(h2, self.t.fg2) }.fade(seen);
            cv.icon("star", &Rect::centered(b.cx(), b.cy(), 17.0, 17.0), c, 2.0, star);
            cv.restore();
        }
        self.fx_end(cv, g);
        slot
    }
}
