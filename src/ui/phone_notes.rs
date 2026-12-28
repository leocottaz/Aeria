//! Notifications du téléphone et codes reçus par SMS ou WhatsApp, envoyés par `PhoneNotes.kt` par le canal éphémère du
//! relais. Une notification prend la carte des autres applis (`got_note`) ; un code reste 2 minutes, avec « Copier ».
//! Un code n'est jamais écrit sur le disque, et la copie s'efface seule (`Cmd::Secret`).

use super::mini::Ask;
use super::*;
use crate::appnotifs::Note;
use serde_json::{json, Value};

/// Un code ne sert plus à grand-chose au-delà (ms). Compté depuis son arrivée ici : l'horloge du téléphone peut avancer.
const KEEP: f64 = 120_000.0;
/// Temps d'affichage de « Copié ».
const DONE: f64 = 2200.0;
/// Temps pendant lequel il passe devant une appli en plein écran.
const FRONT: f64 = 10_000.0;

struct Code {
    /// notification du téléphone
    id: String,
    code: String,
    /// « Code WhatsApp »
    what: String,
    /// expéditeur
    from: String,
    born: f64,
    /// quand il a pu être vu : il attend que quelqu'un soit devant le PC
    shown: Option<f64>,
    copied: Option<f64>,
}

#[derive(Default)]
pub(super) struct PhoneNotes {
    code: Option<Code>,
}

impl PhoneNotes {
    /// Un code est à l'écran.
    pub fn busy(&self) -> bool {
        self.code.as_ref().is_some_and(|c| c.shown.is_some())
    }
}

/// Texte d'une ligne venu du téléphone.
fn line(v: &Value, k: &str, max: usize) -> String {
    let t: String = v[k].as_str().unwrap_or_default().chars().map(|c| if c.is_control() { ' ' } else { c }).take(max).collect();
    t.trim().to_string()
}

/// « 482913 » se lit mieux « 482 913 ». L'affichage seulement : la copie reste d'un bloc.
fn spaced(code: &str) -> String {
    let n = code.len();
    if !matches!(n, 6 | 8) || !code.bytes().all(|b| b.is_ascii_digit()) {
        return code.into();
    }
    format!("{} {}", &code[..n / 2], &code[n / 2..])
}

impl Ui {
    /// Message du téléphone, déjà déchiffré.
    pub fn phone_note(&mut self, v: &Value, now: f64) {
        self.now = now;
        let id = v["id"].as_str().unwrap_or_default().to_string();
        if id.is_empty() || !self.m.sync_on() {
            return;
        }
        match v["do"].as_str() {
            Some("note") => {}
            // Lue ou effacée sur le téléphone, ou fermée sur un autre PC du compte.
            Some("gone" | "close") => {
                if self.phone_notes.code.as_ref().is_some_and(|c| c.id == id && c.copied.is_none()) {
                    self.drop_code();
                }
                if self.notice_phone().is_some_and(|p| p == id) {
                    self.drop_notice();
                }
                return;
            }
            _ => return,
        }
        let s = &self.m.settings;
        let (notes, codes, full) = (s.phone_notes, s.phone_codes, s.phone_notes_text);
        let (app, title, text) = (line(v, "app", 40), line(v, "title", 120), line(v, "text", 400));
        let code = line(v, "code", 24);
        let chat = v["pkg"].as_str().is_some_and(|p| p.starts_with("com.whatsapp"));
        let what = if chat { "Code WhatsApp" } else { "Code reçu par SMS" };
        if codes && !code.is_empty() {
            self.drop_offer();
            self.drop_notice();
            self.phone_notes.code = Some(Code { id, code, what: what.into(), from: title, born: now, shown: None, copied: None });
            if self.state.open() {
                self.say(&format!("{what} : à copier dans la pastille, une fois le dock rangé"));
            }
            self.code_tick();
            self.cmds.push(Cmd::Mini);
            self.next = now;
            return;
        }
        // Un code sans son message : l'appli n'est pas cochée sur le téléphone, et les codes sont coupés ici.
        if self.away || (!code.is_empty() && text.is_empty()) {
            return;
        }
        let icon = crate::photo::png(v["icon"].as_str().unwrap_or_default(), 72);
        let note = Note { app, title, text, icon, phone: id, ..Default::default() };
        if v["hidden"].as_bool() == Some(true) {
            if codes {
                self.show_note(Note { title: what.into(), text: "Android l'a masqué : regarde ton téléphone".into(), ..note }, true);
            }
        } else if notes && !(note.title.is_empty() && note.text.is_empty()) {
            self.show_note(note, full);
        }
    }

