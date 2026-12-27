//! Ordres du téléphone (`PcOrders.kt`) : verrouiller ce PC, démarrer ou arrêter un de ses modes.
//!
//! Le téléphone ajoute à `pcOrders` `{id, do: "lock" | "mode" | "stop", mode, pc, created}` ; le PC visé (tous si
//! `pc` est vide) l'exécute et le retire : c'est la réponse. Le téléphone retire lui-même un ordre resté sans réponse.
//! Chaque PC se décrit dans `pcs` : `{id, name, mode, off, at}`, écrit seulement quand quelque chose change, ou une
//! fois par jour pour qu'un PC abandonné finisse par disparaître.

use super::*;
use serde_json::{json, Map, Value};

/// Un ordre plus vieux ne s'exécute pas : le PC qui se rallume ne doit pas se verrouiller une heure après.
const FRESH: i64 = 2 * 60_000;
const DAY: i64 = 86_400_000;

impl Ui {
    /// Une fois par seconde, et dès qu'un changement arrive.
    pub fn orders(&mut self, now: f64) {
        self.now = now;
        self.wall = crate::clock::now_ms();
        if !self.m.sync_on() {
            return;
        }
        let me = self.m.pc_id();
        let on = self.m.settings.phone_orders;
        let wall = self.wall;
        let mine = |o: &Map<String, Value>| (o.s("pc").is_empty() || o.s("pc") == me) && (wall - o.i("created")).abs() < FRESH;
        let mut todo = Vec::new();
        if on && self.m.pc_orders.iter().any(mine) {
            // Retirés d'abord : un ordre ne s'exécute qu'une fois, même si le dock s'arrête ici.
            todo = self.m.pc_orders.iter().filter(|o| mine(o)).cloned().collect();
            todo.sort_by_key(|o| o.i("created"));
            self.m.pc_orders_done(|o| mine(o));
        }
        for o in todo {
            self.order(o.s("do"), o.s("mode"));
        }
        self.m.pc_tell(&me, &crate::relay::device_name(), !on, wall, DAY);
    }

    fn order(&mut self, what: &str, id: &str) {
        let said = match what {
            "lock" => return self.cmds.push(Cmd::Steps(vec![("lock".into(), "now".into())])),
            // Déjà en cours : le refaire rouvrirait ses applis.
            "mode" if self.m.active.as_ref().is_some_and(|a| a.0 == id) => return,
            "mode" => match self.begin_mode(id) {
                Some(name) => format!("Mode « {name} » démarré depuis le téléphone"),
                None => return,
            },
            // L'écran du téléphone peut être en retard : seul le mode qu'il montrait est arrêté.
            "stop" if self.m.active.as_ref().is_some_and(|a| a.0 == id) => {
                let name = self.m.stop_mode().unwrap_or_default();
                self.mode_changed();
                format!("Mode « {} » arrêté depuis le téléphone", name.trim())
            }
            _ => return,
        };
        if self.state.open() {
            self.say(&said);
        } else {
            self.notice(said, "routine", Tab::Today, None);
        }
    }
}

impl Model {
    /// Identité de ce PC pour le téléphone, gardée avec ses données.
    pub(super) fn pc_id(&self) -> String {
        if let Some(Value::String(s)) = self.load_key("pcId") {
            return s;
        }
        let id = crate::model::uid();
        self.save_key("pcId", &json!(id));
        id
    }

    /// Décrit ce PC aux téléphones, si quelque chose a changé.
    fn pc_tell(&mut self, me: &str, name: &str, off: bool, wall: i64, every: i64) {
        let mode = self.active_mode().map_or("", |m| m.s("id")).to_string();
        let same = |p: &Map<String, Value>| p.s("name") == name && p.s("mode") == mode && p.b("off") == off && (wall - p.i("at")).abs() < every;
        if self.pcs.iter().any(|p| p.s("id") == me && same(p)) {
            return;
        }
        self.pcs.retain(|p| p.s("id") != me && wall - p.i("at") < 30 * DAY);
        let v = json!({"id": me, "name": name, "mode": mode, "off": off, "at": wall});
        self.pcs.extend(v.as_object().cloned());
        self.save_pcs();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Store;

    fn put(ui: &mut Ui, id: &str, what: &str, mode: &str, pc: &str, at: i64) {
        let v = json!({"id": id, "do": what, "mode": mode, "pc": pc, "created": at});
        ui.m.pc_orders.push(v.as_object().unwrap().clone());
    }

    #[test]
    fn ordres_du_telephone() {
        let dir = std::env::temp_dir().join(format!("aeria-ordres-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut ui = Ui::new(Model::load(Store::at(dir.clone())));
        let id = ui.m.add_mode();
        ui.m.edit_mode(&id, |m| {
            m.insert("steps".into(), json!([{"type": "volume", "value": 20}]));
        });
        let steps = |ui: &mut Ui| -> Vec<String> {
            let c = std::mem::take(&mut ui.cmds);
            c.into_iter().filter_map(|c| if let Cmd::Steps(s) = c { Some(s[0].0.clone()) } else { None }).collect()
        };
        ui.orders(1.0);
        assert!(ui.m.pcs.is_empty(), "sans compte, rien n'est décrit");

        ui.m.sync_start(false);
        ui.set_state(State::Mini, 1e5);
        ui.orders(1e5);
        ui.m.sync_fresh();
        ui.orders(1e5);
        assert!(ui.m.sync_fresh().is_empty(), "rien ne repart sans changement");
        let me = ui.m.pcs[0].s("id").to_string();
        let now = crate::clock::now_ms();

        put(&mut ui, "a", "lock", "", &me, now);
        put(&mut ui, "b", "mode", &id, "", now + 1);
        put(&mut ui, "vieux", "lock", "", &me, now - 10 * 60_000);
        put(&mut ui, "autre", "lock", "", "un-autre-pc", now);
        ui.orders(1e5);
        assert_eq!(steps(&mut ui), ["lock", "volume"]);
        assert_eq!(ui.m.pc_orders.iter().map(|o| o.s("id")).collect::<Vec<_>>(), ["vieux", "autre"]);
        assert_eq!(ui.m.pcs[0].s("mode"), id);
        assert!(ui.notice.is_some(), "dit dans la pastille");
        ui.orders(1e5);
        assert!(steps(&mut ui).is_empty(), "une seule fois");

        put(&mut ui, "c", "mode", &id, &me, now);
        put(&mut ui, "d", "stop", "un-autre-mode", &me, now + 1);
        ui.orders(1e5);
        assert!(steps(&mut ui).is_empty() && ui.m.active.is_some(), "déjà en cours, et rien d'autre à arrêter");
        put(&mut ui, "e", "stop", &id, &me, now);
        ui.orders(1e5);
        assert!(ui.m.active.is_none() && ui.m.pcs[0].s("mode").is_empty());

        ui.m.set("phoneOrders", false);
        put(&mut ui, "f", "lock", "", &me, now);
        ui.orders(1e5);
        assert!(steps(&mut ui).is_empty() && ui.m.pcs[0].b("off"));
        assert!(ui.m.pc_orders.iter().any(|o| o.s("id") == "f"), "sans réponse : le téléphone le dira");

        // Autre compte : ni les PC ni les ordres de l'ancien ne le suivent.
        ui.m.sync_stop();
        ui.m.sync_start(true);
        assert!(ui.m.pcs.is_empty() && ui.m.pc_orders.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
