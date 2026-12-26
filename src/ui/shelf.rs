//! Étagère : sa carte dans Aujourd'hui, son écran, et les zones de dépôt montrées pendant un glisser (étagère,
//! téléphone, conversation, amis).

use super::*;
use crate::shelf::{icon, names, size};
use serde_json::{Map, Value};

const MAX_ROWS: usize = 3;
const NAME: Style = text(13.0, 550);
const SMALL: Style = text(11.5, 400);
/// hauteur d'une ligne dans la carte et dans l'écran
const CARD_ROW: f32 = 36.0;
const ROW: f32 = 50.0;
/// distance (DIP) à partir de laquelle un clic maintenu devient un glisser
const PULL: f32 = 5.0;

/// Où vont des fichiers déposés.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DropTo {
    /// sur l'étagère
    Keep,
    /// au téléphone, par la synchro
    Phone,
    /// dans la conversation
    Ask,
    /// à cet ami, dans l'ordre des cartes
    Friend(u8),
    /// à un ami à choisir ensuite
    Friends,
}

/// Amis proposés au dépôt ; les autres passent par « Amis… ».
const PICKS: usize = 3;
/// hauteur de leur rangée
const PICK_H: f32 = 62.0;

/// État de l'étagère à l'écran.
#[derive(Default)]
pub(super) struct Shelf {
    /// endroit où un fichier de l'étagère vient d'être saisi
    grab: Option<(f32, f32)>,
    /// zones de dépôt, telles que dessinées (coordonnées de la fenêtre)
    zones: Vec<(DropTo, Rect)>,
    /// amis proposés pendant ce glisser : `uid` et pseudo
    picks: Vec<(String, String)>,
    /// sans zone visée, le dépôt va à la conversation (elle était déjà ouverte)
    ask: bool,
}

fn count(n: usize) -> String {
    format!("{n} fichier{}", if n > 1 { "s" } else { "" })
}

/// Nom de fichier raccourci au milieu, pour tenir dans un message.
pub(super) fn short(name: &str) -> String {
    let c: Vec<char> = name.chars().collect();
    if c.len() <= 32 {
        return name.into();
    }
    c[..19].iter().chain(&['…']).chain(&c[c.len() - 12..]).collect()
}

impl Ui {
    // -------------------------------------------------------------- dépôt

    /// Des fichiers commencent à survoler le dock, ou s'en vont.
    pub fn set_dropping(&mut self, on: bool, now: f64) {
        self.now = now;
        if on {
            // Un panneau qui vient de s'ouvrir pour ce glisser ne dit rien de ce que veut l'utilisateur.
            self.shelf.ask = self.state == State::Panel && self.tab == Tab::Chat && now - self.entered > 1500.0;
            self.shelf.zones.clear();
            // Figés pendant le glisser : une carte ne change pas de nom sous la souris.
            self.shelf.picks = self.friend_picks();
        }
        self.dropping = on;
        self.next = now;
    }

    /// Destinations proposées, de gauche à droite. Le téléphone passe par la synchro : sans compte, il n'y est pas.
    pub(super) fn drop_choices(&self) -> Vec<DropTo> {
        let all = [(DropTo::Keep, crate::shelf::ON), (DropTo::Phone, self.m.sync_on()), (DropTo::Ask, true)];
        all.into_iter().filter(|c| c.1).map(|c| c.0).collect()
    }

    /// L'ami de cette carte.
    pub(super) fn shelf_pick(&self, i: u8) -> Option<(String, String)> {
        self.shelf.picks.get(i as usize).cloned()
    }

    /// Où va un dépôt à cet endroit ? Hors des zones, jamais au téléphone ni à un ami : rien ne sort du PC sans l'avoir visé.
    pub fn drop_to(&self, (x, y): (f32, f32)) -> DropTo {
        match self.shelf.zones.iter().find(|z| z.1.contains(x, y)) {
            Some(z) => z.0,
            None if self.shelf.ask || !crate::shelf::ON => DropTo::Ask,
            None => DropTo::Keep,
        }
    }

