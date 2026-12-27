//! « Toc toc » : pseudos, amis et boîte de réception. Le serveur sait qui est ami avec qui et fait passer des
//! messages chiffrés qu'il ne sait pas lire. Un message reste dans la boîte jusqu'à ce qu'un appareil l'efface,
//! 7 jours au plus.
//!
//! Tout est rangé par espace (= compte). Les autres ne voient jamais cet identifiant : ils reçoivent un `uid`, qui
//! reste le même si le pseudo change. Données : `social.json` (comptes) et `mail/<espace>.json` (boîtes).

use crate::{error, now_ms, random_hex, recent, reply, valid_id, write_in, Reply, HOUR};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::path::{Path, PathBuf};

const DAY: i64 = 24 * HOUR;
/// Amis au plus, et demandes envoyées sans réponse au plus.
const MAX_FRIENDS: usize = 50;
/// Demandes reçues en attente au plus.
const MAX_REQUESTS: usize = 100;
const MAX_BLOCKED: usize = 500;
/// Demandes d'ami par heure au plus, pseudos inconnus compris (on ne devine pas les pseudos à la chaîne).
const ASKS_PER_HOUR: usize = 20;
/// Messages à un même ami par tranche de 10 minutes, au plus.
const SENDS: usize = 60;
const SENDS_WINDOW: i64 = 600_000;
/// Taille d'un message au plus (base64) : une petite photo de profil y tient.
const MAX_BLOB: usize = 32 << 10;
/// Messages en attente d'un même ami au plus : un seul ne remplit pas la boîte des autres.
const MAX_FROM_ONE: usize = 20;
/// Taille d'une boîte au plus.
const MAX_BOX: usize = 2 << 20;
/// Durée de garde d'un message.
const KEEP_MAIL: i64 = 7 * DAY;
/// Pseudos qui feraient passer quelqu'un pour l'appli.
const RESERVED: [&str; 5] = ["aeria", "admin", "support", "aide", "claude"];

/// Pseudo normalisé (minuscules, sans `@`), s'il est permis.
fn pseudo(v: &Value) -> Option<String> {
    let p = v.as_str()?.trim().to_lowercase();
    let p = p.strip_prefix('@').unwrap_or(&p);
    let ok = (3..=20).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_');
    (ok && !RESERVED.contains(&p)).then(|| p.to_string())
}

struct Mail {
    id: String,
    /// espace de l'expéditeur
    from: String,
    t: i64,
    blob: String,
}

#[derive(Default)]
struct Person {
    uid: String,
    pseudo: String,
    /// clé publique, en hexadécimal
    key: String,
    /// date du dernier choix de pseudo
    named: i64,
    /// espace de l'ami → date
    friends: BTreeMap<String, i64>,
    /// demandes reçues : espace → date
    requests: BTreeMap<String, i64>,
    /// demandes envoyées ; y reste même si l'autre a refusé ou bloqué, pour ne pas le révéler
    sent: BTreeMap<String, i64>,
    blocked: BTreeSet<String>,
    /// clé changée : pour chaque ami, la preuve chiffrée avec l'ancienne que la nouvelle est bien d'ici
    moved: BTreeMap<String, String>,
    mail: Vec<Mail>,
    /// change à chaque nouveauté ; pas enregistré : après un redémarrage, chacun relit tout une fois
    ver: u64,
}

impl Person {
    /// Quelque chose a changé pour cette personne : ses appareils en attente seront servis.
    fn bump(&mut self) {
        self.ver = (self.ver + 1).max(now_ms() as u64);
    }
    /// Oublie tout lien avec un autre compte, messages compris (les blocages restent). Dit si quelque chose a changé.
    fn unlink(&mut self, other: &str) -> bool {
        let n = self.mail.len();
        self.mail.retain(|m| m.from != other);
        self.moved.remove(other);
        let links = [self.friends.remove(other), self.requests.remove(other), self.sent.remove(other)];
        links.iter().any(Option::is_some) || n != self.mail.len()
    }
}

pub struct Social {
    dir: PathBuf,
    /// espace → personne (seulement les comptes qui ont choisi un pseudo)
    people: HashMap<String, Person>,
    /// demandes d'ami récentes, par espace
    asks: HashMap<String, Vec<i64>>,
    /// messages récents, par (expéditeur, destinataire)
    sends: HashMap<(String, String), Vec<i64>>,
}