    /// Une fois par seconde, et à l'arrivée d'un code.
    pub(super) fn code_tick(&mut self) {
        let Some(c) = &mut self.phone_notes.code else { return };
        let done = c.copied.is_some_and(|t| self.now - t >= DONE);
        if done || self.now - c.born >= KEEP || !self.m.settings.phone_codes || !self.m.sync_on() {
            return self.drop_code();
        }
        if c.shown.is_none() && !self.away {
            c.shown = Some(self.now);
            self.marks.insert(key("alarm-in", "code"), self.now);
            self.cmds.extend([Cmd::Chime, Cmd::Mini]);
        }
    }

    fn drop_code(&mut self) {
        self.phone_notes.code = None;
        self.cmds.push(Cmd::Mini);
    }

    /// Un code attend que quelqu'un revienne devant le PC.
    pub fn code_waits(&self) -> bool {
        self.phone_notes.code.as_ref().is_some_and(|c| c.shown.is_none())
    }
    pub(super) fn code_shown(&self) -> bool {
        self.phone_notes.busy()
    }
    /// Il vient d'arriver.
    pub(super) fn code_new(&self) -> bool {
        self.phone_notes.code.as_ref().and_then(|c| c.shown).is_some_and(|t| self.now - t < FRONT)
    }

    pub(super) fn code_copy(&mut self) {
        let Some(c) = self.phone_notes.code.as_mut().filter(|c| c.copied.is_none()) else { return };
        c.copied = Some(self.now);
        self.cmds.push(Cmd::Secret(c.code.clone()));
        self.cmds.push(Cmd::Mini);
        self.marks.insert(key("alarm-in", "code"), self.now);
    }

    /// Fermé ici : il disparaît aussi du téléphone.
    pub(super) fn code_close(&mut self) {
        if let Some(c) = self.phone_notes.code.take() {
            self.phone_close(c.id);
            self.cmds.push(Cmd::Mini);
        }
    }

    pub(super) fn phone_close(&mut self, id: String) {
        self.cmds.push(Cmd::Phone(json!({"do": "close", "id": id, "t": crate::clock::now_ms()})));
    }

    /// Avant chaque image : « Copié » s'efface à l'heure, le trait du temps restant avance.
    pub(super) fn run_code(&mut self) {
        let Some(c) = &self.phone_notes.code else { return };
        let wait = c.copied.map_or(1000.0, |t| (t + DONE - self.now).max(0.0) + 1.0);
        if c.copied.is_some() {
            self.code_tick();
        }
        if self.state == State::Mini {
            self.soon(wait);
        }
    }

    pub(super) fn code_ask(&self) -> Option<Ask> {
        let c = self.phone_notes.code.as_ref().filter(|c| c.shown.is_some())?;
        let full = self.m.settings.phone_notes_text;
        let ask = Ask { key: key("alarm-in", "code"), icon: "key", face: None, title: String::new(), detail: String::new(), red: false, buttons: vec![], left: None, level: None, big: false };
        if c.copied.is_some() {
            return Some(Ask { icon: "check", title: "Code copié".into(), detail: "Effacé du presse-papiers dans 2 min".into(), ..ask });
        }
        let code = spaced(&c.code);
        Some(Ask {
            title: if full { code } else { code.chars().map(|c| if c == ' ' { ' ' } else { '•' }).collect() },
            detail: if full && !c.from.is_empty() { format!("{} · {}", c.what, c.from) } else { c.what.clone() },
            buttons: vec![("Copier", Act::CodeCopy), ("Fermer", Act::CodeClose)],
            left: Some((1.0 - (self.now - c.born) / KEEP).clamp(0.0, 1.0) as f32),
            big: true,
            ..ask
        })
    }