    /// Un fichier part vers le téléphone.
    pub fn phone_sending(&mut self, name: &str, pct: u8, now: f64) {
        self.now = now;
        let text = if pct == 0 { format!("Envoi de {}…", short(name)) } else { format!("Envoi de {} · {pct} %", short(name)) };
        match &mut self.toast {
            // Déjà affiché : il reste en place au lieu de réapparaître à chaque pas.
            Some(t) if pct > 0 => *t = (text, now - 1.0),
            _ => self.say(&text),
        }
        self.next = now;
    }

    /// Fichier déposé sur le serveur : on l'annonce au téléphone. Sinon, on dit pourquoi, même dock rangé.
    pub fn phone_sent(&mut self, r: Result<Map<String, Value>, String>, now: f64) {
        self.now = now;
        let (text, icon) = match r {
            // Synchro coupée pendant l'envoi : plus personne à prévenir.
            Ok(_) if !self.m.sync_on() => ("Fichier non envoyé : synchro désactivée".to_string(), "x"),
            Ok(f) => {
                let name = short(f.s("name"));
                self.m.phone_file_add(f);
                (format!("{name} envoyé au téléphone"), "phone")
            }
            Err(e) => (e, "x"),
        };
        if self.state.open() {
            self.say(&text);
        } else {
            self.notice(text, icon, Tab::Today, None);
        }
        self.next = now;
    }

    /// Fichier partagé sur le téléphone, arrivé dans Téléchargements (son chemin est rendu) ou perdu.
    pub fn phone_got(&mut self, id: &str, r: Result<std::path::PathBuf, String>, now: f64) -> Option<std::path::PathBuf> {
        self.now = now;
        let name = self.m.pc_files.iter().find(|f| f.s("id") == id).map_or("Fichier".into(), |f| short(f.s("name")));
        self.m.pc_file_done(id);
        let (text, icon) = match &r {
            Ok(p) => (format!("Reçu du téléphone : {}", short(&names(&p.to_string_lossy()).0)), "phone"),
            Err(e) => (format!("{name} non reçu : {e}"), "x"),
        };
        if self.state.open() {
            self.say(&text);
        } else {
            self.notice(text, icon, if r.is_ok() && crate::shelf::ON { Tab::Shelf } else { Tab::Today }, None);
        }
        self.next = now;
        r.ok()
    }

    /// Fichiers déposés sur l'étagère.
    pub fn kept(&mut self, items: Vec<Map<String, Value>>, now: f64) {
        self.now = now;
        let all = items.len();
        let new = self.m.shelf_add(items);
        for id in &new {
            self.marks.insert(key("pop", id), now);
        }
        let full = self.m.shelf.len() >= crate::shelf::MAX && new.len() < all;
        self.say(&match new.len() {
            _ if full => format!("Étagère pleine : {} au plus", count(crate::shelf::MAX)),
            0 if all == 0 => "Fichier illisible".into(),
            0 => "Déjà sur l'étagère".into(),
            n => format!("{} sur l'étagère", count(n)),
        });
        self.cmds.push(Cmd::Mini);
        self.next = now;
    }

    // -------------------------------------------------------------- sortie

    pub(super) fn shelf_down(&mut self) {
        self.shelf.grab = Some(self.mouse);
    }
    pub(super) fn shelf_up(&mut self) {
        self.shelf.grab = None;
    }
    /// La souris a bougé, bouton enfoncé : au-delà de quelques pixels, les fichiers partent avec elle.
    pub(super) fn shelf_pull(&mut self) {
        let Some((x, y)) = self.shelf.grab else { return };
        if (self.mouse.0 - x).hypot(self.mouse.1 - y) < PULL {
            return;
        }
        self.shelf.grab = None;
        let ids = match self.pressed.take() {
            Some(Act::ShelfItem(id)) => vec![id],
            Some(Act::ShelfAll) => self.m.shelf.iter().map(|f| f.s("id").to_string()).collect(),
            _ => return,
        };
        self.cmds.push(Cmd::DragOut(ids));
    }

    /// Fin du glisser : ce qui a été déposé quelque part quitte l'étagère (le fichier, lui, n'a pas bougé).
    pub fn dragged_out(&mut self, ids: &[String], dropped: bool, now: f64) {
        self.now = now;
        self.pressed = None;
        if dropped {
            self.m.shelf_remove(ids);
        }
        self.cmds.push(Cmd::Mini);
        self.next = now;
    }