impl Social {
    pub fn open(dir: &Path) -> Social {
        let mut s = Social { dir: dir.into(), people: HashMap::new(), asks: HashMap::new(), sends: HashMap::new() };
        let text = match fs::read_to_string(dir.join("social.json")) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return s,
            Err(e) => panic!("social.json illisible : {e}"),
        };
        // Illisible : mieux vaut s'arrêter que repartir de zéro et écraser les amis de tout le monde.
        let v: Value = serde_json::from_str(&text).expect("social.json abîmé");
        for (space, p) in v.as_object().into_iter().flatten().filter(|(k, _)| valid_id(k)) {
            let g = |k: &str| p[k].as_str().unwrap_or("").to_string();
            let dates = |k: &str| -> BTreeMap<String, i64> {
                p[k].as_object().into_iter().flatten().map(|(s, t)| (s.clone(), t.as_i64().unwrap_or(0))).collect()
            };
            let mail = fs::read_to_string(s.mail_file(space)).unwrap_or_default();
            let mail: Value = serde_json::from_str(&mail).unwrap_or_default();
            let mail = mail.as_array().into_iter().flatten().filter_map(|m| {
                let g = |k: &str| m[k].as_str().map(str::to_string);
                Some(Mail { id: g("id")?, from: g("from")?, t: m["t"].as_i64()?, blob: g("blob")? })
            });
            let mut who = Person {
                uid: g("uid"),
                pseudo: g("pseudo"),
                key: g("key"),
                named: p["named"].as_i64().unwrap_or(0),
                friends: dates("friends"),
                requests: dates("requests"),
                sent: dates("sent"),
                blocked: p["blocked"].as_array().into_iter().flatten().filter_map(|b| b.as_str().map(str::to_string)).collect(),
                moved: p["moved"].as_object().into_iter().flatten().filter_map(|(s, b)| Some((s.clone(), b.as_str()?.to_string()))).collect(),
                mail: mail.collect(),
                ver: 0,
            };
            who.bump();
            s.people.insert(space.clone(), who);
        }
        s
    }

    fn mail_file(&self, space: &str) -> PathBuf {
        self.dir.join("mail").join(format!("{space}.json"))
    }

    fn save(&self) -> std::io::Result<()> {
        let m: Map<String, Value> = (self.people.iter())
            .map(|(s, p)| {
                let v = json!({
                    "uid": p.uid, "pseudo": p.pseudo, "key": p.key, "named": p.named,
                    "friends": p.friends, "requests": p.requests, "sent": p.sent, "blocked": p.blocked, "moved": p.moved,
                });
                (s.clone(), v)
            })
            .collect();
        write_in(&self.dir, "social.json", Value::Object(m))
    }

    fn save_mail(&self, space: &str) -> std::io::Result<()> {
        let mail = self.people.get(space).map_or(&[][..], |p| &p.mail);
        if mail.is_empty() {
            return match fs::remove_file(self.mail_file(space)) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
                _ => Ok(()),
            };
        }
        let l: Vec<Value> = mail.iter().map(|m| json!({"id": m.id, "from": m.from, "t": m.t, "blob": m.blob})).collect();
        let dir = self.dir.join("mail");
        fs::create_dir_all(&dir)?;
        write_in(&dir, &format!("{space}.json"), Value::Array(l))
    }

    /// Enregistre les comptes et ces boîtes, puis répond.
    fn done(&self, boxes: &[&str]) -> Reply {
        match self.save().and_then(|_| boxes.iter().try_for_each(|b| self.save_mail(b))) {
            Ok(_) => reply(200, json!({"ok": true})),
            Err(_) => error(500, "enregistrement impossible"),
        }
    }

    pub fn key(&self, space: &str) -> &str {
        self.people.get(space).map_or("", |p| &p.key)
    }

    /// Numéro de la dernière nouveauté d'un compte (0 : pas de pseudo).
    pub fn version(&self, space: &str) -> u64 {
        self.people.get(space).map_or(0, |p| p.ver)
    }

    /// Espaces des amis d'un compte, et espace d'une personne : pour les fichiers en direct (`pass`).
    pub fn friends(&self, space: &str) -> Vec<String> {
        self.people.get(space).map_or(Vec::new(), |p| p.friends.keys().cloned().collect())
    }
    pub fn space_of(&self, uid: &str) -> Option<String> {
        self.people.iter().find(|(_, p)| p.uid == uid).map(|(s, _)| s.clone())
    }

    /// Tout ce qu'un appareil doit savoir : son profil, ses amis, les demandes et les messages en attente.
    pub fn view(&self, space: &str) -> Value {
        let Some(me) = self.people.get(space) else { return json!({"ver": 0, "pseudo": null}) };
        // La clé n'est donnée que pour les amis et les demandes, là où elle sert.
        let list = |m: &BTreeMap<String, i64>| -> Vec<Value> {
            m.iter()
                .filter_map(|(s, t)| {
                    let p = self.people.get(s)?;
                    let mut v = json!({"uid": p.uid, "pseudo": p.pseudo, "key": p.key, "t": t});
                    if let Some(proof) = p.moved.get(space) {
                        v["proof"] = proof.as_str().into();
                    }
                    Some(v)
                })
                .collect()
        };
        let blocked: Vec<Value> = (me.blocked.iter().filter_map(|s| self.people.get(s)))
            .map(|p| json!({"uid": p.uid, "pseudo": p.pseudo}))
            .collect();
        let old = now_ms() - KEEP_MAIL;
        let mail: Vec<Value> = (me.mail.iter().filter(|m| m.t > old))
            .filter_map(|m| Some(json!({"id": m.id, "from": self.people.get(&m.from)?.uid, "t": m.t, "blob": m.blob})))
            .collect();
        json!({
            "ver": me.ver, "uid": me.uid, "pseudo": me.pseudo, "key": me.key,
            "friends": list(&me.friends), "requests": list(&me.requests), "sent": list(&me.sent),
            "blocked": blocked, "mail": mail,
        })
    }

    /// Requêtes d'un compte ; `None` si l'adresse n'est pas d'ici.
    pub fn route(&mut self, method: &str, path: &str, me: &str, body: &Value) -> Option<Reply> {
        if (method, path) == ("PUT", "/v1/profile") {
            return Some(self.profile(me, body));
        }
        let rest = path.strip_prefix("/v1/")?;
        let (what, rest) = rest.split_once('/').unwrap_or((rest, ""));
        if !matches!(what, "friends" | "mail") {
            return None;
        }
        if !self.people.contains_key(me) {
            return Some(error(409, "choisis d'abord un pseudo"));
        }
        if (method, what, rest) == ("POST", "friends", "") {
            return Some(self.ask(me, body));
        }
        if (method, what) == ("DELETE", "mail") {
            return Some(self.read(me, rest));
        }
        let (uid, verb) = rest.split_once('/').unwrap_or((rest, ""));
        let known = match (method, what, verb) {
            ("POST", "friends", "accept" | "refuse" | "block" | "unblock") => true,
            ("DELETE", "friends", "") | ("POST", "mail", "") => true,
            _ => false,
        };
        if !known {
            return Some(error(404, "inconnu"));
        }
        let Some(other) = self.people.iter().find(|(s, p)| p.uid == uid && *s != me).map(|(s, _)| s.clone()) else {
            return Some(error(404, "personne inconnue"));
        };
        Some(match (what, verb) {
            ("mail", _) => self.send(me, &other, body),
            (_, "accept") => self.accept(me, &other),
            (_, "refuse") => {
                self.edit(me, |p| p.requests.remove(&other).is_some());
                self.done(&[])
            }
            (_, "block") => self.block(me, &other),
            (_, "unblock") => {
                self.edit(me, |p| p.blocked.remove(&other));
                self.done(&[])
            }
            // Ami retiré, ou demande envoyée annulée.
            _ => {
                self.edit(me, |p| p.unlink(&other));
                self.edit(&other, |p| (p.friends.contains_key(me) || p.requests.contains_key(me)) && p.unlink(me));
                self.done(&[me, &other])
            }
        })
    }

    /// Modifie une personne ; ses appareils sont prévenus si `f` dit que quelque chose a changé.
    fn edit(&mut self, space: &str, f: impl FnOnce(&mut Person) -> bool) {
        if let Some(p) = self.people.get_mut(space) {
            if f(p) {
                p.bump();
            }
        }
    }

    /// Pseudo et clé publique, au premier choix ou plus tard. La clé d'un compte ne change qu'avec `was` (la clé
    /// remplacée) et une preuve pour chacun de ses amis : un vieux dock ne remet pas la sienne par-dessus.
    fn profile(&mut self, me: &str, body: &Value) -> Reply {
        let Some(name) = pseudo(&body["pseudo"]) else {
            return error(400, "pseudo invalide : 3 à 20 lettres sans accent, chiffres ou _");
        };
        let Some(key) = body["key"].as_str().filter(|k| k.len() == 64 && valid_id(k)).map(str::to_lowercase) else {
            return error(400, "clé invalide");
        };
        if self.people.iter().any(|(s, p)| s != me && p.pseudo == name) {
            return error(409, "ce pseudo est déjà pris");
        }
        let proofs: BTreeMap<String, String> = (body["proofs"].as_object().into_iter().flatten())
            .filter_map(|(uid, b)| Some((self.space_of(uid)?, b.as_str().filter(|b| b.len() <= 1024)?.to_string())))
            .collect();
        let now = now_ms();
        let new = !self.people.contains_key(me);
        let p = self.people.entry(me.into()).or_default();
        if new {
            p.uid = random_hex(8);
        }
        let swap = !new && p.key != key && body["was"].as_str() == Some(&p.key);
        let key = if new || swap { key } else { p.key.clone() };
        if swap {
            if p.friends.keys().chain(p.requests.keys()).any(|f| !proofs.contains_key(f)) {
                return error(409, "tes amis viennent de changer, réessaie");
            }
            p.moved = proofs.into_iter().filter(|(_, b)| !b.is_empty()).collect();
        }
        if p.pseudo == name && p.key == key {
            return reply(200, json!({"ok": true}));
        }
        if p.pseudo != name {
            if !new && now - p.named < DAY {
                return error(429, "pseudo déjà changé aujourd'hui, réessaie demain");
            }
            (p.pseudo, p.named) = (name, now);
        }
        p.key = key;
        p.bump();
        // Ceux qui le connaissent voient le nouveau pseudo ou la nouvelle clé.
        let near = |p: &Person| [&p.friends, &p.requests, &p.sent].iter().any(|m| m.contains_key(me));
        self.people.values_mut().filter(|p| near(p)).for_each(Person::bump);
        self.done(&[])
    }

    /// Demande d'ami, par le pseudo exact. Un refus ou un blocage ne se devine pas à la réponse.
    fn ask(&mut self, me: &str, body: &Value) -> Reply {
        let asks = self.asks.entry(me.into()).or_default();
        if recent(asks, HOUR) >= ASKS_PER_HOUR {
            return error(429, "trop de demandes, réessaie dans une heure");
        }
        asks.push(now_ms());
        let name = pseudo(&body["pseudo"]);
        let found = self.people.iter().find(|(_, p)| Some(&p.pseudo) == name.as_ref());
        let Some((other, them)) = found.map(|(s, p)| (s.clone(), p)) else {
            return error(404, "personne ne porte ce pseudo");
        };
        let (mine, seen) = (&self.people[me], json!({"uid": them.uid, "pseudo": them.pseudo, "key": them.key}));
        if other == me {
            return error(400, "c'est ton propre pseudo");
        }
        if mine.blocked.contains(&other) {
            return error(409, "tu as bloqué cette personne, débloque-la d'abord");
        }
        let ok = |r: Reply| if r.status == 200 { reply(200, seen) } else { r };
        if mine.friends.contains_key(&other) || mine.sent.contains_key(&other) {
            return ok(reply(200, Value::Null));
        }
        // L'autre l'avait déjà demandé : les deux sont d'accord. (Sauf s'il a bloqué depuis.)
        if them.sent.contains_key(me) && !them.blocked.contains(me) {
            return ok(self.befriend(me, &other));
        }
        if mine.sent.len() >= MAX_FRIENDS {
            return error(429, "trop de demandes sans réponse, annules-en une");
        }
        let deaf = them.blocked.contains(me) || them.requests.len() >= MAX_REQUESTS;
        let now = now_ms();
        self.edit(me, |p| p.sent.insert(other.clone(), now).is_none());
        if !deaf {
            self.edit(&other, |p| p.requests.insert(me.into(), now).is_none());
        }
        ok(self.done(&[]))
    }

    fn accept(&mut self, me: &str, other: &str) -> Reply {
        match &self.people[me] {
            p if p.friends.contains_key(other) => reply(200, json!({"ok": true})),
            p if p.requests.contains_key(other) => self.befriend(me, other),
            _ => error(404, "cette demande n'existe plus"),
        }
    }

    fn befriend(&mut self, a: &str, b: &str) -> Reply {
        if self.people[a].friends.len() >= MAX_FRIENDS {
            return error(409, "tu as déjà 50 amis, c'est le maximum");
        }
        if self.people[b].friends.len() >= MAX_FRIENDS {
            return error(409, "cette personne a déjà le maximum d'amis");
        }
        let now = now_ms();
        for (x, y) in [(a, b), (b, a)] {
            self.edit(x, |p| {
                p.requests.remove(y);
                p.sent.remove(y);
                p.friends.insert(y.into(), now).is_none()
            });
        }
        self.done(&[])
    }

    fn block(&mut self, me: &str, other: &str) -> Reply {
        if self.people[me].blocked.len() >= MAX_BLOCKED {
            return error(409, "trop de personnes bloquées");
        }
        self.edit(me, |p| p.unlink(other) | p.blocked.insert(other.into()));
        // L'autre perd un ami, comme pour un simple retrait ; sa demande en attente, elle, ne bouge pas.
        self.edit(other, |p| (p.friends.contains_key(me) || p.requests.contains_key(me)) && p.unlink(me));
        self.done(&[me, other])
    }

    /// Dépose un message chiffré chez un ami.
    fn send(&mut self, me: &str, other: &str, body: &Value) -> Reply {
        let Some(blob) = body["blob"].as_str().filter(|b| !b.is_empty()) else { return error(400, "message manquant") };
        if blob.len() > MAX_BLOB {
            return error(413, "message trop gros");
        }
        if !self.people[me].friends.contains_key(other) {
            return error(403, "vous n'êtes pas amis");
        }
        let sends = self.sends.entry((me.into(), other.into())).or_default();
        if recent(sends, SENDS_WINDOW) >= SENDS {
            return error(429, "trop de messages à la suite, attends un peu");
        }
        let now = now_ms();
        let Some(them) = self.people.get_mut(other) else { return error(404, "personne inconnue") };
        them.mail.retain(|m| m.t > now - KEEP_MAIL);
        let size: usize = them.mail.iter().map(|m| m.blob.len()).sum();
        if them.mail.iter().filter(|m| m.from == me).count() >= MAX_FROM_ONE || size + blob.len() > MAX_BOX {
            return error(507, "sa boîte est pleine, attends qu'il réponde");
        }
        sends.push(now);
        let id = random_hex(8);
        them.mail.push(Mail { id: id.clone(), from: me.into(), t: now, blob: blob.into() });
        them.bump();
        match self.save_mail(other) {
            Ok(_) => reply(200, json!({"id": id})),
            Err(_) => error(500, "enregistrement impossible"),
        }
    }

    /// Message traité : il disparaît pour tous les appareils du compte. Déjà effacé ailleurs = réussi aussi.
    fn read(&mut self, me: &str, id: &str) -> Reply {
        self.edit(me, |p| {
            let n = p.mail.len();
            p.mail.retain(|m| m.id != id);
            n != p.mail.len()
        });
        match self.save_mail(me) {
            Ok(_) => reply(200, json!({"ok": true})),
            Err(_) => error(500, "enregistrement impossible"),
        }
    }

    /// Compte effacé : il disparaît aussi chez les autres.
    pub fn forget(&mut self, space: &str) -> std::io::Result<()> {
        if self.people.remove(space).is_none() {
            return Ok(());
        }
        let _ = fs::remove_file(self.mail_file(space));
        let mut boxes = Vec::new();
        for (s, p) in &mut self.people {
            if p.unlink(space) | p.blocked.remove(space) {
                p.bump();
                boxes.push(s.clone());
            }
        }
        self.save()?;
        boxes.iter().try_for_each(|b| self.save_mail(b))
    }

    /// Ménage régulier : messages trop vieux et compteurs qui ne servent plus.
    pub fn purge(&mut self) {
        let old = now_ms() - KEEP_MAIL;
        let mut boxes = Vec::new();
        for (s, p) in &mut self.people {
            let n = p.mail.len();
            p.mail.retain(|m| m.t > old);
            if n != p.mail.len() {
                p.bump();
                boxes.push(s.clone());
            }
        }
        for b in boxes {
            if let Err(e) = self.save_mail(&b) {
                eprintln!("Ménage d'une boîte impossible : {e}");
            }
        }
        self.asks.retain(|_, l| recent(l, HOUR) > 0);
        self.sends.retain(|_, l| recent(l, SENDS_WINDOW) > 0);
    }

    /// Vieillit tous les messages, pour les tests.
    #[cfg(test)]
    pub fn age(&mut self, ms: i64) {
        self.people.values_mut().flat_map(|p| &mut p.mail).for_each(|m| m.t -= ms);
    }
}
