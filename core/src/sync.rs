//! Synchronisation avec les autres appareils (téléphone) par un serveur relais qui ne voit que des données
//! chiffrées. Ce module ne touche pas au réseau : il tient le registre des éléments déjà connus (date et
//! empreinte de chacun) pour en tirer les changements à envoyer, et décide si un changement reçu l'emporte.
//!
//! Règles : la modification la plus récente l'emporte, élément par élément ; une suppression laisse une
//! pierre tombale (id, date) pour qu'un appareil en retard ne fasse pas revenir l'élément.
//! Un changement automatique (rappel qui sonne) garde la date de l'élément, à peine avancée : fait sur une copie
//! en retard, il ne doit pas l'emporter sur une suppression ou une modification faite ailleurs entre-temps.
//! Format partagé avec l'appli Android et le serveur : voir `server/README.md`.

use crate::sha256::Sha256;
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;

/// Listes synchronisées (clé du store) ; chaque élément a un champ `id`.
/// `phoneChat` : questions posées sur le téléphone et réponses du PC (voir `remote`).
/// `phoneFiles` : fichiers déposés sur le relais, que le téléphone vient chercher puis retire de la liste.
/// `pcFiles` : l'inverse, fichiers partagés sur le téléphone, que le premier PC vient chercher.
/// `phoneLinks` : liens envoyés au téléphone, qui les montre puis les retire de la liste.
/// `phoneLow` : téléphones presque déchargés et débranchés, écrits par eux seuls (voir `ui/low.rs`).
/// `pcOrders` : ordres du téléphone (verrouiller, mode), retirés par le PC qui les exécute ; `pcs` : les PC et leur mode en cours (voir `ui/orders.rs`).
/// `direct` : gros fichiers qui passent en direct entre PC et téléphone (voir `ui/direct.rs`).
/// `faces` : photos de profil, la sienne (`me`) et celles des amis (leur `uid`) ; le téléphone les ignore.
pub const LISTS: [&str; 14] = [
    "todos", "reminders", "notes", "noteFolders", "modes", "phoneChat", "phoneFiles", "pcFiles", "phoneLinks", "phoneLow", "pcOrders", "pcs", "direct", "faces",
];
/// Réglages communs à tous les appareils ; les autres (largeur, position…) restent propres à chacun.
pub const SETTINGS: [&str; 3] = ["theme", "accent", "customInstr"];
/// Changements par envoi au plus.
const BATCH: usize = 200;
/// Taille d'un envoi au plus (avant chiffrement).
pub const MAX_SEND: usize = 1 << 20;
/// Élément le plus gros que le serveur accepte (8 Mio une fois chiffré et mis en base64).
const MAX_ITEM: usize = 5 << 20;

/// Un élément créé, modifié (`data`) ou supprimé (`None`) à l'heure `t` (ms).
#[derive(Clone, Debug, PartialEq)]
pub struct Change {
    pub kind: String,
    pub id: String,
    pub t: i64,
    pub data: Option<Value>,
}

impl Change {
    pub fn json(&self) -> Value {
        json!({"k": self.kind, "id": self.id, "t": self.t, "d": self.data.clone().unwrap_or(Value::Null)})
    }
    pub fn read(v: &Value) -> Option<Change> {
        let kind = v.get("k")?.as_str()?;
        if !LISTS.contains(&kind) && kind != "settings" {
            return None;
        }
        let id = v.get("id")?.as_str().filter(|s| !s.is_empty())?;
        let data = v.get("d").filter(|d| !d.is_null()).cloned();
        if kind != "settings" && data.as_ref().is_some_and(|d| d.get("id").and_then(Value::as_str) != Some(id)) {
            return None;
        }
        Some(Change { kind: kind.into(), id: id.into(), t: v.get("t")?.as_i64()?, data })
    }
}

impl Change {
    fn len(&self) -> usize {
        self.json().to_string().len()
    }
    /// Trop gros pour le serveur : il bloquerait tout ce qui le suit.
    pub fn too_big(&self) -> bool {
        self.len() > MAX_ITEM
    }
}

