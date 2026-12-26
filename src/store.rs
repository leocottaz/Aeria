//! Données de l'utilisateur : un fichier JSON par clé, mêmes formats que la version C++.
//! Écriture atomique, une sauvegarde par jour (7 gardées), fichier abîmé mis de côté et dernière sauvegarde reprise.
//! Une version publiée (numéro compilé, voir `updater::version`) remplace la version C++ : elle lit et écrit
//! directement ses données (`%APPDATA%\Aeria`), et reprend une fois ce qu'un build de développement a enregistré à
//! part. Un build de développement garde son propre dossier (`Aeria Native`) : les deux versions peuvent tourner
//! côte à côte sans s'écraser ; une clé encore absente y est copiée depuis Aeria au lancement.

use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};

/// Clés reprises de la version C++ ou d'un build de développement (seulement ce que cette version sait utiliser).
const KEYS: [&str; 13] = [
    "settings", "reminders", "todos", "timer", "notes", "convo", "found", "noteprops", "freeModels", "modes", "activeMode",
    "noteFolders", "shelf",
];
const KEEP_DAYS: usize = 7;

pub struct Store {
    dir: PathBuf,
}

/// Données d'essai (`AERIA_DATA`) : l'instance vit à côté du vrai dock, sans le remplacer.
pub fn trial() -> bool {
    std::env::var_os("AERIA_DATA").is_some()
}

/// Essai où seule la dictée (« Dis-le, c'est écrit ») est réelle, avec `AERIA_ECRIRE=vrai` : micro, Groq et Claude Code.
/// La clé Groq est lue dans les données d'Aeria, jamais copiée.
pub fn live_writing() -> bool {
    trial() && std::env::var("AERIA_ECRIRE").is_ok_and(|v| v == "vrai")
}

/// Clés API de l'Aeria installée.
pub fn real_keys() -> PathBuf {
    let (var, home) = if cfg!(windows) { ("APPDATA", "") } else { ("XDG_CONFIG_HOME", ".config") };
    let base = std::env::var_os(var).filter(|v| !v.is_empty()).map(PathBuf::from);
    base.unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(home)).join("Aeria")
}

impl Store {
    /// `AERIA_DATA` remplace le dossier (tests, démonstrations).
    pub fn open() -> Store {
        if let Some(d) = std::env::var_os("AERIA_DATA") {
            return Store::at(PathBuf::from(d));
        }
        // Linux : mêmes dossiers que la version C++ (données dans ~/.local/share, clés dans ~/.config).
        #[cfg(not(windows))]
        {
            let xdg = |var: &str, home: &str| {
                std::env::var_os(var).filter(|v| !v.is_empty()).map(PathBuf::from).unwrap_or_else(|| {
                    PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(home)
                })
            };
            let s = Store::at(xdg("XDG_DATA_HOME", ".local/share").join("Aeria").join("data"));
            crate::keys::import(&xdg("XDG_CONFIG_HOME", ".config").join("Aeria"), s.keys_dir());
            return s;
        }
        #[cfg(windows)]
        let base = PathBuf::from(std::env::var_os("APPDATA").unwrap_or_default());
        #[cfg(windows)]
        if !crate::updater::is_dev() {
            let s = Store::at(base.join("Aeria").join("data"));
            s.adopt(&base.join("Aeria Native").join("data"));
            crate::keys::import(&base.join("Aeria Native"), s.keys_dir());
            return s;
        }
        #[cfg(windows)]
        let s = Store::at(base.join("Aeria Native").join("data"));
        #[cfg(windows)]
        s.import(&base.join("Aeria").join("data"));
        #[cfg(windows)]
        crate::keys::import(&base.join("Aeria"), s.keys_dir());
        #[cfg(windows)]
        s
    }

    pub fn at(dir: PathBuf) -> Store {
        let _ = fs::create_dir_all(dir.join("backups"));
        Store { dir }
    }

    /// Copie les données d'Aeria que cette version n'a pas encore ; l'original n'est jamais modifié.
    fn import(&self, from: &Path) {
        for k in KEYS {
            let src = from.join(format!("{k}.json"));
            if !self.path(k).exists() && read(&src).is_some() {
                let _ = fs::copy(src, self.path(k));
            }
        }
    }

    /// Reprise, une seule fois, des données d'un build de développement : une clé plus récente là-bas remplace
    /// celle d'ici, qui est d'abord mise de côté dans `avant-natif\`.
    fn adopt(&self, from: &Path) {
        let mark = self.dir.join("avant-natif");
        if mark.exists() || !from.is_dir() {
            return;
        }
        let _ = fs::create_dir_all(&mark);
        let modified = |p: &Path| fs::metadata(p).and_then(|m| m.modified()).ok();
        for k in KEYS {
            let (src, dst) = (from.join(format!("{k}.json")), self.path(k));
            if read(&src).is_none() || modified(&src) <= modified(&dst) {
                continue;
            }
            if dst.exists() {
                let _ = fs::copy(&dst, mark.join(format!("{k}.json")));
            }
            let _ = fs::copy(&src, &dst);
        }
    }

