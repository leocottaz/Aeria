//! Fichiers entre amis, en direct : le relais fait passer des morceaux chiffrés d'un compte à l'autre sans jamais
//! les écrire sur le disque. Celui qui reçoit ouvre le passage (= il a accepté) ; l'expéditeur dépose les morceaux,
//! quelques-uns d'avance au plus ; un morceau est oublié dès que l'autre dit l'avoir écrit. Chacun peut en faire
//! passer plusieurs à la fois (`free`, `have`) ; les docks d'avant, un par un, marchent toujours.
//!
//! Le même passage sert entre deux appareils d'un compte (gros fichiers PC ↔ téléphone) : celui qui ouvre reçoit, les
//! autres envoient ; le premier qui ouvre est le seul à recevoir.
//!
//! Rien n'est gardé au redémarrage : celui qui reçoit rouvre le passage là où il en était, l'envoi reprend de là.

use crate::{error, reply, Reply};
use serde_json::json;
use std::collections::{BTreeMap, HashMap};
use std::sync::{Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// Morceaux d'avance au plus.
const AHEAD: usize = 8;
/// Taille d'un morceau chiffré au plus.
const MAX_PART: usize = (2 << 20) + 64;
/// Morceaux en mémoire, tous passages confondus.
const MAX_ALL: usize = 128 << 20;
/// Part d'un compte qui reçoit : large tant qu'il y a de la place, puis deux morceaux pour que tous avancent.
const SHARE: usize = 48 << 20;
const SMALL_SHARE: usize = 2 * MAX_PART;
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
    /// entre appareils d'un même compte : celui qui reçoit
    dev: Option<String>,
    /// premier morceau que le destinataire n'a pas encore
    base: usize,
    parts: BTreeMap<usize, Vec<u8>>,
    /// dernier signe du destinataire
    seen: Instant,
}

impl Lane {
    fn size(&self) -> usize {
        self.parts.values().map(Vec::len).sum()
    }
    /// Premier morceau qui manque.
    fn end(&self) -> usize {
        (self.base..).find(|n| !self.parts.contains_key(n)).unwrap_or(self.base)
    }
    /// Morceaux à déposer, le plus pressé d'abord ; octets en mémoire : `all` en tout, `mine` pour ce destinataire.
    fn free(&self, all: usize, mine: usize) -> Vec<usize> {
        let share = if all > MAX_ALL / 2 { SMALL_SHARE } else { SHARE };
        let room = MAX_ALL.saturating_sub(all).min(share.saturating_sub(mine)) / MAX_PART;
        (self.base..self.base + AHEAD).filter(|n| !self.parts.contains_key(n)).take(room).collect()
    }
    /// Le destinataire a tout ce qui précède `n`.
    fn drop_before(&mut self, n: usize) {
        self.parts = self.parts.split_off(&n);
        self.base = n;
    }
}

/// Requête déjà identifiée (`State::route`).
pub struct Ask {
    pub me: String,
    /// appareil qui demande
    pub dev: String,
    /// à l'ouverture : l'expéditeur est un autre appareil du même compte
    pub own: bool,
    /// espaces de ses amis, en ce moment
    pub friends: Vec<String>,
    /// expéditeur, à l'ouverture
    pub other: Option<String>,
    pub method: String,
    pub id: String,
    pub part: Option<usize>,
    /// premier morceau voulu, à l'ouverture
    pub next: usize,
    /// destinataire : tout ce qui précède est chez lui (absent : ce qui précède le morceau demandé)
    pub have: Option<usize>,
    pub wait: u64,
}

#[derive(Default)]
pub struct Pass {
    lanes: Mutex<HashMap<String, Lane>>,
    moved: Condvar,
}