/// Le prochain envoi : le début de la file, un changement au moins s'il y en a.
pub fn batch(queue: &[Change]) -> &[Change] {
    let (mut n, mut size) = (0, 0);
    for c in queue.iter().take(BATCH) {
        size += c.len();
        if n > 0 && size > MAX_SEND {
            break;
        }
        n += 1;
    }
    &queue[..n]
}

/// Empreinte courte d'un élément ; vide pour une pierre tombale.
fn print(v: Option<&Value>) -> String {
    let Some(v) = v else { return String::new() };
    let mut h = Sha256::default();
    h.update(v.to_string().as_bytes());
    h.hex()[..16].into()
}

/// Éléments d'une clé du store, par id : les objets d'une liste, ou les réglages communs (`{"v": valeur}`).
pub fn items(kind: &str, v: &Value) -> Vec<(String, Value)> {
    if kind == "settings" {
        let Some(m) = v.as_object() else { return Vec::new() };
        return SETTINGS.iter().filter_map(|k| Some((k.to_string(), json!({"v": m.get(*k)?})))).collect();
    }
    let Some(a) = v.as_array() else { return Vec::new() };
    a.iter()
        .filter_map(|x| Some((x.get("id")?.as_str().filter(|s| !s.is_empty())?.to_string(), x.clone())))
        .collect()
}

/// Ce que cet appareil sait des éléments synchronisés, et ce qui reste à envoyer.
#[derive(Default, Debug, PartialEq)]
pub struct Ledger {
    /// clé → id → (date, empreinte) ; empreinte vide = supprimé
    known: BTreeMap<String, BTreeMap<String, (i64, String)>>,
    /// changements faits ici, pas encore reçus par le serveur
    pub outbox: Vec<Change>,
    /// dernier numéro reçu du serveur
    pub seen: u64,
}

impl Ledger {
    pub fn read(v: Option<Value>) -> Ledger {
        let mut l = Ledger::default();
        let Some(Value::Object(m)) = v else { return l };
        l.seen = m.get("seen").and_then(Value::as_u64).unwrap_or(0);
        for (kind, ids) in m.get("known").and_then(Value::as_object).into_iter().flatten() {
            let ids = ids.as_object().into_iter().flatten().filter_map(|(id, e)| {
                Some((id.clone(), (e.get(0)?.as_i64()?, e.get(1)?.as_str()?.to_string())))
            });
            l.known.insert(kind.clone(), ids.collect());
        }
        let out = m.get("outbox").and_then(Value::as_array);
        l.outbox = out.into_iter().flatten().filter_map(Change::read).collect();
        l
    }
    pub fn json(&self) -> Value {
        let known: Map<String, Value> = (self.known.iter())
            .map(|(k, ids)| (k.clone(), ids.iter().map(|(id, (t, h))| (id.clone(), json!([t, h]))).collect()))
            .collect();
        json!({"seen": self.seen, "known": known, "outbox": self.outbox.iter().map(Change::json).collect::<Vec<_>>()})
    }

    /// Compare l'état enregistré d'une clé à ce qui est connu ; les différences partent dans `outbox`.
    /// Renvoie les changements trouvés.
    pub fn diff(&mut self, kind: &str, v: &Value, now: i64) -> Vec<Change> {
        self.diff_as(kind, v, now, false)
    }
    /// Comme `diff`, pour un changement que personne n'a demandé (rappel qui sonne, rappel répété qui avance) :
    /// un élément déjà connu garde sa date + 1 ms au lieu de prendre l'heure actuelle.
    pub fn diff_auto(&mut self, kind: &str, v: &Value, now: i64) -> Vec<Change> {
        self.diff_as(kind, v, now, true)
    }
    fn diff_as(&mut self, kind: &str, v: &Value, now: i64, auto: bool) -> Vec<Change> {
        if !LISTS.contains(&kind) && kind != "settings" {
            return Vec::new();
        }
        let known = self.known.entry(kind.into()).or_default();
        let mut found = Vec::new();
        let mut here = std::collections::HashSet::new();
        for (id, item) in items(kind, v) {
            let h = print(Some(&item));
            here.insert(id.clone());
            match known.get(&id) {
                Some((_, old)) if *old == h => {}
                k => {
                    let t = match k {
                        Some(k) if auto => k.0 + 1,
                        _ => now.max(k.map_or(0, |k| k.0 + 1)),
                    };
                    known.insert(id.clone(), (t, h));
                    found.push(Change { kind: kind.into(), id, t, data: Some(item) });
                }
            }
        }
        for (id, (t, h)) in known.iter_mut() {
            if !h.is_empty() && !here.contains(id) {
                *t = now.max(*t + 1);
                h.clear();
                found.push(Change { kind: kind.into(), id: id.clone(), t: *t, data: None });
            }
        }
        // Un élément changé deux fois avant l'envoi : seule la dernière version part.
        self.outbox.retain(|o| !found.iter().any(|f| f.kind == o.kind && f.id == o.id));
        self.outbox.extend(found.iter().cloned());
        found
    }

