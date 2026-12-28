//! Canal éphémère entre les appareils d'un compte : notifications et codes du téléphone. Des blocs chiffrés, en mémoire
//! seulement et pour deux minutes : rien n'est écrit sur le disque ni dans les traces du service, au contraire du journal.

use crate::{error, now_ms, reply, Reply};
use serde_json::{json, Value};
use std::collections::{HashMap, VecDeque};

/// Durée de garde (ms).
const KEEP: i64 = 120_000;
/// Taille d'un bloc, blocs gardés par compte, octets gardés pour tous.
const MAX_BLOB: usize = 16 << 10;
const MAX_BLOBS: usize = 50;
const MAX_ALL: usize = 32 << 20;
/// Blocs par compte en dix minutes.
const MAX_SENDS: usize = 300;
const WINDOW: i64 = 600_000;
/// Entre deux requêtes longues, un appareil passe encore pour présent (ms).
const PAUSE: i64 = 15_000;

struct Blob {
    n: u64,
    dev: String,
    t: i64,
    blob: String,
}

#[derive(Default)]
struct Line {
    blobs: VecDeque<Blob>,
    /// début de la période et blocs reçus depuis
    sends: (i64, usize),
    /// appareil → requêtes en attente, et dernier signe
    here: HashMap<String, (usize, i64)>,
}

#[derive(Default)]
pub struct Live {
    lines: HashMap<String, Line>,
    /// octets gardés
    size: usize,
    /// dernier numéro donné
    last: u64,
}

impl Live {
    /// `POST /v1/live` : garde le bloc et dit si un autre appareil écoute.
    pub fn post(&mut self, space: &str, dev: &str, body: &Value) -> Reply {
        self.post_at(space, dev, body, now_ms())
    }

    fn post_at(&mut self, space: &str, dev: &str, body: &Value, now: i64) -> Reply {
        let Some(blob) = body["blob"].as_str().filter(|b| !b.is_empty()) else { return error(400, "bloc manquant") };
        if blob.len() > MAX_BLOB {
            return error(413, "bloc trop gros");
        }
        self.purge_at(now);
        let l = self.lines.entry(space.into()).or_default();
        if now - l.sends.0 >= WINDOW {
            l.sends = (now, 0);
        }
        if l.sends.1 >= MAX_SENDS {
            return error(429, "trop de messages à la fois, réessaie dans quelques minutes");
        }
        // Compte plein : le plus ancien laisse sa place, il était presque périmé.
        if l.blobs.len() >= MAX_BLOBS {
            self.size -= l.blobs.pop_front().map_or(0, |b| b.blob.len());
        }
        if self.size + blob.len() > MAX_ALL {
            return error(503, "le serveur est plein, réessaie plus tard");
        }
        // Numéros tirés de l'heure : ils avancent encore après un redémarrage, sans rien garder.
        self.last = (self.last + 1).max(now as u64);
        self.size += blob.len();
        l.sends.1 += 1;
        l.blobs.push_back(Blob { n: self.last, dev: dev.into(), t: now, blob: blob.into() });
        let here = l.here.iter().any(|(d, (open, at))| d != dev && (*open > 0 || now - at < PAUSE));
        reply(200, json!({"n": self.last, "here": here}))
    }

    /// Blocs des autres appareils après `since` : `{"n", "items": [{"n", "blob"}]}`.
    pub fn after(&self, space: &str, dev: &str, since: u64) -> Option<Value> {
        self.after_at(space, dev, since, now_ms())
    }

    fn after_at(&self, space: &str, dev: &str, since: u64, now: i64) -> Option<Value> {
        let new = |b: &&Blob| b.n > since && b.dev != dev && now - b.t < KEEP;
        let l: Vec<&Blob> = self.lines.get(space)?.blobs.iter().filter(new).collect();
        let n = l.last()?.n;
        Some(json!({"n": n, "items": l.iter().map(|b| json!({"n": b.n, "blob": b.blob})).collect::<Vec<_>>()}))
    }

    /// Un appareil commence à attendre (`true`) ou a fini.
    pub fn listen(&mut self, space: &str, dev: &str, on: bool) {
        // Compte effacé pendant l'attente : ne pas le recréer.
        if !on && !self.lines.contains_key(space) {
            return;
        }
        let h = self.lines.entry(space.into()).or_default().here.entry(dev.into()).or_default();
        h.0 = if on { h.0 + 1 } else { h.0.saturating_sub(1) };
        h.1 = now_ms();
    }

