//! Modes : des étapes au démarrage, puis des comportements imposés tant que le mode est en
//! cours. Les réglages de l'utilisateur ne sont pas modifiés : arrêter le mode les rend tels quels.

use crate::clock::now_ms;
use crate::gfx::Color;
use crate::model::{fold, list, near, uid, Model, Rec, ACCENTS};
use serde_json::{json, Map, Value};

/// Sortes d'étapes, valeur de départ.
pub const STEPS: [(&str, &str); 6] =
    [("open", "Ouvrir"), ("volume", "Volume"), ("mute", "Son"), ("music", "Musique"), ("wait", "Attendre"), ("lock", "Verrouiller")];
pub const MUSIC: [(&str, &str); 4] =
    [("play", "Lecture"), ("pause", "Pause"), ("next", "Morceau suivant"), ("previous", "Morceau précédent")];
pub const MUTE: [(&str, &str); 3] = [("on", "Couper le son"), ("off", "Rétablir le son"), ("toggle", "Basculer")];
pub const VOICE: [(&str, &str); 3] = [("", "Inchangée"), ("off", "Coupée"), ("on", "Forcée")];

pub fn default_value(kind: &str) -> Value {
    match kind {
        "volume" => json!(20),
        "mute" => json!("on"),
        "music" => json!("play"),
        "wait" => json!(3),
        "lock" => json!("now"),
        _ => json!(""),
    }
}

/// Valeur d'une étape sous forme de texte (nombre ou chaîne).
pub fn step_text(v: Option<&Value>) -> String {
    match v {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    }
}

/// « C:\…\Teams.exe » → « Teams.exe »
pub fn app_file(s: &str) -> &str {
    s.trim().rsplit(['\\', '/']).next().unwrap_or("")
}
/// « Teams.exe », « teams » : la même appli.
pub fn app_id(s: &str) -> String {
    let f = app_file(s).to_lowercase();
    f.strip_suffix(".exe").map_or(f.clone(), str::to_string)
}

fn plain(name: &str) -> String {
    let mut s = fold(name);
    while let Some(rest) = ["le ", "la ", "l'", "mode ", "routine "].iter().find_map(|p| s.strip_prefix(p)) {
        s = rest.trim_start().to_string();
    }
    s
}

fn behavior<'a>(m: &'a Map<String, Value>, key: &str) -> &'a str {
    m.get("on").and_then(|o| o.get(key)).and_then(Value::as_str).unwrap_or("")
}

impl Model {
    pub fn mode(&self, id: &str) -> Option<&Map<String, Value>> {
        self.modes.iter().find(|m| m.s("id") == id)
    }
    pub fn active_mode(&self) -> Option<&Map<String, Value>> {
        self.mode(&self.active.as_ref()?.0)
    }
    pub fn mode_names(&self) -> Vec<String> {
        self.modes.iter().map(|m| m.s("name").trim().to_string()).filter(|n| !n.is_empty()).collect()
    }
    /// Par nom : « mode travail », « Travail »… Renvoie l'id.
    pub fn find_mode(&self, name: &str) -> Option<String> {
        let i = near(&plain(name), self.modes.iter().map(|m| plain(m.s("name"))))?;
        Some(self.modes[i].s("id").into())
    }
    /// Ce que le mode change pendant qu'il est en cours, dit en clair.
    pub fn behaviors(m: &Map<String, Value>) -> Vec<String> {
        let on = |k: &str| m.get("on").and_then(|o| o.get(k)).and_then(Value::as_bool).unwrap_or(false);
        let mut out = Vec::new();
        for (k, name) in [
            ("silent", "notifications sans son"),
            ("noTrackCard", "carte musique rangée"),
            ("noLyrics", "paroles du mini-dock coupées"),
        ] {
            if on(k) {
                out.push(name.to_string());
            }
        }
        match behavior(m, "voice") {
            "on" => out.push("voix forcée".into()),
            "off" => out.push("voix coupée".into()),
            _ => {}
        }
        if ACCENTS.iter().any(|a| a.0 == behavior(m, "accent")) {
            out.push(format!("accent {}", behavior(m, "accent")));
        }
        out
    }

    /// Réglages en vigueur : ceux de l'utilisateur, puis ce que le mode en cours impose.
    pub fn apply_mode(&mut self) {
        for m in &mut self.modes {
            // Anciennes « routines » ou mode écrit à la main : champs manquants.
            if m.s("id").is_empty() {
                m.insert("id".into(), json!(uid()));
            }
            for (k, v) in [("steps", json!([])), ("on", json!({})), ("apps", json!([]))] {
                if !m.get(k).is_some_and(|x| x.is_array() == v.is_array() && x.is_object() == v.is_object()) {
                    m.insert(k.into(), v);
                }
            }
        }
        let mut s = self.own.clone();
        if let Some(m) = self.active_mode() {
            let on = |k: &str| m["on"].get(k).and_then(Value::as_bool).unwrap_or(false);
            s.sound &= !on("silent");
            s.music_reveal &= !on("noTrackCard");
            s.mini_lyrics &= !on("noLyrics");
            match behavior(m, "voice") {
                "on" => s.voice_wake = true,
                "off" => s.voice_wake = false,
                _ => {}
            }
            if let Some((name, a, b)) = ACCENTS.iter().find(|a| a.0 == behavior(m, "accent")) {
                (s.accent_name, s.accent, s.accent2) = (name, Color::hex(*a), Color::hex(*b));
            }
        } else {
            self.active = None;
        }
        self.settings = s;
    }