    /// Le changement reçu l'emporte-t-il sur ce qu'on a ? Si oui, il devient l'état connu.
    /// À égalité de date, la plus grande empreinte gagne : tous les appareils font le même choix.
    pub fn accept(&mut self, c: &Change) -> bool {
        let h = print(c.data.as_ref());
        let known = self.known.entry(c.kind.clone()).or_default();
        let wins = match known.get(&c.id) {
            None => c.data.is_some(),
            Some((t, old)) => c.t > *t || (c.t == *t && h > *old),
        };
        if wins || (c.data.is_none() && !known.contains_key(&c.id)) {
            known.insert(c.id.clone(), (c.t, h));
            // Un changement local plus ancien sur le même élément n'a plus lieu d'être envoyé.
            self.outbox.retain(|o| !(o.kind == c.kind && o.id == c.id && o.t <= c.t));
        }
        wins
    }

    /// Refait les empreintes des éléments connus d'une clé, tels qu'ils sont enregistrés, sans toucher à leurs dates ni
    /// à la file : pour reprendre un registre dont les empreintes étaient calculées autrement.
    pub fn rehash(&mut self, kind: &str, v: &Value) {
        let Some(known) = self.known.get_mut(kind) else { return };
        for (id, item) in items(kind, v) {
            if let Some((_, h)) = known.get_mut(&id).filter(|e| !e.1.is_empty()) {
                *h = print(Some(&item));
            }
        }
    }

    /// Retire de la file les changements que le serveur a reçus.
    pub fn sent(&mut self, done: &[Change]) {
        self.outbox.retain(|o| !done.contains(o));
    }
}

/// Applique un changement accepté à une liste (`Vec` d'objets) : remplace, ajoute à la fin ou retire.
pub fn apply_list(list: &mut Vec<Map<String, Value>>, c: &Change) {
    let at = list.iter().position(|x| x.get("id").and_then(Value::as_str) == Some(c.id.as_str()));
    match (&c.data, at) {
        (Some(Value::Object(m)), Some(i)) => list[i] = m.clone(),
        (Some(Value::Object(m)), None) => list.push(m.clone()),
        (None, Some(i)) => {
            list.remove(i);
        }
        _ => {}
    }
}

/// Applique un réglage commun accepté.
pub fn apply_setting(settings: &mut Map<String, Value>, c: &Change) {
    match c.data.as_ref().and_then(|d| d.get("v")) {
        Some(v) => settings.insert(c.id.clone(), v.clone()),
        None => settings.remove(&c.id),
    };
}

/// Dernier état de chaque élément d'un journal entier, sortes inconnues comprises : un dock plus récent peut en
/// avoir envoyé que celui-ci ne connaît pas.
pub type Whole = BTreeMap<(String, String), (i64, String, Value)>;

/// Ajoute un envoi déchiffré à `all`, avec la même règle que `Ledger::accept`. Faux : illisible, rien n'est sûr.
pub fn merge(all: &mut Whole, plain: &[u8]) -> bool {
    let v: Value = serde_json::from_slice(plain).unwrap_or(Value::Null);
    let Some(list) = v["changes"].as_array() else { return false };
    for c in list {
        let (Some(k), Some(id), Some(t)) = (c["k"].as_str(), c["id"].as_str(), c["t"].as_i64()) else { return false };
        let h = print(c.get("d").filter(|d| !d.is_null()));
        let key = (k.to_string(), id.to_string());
        if all.get(&key).is_none_or(|(old, was, _)| t > *old || (t == *old && h > *was)) {
            all.insert(key, (t, h, c.clone()));
        }
    }
    true
}

