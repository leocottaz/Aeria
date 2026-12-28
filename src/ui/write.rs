//! « Dis-le, c'est écrit » dans la pastille : écoute, rédaction, puis « Annuler » et « Refaire ». Elle passe devant
//! tout le reste. Le travail est dans `crate::write`.

use super::mini::Ask;
use super::*;
use crate::write::{Do, Signal, Step};

enum Phase {
    Hearing,
    Reading,
    Writing(String),
    /// vrai : à la place d'une sélection
    Done(bool),
    /// pas collé : texte, raison
    Ready(String, &'static str),
    Undone,
    Copied,
    Failed(String),
    Nothing,
}

pub(super) struct Write {
    phase: Phase,
    /// niveau du micro, 0 à 1, adouci
    level: f32,
    /// temps restant (ms), hors survol ; `None` : tant que le travail dure
    left: Option<f64>,
    seen: Option<f64>,
}

fn time(p: &Phase) -> Option<f64> {
    match p {
        Phase::Hearing | Phase::Reading | Phase::Writing(_) => None,
        Phase::Done(_) => Some(8000.0),
        Phase::Ready(..) => Some(20_000.0),
        Phase::Failed(_) => Some(5000.0),
        Phase::Undone | Phase::Copied | Phase::Nothing => Some(2200.0),
    }
}

impl Ui {
    pub fn writing(&self) -> bool {
        self.write.is_some()
    }

    fn write_phase(&mut self, phase: Phase) {
        let left = time(&phase);
        self.write = Some(Write { phase, level: 0.0, left, seen: None });
        self.marks.insert(key("alarm-in", "ecrire"), self.now);
        self.cmds.push(Cmd::Mini);
        self.next = self.now;
        // Dock resté ouvert : la pastille ne se voit pas.
        if self.state.open() {
            if let Some(a) = self.write_ask() {
                self.say(&a.title);
            }
        }
    }

    pub(super) fn write_close(&mut self) {
        if self.write.take().is_some() {
            self.cmds.push(Cmd::Write(Do::Forget));
            self.cmds.push(Cmd::Mini);
            self.next = self.now;
        }
    }

    /// Ce que fait la touche.
    pub fn write_signal(&mut self, s: Signal, now: f64) {
        self.now = now;
        match s {
            Signal::Started => {
                self.drop_offer();
                self.write_phase(Phase::Hearing);
            }
            Signal::Level(l) => {
                if let Some(w) = &mut self.write {
                    w.level += (l - w.level) * 0.4;
                }
            }
            Signal::Released => self.write_phase(Phase::Reading),
            Signal::Cancelled => self.write_close(),
            Signal::Typed if matches!(self.write, Some(Write { phase: Phase::Done(_), .. })) => self.write_close(),
            Signal::Typed => {}
        }
    }

    /// Avancement du travail.
    pub fn write_step(&mut self, s: Step, now: f64) {
        self.now = now;
        self.write_phase(match s {
            Step::Writing(said) => Phase::Writing(said),
            Step::Done(p) => Phase::Done(p.selection.is_some()),
            Step::Ready(text, why) => Phase::Ready(text, why),
            Step::Undone => Phase::Undone,
            Step::Failed(e) => Phase::Failed(e),
            Step::Nothing(false) => Phase::Nothing,
            Step::Nothing(true) | Step::Stopped => return self.write_close(),
        });
    }

    pub(super) fn write_click(&mut self, label: &str) {
        match label {
            "Arrêter" => {
                self.cmds.push(Cmd::Write(Do::Stop));
                self.write_close();
            }
            "Annuler" | "Refaire" => {
                self.cmds.push(Cmd::Write(if label == "Annuler" { Do::Undo } else { Do::Redo }));
                if let Some(w) = &mut self.write {
                    w.left = None; // le résultat arrive
                }
            }
            _ => {
                let Some(Write { phase: Phase::Ready(text, _), .. }) = &self.write else { return };
                self.cmds.push(Cmd::Copy(text.clone()));
                self.write_phase(Phase::Copied);
            }
        }
    }

    /// Clic à côté des boutons : referme ce qui attendait.
    pub(super) fn write_dismiss(&mut self) {
        if self.write.as_ref().is_some_and(|w| w.left.is_some()) {
            self.write_close();
        }
    }

    pub(super) fn run_write(&mut self) {
        let hovered = self.is_hover(&Act::Pill);
        let (now, mini) = (self.now, self.state == State::Mini);
        let Some(w) = &mut self.write else { return };
        let last = std::mem::replace(&mut w.seen, Some(now));
        if let (Some(left), Some(last)) = (&mut w.left, last) {
            if !(mini && hovered) {
                *left -= now - last;
            }
        }
        if w.left.is_some_and(|l| l <= 0.0) {
            self.write_close();
        } else if mini {
            self.soon(if self.m.settings.reduce { 250.0 } else { 33.0 });
        }
    }