    pub fn shelf_missing(&mut self) {
        self.say("Fichier introuvable : il a été déplacé ou supprimé");
        self.next = self.now;
    }

    pub(super) fn shelf_click(&mut self, a: Act) {
        match a {
            Act::ShelfItem(id) => {
                let Some(path) = self.m.shelf.iter().find(|f| f.s("id") == id).map(|f| f.s("path").to_string()) else { return };
                if std::path::Path::new(&path).exists() {
                    self.cmds.push(Cmd::File(path));
                } else {
                    self.shelf_missing();
                }
            }
            Act::ShelfAll => self.say("Garde le clic enfoncé et glisse pour tout emporter"),
            Act::ShelfDel(id) => self.leave(id, Out::Shelf),
            Act::ShelfClear => {
                for f in self.m.shelf.clone() {
                    self.leave(f.s("id").into(), Out::Shelf);
                }
            }
            _ => {}
        }
    }

    // -------------------------------------------------------------- dessin

    /// Ligne d'un fichier : glissée, elle l'emporte ; cliquée, elle l'ouvre.
    fn shelf_row(&mut self, cv: &mut Canvas, f: &Map<String, Value>, r: &Rect, tall: bool) {
        let id = f.s("id").to_string();
        let (act, del) = (Act::ShelfItem(id.clone()), Act::ShelfDel(id.clone()));
        let since = self.leaving.iter().find(|l| l.0 == id).map(|l| l.1);
        let gone = since.map_or(0.0, |s| Ease::Smooth.at(self.anim(s, 0.0, 320.0)));
        let g = self.row_fx(cv, &id, r, gone, 1.0);
        let h = self.hover(&act);
        self.button(cv, act, r);
        if tall {
            self.glass(cv, r, 12.0, key("shelf", &id), None, None);
        }
        cv.fill(r, if tall { 12.0 } else { 10.0 }, self.t.hover.fade(h));
        let (name, folder) = names(f.s("path"));
        let side = if tall { 32.0 } else { 26.0 };
        let ico = Rect::new(r.x + if tall { 9.0 } else { 4.0 }, r.cy() - side / 2.0, side, side);
        cv.fill(&ico, 9.0, self.t.field);
        let mark = Rect::centered(ico.cx(), ico.cy(), side / 2.0, side / 2.0);
        cv.icon(icon(f.s("path"), f.b("dir")), &mark, self.t.ink(), 2.0, false);
        let x = ico.right() + 10.0;
        let cross = Rect::new(r.right() - 34.0, r.cy() - 14.0, 28.0, 28.0);
        let w = cross.x - 8.0 - x;
        if tall {
            cv.text(&name, &NAME, x, r.cy() - 18.0, w, self.t.fg);
            let sub = if f.b("dir") { folder } else { format!("{} · {folder}", size(f.i("size"))) };
            cv.text(&sub, &SMALL, x, r.cy() + 2.0, w, self.t.fg2);
        } else {
            cv.text(&name, &NAME, x, r.cy() - 9.4, w, self.t.fg);
        }
        self.icon_button(cv, del, &cross, "x", 0.0);
        self.fx_end(cv, g);
    }

    /// Carte d'Aujourd'hui. Renvoie la hauteur.
    pub(super) fn shelf_card(&mut self, cv: &mut Canvas, x: f32, y: f32, w: f32) -> f32 {
        let items = self.m.shelf.clone();
        let shown = items.len().min(MAX_ROWS);
        let extra = items.len() - shown;
        let body = if shown == 0 { 34.1 } else { shown as f32 * CARD_ROW + if extra > 0 { 24.0 } else { 0.0 } };
        let h = 41.0 + body + 13.0;
        self.card(cv, Tab::Shelf, &Rect::new(x, y, w, h), "inbox", "Étagère", items.len(), false);
        let (ix, iw) = (x + 13.0, w - 26.0);
        let mut top = y + 41.0;
        if shown == 0 {
            cv.text("Glisse un fichier en haut de l’écran", &text(12.5, 400), ix + 2.0, top + 8.0, iw, self.t.fg3);
        }
        for f in items.iter().take(MAX_ROWS) {
            self.shelf_row(cv, f, &Rect::new(ix - 4.0, top, iw + 8.0, CARD_ROW), false);
            top += CARD_ROW;
        }
        if extra > 0 {
            self.more(cv, Tab::Shelf, extra, ix, top);
        }
        h
    }