/// `want` : le premier de `free`, pour les docks qui les déposent un par un.
fn todo(free: Vec<usize>) -> Reply {
    reply(200, json!({"want": free.first(), "free": free}))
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
            let all: usize = lanes.values().map(Lane::size).sum();
            let to = lanes.get(&a.id).map(|l| l.to.clone());
            let his: usize = lanes.values().filter(|l| Some(&l.to) == to.as_ref()).map(Lane::size).sum();
            let mine = |l: &&mut Lane| l.from == a.me || l.to == a.me;
            let Some(l) = lanes.get_mut(&a.id).filter(mine) else { return closed() };
            let sender = l.dev.as_ref().map_or(l.from == a.me, |d| *d != a.dev);
            if a.method == "DELETE" || l.dev.is_none() && !a.friends.contains(if sender { &l.to } else { &l.from }) {
                lanes.remove(&a.id);
                self.moved.notify_all();
                return if a.method == "DELETE" { reply(200, json!({"ok": true})) } else { closed() };
            }
            let free = l.free(all, his);
            match (a.method.as_str(), a.part) {
                // Expéditeur : quel morceau déposer ? (aucun tant qu'il n'y a pas de place)
                ("GET", None) if sender => {
                    if !free.is_empty() || Instant::now() >= end {
                        return todo(free);
                    }
                }
                ("POST", Some(n)) if sender => {
                    if body.is_empty() || body.len() > MAX_PART {
                        return error(413, "morceau invalide");
                    }
                    // Pas un de ceux attendus (reprise, réponse perdue) : on dit seulement lesquels le sont.
                    if !free.contains(&n) {
                        return todo(free);
                    }
                    let (all, his) = (all + body.len(), his + body.len());
                    l.parts.insert(n, body);
                    self.moved.notify_all();
                    return todo(l.free(all, his));
                }
                // Destinataire : sans `have`, demander un morceau, c'est avoir bien reçu ceux d'avant.
                ("GET", Some(n)) if !sender => {
                    l.seen = Instant::now();
                    let have = a.have.unwrap_or(n).min(n);
                    let far = if a.have.is_some() { l.base.max(have) + AHEAD - 1 } else { l.end() };
                    if n < l.base || n > far || have > l.end() {
                        lanes.remove(&a.id);
                        self.moved.notify_all();
                        return closed();
                    }
                    if have > l.base {
                        l.drop_before(have);
                        self.moved.notify_all();
                    }
                    if let Some(p) = l.parts.get(&n) {
                        return crate::bytes(p.clone());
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
        let from = if a.own { Some(a.me.clone()) } else { a.other.filter(|o| a.friends.contains(o)) };
        let Some(from) = from else { return error(403, "vous n'êtes pas amis") };
        let dev = a.own.then_some(a.dev);
        if a.next > MAX_PARTS {
            return error(400, "morceau invalide");
        }
        match lanes.get_mut(&a.id) {
            Some(l) if l.from != from || l.to != a.me || l.dev != dev => return error(409, "identifiant déjà pris"),
            Some(l) => {
                l.seen = Instant::now();
                if (l.base..=l.end()).contains(&a.next) {
                    l.drop_before(a.next);
                } else {
                    l.parts.clear();
                    l.base = a.next;
                }
            }
            None => {
                if lanes.values().filter(|l| l.to == a.me).count() >= MAX_OPEN {
                    return error(429, "trop de fichiers à la fois");
                }
                lanes.insert(a.id, Lane { from, to: a.me, dev, base: a.next, parts: BTreeMap::new(), seen: Instant::now() });
            }
        }
        self.moved.notify_all();
        reply(200, json!({"ok": true, "ahead": AHEAD}))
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
    use serde_json::Value;
    use std::sync::Arc;

    fn ask(me: &str, method: &str, part: Option<usize>) -> Ask {
        let friends = if me == "eve" { vec![] } else { vec!["lea".into(), "bob".into()] };
        Ask { me: me.into(), dev: format!("d-{me}"), own: false, friends, other: Some("lea".into()), method: method.into(), id: "f1".into(), part, next: 0, have: None, wait: 0 }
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
        for n in 0..AHEAD - 1 {
            assert_eq!(want(put(n)), n + 1);
        }
        assert_eq!(want(put(1)), AHEAD - 1, "déjà là : rien n'est doublé");
        assert_eq!(want(put(AHEAD - 1)), Value::Null, "huit d'avance, pas plus");
        assert_eq!(want(put(AHEAD)), Value::Null);
        assert_eq!(p.lock()["f1"].parts.len(), AHEAD);
        // Redemandé (réponse perdue), le même revient ; demander le suivant l'efface.
        assert_eq!((get(0).raw, get(0).raw), (Some(vec![0; 3]), Some(vec![0; 3])));
        assert_eq!(get(2).raw, Some(vec![2; 3]));
        assert_eq!(p.lock()["f1"].parts.len(), AHEAD - 2);
        assert_eq!(want(p.serve(ask("lea", "GET", None), vec![])), AHEAD);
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
    fn plusieurs_morceaux_a_la_fois() {
        let p = Pass::default();
        assert_eq!(p.serve(ask("bob", "POST", None), vec![]).body["ahead"], AHEAD);
        let put = |n: usize| p.serve(ask("lea", "POST", Some(n)), vec![n as u8; 3]).body["free"].clone();
        let get = |n: usize, have: usize| {
            let mut a = ask("bob", "GET", Some(n));
            a.have = Some(have);
            p.serve(a, vec![])
        };
        // Déposés et pris dans le désordre ; rien n'est oublié avant que l'autre l'ait écrit.
        assert_eq!(put(2), json!([0, 1, 3, 4, 5, 6, 7]));
        assert_eq!(put(8), json!([0, 1, 3, 4, 5, 6, 7]), "trop loin");
        put(0);
        assert_eq!(get(2, 0).raw, Some(vec![2; 3]));
        assert_eq!(get(1, 0).body["error"], "pas encore");
        assert_eq!(get(0, 0).raw, Some(vec![0; 3]));
        put(1);
        assert_eq!(get(3, 2).body["error"], "pas encore");
        assert_eq!(p.lock()["f1"].parts.keys().copied().collect::<Vec<_>>(), [2]);
        // Une demande partie plus tôt arrive après : sans effet sur ce qui est gardé.
        assert_eq!(get(2, 0).raw, Some(vec![2; 3]));
        assert_eq!(put(9), json!([3, 4, 5, 6, 7, 8]));
        // Il prétend avoir ce qui n'est jamais passé, ou demande trop loin : fermé.
        assert_eq!(get(9, 9).body["error"], "passage fermé");
        assert!(p.lock().is_empty());
    }

    #[test]
    fn une_part_pour_chacun() {
        let p = Pass::default();
        let of = |who: &str, dev: &str, method: &str, id: String, part| Ask { me: who.into(), dev: dev.into(), own: true, friends: vec![], other: None, id, ..ask(who, method, part) };
        // Deux comptes prennent tout ce qu'ils peuvent sans jamais rien lire.
        for (who, i) in ["max", "tom", "zed"].iter().flat_map(|w| (0..MAX_OPEN).map(move |i| (*w, i))) {
            let id = format!("{who}{i}");
            p.serve(of(who, "a", "POST", id.clone(), None), vec![]);
            for n in 0..AHEAD {
                p.serve(of(who, "b", "POST", id.clone(), Some(n)), vec![0; MAX_PART]);
            }
        }
        let kept = p.lock().values().map(Lane::size).sum::<usize>();
        assert!(kept < MAX_ALL * 3 / 4, "{kept}");
        p.serve(of("lea", "a", "POST", "l".into(), None), vec![]);
        assert_eq!(p.serve(of("lea", "b", "POST", "l".into(), Some(0)), vec![0; MAX_PART]).body["free"], json!([1]));
    }

    #[test]
    fn entre_ses_appareils() {
        let p = Pass::default();
        let of = |dev: &str, method: &str, part: Option<usize>| Ask { me: "lea".into(), dev: dev.into(), own: true, friends: vec![], other: None, ..ask("lea", method, part) };
        assert_eq!(p.serve(of("tel", "POST", None), vec![]).status, 200);
        assert_eq!(p.serve(of("portable", "POST", None), vec![]).status, 409, "un seul reçoit");
        assert_eq!(p.serve(of("tel", "POST", None), vec![]).status, 200, "reprise");
        assert_eq!(want(p.serve(of("pc", "POST", Some(0)), vec![7])), 1);
        assert_eq!(p.serve(of("tel", "POST", Some(1)), vec![7]).status, 404, "celui qui reçoit n'envoie pas");
        assert_eq!(p.serve(of("tel", "GET", Some(0)), vec![]).raw, Some(vec![7]));
        // Un ami n'y a pas accès, même s'il connaît l'identifiant.
        assert_eq!(p.serve(ask("bob", "GET", Some(0)), vec![]).status, 404);
        assert_eq!(p.serve(ask("bob", "POST", None), vec![]).status, 409);
        assert_eq!(p.serve(of("tel", "DELETE", None), vec![]).status, 200);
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