    /// Met le mode en cours ; renvoie ses étapes, à faire exécuter.
    pub fn start_mode(&mut self, id: &str) -> Vec<(String, String)> {
        let Some(m) = self.mode(id) else { return Vec::new() };
        let steps = m["steps"].as_array().into_iter().flatten().filter_map(Value::as_object);
        let steps = steps
            .map(|s| (s.s("type").to_string(), step_text(s.get("value")).split(['\t', '\r', '\n']).collect::<Vec<_>>().join(" ").trim().to_string()))
            .filter(|(kind, v)| STEPS.iter().any(|s| s.0 == kind) && (kind != "open" || !v.is_empty()))
            .collect();
        self.active = Some((id.into(), now_ms()));
        self.apply_mode();
        self.save_modes();
        steps
    }
    /// Arrête le mode en cours et renvoie son nom.
    pub fn stop_mode(&mut self) -> Option<String> {
        let name = self.active_mode().map(|m| m.s("name").to_string());
        self.active = None;
        self.apply_mode();
        self.save_modes();
        name
    }

    pub fn add_mode(&mut self) -> String {
        let id = uid();
        let name = if self.modes.is_empty() { "Travail" } else { "Nouveau mode" };
        let steps = json!([{"type": "open", "value": ""}, {"type": "volume", "value": 20}]);
        self.modes.extend(list(Some(json!([{"id": id, "name": name, "steps": steps, "on": {}, "apps": []}]))));
        self.save_modes();
        id
    }
    pub fn delete_mode(&mut self, id: &str) {
        self.modes.retain(|m| m.s("id") != id);
        self.apply_mode();
        self.save_modes();
    }
    /// Modifie un mode ; effet immédiat s'il est en cours.
    pub fn edit_mode(&mut self, id: &str, f: impl FnOnce(&mut Map<String, Value>)) {
        if let Some(m) = self.modes.iter_mut().find(|m| m.s("id") == id) {
            f(m);
            self.apply_mode();
            self.save_modes();
        }
    }

    /// Exécutables à surveiller, en minuscules, avec « .exe ».
    pub fn watched_apps(&self) -> Vec<String> {
        let mut v: Vec<String> = self
            .modes
            .iter()
            .flat_map(|m| m["apps"].as_array().into_iter().flatten().filter_map(Value::as_str))
            .map(|a| app_file(a).to_lowercase())
            .filter(|a| !a.is_empty() && a.len() <= 128 && !a.contains(':'))
            .map(|a| if a.contains('.') { a } else { a + ".exe" })
            .collect();
        v.sort();
        v.dedup();
        v.truncate(64);
        v
    }
    /// Mode que l'ouverture de cette appli doit démarrer ; aucun s'il est déjà en cours.
    pub fn mode_for_app(&self, app: &str) -> Option<String> {
        let id = app_id(app);
        let has = |m: &&Map<String, Value>| m["apps"].as_array().is_some_and(|a| a.iter().filter_map(Value::as_str).any(|a| app_id(a) == id));
        let m = self.modes.iter().find(has)?;
        (self.active.as_ref().map(|a| a.0.as_str()) != Some(m.s("id"))).then(|| m.s("id").to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Store;

    #[test]
    fn mode_demarre_puis_rend_les_reglages() {
        let dir = std::env::temp_dir().join(format!("aeria-modes-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let store = Store::at(dir.clone());
        let mode = json!([{"id": "a", "name": "Réunion", "on": {"silent": true, "accent": "rose", "voice": "off"}, "apps": ["C:\\x\\Teams.exe"],
            "steps": [{"type": "open", "value": " "}, {"type": "volume", "value": 20}, {"type": "pirate", "value": "x"}]}, {"name": "Ancienne"}]);
        store.save("modes", &mode).unwrap();
        let mut m = Model::load(store);
        assert_eq!((m.modes.len(), m.mode_names().len()), (2, 2));
        assert_eq!(m.find_mode("le mode reunion").as_deref(), Some("a"));
        assert_eq!(m.watched_apps(), ["teams.exe"]);
        assert_eq!(m.mode_for_app("TEAMS.EXE").as_deref(), Some("a"));
        assert_eq!(m.start_mode("a"), [("volume".to_string(), "20".to_string())]);
        assert!(!m.settings.sound && m.own.sound && m.settings.accent_name == "rose");
        assert!(m.mode_for_app("teams").is_none());
        m.set("width", 700); // changer un réglage ne perd pas le mode
        assert!(!m.settings.sound);
        // Le mode survit à un redémarrage du dock.
        assert_eq!(Model::load(Store::at(dir.clone())).active_mode().unwrap().s("name"), "Réunion");
        assert_eq!(m.stop_mode().as_deref(), Some("Réunion"));
        assert!(m.settings.sound && m.settings.accent_name == "violet" && m.stop_mode().is_none());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