    pub(super) fn write_ask(&self) -> Option<Ask> {
        let w = self.write.as_ref()?;
        let key_name = crate::write::key_name(self.m.settings.voice_write_key);
        let (icon, title, detail, labels): (_, String, String, &[&'static str]) = match &w.phase {
            Phase::Hearing => ("mic", "J'écoute…".into(), format!("Relâche {key_name} pour envoyer"), &[]),
            Phase::Reading => ("mic", "Je transcris…".into(), "Un instant".into(), &["Arrêter"]),
            Phase::Writing(said) => ("pen", "J'écris…".into(), format!("« {said} »"), &["Arrêter"]),
            Phase::Done(true) => ("check", "Sélection remplacée".into(), "Ctrl+Z marche aussi".into(), &["Annuler", "Refaire"]),
            Phase::Done(false) => ("check", "Texte écrit".into(), "Ctrl+Z marche aussi".into(), &["Annuler", "Refaire"]),
            Phase::Ready(_, why) => ("pen", why.to_string(), "Texte prêt, rien n'a été collé".into(), &["Copier"]),
            Phase::Undone => ("check", "C'est annulé".into(), "Ton texte est revenu".into(), &[]),
            Phase::Copied => ("check", "Copié".into(), "Colle-le où tu veux".into(), &[]),
            Phase::Failed(e) => ("x", "Je n'ai pas pu écrire".into(), e.clone(), &[]),
            Phase::Nothing => ("mic", "Je n'ai rien entendu".into(), format!("Garde {key_name} enfoncé en parlant"), &[]),
        };
        let left = time(&w.phase).zip(w.left).filter(|_| !labels.is_empty()).map(|(all, l)| (l / all).clamp(0.0, 1.0) as f32);
        let level = matches!(w.phase, Phase::Hearing).then_some(w.level);
        let buttons = labels.iter().map(|l| (*l, Act::Write(l))).collect();
        Some(Ask { key: key("alarm-in", "ecrire"), icon, face: None, title, detail, red: false, buttons, left, level, big: false })
    }

    /// Étapes inventées, pour les captures.
    #[cfg(feature = "shot")]
    pub fn write_demo(&mut self, name: &str, now: f64) {
        self.now = now;
        self.offers = Default::default();
        self.write_phase(match name {
            "write-hear" => Phase::Hearing,
            "write-work" => Phase::Writing("Dis à Paul que j'aurai vingt minutes de retard, ton pro".into()),
            "write-done" => Phase::Done(false),
            "write-swap" => Phase::Done(true),
            "write-ready" => Phase::Ready(String::new(), "Tu as changé de fenêtre"),
            "write-fail" => Phase::Failed("Ajoute une clé Groq dans Réglages › Aeria (mode Gratuit).".into()),
            _ => return self.write_close(),
        });
        if let Some(w) = &mut self.write {
            w.level = 0.7;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Store;

    #[test]
    fn deroule_de_la_pastille() {
        let dir = std::env::temp_dir().join(format!("aeria-ecrire-{}", std::process::id()));
        let mut ui = Ui::new(crate::model::Model::load(Store::at(dir.clone())));
        ui.set_state(State::Mini, 0.0);
        ui.write_signal(Signal::Started, 0.0);
        assert!(ui.writing() && ui.wants_mini() && ui.has_notice() && ui.pill_has_buttons());
        ui.now = 60_000.0;
        ui.run_write();
        assert!(ui.writing()); // l'écoute dure tant que la touche est tenue
        ui.write_signal(Signal::Released, 60_000.0);
        ui.write_step(Step::Ready("Bonjour".into(), "Tu as changé de fenêtre"), 61_000.0);
        ui.cmds.clear();
        ui.write_click("Copier");
        assert!(ui.cmds.contains(&Cmd::Copy("Bonjour".into())));
        ui.run_write();
        ui.now += 3000.0;
        ui.run_write();
        assert!(!ui.writing());
        // Taper après coup retire « Annuler », qui effacerait autre chose.
        ui.write_phase(Phase::Done(false));
        ui.write_signal(Signal::Typed, 70_000.0);
        assert!(!ui.writing() && ui.cmds.contains(&Cmd::Write(Do::Forget)));
        ui.write_step(Step::Nothing(true), 70_000.0);
        assert!(!ui.writing());
        let _ = std::fs::remove_dir_all(dir);
    }
}