    pub(super) fn shelf_view(&mut self, cv: &mut Canvas, a: &Rect) {
        let items = self.m.shelf.clone();
        let sub = match items.len() {
            0 => "Des fichiers à portée de main".into(),
            1 => "1 fichier · glisse-le où tu veux".into(),
            n => format!("{} · glisse-les où tu veux", count(n)),
        };
        let y = self.view_head(cv, a, "Étagère", &sub, true);
        if items.is_empty() {
            let body = "Glisse un fichier jusqu'en haut de l'écran : il reste ici pendant que tu changes de fenêtre, puis tu le \
                        ressors où tu veux.";
            self.empty(cv, a, y, "inbox", "Rien sur l'étagère", body);
            return;
        }
        let clear = Rect::new(a.right() - 66.0, a.y + 6.1, 66.0, 30.0);
        self.ghost(cv, Act::ShelfClear, "Vider", &clear);
        if items.len() > 1 {
            self.ghost(cv, Act::ShelfAll, "Tout prendre", &Rect::new(clear.x - 118.0, clear.y, 110.0, 30.0));
        }
        self.scroller(cv, a, y, |ui, cv, r| {
            for (i, f) in items.iter().enumerate() {
                ui.shelf_row(cv, f, &Rect::new(r.x, r.y + i as f32 * (ROW + 6.0), r.w, ROW), true);
            }
            items.len() as f32 * (ROW + 6.0)
        });
    }

    /// Les zones de dépôt, par-dessus le panneau tant que des fichiers le survolent.
    pub(super) fn drop_zones(&mut self, cv: &mut Canvas) {
        let on = self.dropping && self.state == State::Panel;
        let op = self.on(key("zones-op", 0), on, 200.0, Ease::Css);
        if op <= 0.003 {
            return;
        }
        let s = &self.m.settings;
        let all = Rect::new(PAD + 8.0, INSET + BAR_H + 6.0, s.width - 16.0, s.panel_h - 14.0);
        let picks = self.shelf.picks.clone();
        let p = Rect::new(all.x, all.y, all.w, all.h - if picks.is_empty() { 0.0 } else { PICK_H + 10.0 });
        let choices = self.drop_choices();
        let n = choices.len() as f32;
        let w = (p.w - 10.0 * (n - 1.0)) / n;
        let mut zones: Vec<(DropTo, Rect)> =
            choices.iter().enumerate().map(|(i, c)| (*c, Rect::new(p.x + i as f32 * (w + 10.0), p.y, w, p.h))).collect();
        let cards = picks.len().min(PICKS) + usize::from(picks.len() > PICKS);
        let fw = (p.w - 10.0 * (cards as f32 - 1.0)) / cards.max(1) as f32;
        zones.extend((0..cards).map(|i| {
            let to = if i < PICKS { DropTo::Friend(i as u8) } else { DropTo::Friends };
            (to, Rect::new(p.x + i as f32 * (fw + 10.0), p.bottom() + 10.0, fw, PICK_H))
        }));
        if on {
            self.shelf.zones = zones.iter().map(|(c, z)| (*c, cv.to_view(z))).collect();
        }
        let to = self.drop_to(self.mouse);
        let g = self.fx(cv, &all, op, 1.0, 0.0, 0.0);
        let (a, base) = (self.t.accent, Color { a: 1.0, ..self.t.fill });
        cv.fill(&all.inset(-4.0), 20.0, base);
        // Dock étroit à trois zones : les sous-titres ne tiennent plus.
        let roomy = w >= 190.0;
        for (c, z) in &zones {
            let (icon, title, brief, sub) = match c {
                DropTo::Keep => ("inbox", "Garder sur l'étagère", "Garder", "Pour le ressortir ailleurs"),
                DropTo::Phone => ("phone", "Envoyer au téléphone", "Téléphone", "Dans ses téléchargements"),
                DropTo::Ask => ("sparkles", "Demander à Aeria", "Demander", "Pour en parler dans le chat"),
                DropTo::Friend(_) | DropTo::Friends => ("users", "", "", ""),
            };
            let n = match c {
                DropTo::Keep => 0,
                DropTo::Phone => 1,
                DropTo::Ask => 2,
                DropTo::Friends => 3,
                DropTo::Friend(i) => 4 + *i as usize,
            };
            let lit = self.on(key("zone", n), to == *c, 200.0, Ease::Css);
            cv.fill(z, 18.0, a.fade(lerp(0.05, 0.24, lit)));
            cv.border(z, 18.0, lerp(1.0, 2.0, lit), a.mix(lit, self.t.stroke_hi));
            if matches!(c, DropTo::Friend(_) | DropTo::Friends) {
                let who = if let DropTo::Friend(i) = c { picks.get(*i as usize) } else { None };
                let name = who.map_or("Amis…".to_string(), |w| w.1.clone());
                let st = text(13.5, 650);
                let room = z.w - 28.0 - 10.0 - 24.0;
                let tw = cv.width(&name, &st).min(room);
                let f = Rect::new(z.cx() - (tw + 38.0) / 2.0, z.cy() - 14.0, 28.0, 28.0);
                match who {
                    Some(w) => self.face(cv, &w.0, &w.1, &f),
                    None => cv.icon(icon, &f.inset(4.0), a, 1.8, false),
                }
                cv.text(&name, &st, f.right() + 10.0, z.cy() - st.line / 2.0, tw + 1.0, self.t.fg);
                continue;
            }
            let k = lerp(30.0, 36.0, lit);
            cv.icon(icon, &Rect::centered(z.cx(), z.cy() - 30.0, k, k), a, 1.8, false);
            cv.text_in(if roomy { title } else { brief }, &text(15.0, 650), &Rect::new(z.x, z.cy() + 2.0, z.w, 22.0), self.t.fg);
            if roomy {
                cv.text_in(sub, &text(12.5, 400), &Rect::new(z.x, z.cy() + 26.0, z.w, 18.0), self.t.fg2);
            }
        }
        self.fx_end(cv, g);
    }

