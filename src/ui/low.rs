//! Batterie du téléphone faible (liste synchronisée `phoneLow`, écrite par `PhoneBattery.kt`) : une ligne dans la
//! pastille à 20 %, puis une alerte rouge avec un son à 10 %, qui reste jusqu'à « OK » ou au branchement.
//! Rien ne se montre tant que personne n'est devant le PC.

use super::mini::Ask;
use super::*;

/// Au-delà, l'annonce n'apprend plus rien : téléphone éteint, ou rechargé sans réseau.
const OLD: i64 = 3 * 3_600_000;
/// Le niveau exact n'est affiché que s'il est récent.
const FRESH: i64 = 15 * 60_000;
/// Un câble qui bouge ne fait pas répéter la même alerte.
const AGAIN: i64 = 30 * 60_000;
/// Temps pendant lequel l'alerte passe devant une appli en plein écran (ms).
const FRONT: f64 = 10_000.0;

#[derive(Default)]
pub(super) struct Low {
    /// dernière annonce montrée, par téléphone : palier et heure
    told: HashMap<String, (i64, i64)>,
    /// téléphone de l'alerte affichée, et depuis quand
    ask: Option<(String, f64)>,
}

impl Low {
    /// Ce qui attendait déjà au lancement a été dit avant.
    pub fn new(m: &Model) -> Low {
        Low { told: m.phone_low.iter().map(|p| (p.s("id").into(), (p.i("step"), p.i("created")))).collect(), ask: None }
    }
}

impl Ui {
    /// Une fois par seconde.
    pub(super) fn low_tick(&mut self) {
        let on = self.m.settings.phone_low && self.m.sync_on();
        let wall = self.wall;
        let live: Vec<_> = self.m.phone_low.iter().filter(|p| on && wall - p.i("created") < OLD).cloned().collect();
        if self.low.ask.as_ref().is_some_and(|(id, _)| !live.iter().any(|p| p.s("id") == id && p.i("step") == 10)) {
            self.low.ask = None;
        }
        if self.away {
            return;
        }
        for p in live {
            let (id, step, at) = (p.s("id").to_string(), p.i("step"), p.i("created"));
            if self.low.told.get(&id).is_some_and(|(s, t)| *s <= step && at - t < AGAIN) {
                continue;
            }
            if step == 10 {
                self.drop_offer();
                self.low.ask = Some((id.clone(), self.now));
                self.marks.insert(key("low-in", &id), self.now);
                self.cmds.push(Cmd::Chime);
            } else {
                // Une ligne discrète : elle attend que la pastille soit libre.
                if self.state.open() || self.notice.is_some() {
                    continue;
                }
                let level = if wall - at < FRESH { format!("à {} %", p.i("level")) } else { "sous 20 %".into() };
                self.notice(format!("Téléphone {level} : pense à le charger"), "battery", Tab::Today, None);
            }
            self.low.told.insert(id, (step, at));
        }
    }

    pub(super) fn low_shown(&self) -> bool {
        self.low.ask.is_some()
    }
    /// Elle vient d'arriver.
    pub(super) fn low_new(&self) -> bool {
        self.low.ask.as_ref().is_some_and(|(_, t)| self.now - t < FRONT)
    }
    pub(super) fn low_ok(&mut self) {
        self.low.ask = None;
        self.cmds.push(Cmd::Mini);
    }

    pub(super) fn low_ask(&self) -> Option<Ask> {
        let (id, _) = self.low.ask.as_ref()?;
        let p = self.m.phone_low.iter().find(|p| p.s("id") == id)?;
        let level = if self.wall - p.i("created") < FRESH { format!("{} %", p.i("level")) } else { "Moins de 10 %".into() };
        let name: String = p.s("name").chars().filter(|c| !c.is_control()).take(24).collect();
        Some(Ask {
            key: key("low-in", id),
            icon: "battery",
            face: None,
            title: "Téléphone presque vide".into(),
            detail: if name.is_empty() { level } else { format!("{level} · {name}") },
            red: true,
            buttons: vec![("OK", Act::LowOk)],
            left: None,
            level: None,
            big: false,
        })
    }