/// Le même contenu, en aussi peu d'envois que possible.
pub fn repack(dev: &str, all: &Whole, max: usize) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    let (mut part, mut size) = (Vec::new(), 0);
    let mut close = |part: &mut Vec<&Value>| out.push(json!({"dev": dev, "changes": std::mem::take(part)}).to_string().into_bytes());
    for (_, _, c) in all.values() {
        let n = c.to_string().len();
        if !part.is_empty() && size + n > max {
            close(&mut part);
            size = 0;
        }
        size += n;
        part.push(c);
    }
    if !part.is_empty() {
        close(&mut part);
    }
    out
}

// ------------------------------------------------------------ chiffrement

/// Octets aléatoires du système.
pub fn random<const N: usize>() -> [u8; N] {
    let mut b = [0u8; N];
    getrandom::getrandom(&mut b).expect("aléa du système indisponible");
    b
}

/// Chiffre un envoi : base64(nonce de 12 octets ‖ texte chiffré ‖ étiquette). L'espace sert de donnée associée :
/// un envoi recopié d'un autre espace ne se déchiffre pas.
pub fn seal(key: &[u8; 32], space: &str, plain: &[u8]) -> String {
    b64(&seal_raw(key, space, plain))
}

/// Comme `seal`, sans le base64 (morceaux de fichier).
pub fn seal_raw(key: &[u8; 32], aad: &str, plain: &[u8]) -> Vec<u8> {
    use chacha20poly1305::aead::{Aead, KeyInit, Payload};
    let nonce = random::<12>();
    let c = chacha20poly1305::ChaCha20Poly1305::new(key.into());
    let mut out = nonce.to_vec();
    out.extend(c.encrypt(&nonce.into(), Payload { msg: plain, aad: aad.as_bytes() }).expect("chiffrement"));
    out
}

/// Déchiffre un envoi ; `None` s'il a été modifié ou vient d'une autre clé.
pub fn open(key: &[u8; 32], space: &str, blob: &str) -> Option<Vec<u8>> {
    open_raw(key, space, &unb64(blob)?)
}

/// Comme `open`, sans le base64 (morceaux de fichier).
pub fn open_raw(key: &[u8; 32], aad: &str, raw: &[u8]) -> Option<Vec<u8>> {
    use chacha20poly1305::aead::{Aead, KeyInit, Payload};
    if raw.len() < 12 + 16 {
        return None;
    }
    let (nonce, msg) = raw.split_at(12);
    let c = chacha20poly1305::ChaCha20Poly1305::new(key.into());
    c.decrypt(nonce.into(), Payload { msg, aad: aad.as_bytes() }).ok()
}

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Base64 standard, avec bourrage.
pub fn b64(data: &[u8]) -> String {
    let mut s = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            s.push(if i <= c.len() { B64[(n >> (18 - 6 * i)) as usize & 63] as char } else { '=' });
        }
    }
    s
}

/// Lit le base64 standard ou « URL » (`-_`), avec ou sans bourrage.
pub fn unb64(s: &str) -> Option<Vec<u8>> {
    let val = |b: u8| match b {
        b'A'..=b'Z' => Some(b - b'A'),
        b'a'..=b'z' => Some(b - b'a' + 26),
        b'0'..=b'9' => Some(b - b'0' + 52),
        b'+' | b'-' => Some(62),
        b'/' | b'_' => Some(63),
        _ => None,
    };
    let s = s.trim_end_matches('=').as_bytes();
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    for c in s.chunks(4) {
        if c.len() == 1 {
            return None;
        }
        let mut n = 0u32;
        for (i, &b) in c.iter().enumerate() {
            n |= (val(b)? as u32) << (18 - 6 * i);
        }
        out.extend(&n.to_be_bytes()[1..c.len()]);
    }
    Some(out)
}