    /// Compte effacé, révoqué, ou clé changée.
    pub fn forget(&mut self, space: &str) {
        self.size -= self.lines.remove(space).map_or(0, |l| l.blobs.iter().map(|b| b.blob.len()).sum());
    }

    pub fn purge(&mut self) {
        self.purge_at(now_ms());
    }

    fn purge_at(&mut self, now: i64) {
        let size = &mut self.size;
        self.lines.retain(|_, l| {
            l.blobs.retain(|b| {
                let keep = now - b.t < KEEP;
                *size -= if keep { 0 } else { b.blob.len() };
                keep
            });
            l.here.retain(|_, (open, at)| *open > 0 || now - *at < PAUSE);
            !l.blobs.is_empty() || !l.here.is_empty() || now - l.sends.0 < WINDOW
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put(l: &mut Live, space: &str, dev: &str, blob: &str, t: i64) -> Reply {
        l.post_at(space, dev, &json!({"blob": blob}), t)
    }
    fn got(l: &Live, space: &str, dev: &str, since: u64, t: i64) -> Vec<String> {
        let v = l.after_at(space, dev, since, t).unwrap_or_default();
        v["items"].as_array().into_iter().flatten().map(|b| b["blob"].as_str().unwrap().into()).collect()
    }

    #[test]
    fn pour_les_autres_appareils_et_deux_minutes() {
        let (mut l, t) = (Live::default(), now_ms());
        let n = put(&mut l, "s", "tel", "a", t).body["n"].as_u64().unwrap();
        put(&mut l, "s", "tel", "b", t);
        put(&mut l, "autre", "x", "c", t);
        assert_eq!(got(&l, "s", "pc", 0, t), ["a", "b"]);
        assert_eq!(got(&l, "s", "pc", n, t), ["b"]);
        assert!(got(&l, "s", "tel", 0, t).is_empty(), "pas à celui qui l'a envoyé");
        assert!(got(&l, "s", "pc", 0, t + KEEP).is_empty(), "périmé, même avant le ménage");
        l.purge_at(t + KEEP);
        assert_eq!(l.size, 0);
        l.purge_at(t + WINDOW);
        assert!(l.lines.is_empty());
        // Après un redémarrage, les numéros avancent encore.
        assert!(put(&mut Live::default(), "s", "tel", "d", t + 5000).body["n"].as_u64().unwrap() > n + 1);
    }

    #[test]
    fn limites() {
        let (mut l, t) = (Live::default(), now_ms());
        assert_eq!(l.post_at("s", "tel", &json!({}), t).status, 400);
        assert_eq!(put(&mut l, "s", "tel", &"x".repeat(MAX_BLOB + 1), t).status, 413);
        for i in 0..MAX_SENDS {
            assert_eq!(put(&mut l, "s", "tel", &format!("{i:03}"), t).status, 200);
        }
        let kept = got(&l, "s", "pc", 0, t);
        assert_eq!((kept.len(), kept[0].as_str(), l.size), (MAX_BLOBS, "250", MAX_BLOBS * 3), "les plus récents restent");
        assert_eq!(put(&mut l, "s", "tel", "x", t).status, 429);
        assert_eq!(put(&mut l, "s", "tel", "x", t + WINDOW).status, 200);
        // Mémoire commune.
        let (mut l, big) = (Live::default(), "x".repeat(MAX_BLOB));
        for i in 0..MAX_ALL / MAX_BLOB {
            assert_eq!(put(&mut l, &format!("s{}", i / MAX_BLOBS), "tel", &big, t).status, 200);
        }
        assert_eq!(put(&mut l, "z", "tel", "x", t).status, 503);
        l.forget("s0");
        assert_eq!(put(&mut l, "z", "tel", "x", t).status, 200);
    }

    #[test]
    fn presence() {
        let mut l = Live::default();
        let here = |l: &mut Live, after: i64| put(l, "s", "tel", "a", now_ms() + after).body["here"] == true;
        l.listen("s", "tel", true);
        assert!(!here(&mut l, 0), "lui-même ne compte pas");
        l.listen("s", "pc", true);
        assert!(here(&mut l, 3 * PAUSE), "en attente");
        l.listen("s", "pc", false);
        assert!(here(&mut l, 0), "entre deux requêtes");
        assert!(!here(&mut l, PAUSE + 1000));
        l.forget("s");
        l.listen("s", "pc", false);
        assert!(l.lines.is_empty());
    }
}
