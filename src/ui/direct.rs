//! Fichiers entre ce PC et le téléphone, en direct (`Direct.kt`) quand les deux sont là : rien n'est stocké. Sinon, le
//! relais les garde (`Cmd::Store`), jusqu'à `relay::MAX_FILE`. Même passage que pour les amis (`pass`).
//!
//! L'annonce est un élément de la liste synchronisée `direct` : `{id, to: "phone" | "pc", from, b, name, created}`, où
//! `b` est un `Bundle` (sa clé ne sort donc pas du compte). Celui qui la voit ouvre le passage aussitôt ; à la fin, il
//! y écrit `state` (`done` ou `error`, avec `why`) et l'expéditeur la retire. Retirée avant : envoi annulé.

use super::shelf::short;
use super::*;
use crate::pass::{self, Bundle, In, Out};
use serde_json::{json, Map, Value};
use std::collections::HashSet;
use std::path::PathBuf;

/// S'il n'a pas ouvert le passage dans ce délai, le téléphone n'est pas là (ms). Court quand le relais peut prendre la
/// suite ; un gros fichier n'a pas d'autre chemin.
const SOON: f64 = 8_000.0;
const OPEN: f64 = 60_000.0;
/// Fichiers par envoi (`Out::new`).
const GROUP: usize = 20;
/// En cours de route, une coupure plus longue arrête l'envoi.
const STALL: f64 = 180_000.0;
const DAY: i64 = 86_400_000;

#[derive(Default)]
pub(super) struct Direct {
    outs: Vec<Sent>,
    /// annonces prises ici : identifiant et nom ; les autres sont laissées à un autre PC
    ins: HashMap<String, String>,
    seen: HashSet<String>,
}

struct Sent {
    id: String,
    name: String,
    /// dernier signe du téléphone, et s'il en a déjà donné un
    last: f64,
    on: bool,
    /// assez petits pour que le relais les garde ; vide sinon
    small: Vec<PathBuf>,
}

fn of<'a>(m: &'a Model, id: &str) -> Option<&'a Map<String, Value>> {
    m.direct.iter().find(|d| d.s("id") == id)
}

impl Ui {
    /// Fichiers déposés sur « Envoyer au téléphone ». Petits et gros partent à part : seuls les petits ont un repli.
    pub fn direct_drop_files(&mut self, list: Vec<PathBuf>, now: f64) {
        let size = |p: &PathBuf| std::fs::metadata(p).ok().filter(|m| m.is_file()).map(|m| m.len());
        let (files, odd): (Vec<_>, Vec<_>) = list.into_iter().partition(|p| size(p).is_some());
        let (big, small): (Vec<_>, Vec<_>) = files.into_iter().partition(|p| size(p).is_some_and(|s| s > crate::relay::MAX_FILE));
        for l in small.chunks(GROUP) {
            self.direct_send(l, true, now);
        }
        for l in big.chunks(GROUP) {
            self.direct_send(l, false, now);
        }
        if !odd.is_empty() {
            self.cmds.push(Cmd::Store(odd)); // dossier ou illisible : il dira pourquoi
        }
    }

    fn direct_send(&mut self, paths: &[PathBuf], small: bool, now: f64) {
        self.now = now;
        self.next = now;
        let tag: String = crate::sync::random::<4>().iter().map(|b| format!("{b:02x}")).collect();
        let o = match Out::new(&tag, "", paths) {
            Ok(o) => o,
            Err(e) => return self.direct_say(e, "x"),
        };
        let (id, name) = (o.bundle.id.clone(), short(&o.bundle.label()));
        let v = json!({"id": id, "to": "phone", "from": self.m.pc_id(), "name": name, "b": o.bundle.json(), "created": o.t});
        self.m.direct.extend(v.as_object().cloned());
        self.m.save_direct();
        self.say(&if small { format!("Envoi de {name}…") } else { format!("Envoi de {name} : en attente du téléphone…") });
        let small = if small { paths.to_vec() } else { Vec::new() };
        self.direct.outs.push(Sent { id, name, last: now, on: false, small });
        self.cmds.push(Cmd::Pass(pass::Do::Send(o)));
    }

