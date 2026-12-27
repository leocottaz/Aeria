//! Actions sur le PC : recherche de fichiers, ouverture, étapes des modes, applis surveillées. Ici : les règles
//! communes ; les appels au système sont dans `windows/pc.rs` et `linux/pc.rs`. Dans une instance d'essai, rien n'est
//! cherché ni ouvert.

use crate::chat::tools::file_value;
use crate::clock::valid_date;
use crate::feed::{Feed, News};
use crate::media::Do;
use crate::model::fold;
use serde_json::Value;
use std::collections::HashSet;
use std::time::Duration;

#[cfg(windows)]
#[path = "windows/pc.rs"]
mod sys;
#[cfg(not(windows))]
#[path = "linux/pc.rs"]
mod sys;
pub use sys::{open_file, pick, pick_files, pick_photo};

const MAX_RESULTS: usize = 15;

// ------------------------------------------------------------------ recherche

#[derive(Debug)]
struct Found {
    path: String,
    /// dernière modification (ms)
    modified: i64,
    size: i64,
}

/// Demande nettoyée : les mots viennent d'un modèle, rien ne doit pouvoir sortir des guillemets de la requête.
struct Query {
    words: Vec<String>,
    exts: Vec<String>,
    from: Option<String>,
    to: Option<String>,
}

impl Query {
    fn new(words: &str, ext: &str, from: &str, to: &str) -> Query {
        let keep = |c: char| c.is_alphanumeric() || c == '-' || c == '_';
        let words = words.split(|c| !keep(c)).filter(|w| !w.is_empty()).take(6).map(str::to_string).collect();
        let mut exts: Vec<String> = Vec::new();
        for e in ext.split(|c: char| !c.is_ascii_alphanumeric()).filter(|e| (1..=8).contains(&e.len())) {
            let e = e.to_ascii_lowercase();
            if exts.len() < 5 && !exts.contains(&e) {
                exts.push(e);
            }
        }
        let date = |s: &str| valid_date(s).then(|| s.to_string());
        Query { words, exts, from: date(from), to: date(to) }
    }

    fn empty(&self) -> bool {
        self.words.is_empty() && self.exts.is_empty() && self.from.is_none() && self.to.is_none()
    }
}

/// Nom du fichier d'abord (début de mot > ailleurs), contenu seul en dernier ; tous les mots = bonus.
fn score(path: &str, words: &[String]) -> i32 {
    let name = fold(path.rsplit(['\\', '/']).next().unwrap_or(path));
    let mut named = 0;
    let mut sum = 0;
    for w in words {
        let Some(at) = name.find(w.as_str()) else {
            sum += 1; // trouvé dans le contenu
            continue;
        };
        named += 1;
        sum += if name[..at].chars().last().is_none_or(|c| !c.is_alphanumeric()) { 15 } else { 10 };
    }
    sum + if named > 0 && named == words.len() { 20 } else { 0 }
}

pub fn search(feed: &Feed, id: u64, words: &str, ext: &str, from: &str, to: &str) {
    let (feed, q) = (feed.clone(), Query::new(words, ext, from, to));
    std::thread::spawn(move || {
        let r = if q.empty() {
            Err("Donne au moins un mot, une extension ou une date.".into())
        } else if crate::store::trial() {
            Ok(demo())
        } else {
            sys::search_all(&q)
        };
        let r = r.map(|l| l.iter().map(|f| file_value(&f.path, f.modified, f.size)).collect::<Vec<Value>>());
        feed.send(News::Found(id, r));
    });
}

fn demo() -> Vec<Found> {
    let now = crate::clock::now_ms();
    let f = |path: &str, days: i64, size| Found { path: format!("C:\\Users\\essai\\{path}"), modified: now - days * 86_400_000, size };
    vec![
        f("Documents\\Maison\\Facture électricité.pdf", 3, 248_000),
        f("Downloads\\facture-2026-10.pdf", 41, 1_900_000),
        f("Documents\\Archives\\Facture internet ancienne.pdf", 400, 86_000),
    ]
}

/// Lit des fichiers à joindre (cinq au plus sont gardés ensuite).
pub fn read_files(paths: &[std::path::PathBuf]) -> Vec<std::result::Result<crate::chat::attach::Attachment, String>> {
    paths.iter().take(12).map(|p| crate::chat::attach::read(p)).collect()
}

// ------------------------------------------------------------------ étapes d'un mode

/// Lance les étapes l'une après l'autre. `playing` : la musique joue au départ ; `music` transmet un ordre au lecteur.
pub fn run_steps(steps: Vec<(String, String)>, mut playing: bool, music: impl Fn(Do) + Send + 'static) {
    if crate::store::trial() {
        return;
    }
    std::thread::spawn(move || {
        sys::session(|| {
            for (kind, value) in &steps {
                match (kind.as_str(), value.as_str()) {
                    ("open", v) if !v.is_empty() => sys::open_target(v),
                    ("volume", v) => sys::set_volume(v.parse().unwrap_or(0)),
                    ("music", "play" | "pause") => {
                        if (value == "play") != playing {
                            music(Do::Toggle);
                            playing = !playing;
                        }
                    }
                    ("music", "next") => music(Do::Next),
                    ("music", "previous") => music(Do::Prev),
                    ("mute", v) => sys::set_mute(v),
                    ("lock", _) => sys::lock(),
                    ("wait", v) => std::thread::sleep(Duration::from_secs(v.parse::<u64>().unwrap_or(0).min(60))),
                    _ => {}
                }
            }
        });
    });
}

// ------------------------------------------------------------------ applis qui déclenchent un mode

/// Surveille l'ouverture de quelques applis, par leur nom d'exécutable (en minuscules).
#[derive(Default)]
pub struct AppWatch {
    names: Vec<String>,
    running: HashSet<String>,
}

impl AppWatch {
    pub fn set(&mut self, names: Vec<String>) {
        if names != self.names {
            self.names = names;
            self.running = self.look(); // ce qui tourne déjà ne déclenche rien
        }
    }

    fn look(&self) -> HashSet<String> {
        if self.names.is_empty() || crate::store::trial() {
            return HashSet::new();
        }
        sys::running(&self.names)
    }

    /// Applis ouvertes depuis le dernier appel.
    pub fn started(&mut self) -> Vec<String> {
        if self.names.is_empty() {
            return Vec::new();
        }
        let now = self.look();
        let new = now.difference(&self.running).cloned().collect();
        self.running = now;
        new
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nom_avant_contenu() {
        let w = vec!["facture".to_string()];
        assert!(score("C:\\a\\Facture.pdf", &w) > score("C:\\a\\mafacture.pdf", &w));
        assert!(score("C:\\a\\mafacture.pdf", &w) > score("C:\\facture\\note.txt", &w));
    }
}