/// Contenu chiffré d'un envoi : les changements, et l'appareil qui les a faits.
pub fn pack(dev: &str, changes: &[Change]) -> Vec<u8> {
    json!({"dev": dev, "changes": changes.iter().map(Change::json).collect::<Vec<_>>()}).to_string().into_bytes()
}

/// Changements d'un envoi déchiffré ; ceux qui ne sont pas lisibles sont ignorés.
pub fn unpack(plain: &[u8]) -> Vec<Change> {
    let v: Value = serde_json::from_slice(plain).unwrap_or(Value::Null);
    v.get("changes").and_then(Value::as_array).into_iter().flatten().filter_map(Change::read).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn todos(items: &[(&str, &str)]) -> Value {
        Value::Array(items.iter().map(|(id, text)| json!({"id": id, "text": text})).collect())
    }

    #[test]
    fn envois_decoupes() {
        let c = |n: usize| Change { kind: "notes".into(), id: "a".into(), t: 1, data: Some(json!({"id": "a", "html": "x".repeat(n)})) };
        assert_eq!(batch(&[]).len(), 0);
        assert_eq!(batch(&vec![c(1); 450]).len(), 200);
        assert_eq!(batch(&[c(600_000), c(600_000), c(1)]).len(), 1, "un Mio par envoi");
        assert_eq!(batch(&[c(3 << 20), c(1)]).len(), 1, "un gros élément part seul");
        assert!(!c(3 << 20).too_big() && c(6 << 20).too_big());
    }

    #[test]
    fn journal_resume() {
        let send = |c: Value| json!({"dev": "x", "changes": c}).to_string().into_bytes();
        let mut all = Whole::new();
        assert!(merge(&mut all, &send(json!([{"k": "todos", "id": "a", "t": 5, "d": {"id": "a", "text": "neuf"}}, {"k": "todos", "id": "b", "t": 1, "d": {"id": "b"}}]))));
        // Plus vieux : ignoré ; supprimé : la pierre tombale reste ; sorte inconnue : gardée telle quelle.
        assert!(merge(&mut all, &send(json!([{"k": "todos", "id": "a", "t": 4, "d": {"id": "a", "text": "vieux"}}, {"k": "todos", "id": "b", "t": 2, "d": null}]))));
        assert!(merge(&mut all, &send(json!([{"k": "demain", "id": "z", "t": 1, "d": {"id": "z"}, "plus": 1}]))));
        assert!(!merge(&mut all, b"{}") && !merge(&mut all, &send(json!([{"k": "todos"}]))));
        for max in [1, 1 << 20] {
            let parts = repack("pc", &all, max);
            assert_eq!(parts.len(), if max == 1 { 3 } else { 1 });
            let mut again = Whole::new();
            assert!(parts.iter().all(|p| merge(&mut again, p)));
            assert_eq!(again, all);
        }
        // Un appareil qui a déjà tout n'y voit rien de neuf ; un nouveau retrouve le même état.
        let changes: Vec<Change> = repack("pc", &all, 1 << 20).iter().flat_map(|p| unpack(p)).collect();
        let mut l = Ledger::default();
        assert_eq!(changes.iter().filter(|c| l.accept(c)).count(), 1);
        assert_eq!(changes.iter().filter(|c| l.accept(c)).count(), 0);
        assert!(repack("pc", &Whole::new(), 1).is_empty());
    }

    #[test]
    fn diff_trouve_ajouts_modifs_et_suppressions() {
        let mut l = Ledger::default();
        assert_eq!(l.diff("todos", &todos(&[("a", "pain"), ("b", "lait")]), 100).len(), 2);
        assert_eq!(l.diff("todos", &todos(&[("a", "pain"), ("b", "lait")]), 200).len(), 0, "rien n'a changé");
        l.outbox.clear();
        assert_eq!(l.diff("todos", &todos(&[("a", "pain complet")]), 300).len(), 2);
        assert_eq!(l.outbox[0].data.as_ref().unwrap()["text"], "pain complet");
        assert_eq!((l.outbox[1].id.as_str(), l.outbox[1].data.is_none(), l.outbox[1].t), ("b", true, 300));
        // La pierre tombale n'est pas renvoyée.
        assert_eq!(l.diff("todos", &todos(&[("a", "pain complet")]), 400).len(), 0);
    }

    #[test]
    fn deux_modifs_avant_envoi_une_seule_part() {
        let mut l = Ledger::default();
        l.diff("todos", &todos(&[("a", "1")]), 100);
        l.diff("todos", &todos(&[("a", "2")]), 100);
        assert_eq!(l.outbox.len(), 1);
        assert_eq!(l.outbox[0].t, 101, "la date avance même si l'horloge n'a pas bougé");
    }

    #[test]
    fn reglages_communs_seulement() {
        let mut l = Ledger::default();
        let s = json!({"theme": "sombre", "accent": "rose", "width": 900, "dockX": 12});
        assert_eq!(l.diff("settings", &s, 1).len(), 2);
        assert!(l.outbox.iter().all(|c| SETTINGS.contains(&c.id.as_str())));
        assert_eq!(l.diff("settings", &json!({"theme": "sombre", "accent": "rose", "width": 1000}), 2).len(), 0);
        assert_eq!(l.diff("timer", &json!({"x": 1}), 3).len(), 0, "clé non synchronisée");
    }

    #[test]
    fn le_plus_recent_l_emporte() {
        let mut l = Ledger::default();
        l.diff("todos", &todos(&[("a", "ici")]), 500);
        let old = Change { kind: "todos".into(), id: "a".into(), t: 400, data: Some(json!({"id": "a", "text": "là-bas"})) };
        assert!(!l.accept(&old));
        assert_eq!(l.outbox.len(), 1, "le changement local reste à envoyer");
        let new = Change { t: 600, ..old };
        assert!(l.accept(&new));
        assert!(l.outbox.is_empty(), "le changement local, plus ancien, ne part plus");
        // Ce qu'on vient d'appliquer n'est pas renvoyé.
        let mut list = list_of(&todos(&[("a", "ici")]));
        apply_list(&mut list, &new);
        assert_eq!(l.diff("todos", &Value::Array(list.into_iter().map(Value::Object).collect()), 700).len(), 0);
    }

    fn list_of(v: &Value) -> Vec<Map<String, Value>> {
        v.as_array().unwrap().iter().map(|x| x.as_object().unwrap().clone()).collect()
    }

    #[test]
    fn une_suppression_ne_revient_pas() {
        let mut l = Ledger::default();
        l.diff("todos", &todos(&[("a", "x")]), 100);
        l.diff("todos", &todos(&[]), 200);
        let late = Change { kind: "todos".into(), id: "a".into(), t: 150, data: Some(json!({"id": "a", "text": "x"})) };
        assert!(!l.accept(&late), "modifié avant la suppression : reste supprimé");
        let gone = Change { kind: "todos".into(), id: "z".into(), t: 50, data: None };
        assert!(!l.accept(&gone), "rien à retirer");
        let again = Change { kind: "todos".into(), id: "z".into(), t: 40, data: Some(json!({"id": "z"})) };
        assert!(!l.accept(&again), "la pierre tombale reçue est retenue");
    }

    /// Une copie en retard (dock de dev, téléphone resté éteint) fait sonner un rappel supprimé ailleurs :
    /// la suppression, plus récente que la dernière vraie modification, l'emporte quand même.
    #[test]
    fn un_rappel_qui_sonne_ne_revient_pas() {
        let start = json!([{"id": "r", "text": "Appeler", "firedAt": null}]);
        let (mut vieux, mut pc) = (Ledger::default(), Ledger::default());
        vieux.diff("reminders", &start, 100);
        pc.diff("reminders", &start, 100);
        pc.diff("reminders", &json!([]), 500); // supprimé sur le PC
        let fired = json!([{"id": "r", "text": "Appeler", "firedAt": 900}]);
        let c = vieux.diff_auto("reminders", &fired, 900);
        assert_eq!(c[0].t, 101, "garde la date de la dernière vraie modification");
        assert!(!pc.accept(&c[0]), "la suppression l'emporte");
        assert_eq!(vieux.diff_auto("reminders", &json!([{"id": "n", "firedAt": 900}]), 900)[0].t, 900, "nouveau : l'heure");
        // Une vraie modification faite ensuite, elle, l'emporte.
        let edit = vieux.diff("reminders", &json!([{"id": "r", "text": "Rappeler", "firedAt": 900}]), 1000);
        assert!(pc.accept(&edit[0]));
    }

    #[test]
    fn egalite_meme_choix_partout() {
        let a = Change { kind: "todos".into(), id: "x".into(), t: 9, data: Some(json!({"id": "x", "text": "a"})) };
        let b = Change { data: Some(json!({"id": "x", "text": "b"})), ..a.clone() };
        let (mut l1, mut l2) = (Ledger::default(), Ledger::default());
        l1.accept(&a);
        l1.accept(&b);
        l2.accept(&b);
        l2.accept(&a);
        assert_eq!(l1.known, l2.known);
    }

    #[test]
    fn deux_appareils_convergent() {
        // PC et téléphone partent de la même liste, chacun change un élément différent.
        let start = todos(&[("a", "1"), ("b", "2")]);
        let (mut pc, mut tel) = (Ledger::default(), Ledger::default());
        pc.diff("todos", &start, 10);
        for c in pc.outbox.clone() {
            tel.accept(&c);
        }
        pc.outbox.clear();
        let mut pc_list = list_of(&start);
        let mut tel_list = list_of(&start);
        pc_list[0].insert("text".into(), json!("1 bis"));
        tel_list.remove(1);
        let to_value = |l: &Vec<Map<String, Value>>| Value::Array(l.iter().cloned().map(Value::Object).collect());
        pc.diff("todos", &to_value(&pc_list), 20);
        tel.diff("todos", &to_value(&tel_list), 21);
        for c in tel.outbox.clone() {
            if pc.accept(&c) {
                apply_list(&mut pc_list, &c);
            }
        }
        for c in pc.outbox.clone() {
            if tel.accept(&c) {
                apply_list(&mut tel_list, &c);
            }
        }
        assert_eq!(pc_list, tel_list);
        assert_eq!(pc_list.len(), 1);
        assert_eq!(pc_list[0]["text"], "1 bis");
    }

    #[test]
    fn registre_relu_a_l_identique() {
        let mut l = Ledger::default();
        l.diff("todos", &todos(&[("a", "x"), ("b", "y")]), 5);
        l.diff("todos", &todos(&[("a", "x")]), 6);
        l.seen = 42;
        assert_eq!(Ledger::read(Some(l.json())), l);
    }

    #[test]
    fn chiffrement() {
        let key = random::<32>();
        let blob = seal(&key, "espace", b"bonjour");
        assert_eq!(open(&key, "espace", &blob).as_deref(), Some(&b"bonjour"[..]));
        assert_eq!(open(&key, "autre", &blob), None);
        assert_eq!(open(&random::<32>(), "espace", &blob), None);
        let mut raw = unb64(&blob).unwrap();
        raw[14] ^= 1;
        assert_eq!(open(&key, "espace", &b64(&raw)), None);
    }

    #[test]
    fn base64() {
        for s in ["", "f", "fo", "foo", "foob", "fooba", "foobar"] {
            assert_eq!(unb64(&b64(s.as_bytes())).unwrap(), s.as_bytes());
        }
        assert_eq!(b64(b"foobar"), "Zm9vYmFy");
        assert_eq!(b64(b"fo"), "Zm8=");
        assert_eq!(unb64("-_8").unwrap(), vec![0xfb, 0xff]);
    }

    #[test]
    fn envoi_lu_a_l_identique() {
        let c = vec![
            Change { kind: "notes".into(), id: "n".into(), t: 3, data: Some(json!({"id": "n", "html": "<b>é</b>"})) },
            Change { kind: "settings".into(), id: "theme".into(), t: 4, data: None },
        ];
        assert_eq!(unpack(&pack("pc", &c)), c);
        assert!(unpack(br#"{"changes":[{"k":"keys","id":"a","t":1}]}"#).is_empty(), "clé inconnue refusée");
    }
}