    /// Les clés API vivent à côté du dossier des données, jamais dans ses sauvegardes.
    pub fn keys_dir(&self) -> &Path {
        if trial() { &self.dir } else { self.dir.parent().unwrap_or(&self.dir) }
    }

    fn path(&self, key: &str) -> PathBuf {
        self.dir.join(format!("{key}.json"))
    }

    fn backups(&self, key: &str) -> Vec<PathBuf> {
        let prefix = format!("{key}-");
        let mut v: Vec<PathBuf> = fs::read_dir(self.dir.join("backups"))
            .map(|d| d.flatten().map(|e| e.path()).collect())
            .unwrap_or_default();
        v.retain(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with(&prefix) && n.ends_with(".json")));
        v.sort();
        v.reverse();
        v
    }

    pub fn load(&self, key: &str) -> Option<Value> {
        let p = self.path(key);
        if !p.exists() {
            return None;
        }
        if let Some(v) = read(&p) {
            return Some(v);
        }
        let _ = fs::rename(&p, self.dir.join(format!("{key}.corrupt.json")));
        let (file, v) = self.backups(key).into_iter().find_map(|b| read(&b).map(|v| (b, v)))?;
        let _ = fs::copy(file, &p);
        Some(v)
    }

    pub fn save(&self, key: &str, value: &Value) -> std::io::Result<()> {
        let p = self.path(key);
        if p.exists() {
            let t = crate::clock::local(crate::clock::now_ms());
            let snap = self.dir.join("backups").join(format!("{key}-{:04}{:02}{:02}.json", t.year, t.month, t.day));
            if !snap.exists() && read(&p).is_some() {
                let _ = fs::copy(&p, &snap);
            }
            for old in self.backups(key).iter().skip(KEEP_DAYS) {
                let _ = fs::remove_file(old);
            }
        }
        let tmp = self.dir.join(format!("{key}.json.tmp"));
        fs::write(&tmp, value.to_string())?;
        fs::rename(&tmp, &p)
    }
}

fn read(p: &Path) -> Option<Value> {
    let text = fs::read_to_string(p).ok()?;
    serde_json::from_str(text.trim_start_matches('\u{feff}')).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reprise_des_cles_absentes() {
        let dir = std::env::temp_dir().join(format!("aeria-import-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let (old, new) = (Store::at(dir.join("a")), Store::at(dir.join("b")));
        old.save("notes", &json!(["ancienne"])).unwrap();
        old.save("todos", &json!(["ancienne"])).unwrap();
        new.save("todos", &json!(["nouvelle"])).unwrap();
        new.import(&dir.join("a"));
        assert_eq!(new.load("notes"), Some(json!(["ancienne"])));
        assert_eq!(new.load("todos"), Some(json!(["nouvelle"]))); // jamais écrasée
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn reprise_du_build_de_developpement() {
        let dir = std::env::temp_dir().join(format!("aeria-adopt-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let (main, dev) = (Store::at(dir.join("main")), Store::at(dir.join("dev")));
        main.save("notes", &json!(["c++"])).unwrap();
        main.save("todos", &json!(["c++"])).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(30)); // horloge des fichiers grossière sous Linux
        dev.save("notes", &json!(["natif"])).unwrap(); // plus récente
        std::thread::sleep(std::time::Duration::from_millis(30));
        main.save("todos", &json!(["c++ récente"])).unwrap();
        main.adopt(&dir.join("dev"));
        assert_eq!(main.load("notes"), Some(json!(["natif"])));
        assert_eq!(main.load("todos"), Some(json!(["c++ récente"])));
        assert_eq!(read(&dir.join("main/avant-natif/notes.json")), Some(json!(["c++"])));
        // Une seule fois.
        std::thread::sleep(std::time::Duration::from_millis(30));
        dev.save("todos", &json!(["natif"])).unwrap();
        main.adopt(&dir.join("dev"));
        assert_eq!(main.load("todos"), Some(json!(["c++ récente"])));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn fichier_abime_repris_de_la_sauvegarde() {
        let dir = std::env::temp_dir().join(format!("aeria-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let s = Store::at(dir.clone());
        assert!(s.load("todos").is_none());
        s.save("todos", &json!([1])).unwrap();
        s.save("todos", &json!([1, 2])).unwrap(); // la première version part en sauvegarde du jour
        assert_eq!(s.load("todos"), Some(json!([1, 2])));
        fs::write(dir.join("todos.json"), "[1, 2").unwrap();
        assert_eq!(s.load("todos"), Some(json!([1])));
        assert!(dir.join("todos.corrupt.json").exists());
        fs::remove_dir_all(&dir).unwrap();
    }
}