    /// Une fois par seconde, et dès qu'un changement arrive.
    pub fn direct_tick(&mut self, now: f64) {
        self.now = now;
        if !self.m.sync_on() {
            for id in self.direct.outs.drain(..).map(|s| s.id).chain(self.direct.ins.drain().map(|i| i.0)) {
                self.cmds.push(Cmd::Pass(pass::Do::Stop(id)));
            }
            return;
        }
        if self.m.direct.is_empty() && self.direct.outs.is_empty() && self.direct.ins.is_empty() {
            return;
        }
        // Envois : ce que le téléphone en a dit, ou son silence.
        for s in std::mem::take(&mut self.direct.outs) {
            let said = of(&self.m, &s.id).map(|d| (d.s("state").to_string(), d.s("why").to_string()));
            let (text, icon) = match &said {
                Some((st, _)) if st == "done" => (format!("{} envoyé au téléphone", s.name), "phone"),
                Some((st, why)) if st == "error" => (format!("{} non envoyé : {why}", s.name), "x"),
                None => (format!("{} : envoi annulé", s.name), "x"),
                _ if now - s.last <= if s.on { STALL } else if s.small.is_empty() { OPEN } else { SOON } => {
                    self.direct.outs.push(s);
                    continue;
                }
                // Pas là, ou parti en route : le relais les garde jusqu'à son retour.
                _ if !s.small.is_empty() => {
                    self.cmds.push(Cmd::Pass(pass::Do::Stop(s.id.clone())));
                    self.direct_drop(&s.id);
                    self.cmds.push(Cmd::Store(s.small));
                    continue;
                }
                _ => {
                    let why = if s.on { "la connexion avec le téléphone est perdue" } else { "le téléphone ne répond pas. Au-delà de 100 Mo, il doit être allumé et connecté" };
                    (format!("{} non envoyé : {why}", s.name), "x")
                }
            };
            self.cmds.push(Cmd::Pass(pass::Do::Stop(s.id.clone())));
            self.direct_drop(&s.id);
            self.direct_say(text, icon);
        }
        // Annonces d'un dock fermé en plein envoi : plus personne derrière.
        let me = self.m.pc_id();
        let dead = |d: &Map<String, Value>, s: &Direct| d.s("from") == me && !s.outs.iter().any(|o| o.id == d.s("id"));
        if self.m.direct.iter().any(|d| dead(d, &self.direct)) {
            let s = &self.direct;
            self.m.direct.retain(|d| !dead(d, s));
            self.m.save_direct();
        }
        // Réceptions annulées sur le téléphone.
        let gone: Vec<String> = self.direct.ins.keys().filter(|id| of(&self.m, id).is_none()).cloned().collect();
        for id in gone {
            let name = self.direct.ins.remove(&id).unwrap_or_default();
            self.cmds.push(Cmd::Pass(pass::Do::Stop(id)));
            self.direct_say(format!("{name} : envoi annulé sur le téléphone"), "x");
        }
        // Nouvelles annonces pour un PC : le premier qui ouvre le passage les reçoit.
        let old = crate::clock::now_ms() - DAY;
        let new = |d: &&Map<String, Value>| d.s("to") == "pc" && d.s("state").is_empty() && d.i("created") > old && !self.direct.seen.contains(d.s("id"));
        let new: Vec<_> = self.m.direct.iter().filter(new).cloned().collect();
        for d in new {
            let id = d.s("id").to_string();
            self.direct.seen.insert(id.clone());
            let Some(b) = d.get("b").and_then(Bundle::read).filter(|b| b.id == id) else { continue };
            self.direct.ins.insert(id, short(&b.label()));
            self.cmds.push(Cmd::Pass(pass::Do::Get(In { bundle: b, from: String::new(), t: d.i("created") })));
        }
    }

    /// Nouvelles d'un passage ; rendues telles quelles si ce n'est pas l'un des nôtres. Sinon, les fichiers reçus.
    pub fn direct_pass(&mut self, id: &str, n: pass::News, now: f64) -> Result<Vec<PathBuf>, pass::News> {
        if let Some(s) = self.direct.outs.iter_mut().find(|s| s.id == id) {
            match n {
                pass::News::Pct(p) => {
                    (s.last, s.on) = (now, true);
                    let name = s.name.clone();
                    self.phone_sending(&name, p, now);
                }
                pass::News::Failed(e) => {
                    self.direct.outs.retain(|s| s.id != id);
                    self.direct_drop(id);
                    self.direct_say(e, "x");
                }
                pass::News::Done(_) => {}
            }
            return Ok(Vec::new());
        }
        let Some(name) = self.direct.ins.get(id).cloned() else { return Err(n) };
        self.now = now;
        self.next = now;
        match n {
            pass::News::Pct(p) => {
                let text = format!("Réception de {name} · {p} %");
                match &mut self.toast {
                    Some(t) if p > 0 && t.0.starts_with("Réception de ") => *t = (text, now - 1.0),
                    _ => self.say(&text),
                }
                Ok(Vec::new())
            }
            pass::News::Done(paths) => {
                self.direct.ins.remove(id);
                self.direct_state(id, "done", "");
                self.direct_say(format!("Reçu du téléphone : {name}"), "phone");
                Ok(paths)
            }
            pass::News::Failed(e) => {
                self.direct.ins.remove(id);
                // Un autre PC du compte a été plus rapide : c'est lui qui répondra.
                if !e.contains(pass::TAKEN) {
                    self.direct_state(id, "error", e.rsplit(" : ").next().unwrap_or(&e));
                    self.direct_say(e, "x");
                }
                Ok(Vec::new())
            }
        }
    }