    /// Téléphone inventé, pour les captures.
    #[cfg(feature = "shot")]
    pub fn low_demo(&mut self, step: i64, ms: f64) {
        self.now = ms;
        self.low = Low::default();
        self.notice = None;
        self.m.phone_low.clear();
        if step == 0 {
            return;
        }
        let now = crate::clock::now_ms();
        self.m.phone_low = vec![demo("t", step, now)];
        if !self.m.sync_on() {
            self.m.sync_start(false);
        }
        self.wall = now;
        self.low_tick();
    }
}

#[cfg(any(test, feature = "shot"))]
fn demo(id: &str, step: i64, at: i64) -> serde_json::Map<String, serde_json::Value> {
    let v = serde_json::json!({"id": id, "name": "Pixel 9", "level": step, "step": step, "created": at});
    v.as_object().unwrap().clone()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Store;

    #[test]
    fn telephone_faible_dans_la_pastille() {
        let dir = std::env::temp_dir().join(format!("aeria-batterie-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut ui = Ui::new(Model::load(Store::at(dir.clone())));
        ui.m.sync_start(false);
        ui.set_state(State::Mini, 1e5);
        let (t0, chime) = (crate::clock::now_ms(), |ui: &mut Ui| std::mem::take(&mut ui.cmds).contains(&Cmd::Chime));
        let at = |ui: &mut Ui, min: i64| {
            ui.wall = t0 + min * 60_000;
            ui.now = 1e5 + min as f64 * 60_000.0;
            ui.low_tick();
        };

        // 20 % : personne devant le PC, l'annonce attend ; puis une ligne, sans son, une seule fois.
        ui.m.phone_low = vec![demo("t", 20, t0)];
        ui.away = true;
        at(&mut ui, 1);
        assert!(!ui.has_notice());
        ui.away = false;
        at(&mut ui, 2);
        assert!(ui.has_notice() && !ui.pill_has_buttons() && !chime(&mut ui));
        ui.drop_notice();
        at(&mut ui, 3);
        assert!(!ui.has_notice());

        // 10 % : alerte avec un son, qui reste.
        ui.m.phone_low = vec![demo("t", 10, t0 + 4 * 60_000)];
        at(&mut ui, 4);
        assert!(chime(&mut ui) && ui.has_notice() && ui.pill_has_buttons() && ui.wants_mini());
        assert_eq!(ui.low_ask().unwrap().detail, "10 % · Pixel 9");
        at(&mut ui, 25);
        assert!(!chime(&mut ui) && !ui.has_notice() && ui.pill_has_buttons());
        assert_eq!(ui.low_ask().unwrap().detail, "Moins de 10 % · Pixel 9");
        ui.click(Act::LowOk);
        at(&mut ui, 26);
        assert!(!ui.low_shown() && !ui.wants_mini());

        // Débranché de nouveau : pas deux fois en une demi-heure ; branché, l'alerte s'efface.
        ui.m.phone_low = vec![demo("t", 10, t0 + 27 * 60_000)];
        at(&mut ui, 27);
        assert!(!ui.low_shown());
        ui.m.phone_low = vec![demo("t", 10, t0 + 60 * 60_000)];
        at(&mut ui, 60);
        assert!(ui.low_shown());
        ui.m.phone_low.clear();
        at(&mut ui, 61);
        assert!(!ui.low_shown());

        // Trop vieux, ou réglage coupé : rien.
        ui.m.phone_low = vec![demo("u", 10, t0)];
        at(&mut ui, 181);
        assert!(!ui.low_shown());
        ui.m.set("phoneLow", false);
        ui.m.phone_low = vec![demo("v", 10, t0 + 182 * 60_000)];
        at(&mut ui, 182);
        assert!(!ui.low_shown());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