    /// Fichiers inventés, pour les captures.
    #[cfg(feature = "shot")]
    pub fn shelf_demo(&mut self) {
        let files = [
            ("Devis cuisine.pdf", false, 248_000),
            ("Photo du lac.jpg", false, 3_400_000),
            ("Maquettes", true, 0),
            ("Un nom de fichier vraiment très long pour vérifier la coupure en fin de ligne.docx", false, 52_000),
        ];
        let item = |(i, (name, dir, size)): (usize, &(&str, bool, i64))| {
            let path = std::path::Path::new("Téléchargements").join(name);
            serde_json::json!({"id": format!("f{i}"), "path": path.to_str(), "dir": dir, "size": size}).as_object().cloned()
        };
        self.m.shelf = files.iter().enumerate().filter_map(item).collect();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gfx::{Px, Surface};
    use crate::store::Store;

    fn draw(ui: &mut Ui, cv: &mut Canvas, s: &Surface, now: &mut f64) {
        for _ in 0..8 {
            *now += 200.0;
            cv.begin(s, &Px { left: 0, top: 0, right: 1000, bottom: 900 }).unwrap();
            ui.draw(cv, 0.0, 0.0, *now);
            cv.end().unwrap();
        }
    }

    #[test]
    fn deposer_garder_ressortir() {
        let dir = std::env::temp_dir().join(format!("aeria-etagere-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut ui = Ui::new(Model::load(Store::at(dir.clone())));
        let (mut cv, s, mut now) = (Canvas::new(1.0).unwrap(), Surface::new(1000, 900).unwrap(), 1e5);
        ui.open_tab(Tab::Today);
        ui.set_state(State::Panel, now);

        // Deux zones ; ailleurs, le dépôt va à l'étagère.
        ui.set_dropping(true, now);
        draw(&mut ui, &mut cv, &s, &mut now);
        let seen = |ui: &Ui| ui.shelf.zones.iter().map(|z| (z.0, ui.drop_to((z.1.cx(), z.1.cy())))).collect::<Vec<_>>();
        assert_eq!(seen(&ui), [(DropTo::Keep, DropTo::Keep), (DropTo::Ask, DropTo::Ask)]);
        assert_eq!(ui.drop_to((400.0, 2.0)), DropTo::Keep);
        ui.set_dropping(false, now);

        // Synchro activée : le téléphone s'ajoute, au milieu. Envoyé, le fichier est annoncé par la synchro.
        ui.m.sync_start(false);
        ui.m.sync_fresh();
        ui.set_dropping(true, now);
        draw(&mut ui, &mut cv, &s, &mut now);
        assert_eq!(seen(&ui).iter().map(|z| z.1).collect::<Vec<_>>(), [DropTo::Keep, DropTo::Phone, DropTo::Ask]);
        assert_eq!(ui.drop_to((400.0, 2.0)), DropTo::Keep);
        ui.set_dropping(false, now);
        let f = serde_json::json!({"id": "f1", "name": "a.txt", "created": crate::clock::now_ms()});
        ui.phone_sent(Err("panne".into()), now);
        assert!(ui.m.sync_fresh().is_empty());
        ui.phone_sent(Ok(f.as_object().cloned().unwrap()), now);
        assert!(matches!(&ui.m.sync_fresh()[..], [c] if c.kind == "phoneFiles" && c.id == "f1"));

        // Dans l'autre sens : annoncé par le téléphone, il quitte la liste une fois rangé (ou perdu).
        let got = |id: &str| crate::sync::Change { kind: "pcFiles".into(), id: id.into(), t: 5, data: Some(serde_json::json!({"id": id, "name": "b.txt"})) };
        assert!(ui.m.absorb(&[got("p1"), got("p2")], 9));
        assert_eq!(ui.m.pc_files.len(), 2);
        assert_eq!(ui.phone_got("p1", Ok(dir.join("b.txt")), now), Some(dir.join("b.txt")));
        assert_eq!(ui.phone_got("p2", Err("perdu".into()), now), None);
        assert!(ui.m.pc_files.is_empty() && ui.m.sync_fresh().iter().all(|c| c.kind == "pcFiles" && c.data.is_none()));
        ui.m.sync_stop();

        // Gardés une seule fois, et retrouvés au prochain lancement.
        let files: Vec<_> = ["a.txt", "b.txt"].map(|n| dir.join(n)).to_vec();
        files.iter().for_each(|f| std::fs::write(f, "x").unwrap());
        ui.kept(crate::shelf::read(&files), now);
        ui.kept(crate::shelf::read(&files), now);
        assert_eq!(ui.m.shelf.len(), 2);
        assert_eq!(Model::load(Store::at(dir.clone())).shelf.len(), 2);
        assert!(ui.wants_mini());

        // Un clic ouvre, un clic qui glisse emporte.
        let id = ui.m.shelf[0].s("id").to_string();
        ui.open_tab(Tab::Shelf);
        draw(&mut ui, &mut cv, &s, &mut now);
        let r = ui.hits.iter().find(|h| h.act == Act::ShelfItem(id.clone())).unwrap().rect;
        let (x, y) = (r.x + 60.0, r.cy());
        ui.mouse_move(x, y);
        ui.cmds.clear();
        ui.mouse_down(false);
        ui.mouse_move(x + 2.0, y);
        ui.mouse_up();
        assert!(ui.cmds.iter().any(|c| matches!(c, Cmd::File(p) if p.ends_with("a.txt"))));
        ui.cmds.clear();
        ui.mouse_down(false);
        ui.mouse_move(x + 20.0, y);
        ui.mouse_up();
        assert!(ui.cmds.iter().any(|c| matches!(c, Cmd::DragOut(l) if *l == [id.clone()])));
        assert!(!ui.cmds.iter().any(|c| matches!(c, Cmd::File(_))));

        // Annulé, il reste ; déposé, il quitte l'étagère mais pas le disque.
        ui.dragged_out(&[id.clone()], false, now);
        assert_eq!(ui.m.shelf.len(), 2);
        ui.dragged_out(&[id], true, now);
        assert_eq!(ui.m.shelf.len(), 1);
        assert!(files[0].exists());

        // « Vider » oublie tout, sans toucher aux fichiers.
        ui.click(Act::ShelfClear);
        draw(&mut ui, &mut cv, &s, &mut now);
        assert!(ui.m.shelf.is_empty() && files[1].exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