    /// Messages inventés, pour les captures.
    #[cfg(feature = "shot")]
    pub fn phone_note_demo(&mut self, name: &str, now: f64) {
        self.phone_notes = PhoneNotes::default();
        self.notice = None;
        if !self.m.sync_on() {
            self.m.sync_start(false);
        }
        self.m.set("phoneNotesText", name != "phone-code-hidden");
        let v = match name {
            "phone-note" => json!({"do": "note", "id": "n", "app": "Messages", "title": "Camille (exemple)", "text": "Je pars dans dix minutes, tu veux que je passe te prendre ?"}),
            "phone-masked" => json!({"do": "note", "id": "m", "app": "Messages", "hidden": true}),
            "phone-none" => return,
            _ => json!({"do": "note", "id": "c", "app": "WhatsApp", "pkg": "com.whatsapp", "title": "Boutique (exemple)", "code": "482913"}),
        };
        self.phone_note(&v, now);
        if name == "phone-code-done" {
            self.code_copy();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Store;

    fn bench(name: &str) -> (Ui, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("aeria-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut ui = Ui::new(Model::load(Store::at(dir.clone())));
        ui.m.sync_start(false);
        ui.set_state(State::Mini, 1e5);
        ui.cmds.clear();
        (ui, dir)
    }
    fn code(id: &str) -> Value {
        json!({"do": "note", "id": id, "app": "Messages", "pkg": "sms", "title": "Banque", "text": "", "code": "482913"})
    }
    fn close(id: &str, ui: &mut Ui) -> bool {
        std::mem::take(&mut ui.cmds).iter().any(|c| matches!(c, Cmd::Phone(v) if v["do"] == "close" && v["id"] == id))
    }

    #[test]
    fn code_recu_copie_ferme() {
        let (mut ui, dir) = bench("code-recu");
        ui.phone_note(&code("a"), 1e5);
        assert!(ui.wants_mini() && ui.has_notice() && ui.pill_has_buttons() && ui.cmds.contains(&Cmd::Chime));
        let a = ui.code_ask().unwrap();
        assert_eq!((a.title.as_str(), a.detail.as_str()), ("482 913", "Code reçu par SMS · Banque"));
        ui.click(Act::CodeCopy);
        assert!(ui.cmds.contains(&Cmd::Secret("482913".into())), "copié d'un bloc");
        assert!(ui.code_ask().unwrap().title == "Code copié" && !close("a", &mut ui));
        ui.tick(1e5 + 3000.0);
        assert!(!ui.wants_mini());

        // Fermé ici : effacé là-bas. Effacé là-bas : fermé ici.
        ui.phone_note(&code("b"), 2e5);
        ui.click(Act::CodeClose);
        assert!(!ui.wants_mini() && close("b", &mut ui));
        ui.phone_note(&code("c"), 2e5);
        ui.phone_note(&json!({"do": "gone", "id": "autre"}), 2e5);
        assert!(ui.code_shown());
        ui.phone_note(&json!({"do": "gone", "id": "c"}), 2e5);
        assert!(!ui.wants_mini() && !close("c", &mut ui));
        ui.phone_note(&code("c"), 2e5);
        ui.phone_note(&json!({"do": "close", "id": "c"}), 2e5);
        assert!(!ui.wants_mini() && !close("c", &mut ui), "fermé sur l'autre PC");

        // Contenu caché (écran partagé) : ni code ni expéditeur, mais la copie marche.
        ui.m.set("phoneNotesText", false);
        ui.phone_note(&code("d"), 3e5);
        let a = ui.code_ask().unwrap();
        assert_eq!((a.title.as_str(), a.detail.as_str()), ("••• •••", "Code reçu par SMS"));
        ui.click(Act::Pill);
        assert!(ui.cmds.contains(&Cmd::Secret("482913".into())));

        // Rien sur le disque.
        ui.flush();
        fn all(d: &std::path::Path, out: &mut Vec<u8>) {
            for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
                if e.path().is_dir() { all(&e.path(), out) } else { out.extend(std::fs::read(e.path()).unwrap_or_default()) }
            }
        }
        let mut disk = Vec::new();
        all(&dir, &mut disk);
        assert!(!disk.is_empty() && !String::from_utf8_lossy(&disk).contains("482913"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn code_attend_puis_expire() {
        let (mut ui, dir) = bench("code-attend");
        ui.away = true;
        ui.phone_note(&code("a"), 1e5);
        assert!(ui.code_waits() && !ui.wants_mini() && !ui.cmds.contains(&Cmd::Chime));
        ui.away = false;
        ui.tick(1e5 + 60_000.0);
        assert!(ui.code_shown() && ui.cmds.contains(&Cmd::Chime));
        ui.tick(1e5 + 119_000.0);
        assert!(ui.code_shown() && !ui.has_notice(), "ne passe plus devant le plein écran");
        ui.tick(1e5 + 120_000.0);
        assert!(!ui.wants_mini() && !close("a", &mut ui));

        // Coupé, ou synchro arrêtée : rien.
        ui.m.set("phoneCodes", false);
        ui.phone_note(&code("b"), 3e5);
        ui.phone_note(&json!({"do": "note", "id": "m", "app": "Messages", "hidden": true}), 3e5);
        assert!(!ui.wants_mini());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn notification_dans_la_pastille() {
        let (mut ui, dir) = bench("notif-tel");
        let note = json!({"do": "note", "id": "n", "app": "Messages", "title": "Camille", "text": "Tu viens\n?", "icon": "pas une image"});
        ui.away = true;
        ui.phone_note(&note, 1e5);
        assert!(!ui.has_notice(), "personne devant le PC");
        ui.away = false;
        // Indépendant du réglage des applis de Windows.
        ui.m.set("appNotifs", false);
        ui.phone_note(&note, 1e5);
        assert!(ui.has_notice() && ui.notice_phone() == Some("n"));
        // Un clic la ferme, ici et sur le téléphone, sans ouvrir le dock.
        ui.click(Act::Pill);
        assert!(!ui.has_notice() && close("n", &mut ui) && ui.state == State::Mini);
        ui.phone_note(&note, 1e5);
        ui.phone_note(&json!({"do": "gone", "id": "n"}), 1e5);
        assert!(!ui.has_notice());
        // Un code passe devant la notification ; celle d'après attend derrière lui.
        ui.phone_note(&note, 1e5);
        ui.phone_note(&code("c"), 1e5);
        assert!(!ui.notice_phone().is_some() && ui.code_shown());
        ui.phone_note(&note, 1e5);
        ui.click(Act::Pill);
        assert!(ui.cmds.contains(&Cmd::Secret("482913".into())) && ui.notice_phone() == Some("n"));
        ui.drop_notice();
        ui.m.set("phoneNotes", false);
        ui.phone_note(&note, 2e5);
        assert!(!ui.has_notice());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `AERIA_RELAY_TEST=127.0.0.1:8480 AERIA_DATA=<dossier> cargo test telephone_vrai_relais -- --ignored`.
    #[test]
    #[ignore]
    fn telephone_vrai_relais() {
        let host = std::env::var("AERIA_RELAY_TEST").expect("AERIA_RELAY_TEST");
        let (mut ui, dir) = bench("tel-relais");
        crate::relay::phone_bench(&host, |pc, phone| {
            phone(code("a"));
            let (v, late) = pc();
            assert!(late < 1.0, "{late} s");
            ui.phone_note(&v, 1e5);
            ui.click(Act::CodeClose);
            ui.cmds.drain(..).find_map(|c| if let Cmd::Phone(v) = c { Some(v) } else { None }).unwrap()
        });
        let _ = std::fs::remove_dir_all(&dir);
    }
}