    fn direct_state(&mut self, id: &str, state: &str, why: &str) {
        if let Some(d) = self.m.direct.iter_mut().find(|d| d.s("id") == id) {
            d.insert("state".into(), json!(state));
            d.insert("why".into(), json!(why));
            self.m.save_direct();
        }
    }
    fn direct_drop(&mut self, id: &str) {
        self.m.direct.retain(|d| d.s("id") != id);
        self.m.save_direct();
    }
    fn direct_say(&mut self, text: String, icon: &'static str) {
        if self.state.open() {
            self.say(&text);
        } else {
            self.notice(text, icon, Tab::Today, None);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Store;

    fn passes(ui: &mut Ui) -> Vec<pass::Do> {
        std::mem::take(&mut ui.cmds).into_iter().filter_map(|c| if let Cmd::Pass(d) = c { Some(d) } else { None }).collect()
    }

    #[test]
    fn gros_fichiers_avec_le_telephone() {
        let dir = std::env::temp_dir().join(format!("aeria-direct-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut ui = Ui::new(Model::load(Store::at(dir.clone())));
        ui.m.sync_start(false);
        let file = dir.join("film.mp4");
        std::fs::write(&file, "contenu").unwrap();
        let send = |ui: &mut Ui, now: f64| {
            ui.direct_send(&[file.clone()], false, now);
            let d = passes(ui);
            assert!(matches!(&d[..], [pass::Do::Send(_)]));
            ui.m.direct.last().unwrap().s("id").to_string()
        };

        // Reçu par le téléphone : il l'écrit, l'annonce disparaît.
        let id = send(&mut ui, 0.0);
        assert_eq!(Bundle::read(&ui.m.direct[0]["b"]).unwrap().id, id);
        ui.direct_tick(30_000.0);
        assert!(ui.direct_pass(&id, pass::News::Pct(10), 50_000.0).is_ok());
        ui.direct_tick(150_000.0);
        assert!(passes(&mut ui).is_empty(), "commencé : on lui laisse plus de temps");
        ui.direct_state(&id, "done", "");
        ui.direct_tick(151_000.0);
        assert!(matches!(&passes(&mut ui)[..], [pass::Do::Stop(_)]) && ui.m.direct.is_empty() && ui.direct.outs.is_empty());

        // Personne en face.
        send(&mut ui, 0.0);
        ui.direct_tick(OPEN + 1.0);
        assert!(matches!(&passes(&mut ui)[..], [pass::Do::Stop(_)]) && ui.m.direct.is_empty());

        // Petit fichier : le relais prend vite la suite, sauf si le téléphone a déjà ouvert le passage.
        let store = |ui: &mut Ui| std::mem::take(&mut ui.cmds).into_iter().any(|c| c == Cmd::Store(vec![file.clone()]));
        for open in [false, true] {
            ui.direct_drop_files(vec![file.clone()], 0.0);
            let id = ui.m.direct[0].s("id").to_string();
            assert!(!store(&mut ui));
            if open {
                ui.direct_pass(&id, pass::News::Pct(0), 5_000.0).unwrap();
            }
            ui.direct_tick(SOON + 1.0);
            assert_eq!((store(&mut ui), ui.m.direct.is_empty()), (!open, !open));
            ui.direct_tick(STALL + 6_000.0);
            assert_eq!((store(&mut ui), ui.m.direct.is_empty()), (open, true));
        }

        // Dock relancé en plein envoi : son annonce ne traîne pas.
        send(&mut ui, 0.0);
        ui.direct = Direct::default();
        ui.direct_tick(1.0);
        assert!(ui.m.direct.is_empty());

        // Du téléphone : pris une fois, puis dit.
        let b = Out::new("0a0b0c0d", "", &[file.clone()]).unwrap().bundle;
        let v = json!({"id": b.id, "to": "pc", "from": "tel", "b": b.json(), "created": crate::clock::now_ms()});
        ui.m.direct.push(v.as_object().unwrap().clone());
        ui.direct_tick(2.0);
        ui.direct_tick(3.0);
        assert!(matches!(&passes(&mut ui)[..], [pass::Do::Get(i)] if i.from.is_empty() && i.bundle == b));
        assert_eq!(ui.direct_pass(&b.id, pass::News::Done(vec!["x".into()]), 4.0).unwrap().len(), 1);
        assert_eq!(ui.m.direct[0].s("state"), "done");
        assert!(ui.direct_pass(&b.id, pass::News::Pct(1), 5.0).is_err(), "fini : plus à nous");

        // Un autre PC l'a pris : silence. Annulé sur le téléphone : on arrête.
        for (other, stops) in [(true, 0), (false, 1)] {
            ui.direct = Direct::default();
            ui.m.direct = vec![v.as_object().unwrap().clone()];
            ui.direct_tick(6.0);
            passes(&mut ui);
            if other {
                ui.direct_pass(&b.id, pass::News::Failed(format!("film.mp4 non reçu : {}", pass::TAKEN)), 7.0).unwrap();
                assert!(ui.m.direct[0].s("state").is_empty());
            }
            ui.m.direct.clear();
            ui.direct_tick(8.0);
            assert_eq!(passes(&mut ui).len(), stops);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
