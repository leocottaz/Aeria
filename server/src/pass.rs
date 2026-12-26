//! Fichiers entre amis, en direct : le relais fait passer des morceaux chiffrés d'un compte à l'autre sans jamais
//! les écrire sur le disque. Celui qui reçoit ouvre le passage (= il a accepté) ; l'expéditeur dépose les morceaux
//! dans l'ordre, quelques-uns d'avance au plus ; un morceau est oublié dès que le suivant est demandé.
//!
//! Rien n'est gardé au redémarrage : celui qui reçoit rouvre le passage là où il en était, l'envoi reprend de là.

use crate::{error, reply, Reply};
use serde_json::{json, Value};
use std::collections::{HashMap, VecDeque};
use std::sync::{Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// Morceaux d'avance au plus.
const AHEAD: usize = 4;
/// Taille d'un morceau chiffré au plus.
const MAX_PART: usize = (2 << 20) + 64;
/// Morceaux en mémoire, tous passages confondus.
const MAX_ALL: usize = 128 << 20;
/// Passages ouverts par un même compte, et numéro de morceau, au plus.
const MAX_OPEN: usize = 5;
const MAX_PARTS: usize = 1000;
const MAX_WAIT: u64 = 60;
/// Sans nouvelles de celui qui reçoit, le passage se ferme.
const IDLE: Duration = Duration::from_secs(120);

struct Lane {
    /// espaces de l'expéditeur et du destinataire
    from: String,
    to: String,
    /// numéro du premier morceau en attente
    base: usize,
    parts: VecDeque<Vec<u8>>,
    /// dernier signe du destinataire
    seen: Instant,
}

impl Lane {
    fn end(&self) -> usize {
        self.base + self.parts.len()
    }
}

/// Requête déjà identifiée (`State::route`).
pub struct Ask {
    pub me: String,
    /// espaces de ses amis, en ce moment
    pub friends: Vec<String>,
    /// expéditeur, à l'ouverture
    pub other: Option<String>,
    pub method: String,
    pub id: String,
    pub part: Option<usize>,
    /// premier morceau voulu, à l'ouverture
    pub next: usize,
    pub wait: u64,
}

#[derive(Default)]
pub struct Pass {
    lanes: Mutex<HashMap<String, Lane>>,
    moved: Condvar,
}

fn closed() -> Reply {
    error(404, "passage fermé")
}

impl Pass {
    fn lock(&self) -> MutexGuard<'_, HashMap<String, Lane>> {
        self.lanes.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Ferme les passages abandonnés.
    pub fn purge(&self) {
        let n = &mut *self.lock();
        n.retain(|_, l| l.seen.elapsed() < IDLE);
    }

    pub fn serve(&self, a: Ask, body: Vec<u8>) -> Reply {
        let mut lanes = self.lock();
        lanes.retain(|_, l| l.seen.elapsed() < IDLE);
        if (a.method.as_str(), a.part) == ("POST", None) {
            return self.open(lanes, a);
        }
        let end = Instant::now() + Duration::from_secs(a.wait.min(MAX_WAIT));
        // Tout est revérifié après chaque attente : le passage a pu se fermer.
        loop {
            let all: usize = lanes.values().flat_map(|l| &l.parts).map(Vec::len).sum();
            let mine = |l: &&mut Lane| l.from == a.me || l.to == a.me;
            let Some(l) = lanes.get_mut(&a.id).filter(mine) else { return closed() };
            let sender = l.from == a.me;
            if a.method == "DELETE" || !a.friends.contains(if sender { &l.to } else { &l.from }) {
                lanes.remove(&a.id);
                self.moved.notify_all();
                return if a.method == "DELETE" { reply(200, json!({"ok": true})) } else { closed() };
            }
            let room = l.parts.len() < AHEAD && all + MAX_PART <= MAX_ALL;
            let want = if room { json!(l.end()) } else { Value::Null };
            match (a.method.as_str(), a.part) {
                // Expéditeur : quel morceau déposer ? (aucun tant qu'il n'y a pas de place)
                ("GET", None) if sender => {
                    if room || Instant::now() >= end {
                        return reply(200, json!({"want": want}));
                    }
                }
                ("POST", Some(n)) if sender => {
                    if body.is_empty() || body.len() > MAX_PART {
                        return error(413, "morceau invalide");
                    }
                    // Pas celui attendu (reprise, réponse perdue) : on dit seulement lequel l'est.
                    if room && n == l.end() {
                        l.parts.push_back(body);
                        let free = l.parts.len() < AHEAD && all + 2 * MAX_PART <= MAX_ALL;
                        let want = if free { json!(l.end()) } else { Value::Null };
                        self.moved.notify_all();
                        return reply(200, json!({"want": want}));
                    }
                    return reply(200, json!({"want": want}));
                }
                // Destinataire : demander un morceau, c'est avoir bien reçu ceux d'avant.
                ("GET", Some(n)) if !sender => {
                    l.seen = Instant::now();
                    if n < l.base || n > l.end() {
                        lanes.remove(&a.id);
                        self.moved.notify_all();
                        return closed();
                    }
                    if n > l.base {
                        l.parts.drain(..n - l.base);
                        l.base = n;
                        self.moved.notify_all();
                    }
                    if let Some(p) = l.parts.front() {
                        return Reply { status: 200, body: Value::Null, raw: Some(p.clone()) };
                    }
                    if Instant::now() >= end {
                        return error(404, "pas encore");
                    }
                }
                _ => return error(404, "inconnu"),
            }
            let left = end.saturating_duration_since(Instant::now());
            lanes = self.moved.wait_timeout(lanes, left).unwrap_or_else(|e| e.into_inner()).0;
        }
    }

    /// Le destinataire a accepté : l'expéditeur peut déposer à partir du morceau `next`.
    fn open(&self, mut lanes: MutexGuard<HashMap<String, Lane>>, a: Ask) -> Reply {
        let Some(from) = a.other.filter(|o| a.friends.contains(o)) else { return error(403, "vous n'êtes pas amis") };
        if a.next > MAX_PARTS {
            return error(400, "morceau invalide");
        }
        match lanes.get_mut(&a.id) {
            Some(l) if l.from != from || l.to != a.me => return error(409, "identifiant déjà pris"),
            Some(l) => {
                l.seen = Instant::now();
                if (l.base..=l.end()).contains(&a.next) {
                    l.parts.drain(..a.next - l.base);
                } else {
                    l.parts.clear();
                }
                l.base = a.next;
            }
            None => {
                if lanes.values().filter(|l| l.to == a.me).count() >= MAX_OPEN {
                    return error(429, "trop de fichiers à la fois");
                }
                lanes.insert(a.id, Lane { from, to: a.me, base: a.next, parts: VecDeque::new(), seen: Instant::now() });
            }
        }
        self.moved.notify_all();
        reply(200, json!({"ok": true}))
    }

    /// Vieillit tous les passages, pour les tests.
    #[cfg(test)]
    fn age(&self, d: Duration) {
        self.lock().values_mut().for_each(|l| l.seen -= d);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn ask(me: &str, method: &str, part: Option<usize>) -> Ask {
        let friends = if me == "eve" { vec![] } else { vec!["lea".into(), "bob".into()] };
        Ask { me: me.into(), friends, other: Some("lea".into()), method: method.into(), id: "f1".into(), part, next: 0, wait: 0 }
    }
    fn want(r: Reply) -> Value {
        assert_eq!(r.status, 200, "{}", r.body);
        r.body["want"].clone()
    }

    #[test]
    fn rien_sans_accord_puis_dans_l_ordre() {
        let p = Pass::default();
        let put = |n: usize| p.serve(ask("lea", "POST", Some(n)), vec![n as u8; 3]);
        let get = |n: usize| p.serve(ask("bob", "GET", Some(n)), vec![]);
        assert_eq!(put(0).status, 404, "pas encore accepté");
        assert_eq!(p.serve(ask("eve", "POST", None), vec![]).status, 403);
        assert_eq!(p.serve(ask("bob", "POST", None), vec![]).status, 200);
        assert_eq!(get(0).body["error"], "pas encore");
        assert_eq!(p.serve(ask("eve", "GET", Some(0)), vec![]).status, 404);
        for n in 0..3 {
            assert_eq!(want(put(n)), n + 1);
        }
        assert_eq!(want(put(1)), 3, "déjà là : rien n'est doublé");
        assert_eq!(want(put(3)), Value::Null, "quatre d'avance, pas plus");
        assert_eq!(want(put(4)), Value::Null);
        assert_eq!(p.lock()["f1"].parts.len(), 4);
        // Redemandé (réponse perdue), le même revient ; demander le suivant l'efface.
        assert_eq!((get(0).raw, get(0).raw), (Some(vec![0; 3]), Some(vec![0; 3])));
        assert_eq!(get(2).raw, Some(vec![2; 3]));
        assert_eq!(p.lock()["f1"].parts.len(), 2);
        assert_eq!(want(p.serve(ask("lea", "GET", None), vec![])), 4);
        // Reprise plus loin en arrière : on repart de là.
        let mut a = ask("bob", "POST", None);
        a.next = 1;
        assert_eq!(p.serve(a, vec![]).status, 200);
        assert_eq!(want(p.serve(ask("lea", "GET", None), vec![])), 1);
        assert_eq!(p.serve(ask("lea", "POST", Some(1)), vec![0; MAX_PART + 1]).status, 413);
        // Plus amis : fermé aussitôt.
        let mut a = ask("lea", "POST", Some(1));
        a.friends.clear();
        assert_eq!(p.serve(a, vec![1]).status, 404);
        assert!(p.lock().is_empty());
    }

    #[test]
    fn attente_et_abandon() {
        let p = Arc::new(Pass::default());
        p.serve(ask("bob", "POST", None), vec![]);
        let p2 = p.clone();
        let waiting = std::thread::spawn(move || {
            let mut a = ask("bob", "GET", Some(0));
            a.wait = 20;
            p2.serve(a, vec![]).raw
        });
        std::thread::sleep(Duration::from_millis(200));
        let start = Instant::now();
        p.serve(ask("lea", "POST", Some(0)), vec![7]);
        assert_eq!(waiting.join().unwrap(), Some(vec![7]));
        assert!(start.elapsed() < Duration::from_secs(3));
        // Le destinataire ne donne plus signe : tout est oublié, même si l'expéditeur insiste.
        p.age(IDLE);
        assert_eq!(p.serve(ask("lea", "GET", None), vec![]).status, 404);
        assert!(p.lock().is_empty());
        // Annulé par l'un, fermé pour l'autre. Cinq passages au plus.
        for i in 0..6 {
            let mut a = ask("bob", "POST", None);
            a.id = format!("a{i}");
            assert_eq!(p.serve(a, vec![]).status, if i < MAX_OPEN { 200 } else { 429 });
        }
        let mut a = ask("lea", "DELETE", None);
        a.id = "a1".into();
        assert_eq!(p.serve(a, vec![]).status, 200);
        assert_eq!(p.lock().len(), 4);
    }
}
