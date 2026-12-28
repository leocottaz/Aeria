//! « Toc toc » : profil et amis dans Réglages › Compte, carte Amis d'Aujourd'hui, toc toc et demandes dans la pastille.
//! L'état vient du relais en entier à chaque changement (`Circle`) ; ce module en tire ce qu'il y a de nouveau.

use super::mini::Ask;
use super::settings::{FOOT, HINT};
use super::*;
use crate::friends::{before, catch_up, code, read_code, read_key, valid_name, Answer, Circle, Keys, Letter, Msg, Person};
use crate::pass::{self, Bundle, In, Out};
use crate::relay::{Account, Renew, Want};
use serde_json::{json, Value};
use std::cell::RefCell;
use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;

/// Un toc toc attend une réponse 10 minutes ; ensuite il n'en reste qu'une trace.
const FRESH: i64 = 600_000;
/// Une réponse plus vieille n'intéresse plus personne.
const STALE: i64 = 3_600_000;
/// Trace d'un passage manqué.
const TRACE: i64 = 86_400_000;
/// Entre deux toc toc chez le même ami, puis après sa réponse.
const AGAIN: f64 = 30_000.0;
/// Il a répondu « 5 min » : on le laisse arriver.
const SOON: i64 = 300_000;
/// Marge laissée à l'ami quand on compte ces temps chez soi : le réseau et les horloges ne sont pas exacts.
const SLACK: i64 = 5_000;
/// Une demande d'ami reste dans la pastille ce temps-là, puis attend dans la page Compte.
const REQUEST: f64 = 30_000.0;
/// Un nouveau venu se montre aussi devant une appli en plein écran, un court instant.
const NEW: f64 = 8_000.0;
/// Temps pour confirmer un retrait ou un blocage.
const CONFIRM: f64 = 3_000.0;
/// Un envoi que personne n'a terminé est abandonné (le relais oublie la proposition au même moment).
const KEEP: i64 = 7 * TRACE;
/// Message non remis : nouvel essai.
const RETRY: f64 = 30_000.0;
/// Un ami sans photo connue : redemandée une fois par semaine, le temps de garde d'un message.
const LOOK: i64 = 7 * TRACE;
/// Sa propre photo, parmi celles du compte.
const ME: &str = "me";

const BODY: Style = text(12.0, 400);
const NAME: Style = text(13.0, 550);
const SMALL: Style = text(11.5, 400);
const BUTTON: Style = text(13.0, 400);
const COUNT: Style = text(12.0, 600);
const HEAD: Style = text(11.0, 700).spaced(0.6);
const ROW: f32 = 46.0;
/// ligne de la carte d'Aujourd'hui, et ses boutons de réponse
const CARD_ROW: f32 = 42.0;
const REPLY: f32 = 34.0;
/// Fichier proposé (nom, puis boutons) et fichier en route, sous le nom de l'ami.
const OFFER: f32 = 56.0;
const MOVING: f32 = 32.0;
const MAX_ROWS: usize = 4;
const RED: Color = Color::hex(0xff7b8a);
/// Couleurs des initiales.
const FACES: [(u32, u32); 6] =
    [(0x7c6cff, 0x4aa8ff), (0xff5fa8, 0xffa45c), (0x2fcf8a, 0x3fb8d8), (0xff8a3d, 0xffc04d), (0x3d8bff, 0x5fd4e8), (0xb457f0, 0xff6fae)];

#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub enum FriendDo {
    /// valider le pseudo tapé ; le modifier, ou y renoncer
    Name,
    Rename,
    /// demander en ami la personne tapée
    Ask,
    /// copier son propre code
    Code,
    Accept(String),
    Refuse(String),
    /// retirer un ami, ou annuler une demande envoyée
    Remove(String),
    Block(String),
    Unblock(String),
    Knock(String),
    /// répondre à ce message
    Reply(String, Answer),
    /// accepter ou refuser les fichiers de ce message
    Take(String),
    Decline(String),
    /// annuler cet envoi, dans un sens ou dans l'autre
    Cancel(String),
    /// donner à cet ami les fichiers déposés sur « Amis… », ou y renoncer
    Give(String),
    GiveUp,
    /// choisir sa photo, ou l'enlever
    Photo,
    NoPhoto,
    /// ouvrir la page Compte
    Page,
}

#[derive(Default)]
pub(super) struct Friends {
    keys: Option<Keys>,
    /// clé retenue pour chaque ami, propre à cet ordinateur
    pins: BTreeMap<String, String>,
    /// passages manqués : ami → heure
    missed: BTreeMap<String, i64>,
    /// `None` tant que le relais n'a rien dit
    circle: Option<Circle>,
    busy: bool,
    renaming: bool,
    /// résultat de la dernière demande : texte, erreur ou non
    note: Option<(String, bool)>,
    /// toc toc envoyés : ami → quand
    knocked: HashMap<String, f64>,
    /// ami qui a répondu → quand on pourra retoquer
    rest: HashMap<String, f64>,
    /// ami → son dernier toc toc admis, et jusqu'à quand les suivants sont ignorés (heure du relais)
    calls: HashMap<String, (String, i64)>,
    /// dernière réponse de chacun
    told: HashMap<String, (Answer, i64)>,
    /// messages traités, que le relais n'a pas encore effacés
    done: HashSet<String>,
    /// demandes et toc toc déjà annoncés (id) → quand
    seen: HashMap<String, f64>,
    /// demandes qui ont quitté la pastille
    hushed: HashSet<String>,
    confirm: Option<(FriendDo, f64)>,
    /// envois proposés ou en cours, et réceptions en cours
    outs: Vec<Out>,
    ins: Vec<In>,
    /// identifiant de l'envoi → 0 à 100
    pct: HashMap<String, u8>,
    /// messages à remettre coûte que coûte
    queue: Vec<Queued>,
    queued: u64,
    /// début des identifiants d'envoi de ce PC : un autre PC du compte ne répond pas à sa place
    tag: String,
    /// ami → dernière fois qu'on lui a fait signe
    used: BTreeMap<String, i64>,
    /// fichiers déposés sur « Amis… », en attente d'un destinataire
    parcel: Vec<PathBuf>,
    /// ami dont la photo manque → quand elle lui a été demandée
    looked: BTreeMap<String, i64>,
    /// photos décodées, avec l'état de la liste dont elles viennent
    faces: RefCell<(u64, HashMap<(String, bool), Option<Image>>)>,
}

struct Queued {
    n: u64,
    to: String,
    text: String,
    t: i64,
    next: f64,
}

/// Ligne d'un envoi sous le nom d'un ami.
#[derive(Clone)]
struct Moving {
    /// message (proposition reçue) ou envoi
    id: String,
    name: String,
    /// proposition à laquelle répondre
    offer: bool,
    icon: &'static str,
    /// `None` : en attente
    pct: Option<u8>,
}

impl Moving {
    fn h(&self) -> f32 {
        if self.offer { OFFER } else { MOVING }
    }
}

fn offer_in(m: &Letter) -> Option<&Bundle> {
    if let Msg::Offer(b) = &m.msg { Some(b) } else { None }
}

/// Couleurs de quelqu'un, toujours les mêmes.
pub(super) fn tint(pseudo: &str) -> (Color, Color) {
    let n = pseudo.bytes().fold(7usize, |h, b| h.wrapping_mul(31).wrapping_add(b as usize)) % FACES.len();
    (Color::hex(FACES[n].0), Color::hex(FACES[n].1))
}

fn at(pseudo: &str) -> String {
    format!("@{pseudo}")
}

impl Ui {
    // -------------------------------------------------------------- vie

    pub fn friends_start(&mut self, keys: Keys) {
        let book = |k: &str| self.m.load_key(k).and_then(|v| v.as_object().cloned()).unwrap_or_default();
        let pins = book("friendKeys").into_iter().filter_map(|(k, v)| Some((k, v.as_str()?.to_string()))).collect();
        let missed = book("friendMissed").into_iter().filter_map(|(k, v)| Some((k, v.as_i64()?))).collect();
        let used = book("friendUse").into_iter().filter_map(|(k, v)| Some((k, v.as_i64()?))).collect();
        let looked = book("friendLooked").into_iter().filter_map(|(k, v)| Some((k, v.as_i64()?))).collect();
        let list = |k: &str| self.m.load_key(k).and_then(|v| v.as_array().cloned()).unwrap_or_default();
        let outs: Vec<Out> = list("friendOuts").iter().filter_map(Out::read).collect();
        let ins: Vec<In> = list("friendIns").iter().filter_map(In::read).collect();
        let queue: Vec<Queued> = (list("friendQueue").iter().enumerate())
            .filter_map(|(n, v)| Some(Queued { n: n as u64, to: v["to"].as_str()?.into(), text: v["m"].as_str()?.into(), t: v["t"].as_i64()?, next: 0.0 }))
            .collect();
        let tag = self.m.load_key("friendPc").and_then(|v| v.as_str().map(String::from)).filter(|t| t.len() == 8);
        let tag = tag.unwrap_or_else(|| {
            let t: String = crate::sync::random::<4>().iter().map(|b| format!("{b:02x}")).collect();
            self.m.save_key("friendPc", &json!(t));
            t
        });
        // Ce que l'arrêt du dock a interrompu reprend.
        self.cmds.extend(outs.iter().filter(|o| o.on).map(|o| Cmd::Pass(pass::Do::Send(o.clone()))));
        self.cmds.extend(ins.iter().map(|i| Cmd::Pass(pass::Do::Get(i.clone()))));
        let queued = queue.len() as u64;
        self.friends = Friends { keys: Some(keys), pins, missed, used, outs, ins, queue, queued, tag, looked, ..Default::default() };
    }
    pub fn friends_stop(&mut self) {
        let f = std::mem::take(&mut self.friends);
        let ids = f.outs.into_iter().map(|o| o.bundle.id).chain(f.ins.into_iter().map(|i| i.bundle.id));
        self.cmds.extend(ids.map(|id| Cmd::Pass(pass::Do::Stop(id))));
        for k in ["friendKeys", "friendMissed", "friendUse", "friendLooked"] {
            self.m.save_key(k, &json!({}));
        }
        for k in ["friendOuts", "friendIns", "friendQueue"] {
            self.m.save_key(k, &json!([]));
        }
        self.m.drop_faces();
        self.cmds.push(Cmd::Mini);
    }

    /// Le relais envoie l'état des amis, demandes et messages.
    pub fn friends_news(&mut self, v: &Value, now: f64) {
        self.now = now;
        self.renew_keys(v);
        let f = &mut self.friends;
        let Some(keys) = &f.keys else { return };
        let before = f.pins.clone();
        let c = Circle::read(v, keys, &mut f.pins);
        f.done.retain(|id| c.mail.iter().any(|m| m.id == *id));
        f.hushed.retain(|id| c.requests.iter().any(|p| p.uid == *id) || c.mail.iter().any(|m| m.id == *id));
        f.seen.retain(|id, _| c.mail.iter().any(|m| m.id == *id) || c.requests.iter().any(|p| p.uid == *id));
        let news: Vec<(String, String)> = c.requests.iter().map(|p| (p.uid.clone(), at(&p.pseudo))).collect();
        // Plus amis : sa photo s'en va. Rajouté plus tard, il l'enverra de nouveau.
        let gone: Vec<String> = f.circle.iter().flat_map(|old| &old.friends).filter(|p| c.friend(&p.uid).is_none()).map(|p| p.uid.clone()).collect();
        f.circle = Some(c);
        if f.pins != before {
            self.m.save_key("friendKeys", &json!(self.friends.pins));
        }
        for (uid, who) in news {
            self.announce(&uid, format!("{who} veut être ton ami"));
        }
        for uid in gone {
            self.m.set_face(&uid, None);
            self.friends.looked.remove(&uid);
        }
        self.read_mail();
        self.look();
        self.drop_lost();
        self.send_queue();
        self.cmds.push(Cmd::Mini);
        self.next = now;
    }

    /// Clé d'amis au hasard à la place de celle tirée du mot de passe, ou reprise d'un autre PC du compte. Chaque ami
    /// reçoit une preuve de l'ancienne clé ; faute de réponse, tout est reproposé à la prochaine nouvelle.
    fn renew_keys(&mut self, v: &Value) {
        if self.friends.keys.is_none() || !v["seal"].is_string() {
            return;
        }
        let Some(old) = Account::load(self.m.keys_dir()) else { return };
        let (a, publish) = match old.clone().renew(v) {
            Renew::Keep => return,
            Renew::Save(a) => (a, false),
            Renew::Publish(a) => (a, true),
        };
        if a != old && !a.save(self.m.keys_dir()) {
            return eprintln!("Toc toc : nouvelle clé pas enregistrée");
        }
        let (keys, first) = (a.keys(), a.first_keys());
        if publish {
            // Un ami qui vient de changer la sienne, lui aussi, a droit à sa preuve.
            let f = &mut self.friends;
            let pins = f.pins.clone();
            if let Some(k) = &f.keys {
                catch_up(v, k, &mut f.pins);
            }
            if f.pins != pins {
                self.m.save_key("friendKeys", &json!(f.pins));
            }
            let mut proofs = serde_json::Map::new();
            for (list, pinned) in [("friends", true), ("requests", false)] {
                for p in v[list].as_array().into_iter().flatten() {
                    let (Some(uid), Some(key)) = (p["uid"].as_str(), p["key"].as_str()) else { continue };
                    // Clé douteuse : pas de preuve pour elle.
                    let sure = !pinned || self.friends.pins.get(uid).is_none_or(|k| k == key);
                    let proof = read_key(key).filter(|_| sure).and_then(|k| first.hand_over(&k, &keys.public()));
                    proofs.insert(uid.into(), proof.unwrap_or_default().into());
                }
            }
            let body = json!({"pseudo": v["pseudo"], "key": keys.public(), "was": v["key"], "seal": a.seal(), "proofs": proofs});
            self.social("PUT", "/v1/profile".into(), body, Want::Keys);
        }
        self.friends.keys = Some(keys);
    }

    /// Traite les messages en attente : un toc toc récent reste jusqu'à la réponse, le reste s'efface aussitôt.
    fn read_mail(&mut self) {
        let wall = crate::clock::now_ms();
        let Some(c) = &self.friends.circle else { return };
        let mut todo: Vec<(String, String, String, i64, Msg)> = (c.mail.iter().filter(|m| !self.friends.done.contains(&m.id)))
            .filter_map(|m| Some((m.id.clone(), m.from.clone(), at(&c.friend(&m.from)?.pseudo), m.t, m.msg.clone())))
            .collect();
        todo.retain(|(id, from, _, t, msg)| *msg != Msg::Knock || self.admits(id, from, *t));
        for (i, (id, from, who, t, msg)) in todo.iter().enumerate() {
            match msg {
                // Déjà accepté : seul l'effacement a manqué.
                Msg::Offer(b) if self.friends.ins.iter().any(|x| x.bundle.id == b.id) => self.erase(id),
                Msg::Offer(b) => self.announce(id, format!("{who} veut t'envoyer {}", b.label())),
                Msg::Take(b) | Msg::Refuse(b) | Msg::Stop(b) | Msg::Got(b) => {
                    let offer = todo.iter().find(|l| l.1 == *from && matches!(&l.4, Msg::Offer(o) if o.id == *b)).map(|l| l.0.clone());
                    self.pass_said(id, from, who, msg, b, offer);
                }
                // Rangée dans le compte : ses autres PC l'auront par la synchro.
                Msg::Photo(d) => {
                    self.erase(id);
                    if !todo[i + 1..].iter().any(|l| l.1 == *from && matches!(l.4, Msg::Photo(_))) {
                        self.m.set_face(from, (!d.is_empty()).then_some(d));
                    }
                }
                Msg::Look => {
                    self.erase(id);
                    if self.m.face(ME).is_some() {
                        self.send_photo(&[from.clone()]);
                    }
                }
                Msg::Answer(a) => {
                    self.erase(id);
                    // Il a répondu : un temps de repos avant de retoquer (« 5 min » a le sien, voir `coming`).
                    self.friends.knocked.remove(from);
                    if *a != Answer::Soon {
                        self.friends.rest.insert(from.clone(), self.now + AGAIN - (wall - t).max(0) as f64);
                    }
                    if wall - t < STALE {
                        self.friends.told.insert(from.clone(), (*a, *t));
                        self.tell(format!("{who} {}", a.told()));
                    }
                }
                Msg::Knock if self.m.settings.friend_knock && wall - t < FRESH => {
                    // Il insiste : seul le dernier compte.
                    if todo[i + 1..].iter().any(|l| l.1 == *from && l.4 == Msg::Knock) {
                        self.erase(id);
                    } else {
                        // Le voilà : ses « 5 min » n'ont plus cours.
                        if self.friends.told.get(from).is_some_and(|a| a.0 == Answer::Soon && a.1 < *t) {
                            self.friends.told.remove(from);
                        }
                        self.announce_with(id, format!("Toc toc ! C'est {who}"), Cmd::Knock);
                    }
                }
                Msg::Knock => {
                    self.erase(id);
                    if wall - t < TRACE {
                        self.friends.missed.insert(from.clone(), *t);
                        self.save_missed();
                    }
                    if self.m.settings.friend_knock && wall - t < TRACE {
                        self.tell(format!("{who} a toqué à {}", crate::clock::fmt_time(*t)));
                    }
                }
            }
        }
    }

    /// Toc toc trop rapproché : effacé sans rien montrer. Son dock l'empêche déjà, mais il a pu redémarrer, ou être modifié ;
    /// le relais, lui, ne sait pas lire les messages.
    fn admits(&mut self, id: &str, from: &str, t: i64) -> bool {
        match self.friends.calls.get(from) {
            Some((last, _)) if last == id => return true,
            Some((_, until)) if t < *until => {
                self.erase(id);
                return false;
            }
            _ => {}
        }
        self.friends.calls.insert(from.into(), (id.into(), t + AGAIN as i64 - SLACK));
        true
    }

    /// Demande ou toc toc : un son et la pastille la première fois ; dock ouvert, un message.
    fn announce(&mut self, id: &str, text: String) {
        self.announce_with(id, text, Cmd::Chime);
    }
    fn announce_with(&mut self, id: &str, text: String, sound: Cmd) {
        if self.friends.seen.contains_key(id) {
            return;
        }
        self.friends.seen.insert(id.into(), self.now);
        self.cmds.push(sound);
        if self.state.open() {
            self.say(&text);
        } else {
            self.drop_notice();
            self.drop_offer();
        }
    }
    fn tell(&mut self, text: String) {
        if self.state.open() {
            self.say(&text);
        } else {
            self.notice(text, "users", Tab::Today, None);
        }
    }

    fn save_missed(&self) {
        self.m.save_key("friendMissed", &json!(self.friends.missed));
    }
    fn social(&mut self, method: &'static str, path: String, body: Value, want: Want) {
        self.cmds.push(Cmd::Social { method, path, body, want });
    }
    /// Message traité : effacé pour tous les PC du compte.
    fn erase(&mut self, id: &str) {
        self.friends.done.insert(id.into());
        self.social("DELETE", format!("/v1/mail/{id}"), Value::Null, Want::Quiet);
    }
    /// Envoie un message chiffré à un ami. Faux : sa clé a changé, ou il n'est plus là.
    fn write_to(&mut self, uid: &str, msg: Msg, want: Want) -> bool {
        self.write_text(uid, &msg.json(), want)
    }
    fn write_text(&mut self, uid: &str, text: &str, want: Want) -> bool {
        let f = &self.friends;
        let blob = (|| {
            let him = f.circle.as_ref()?.friend(uid).filter(|p| !p.odd)?;
            f.keys.as_ref()?.seal(&read_key(&him.key)?, text.as_bytes())
        })();
        let Some(blob) = blob else { return false };
        self.social("POST", format!("/v1/mail/{uid}"), json!({"blob": blob}), want);
        true
    }

    // -------------------------------------------------------------- photos

    /// Photo choisie : rangée dans le compte, puis envoyée aux amis.
    pub fn friend_photo(&mut self, r: Result<String, String>, now: f64) {
        self.now = now;
        self.next = now;
        match r {
            Ok(p) => self.set_photo(Some(&p)),
            Err(e) => self.say(&e),
        }
    }
    fn set_photo(&mut self, p: Option<&str>) {
        if self.friends.circle.is_none() || self.m.face(ME) == p {
            return;
        }
        self.m.set_face(ME, p);
        self.say(if p.is_some() { "Photo changée" } else { "Photo enlevée" });
        let all: Vec<String> = self.friends.circle.iter().flat_map(|c| &c.friends).map(|p| p.uid.clone()).collect();
        self.send_photo(&all);
    }
    /// Envoie sa photo (ou son absence) à ces amis, cinq par seconde.
    fn send_photo(&mut self, to: &[String]) {
        let text = Msg::Photo(self.m.face(ME).unwrap_or("").into()).json();
        let (wall, now) = (crate::clock::now_ms(), self.now);
        let f = &mut self.friends;
        // Une photo pas encore partie est remplacée.
        f.queue.retain(|q| !(to.contains(&q.to) && q.text.starts_with(r#"{"k":"photo""#)));
        for (i, uid) in to.iter().enumerate() {
            f.queued += 1;
            f.queue.push(Queued { n: f.queued, to: uid.clone(), text: text.clone(), t: wall, next: now + (i / 5) as f64 * 1000.0 });
        }
        self.save_queue();
        self.send_queue();
    }
    /// Demande leur photo aux amis dont on n'en a pas : nouvel ami, message perdu, ou pas de photo.
    fn look(&mut self) {
        let wall = crate::clock::now_ms();
        let f = &self.friends;
        let due = |p: &&Person| !p.odd && self.m.face(&p.uid).is_none() && f.looked.get(&p.uid).is_none_or(|t| wall - t > LOOK);
        let l: Vec<String> = f.circle.iter().flat_map(|c| &c.friends).filter(due).map(|p| p.uid.clone()).collect();
        if l.is_empty() {
            return;
        }
        for uid in l {
            self.friends.looked.insert(uid.clone(), wall);
            self.post(&uid, Msg::Look);
        }
        self.m.save_key("friendLooked", &json!(self.friends.looked));
    }

    // -------------------------------------------------------------- fichiers

    fn save_outs(&self) {
        self.m.save_key("friendOuts", &self.friends.outs.iter().map(Out::json).collect());
    }
    fn save_ins(&self) {
        self.m.save_key("friendIns", &self.friends.ins.iter().map(In::json).collect());
    }
    fn save_queue(&self) {
        let l = self.friends.queue.iter().map(|q| json!({"to": q.to, "m": q.text, "t": q.t})).collect();
        self.m.save_key("friendQueue", &l);
    }
    /// Fait signe à cet ami : il passe en tête des cartes de dépôt.
    fn use_friend(&mut self, uid: &str) {
        self.friends.used.insert(uid.into(), crate::clock::now_ms());
        self.m.save_key("friendUse", &json!(self.friends.used));
    }

    /// Message qui doit arriver, même après une coupure ou un redémarrage.
    fn post(&mut self, to: &str, msg: Msg) {
        let f = &mut self.friends;
        f.queued += 1;
        f.queue.push(Queued { n: f.queued, to: to.into(), text: msg.json(), t: crate::clock::now_ms(), next: 0.0 });
        self.save_queue();
        self.send_queue();
    }
    fn send_queue(&mut self) {
        if self.friends.circle.is_none() {
            return;
        }
        let (now, n) = (self.now, self.friends.queue.len());
        let old = crate::clock::now_ms() - KEEP;
        let mut queue = std::mem::take(&mut self.friends.queue);
        queue.retain_mut(|q| {
            if q.t < old {
                return false;
            }
            if q.next > now {
                return true;
            }
            q.next = now + RETRY;
            self.write_text(&q.to, &q.text, Want::Out(q.n)) // faux : plus un ami, ou clé changée
        });
        self.friends.queue = queue;
        if self.friends.queue.len() != n {
            self.save_queue();
        }
    }

    /// Propose des fichiers à un ami.
    fn offer_files(&mut self, uid: &str, paths: &[PathBuf]) {
        let who = self.friends.circle.as_ref().and_then(|c| c.friend(uid)).map(|p| at(&p.pseudo));
        let Some(who) = who else { return };
        let o = match Out::new(&self.friends.tag, uid, paths) {
            Ok(o) => o,
            Err(e) => return self.say(&e),
        };
        if !self.write_to(uid, Msg::Offer(o.bundle.clone()), Want::Offer(o.bundle.id.clone())) {
            return self.say("Sa clé a changé : retire cet ami, puis rajoute-le");
        }
        self.say(&format!("Proposé à {who} : {}", super::shelf::short(&o.bundle.label())));
        self.use_friend(uid);
        self.friends.outs.push(o);
        self.save_outs();
    }

    /// Fichiers déposés sur la carte d'un ami, ou sur « Amis… » (`None`) : on choisit alors dans la page Compte.
    pub fn friend_drop(&mut self, card: Option<u8>, paths: Vec<PathBuf>, now: f64) {
        self.now = now;
        match card {
            Some(i) => {
                let uid = self.shelf_pick(i).map(|p| p.0);
                self.open_tab(Tab::Today);
                if let Some(uid) = uid {
                    self.offer_files(&uid, &paths);
                }
            }
            None => {
                self.friends.parcel = paths;
                self.friend_do(FriendDo::Page);
            }
        }
        self.next = now;
    }

    /// Amis à qui on peut envoyer un fichier : `uid` et pseudo, du plus récent contact au plus ancien.
    pub(super) fn friend_picks(&self) -> Vec<(String, String)> {
        let f = &self.friends;
        let mut l: Vec<&Person> = f.circle.iter().flat_map(|c| &c.friends).filter(|p| !p.odd).collect();
        l.sort_by_key(|p| std::cmp::Reverse(f.used.get(&p.uid).copied().unwrap_or(0)));
        l.into_iter().map(|p| (p.uid.clone(), p.pseudo.clone())).collect()
    }

    /// L'ami a répondu à une proposition, annulé ou tout reçu. `b` : l'envoi ; `offer` : sa proposition, si elle attend encore.
    fn pass_said(&mut self, id: &str, from: &str, who: &str, msg: &Msg, b: &str, offer: Option<String>) {
        let f = &mut self.friends;
        if let Some(i) = f.outs.iter().position(|o| o.bundle.id == b && o.to == from) {
            let name = super::shelf::short(&f.outs[i].bundle.label());
            if matches!(msg, Msg::Take(_)) {
                f.outs[i].on = true;
                let o = f.outs[i].clone();
                self.cmds.push(Cmd::Pass(pass::Do::Send(o)));
            } else {
                f.outs.remove(i);
                self.cmds.push(Cmd::Pass(pass::Do::Stop(b.into())));
                self.tell(match msg {
                    Msg::Got(_) => format!("{who} a reçu {name}"),
                    Msg::Refuse(_) => format!("{who} a refusé {name}"),
                    _ => format!("{who} a annulé : {name}"),
                });
            }
            self.save_outs();
            return self.erase(id);
        }
        if let (Msg::Stop(_), Some(i)) = (msg, f.ins.iter().position(|x| x.bundle.id == b && x.from == from)) {
            let name = super::shelf::short(&f.ins.remove(i).bundle.label());
            self.save_ins();
            self.cmds.push(Cmd::Pass(pass::Do::Stop(b.into())));
            self.tell(format!("{who} a annulé l'envoi de {name}"));
            return self.erase(id);
        }
        // Annulé avant toute réponse : la proposition disparaît avec. Sinon, le message est pour un autre PC du compte,
        // sauf s'il répond à un envoi d'ici déjà oublié.
        if let (Msg::Stop(_), Some(offer)) = (msg, offer) {
            self.erase(&offer);
            self.erase(id);
        } else if b.starts_with(&f.tag) {
            self.erase(id);
        }
    }

    /// Nouvelles d'un envoi. Renvoie les fichiers reçus.
    pub fn friends_pass(&mut self, id: &str, n: pass::News, now: f64) -> Vec<PathBuf> {
        self.now = now;
        self.next = now;
        if let pass::News::Pct(p) = n {
            self.friends.pct.insert(id.into(), p);
            return Vec::new();
        }
        let Some((uid, label, _)) = self.forget_pass(id) else { return Vec::new() };
        let who = self.friends.circle.as_ref().and_then(|c| c.friend(&uid)).map_or("un ami".into(), |p| at(&p.pseudo));
        match n {
            pass::News::Done(paths) => {
                self.post(&uid, Msg::Got(id.into()));
                let text = format!("Reçu de {who} : {}", super::shelf::short(&label));
                if self.state.open() {
                    self.say(&text);
                } else {
                    self.notice(text, "inbox", if crate::shelf::ON { Tab::Shelf } else { Tab::Today }, None);
                }
                paths
            }
            pass::News::Failed(e) => {
                self.post(&uid, Msg::Stop(id.into()));
                self.tell(sentence(&e));
                Vec::new()
            }
            pass::News::Pct(_) => Vec::new(),
        }
    }

    /// Oublie un envoi : ami, nom, et s'il avait commencé.
    fn forget_pass(&mut self, id: &str) -> Option<(String, String, bool)> {
        let f = &mut self.friends;
        f.pct.remove(id);
        let r = if let Some(i) = f.outs.iter().position(|o| o.bundle.id == id) {
            let o = f.outs.remove(i);
            self.save_outs();
            (o.to, o.bundle.label(), o.on)
        } else {
            let i = f.ins.iter().position(|x| x.bundle.id == id)?;
            let x = f.ins.remove(i);
            self.save_ins();
            (x.from, x.bundle.label(), true)
        };
        self.cmds.push(Cmd::Pass(pass::Do::Stop(id.into())));
        Some(r)
    }

    /// Envois sans suite possible : ami perdu, ou trop vieux.
    fn drop_lost(&mut self) {
        let f = &self.friends;
        let Some(c) = &f.circle else { return };
        let old = crate::clock::now_ms() - KEEP;
        let lost = |uid: &str, t: i64| t < old || c.friend(uid).is_none_or(|p| p.odd);
        let mut ids: Vec<String> = f.outs.iter().filter(|o| lost(&o.to, o.t)).map(|o| o.bundle.id.clone()).collect();
        ids.extend(f.ins.iter().filter(|x| lost(&x.from, x.t)).map(|x| x.bundle.id.clone()));
        for id in ids {
            self.forget_pass(&id);
        }
    }

    /// Propositions reçues, sans réponse.
    fn offers(&self) -> Vec<(&Letter, &Bundle)> {
        let f = &self.friends;
        let waiting = |m: &&Letter| f.seen.contains_key(&m.id) && !f.done.contains(&m.id);
        f.circle.iter().flat_map(|c| &c.mail).filter(waiting).filter_map(|m| offer_in(m).map(|b| (m, b))).collect()
    }

    /// Ce qui passe entre cet ami et ici.
    fn moving(&self, uid: &str) -> Vec<Moving> {
        let f = &self.friends;
        let size = |b: &Bundle| format!("{} · {}", super::shelf::short(&b.label()), crate::shelf::size(b.size() as i64));
        let offers = self.offers().into_iter().filter(|o| o.0.from == uid);
        let mut l: Vec<Moving> = offers.map(|(m, b)| Moving { id: m.id.clone(), name: size(b), offer: true, icon: "file", pct: None }).collect();
        let line = |b: &Bundle, icon, on: bool| {
            let pct = f.pct.get(&b.id).copied().filter(|_| on);
            Moving { id: b.id.clone(), name: super::shelf::short(&b.label()), offer: false, icon, pct }
        };
        l.extend(f.ins.iter().filter(|x| x.from == uid).map(|x| line(&x.bundle, "download", true)));
        l.extend(f.outs.iter().filter(|o| o.to == uid).map(|o| line(&o.bundle, "upload", o.on)));
        l
    }

    /// Dessine ces lignes ; renvoie le bas.
    fn moving_rows(&mut self, cv: &mut Canvas, l: &[Moving], x: f32, mut y: f32, w: f32) -> f32 {
        for m in l {
            let ink = self.lead_color();
            cv.icon(m.icon, &Rect::new(x + 1.0, y + 4.0, 14.0, 14.0), ink, 2.0, false);
            let state = match m.pct {
                _ if m.offer => String::new(),
                Some(p) => format!("{p} %"),
                None => "en attente".into(),
            };
            let sw = if state.is_empty() { 0.0 } else { cv.width(&state, &SMALL) + 8.0 };
            let side = if m.offer { 0.0 } else { 30.0 };
            cv.text(&m.name, &SMALL, x + 22.0, y + 3.0, w - 22.0 - sw - side, self.t.fg);
            if !m.offer {
                cv.text(&state, &SMALL, x + w - side - sw + 8.0, y + 3.0, sw, self.t.fg2);
                self.icon_button(cv, Act::Friend(FriendDo::Cancel(m.id.clone())), &Rect::new(x + w - 26.0, y - 2.0, 26.0, 26.0), "x", 0.0);
                let bar = Rect::new(x + 22.0, y + 22.0, w - 22.0 - side, 3.0);
                cv.fill(&bar, 1.5, self.t.field);
                let done = m.pct.unwrap_or(0) as f32 / 100.0;
                if done > 0.0 {
                    cv.fill(&Rect::new(bar.x, bar.y, (bar.w * done).max(3.0), bar.h), 1.5, ink);
                }
            } else {
                let bw = ((w - 6.0) / 2.0).min(150.0);
                let b = Rect::new(x, y + 22.0, bw, 28.0);
                self.ghost(cv, Act::Friend(FriendDo::Take(m.id.clone())), "Accepter", &b);
                self.ghost(cv, Act::Friend(FriendDo::Decline(m.id.clone())), "Refuser", &Rect::new(b.right() + 6.0, b.y, bw, b.h));
            }
            y += m.h();
        }
        y
    }

    /// Chaque seconde : un toc toc sans réponse devient une trace, une demande quitte la pastille.
    pub(super) fn friends_tick(&mut self) {
        if self.friends.circle.is_none() {
            return;
        }
        self.read_mail();
        self.drop_lost();
        self.send_queue();
        let f = &mut self.friends;
        let now = self.now;
        let old = f.circle.iter().flat_map(|c| &c.requests).filter(|p| f.seen.get(&p.uid).is_some_and(|t| now - t > REQUEST));
        f.hushed.extend(old.map(|p| p.uid.clone()));
        let offer = |m: &&Letter| matches!(m.msg, Msg::Offer(_)) && f.seen.get(&m.id).is_some_and(|t| now - t > REQUEST);
        f.hushed.extend(f.circle.iter().flat_map(|c| &c.mail).filter(offer).map(|m| m.id.clone()));
        if f.confirm.as_ref().is_some_and(|c| now >= c.1) {
            f.confirm = None;
        }
    }

    /// Réponse du relais à une demande.
    pub fn friends_done(&mut self, want: Want, r: Result<Value, String>, now: f64) {
        self.now = now;
        let f = &mut self.friends;
        match (want, r) {
            (Want::Quiet, Err(e)) => return eprintln!("Toc toc : message non effacé : {e}"),
            (Want::Keys, Err(e)) => return eprintln!("Toc toc : nouvelle clé pas encore publiée : {e}"),
            (Want::Keys | Want::Quiet | Want::Other | Want::Knock(_) | Want::Offer(_), Ok(_)) => {}
            (Want::Out(n), Ok(_)) => {
                f.queue.retain(|q| q.n != n);
                self.save_queue();
            }
            (Want::Out(_), Err(e)) => return eprintln!("Toc toc : message pas encore remis : {e}"),
            (Want::Offer(id), Err(e)) => {
                if let Some((_, label, _)) = self.forget_pass(&id) {
                    self.tell(format!("{} non proposé : {e}", super::shelf::short(&label)));
                }
            }
            (Want::Name, r) => {
                f.busy = false;
                f.note = r.as_ref().err().map(|e| (sentence(e), true));
                f.renaming &= r.is_err();
            }
            (Want::Ask(print), Ok(v)) => {
                f.busy = false;
                let (uid, key) = (v["uid"].as_str().unwrap_or("").to_string(), v["key"].as_str().unwrap_or("").to_string());
                let who = v["pseudo"].as_str().filter(|p| valid_name(p)).map(at).unwrap_or_default();
                if print.is_some_and(|p| !key.starts_with(&p)) {
                    f.note = Some((format!("Ce code n'est pas celui de {who} : demande annulée. Redemande-lui son code."), true));
                    if uid.bytes().all(|b| b.is_ascii_alphanumeric()) && !uid.is_empty() {
                        self.social("DELETE", format!("/v1/friends/{uid}"), Value::Null, Want::Quiet);
                    }
                } else {
                    f.pins.insert(uid, key);
                    f.note = Some((format!("Demande envoyée à {who}"), false));
                    self.m.save_key("friendKeys", &json!(f.pins));
                    self.fields[FRIEND].clear();
                }
            }
            (Want::Ask(_), Err(e)) => (f.busy, f.note) = (false, Some((sentence(&e), true))),
            (Want::Knock(uid), Err(e)) => {
                f.knocked.remove(&uid);
                self.tell(format!("Toc toc non envoyé : {e}"));
            }
            (Want::Other, Err(e)) => {
                f.note = Some((sentence(&e), true));
                self.tell(sentence(&e));
            }
        }
        self.next = now;
    }

    // -------------------------------------------------------------- actions

    pub(super) fn friend_do(&mut self, d: FriendDo) {
        // Retirer ou bloquer demande deux pressions, sauf pour une demande sans réponse.
        let friend = |uid: &String| self.friends.circle.as_ref().is_some_and(|c| c.friend(uid).is_some());
        if matches!(&d, FriendDo::Remove(u) | FriendDo::Block(u) if friend(u)) {
            if !self.friends.confirm.as_ref().is_some_and(|c| c.0 == d && self.now < c.1) {
                self.friends.confirm = Some((d, self.now + CONFIRM));
                return;
            }
            self.friends.confirm = None;
        }
        let verb = |uid: &str, v: &str| format!("/v1/friends/{uid}/{v}");
        match d {
            FriendDo::Page => {
                self.click(Act::Page(settings::first_page("devices")));
                self.open_tab(Tab::Settings);
            }
            FriendDo::Photo => self.cmds.push(Cmd::Photo),
            FriendDo::NoPhoto => self.set_photo(None),
            FriendDo::Rename => {
                let f = &mut self.friends;
                (f.renaming, f.note) = (!f.renaming, None);
                if f.renaming {
                    let name = f.circle.as_ref().map_or(String::new(), |c| c.pseudo.clone());
                    self.fields[PSEUDO].set_text(&name);
                    self.set_focus(Some(PSEUDO));
                }
            }
            FriendDo::Name => {
                let name = self.fields[PSEUDO].text().trim().trim_start_matches('@').to_lowercase();
                let Some(key) = self.friends.keys.as_ref().map(Keys::public) else { return };
                if self.friends.busy {
                    return;
                }
                if !valid_name(&name) {
                    self.friends.note = Some(("3 à 20 lettres sans accent, chiffres ou _".into(), true));
                    return self.set_focus(Some(PSEUDO));
                }
                (self.friends.busy, self.friends.note) = (true, None);
                self.set_focus(None);
                let seal = Account::load(self.m.keys_dir()).and_then(|a| a.seal());
                self.social("PUT", "/v1/profile".into(), json!({"pseudo": name, "key": key, "seal": seal}), Want::Name);
            }
            FriendDo::Ask => {
                if self.friends.busy {
                    return;
                }
                let Some((name, print)) = read_code(&self.fields[FRIEND].text()) else {
                    self.friends.note = Some(("Tape son pseudo (ex. @camille) ou colle son code".into(), true));
                    return self.set_focus(Some(FRIEND));
                };
                (self.friends.busy, self.friends.note) = (true, None);
                self.social("POST", "/v1/friends".into(), json!({"pseudo": name}), Want::Ask(print));
            }
            FriendDo::Code => {
                let f = &self.friends;
                let (Some(c), Some(k)) = (&f.circle, &f.keys) else { return };
                let mine = code(&c.pseudo, &k.public());
                self.cmds.push(Cmd::Copy(mine));
                self.say("Code copié : envoie-le à un ami");
            }
            FriendDo::Accept(uid) => self.social("POST", verb(&uid, "accept"), Value::Null, Want::Other),
            FriendDo::Refuse(uid) => {
                self.friends.hushed.insert(uid.clone());
                self.social("POST", verb(&uid, "refuse"), Value::Null, Want::Other);
            }
            FriendDo::Remove(uid) => {
                // Rajouté plus tard, sa clé sera celle du moment.
                self.friends.pins.remove(&uid);
                self.friends.pins.remove(&before(&uid));
                self.m.save_key("friendKeys", &json!(self.friends.pins));
                self.social("DELETE", format!("/v1/friends/{uid}"), Value::Null, Want::Other);
            }
            FriendDo::Block(uid) => {
                self.friends.hushed.insert(uid.clone());
                self.social("POST", verb(&uid, "block"), Value::Null, Want::Other);
            }
            FriendDo::Unblock(uid) => self.social("POST", verb(&uid, "unblock"), Value::Null, Want::Other),
            FriendDo::Knock(uid) => {
                if let Some(n) = self.coming(&uid) {
                    return self.say(&format!("A répondu « 5 min » : encore {n} min"));
                }
                if let Some(ms) = self.rests(&uid) {
                    return self.say(&format!("Déjà toqué : réessaie dans {}", secs(ms)));
                }
                if !self.write_to(&uid, Msg::Knock, Want::Knock(uid.clone())) {
                    return self.say("Sa clé a changé : retire cet ami, puis rajoute-le");
                }
                self.friends.told.remove(&uid);
                // On l'appelle : il peut toquer à son tour.
                self.friends.calls.remove(&uid);
                if self.friends.missed.remove(&uid).is_some() {
                    self.save_missed();
                }
                self.use_friend(&uid);
                self.friends.knocked.insert(uid, self.now);
            }
            FriendDo::Take(id) => {
                let Some((from, bundle)) = self.offers().into_iter().find(|o| o.0.id == id).map(|(l, b)| (l.from.clone(), b.clone())) else { return };
                // Retenu d'abord : à partir d'ici, un arrêt du dock ne perd plus rien.
                let i = In { bundle, from: from.clone(), t: crate::clock::now_ms() };
                self.friends.ins.push(i.clone());
                self.save_ins();
                self.post(&from, Msg::Take(i.bundle.id.clone()));
                self.erase(&id);
                self.cmds.push(Cmd::Pass(pass::Do::Get(i)));
            }
            FriendDo::Decline(id) => {
                let Some((from, b)) = self.offers().into_iter().find(|o| o.0.id == id).map(|(l, b)| (l.from.clone(), b.id.clone())) else { return };
                self.post(&from, Msg::Refuse(b));
                self.erase(&id);
            }
            FriendDo::Cancel(id) => {
                let Some((uid, _, on)) = self.forget_pass(&id) else { return };
                self.post(&uid, Msg::Stop(id.clone()));
                if on {
                    self.social("DELETE", format!("/v1/pass/{id}"), Value::Null, Want::Quiet);
                }
            }
            FriendDo::Give(uid) => {
                let paths = std::mem::take(&mut self.friends.parcel);
                self.offer_files(&uid, &paths);
            }
            FriendDo::GiveUp => self.friends.parcel.clear(),
            FriendDo::Reply(id, a) => {
                let from = self.knocks().into_iter().find(|l| l.id == id).map(|l| l.from.clone());
                let Some(from) = from else { return };
                self.erase(&id);
                let quiet = if a == Answer::Soon { SOON } else { AGAIN as i64 };
                self.friends.calls.insert(from.clone(), (id, crate::clock::now_ms() + quiet - SLACK));
                self.write_to(&from, Msg::Answer(a), Want::Other);
            }
        }
        self.cmds.push(Cmd::Mini);
    }

    /// Minutes restantes s'il a répondu « 5 min » ; `None` : passées, ou il a dit autre chose.
    fn coming(&self, uid: &str) -> Option<i64> {
        let (a, t) = self.friends.told.get(uid)?;
        let left = SOON - (self.wall - t).max(0);
        (*a == Answer::Soon && left > 0).then_some((left + 59_999) / 60_000)
    }
    /// Temps (ms) avant de pouvoir retoquer : 30 s après le toc toc, puis 30 s après sa réponse.
    fn rests(&self, uid: &str) -> Option<f64> {
        let f = &self.friends;
        let end = f.knocked.get(uid).map(|t| t + AGAIN).into_iter().chain(f.rest.get(uid).copied()).fold(0.0, f64::max);
        Some(end - self.now).filter(|ms| *ms > 0.0)
    }
    /// Secondes à afficher sur le bouton Toquer ; redessine à la suivante.
    fn countdown(&mut self, uid: &str) -> Option<String> {
        let ms = self.rests(uid)?;
        self.soon((ms - 1.0).rem_euclid(1000.0) + 1.0);
        Some(secs(ms))
    }

    // -------------------------------------------------------------- pastille

    /// Toc toc qui attendent une réponse, le plus récent d'abord.
    fn knocks(&self) -> Vec<&Letter> {
        let f = &self.friends;
        let waiting = |m: &&Letter| m.msg == Msg::Knock && f.seen.contains_key(&m.id) && !f.done.contains(&m.id);
        let mut l: Vec<&Letter> = f.circle.iter().flat_map(|c| &c.mail).filter(waiting).collect();
        l.sort_by_key(|m| -m.t);
        l
    }
    /// Demandes d'ami encore dans la pastille.
    fn callers(&self) -> Vec<&Person> {
        let f = &self.friends;
        f.circle.iter().flat_map(|c| &c.requests).filter(|p| f.seen.contains_key(&p.uid) && !f.hushed.contains(&p.uid)).collect()
    }

    /// Propositions de fichiers encore dans la pastille.
    fn givers(&self) -> Vec<(&Letter, &Bundle)> {
        self.offers().into_iter().filter(|o| !self.friends.hushed.contains(&o.0.id)).collect()
    }

    /// La pastille montre un ami qui toque, des fichiers proposés ou une demande.
    pub(super) fn friend_shown(&self) -> bool {
        self.notice.is_none() && !self.writing() && (!self.knocks().is_empty() || !self.givers().is_empty() || !self.callers().is_empty())
    }
    /// Il vient d'arriver : la pastille se montre même devant une appli en plein écran.
    pub(super) fn friend_new(&self) -> bool {
        let ids = self.knocks().into_iter().chain(self.givers().into_iter().map(|g| g.0)).map(|l| &l.id).chain(self.callers().into_iter().map(|p| &p.uid));
        self.friend_shown() && ids.filter_map(|id| self.friends.seen.get(id)).any(|t| self.now - t < NEW)
    }

    pub(super) fn friend_ask(&self) -> Option<Ask> {
        let (knocks, givers, callers) = (self.knocks(), self.givers(), self.callers());
        let more = match knocks.len() + givers.len() + callers.len() {
            0 | 1 => String::new(),
            2 => " · + 1 autre".into(),
            n => format!(" · + {} autres", n - 1),
        };
        let ask = |id: &str, icon, (uid, pseudo): (&str, &str), detail: &str, buttons| {
            let (face, title) = (Some((uid.to_string(), pseudo.to_string())), at(pseudo));
            Some(Ask { key: key("alarm-in", id), icon, face, title, detail: format!("{detail}{more}"), red: false, buttons, left: None, level: None, big: false })
        };
        if let Some(l) = knocks.first() {
            let who = (l.from.as_str(), self.friends.circle.as_ref()?.friend(&l.from)?.pseudo.as_str());
            let buttons = Answer::ALL.map(|a| (a.label(), Act::Friend(FriendDo::Reply(l.id.clone(), a)))).to_vec();
            return ask(&l.id, "users", who, "Toc toc !", buttons);
        }
        if let Some((l, b)) = givers.first() {
            let who = (l.from.as_str(), self.friends.circle.as_ref()?.friend(&l.from)?.pseudo.as_str());
            let buttons = vec![("Accepter", Act::Friend(FriendDo::Take(l.id.clone()))), ("Refuser", Act::Friend(FriendDo::Decline(l.id.clone())))];
            let detail = format!("{} · {}", super::shelf::short(&b.label()), crate::shelf::size(b.size() as i64));
            return ask(&l.id, "download", who, &detail, buttons);
        }
        let p = callers.first()?;
        let buttons = vec![("Accepter", FriendDo::Accept(p.uid.clone())), ("Refuser", FriendDo::Refuse(p.uid.clone()))];
        ask(&p.uid, "user", (&p.uid, &p.pseudo), "Veut être ton ami", buttons.into_iter().map(|(t, d)| (t, Act::Friend(d))).collect())
    }

    /// Clic à côté des boutons : le dock s'ouvre là où l'on peut répondre plus tard.
    pub(super) fn friend_click(&mut self) {
        let files: Vec<String> = self.givers().iter().map(|g| g.0.id.clone()).collect();
        if !self.knocks().is_empty() || !files.is_empty() {
            self.friends.hushed.extend(files);
            return self.open_tab(Tab::Today);
        }
        let ids: Vec<String> = self.callers().iter().map(|p| p.uid.clone()).collect();
        self.friends.hushed.extend(ids);
        self.friend_do(FriendDo::Page);
    }

    // -------------------------------------------------------------- dessin

    /// Sa photo dans un rond ; à défaut, un rond de couleur avec l'initiale. `id` : `uid` de l'ami, ou `me`.
    pub(super) fn face(&self, cv: &mut Canvas, id: &str, p: &str, r: &Rect) {
        if let Some(i) = self.photo(id, r.w > 36.0) {
            return cv.fill(r, r.w / 2.0, Paint::Image(i, *r, 1.0));
        }
        let (a, b) = tint(p);
        cv.fill(r, r.w / 2.0, linear(*r, 135.0, a, b));
        let size = r.w * 0.46;
        cv.text_in(&p.chars().next().unwrap_or('?').to_uppercase().to_string(), &display(size, 700, size), r, Color::WHITE);
    }

    /// Photo décodée une fois, à la taille de son usage (nette jusqu'à 200 %).
    fn photo(&self, id: &str, big: bool) -> Option<Image> {
        let d = self.m.face(id)?;
        let mut c = self.friends.faces.borrow_mut();
        if c.0 != self.m.faces_rev {
            *c = (self.m.faces_rev, HashMap::new());
        }
        c.1.entry((id.into(), big)).or_insert_with(|| crate::photo::image(d, if big { 128 } else { 68 })).clone()
    }

    /// Ce qu'il y a à dire d'un ami, et si c'est important.
    fn about(&self, p: &Person) -> (String, bool) {
        let f = &self.friends;
        if p.odd {
            return ("Sa clé a changé : retire-le, puis rajoute-le".into(), true);
        }
        if self.knocks().iter().any(|l| l.from == p.uid) {
            return ("Toque chez toi".into(), true);
        }
        if self.offers().iter().any(|o| o.0.from == p.uid) {
            return ("Veut t'envoyer :".into(), true);
        }
        let fresh = |t: i64, max: i64| self.wall - t < max;
        if let Some((a, t)) = f.told.get(&p.uid).filter(|x| fresh(x.1, FRESH)) {
            if let Some(n) = self.coming(&p.uid) {
                return (format!("Arrive dans {n} min"), true);
            }
            let say = match a {
                Answer::Yes => "Est là 👍",
                Answer::Soon => "Avait dit 5 min",
                Answer::Busy => "Pas dispo",
            };
            return (format!("{say} · {}", crate::clock::fmt_time(*t)), true);
        }
        if f.knocked.get(&p.uid).is_some_and(|t| self.now - t < FRESH as f64) {
            return ("Toqué, en attente de réponse".into(), false);
        }
        if let Some(t) = f.missed.get(&p.uid).filter(|t| fresh(**t, TRACE)) {
            return (format!("A toqué {}", crate::clock::fmt_when(*t, self.wall).to_lowercase()), true);
        }
        (String::new(), false)
    }

    /// Carte Amis d'Aujourd'hui ; `None` sans ami. Renvoie sa hauteur.
    pub(super) fn friends_card(&mut self, cv: &mut Canvas, x: f32, y: f32, w: f32) -> Option<f32> {
        let c = self.friends.circle.as_ref()?;
        let mut rows: Vec<(Person, String, bool, Option<String>, Vec<Moving>)> = (c.friends.iter())
            .map(|p| {
                let (say, lit) = self.about(p);
                let knock = self.knocks().iter().find(|l| l.from == p.uid).map(|l| l.id.clone());
                (p.clone(), say, lit, knock, self.moving(&p.uid))
            })
            .collect();
        let asked = c.requests.len();
        if rows.is_empty() && asked == 0 {
            return None;
        }
        // Ceux qui toquent, puis ceux dont il y a quelque chose à dire, puis les autres.
        rows.sort_by_key(|r| (r.3.is_none(), r.4.is_empty(), !r.2, r.1.is_empty()));
        let extra = rows.len().saturating_sub(MAX_ROWS);
        rows.truncate(MAX_ROWS);
        let body: f32 = rows.iter().map(|r| CARD_ROW + if r.3.is_some() { REPLY } else { 0.0 } + r.4.iter().map(Moving::h).sum::<f32>()).sum();
        let line = if extra > 0 || asked > 0 { 24.0 } else { 0.0 };
        let h = 41.0 + body + line + 13.0;
        let r = Rect::new(x, y, w, h);
        self.glass(cv, &r, 16.0, key("card", "amis"), None, Some(self.t.stroke));
        let open = Act::Friend(FriendDo::Page);
        let hv = self.hover(&open);
        let c = self.t.fg.mix(hv, self.t.fg3);
        cv.icon("users", &Rect::new(x + 13.0, y + 16.0, 14.0, 14.0), c, 2.0, false);
        let tw = cv.text("AMIS", &HEAD, x + 34.0, y + 15.0, 120.0, c);
        self.button(cv, open.clone(), &Rect::new(x + 13.0, y + 11.0, tw + 30.0, 24.0));
        let (ix, iw) = (x + 13.0, w - 26.0);
        let mut top = y + 41.0;
        for (p, say, lit, knock, moving) in rows {
            let cy = top + CARD_ROW / 2.0;
            self.face(cv, &p.uid, &p.pseudo, &Rect::new(ix, cy - 14.0, 28.0, 28.0));
            let mut right = ix + iw;
            if knock.is_none() && !p.odd {
                let b = Rect::new(right - 30.0, cy - 15.0, 30.0, 30.0);
                let act = Act::Friend(FriendDo::Knock(p.uid.clone()));
                if self.coming(&p.uid).is_some() {
                    self.icon_button(cv, act, &b, "timer", 0.0);
                } else if let Some(s) = self.countdown(&p.uid) {
                    let w = cv.width(&s, &COUNT);
                    cv.text(&s, &COUNT, b.cx() - w / 2.0, cy - COUNT.line / 2.0, w + 2.0, self.t.fg2);
                    self.button(cv, act, &b);
                } else {
                    self.icon_button(cv, act, &b, "bell", 0.0);
                }
                right = b.x;
            }
            let (bx, room) = (ix + 38.0, right - ix - 44.0);
            let color = if lit { self.lead_color() } else { self.t.fg3 };
            if say.is_empty() {
                cv.text(&p.pseudo, &NAME, bx, cy - NAME.line / 2.0, room, self.t.fg);
            } else {
                cv.text(&p.pseudo, &NAME, bx, cy - 18.0, room, self.t.fg);
                cv.text(&say, &SMALL, bx, cy + 1.0, room, color);
            }
            top += CARD_ROW;
            if let Some(id) = knock {
                let bw = (iw - 12.0) / 3.0;
                for (i, a) in Answer::ALL.into_iter().enumerate() {
                    let b = Rect::new(ix + i as f32 * (bw + 6.0), top, bw, 28.0);
                    self.ghost(cv, Act::Friend(FriendDo::Reply(id.clone(), a)), a.label(), &b);
                }
                top += REPLY;
            }
            top = self.moving_rows(cv, &moving, ix, top, iw);
        }
        if line > 0.0 {
            let t = match (asked, extra) {
                (0, n) => format!("+ {n} autre{}", if n > 1 { "s" } else { "" }),
                (1, _) => "1 demande d'ami".into(),
                (n, _) => format!("{n} demandes d'ami"),
            };
            let fg = if asked > 0 { self.lead_color() } else { self.t.fg3 };
            let w = cv.text(&t, &text(11.5, 600), ix + 2.0, top + 3.7, iw, self.t.fg.mix(hv, fg));
            self.button(cv, open, &Rect::new(ix, top, w + 4.0, 24.0));
        }
        Some(h)
    }

    /// Haut de la page Compte : profil, puis amis. Renvoie la hauteur.
    pub(super) fn friends_page(&mut self, cv: &mut Canvas, r: &Rect) -> f32 {
        let f = &self.friends;
        let (pseudo, renaming, busy, note) = (f.circle.as_ref().map(|c| c.pseudo.clone()), f.renaming, f.busy, f.note.clone());
        let named = pseudo.as_ref().is_some_and(|p| !p.is_empty());
        let form = pseudo.is_some() && (!named || renaming);
        let say = match &pseudo {
            None if self.sync.online == Some(true) => "Le serveur ne gère pas encore les amis.",
            None => "Connexion au serveur…",
            _ if !named => "Choisis un pseudo pour ajouter des amis, toquer chez eux et qu'ils toquent chez toi. Tes amis le verront ; ton adresse e-mail, jamais.",
            _ if renaming => "Un changement par jour. Tes amis restent tes amis.",
            _ => "",
        };
        let w = r.w - 31.6;
        let l = if say.is_empty() { None } else { cv.layout(say, &BODY, w, true) };
        let lh = l.as_ref().map_or(0.0, |l| l.h);
        let err = if form { note.clone() } else { None };
        let h = 42.4 + lh + if form { 12.0 + 34.0 } else { 0.0 } + if named && !form { 44.0 } else { 0.0 } + if err.is_some() { 22.0 } else { 0.0 } + FOOT + 6.0;
        let c = self.section(cv, Rect::new(r.x, r.y, r.w, h), "Profil");
        let mut y = r.y + 42.4;
        if let Some(l) = &l {
            cv.draw(l, c.x, y, self.t.fg2);
            y += lh;
        }
        if form {
            y += 12.0;
            let label = if busy { "Un instant…" } else { "Valider" };
            let pw = cv.width("Un instant…", &text(13.0, 600)) + 24.0;
            let cw = if renaming { cv.width("Annuler", &BUTTON) + 32.0 } else { 0.0 };
            let b = Rect::new(c.x, y, (c.w - pw - cw - 16.0).min(260.0), 34.0);
            self.field_box(cv, &b, PSEUDO, self.focus == Some(PSEUDO));
            self.input(cv, PSEUDO, &Rect::new(b.x + 11.0, b.y + 8.0, b.w - 22.0, b.h - 16.0), &text(12.5, 400));
            self.primary_text(cv, Act::Friend(FriendDo::Name), label, &Rect::new(b.right() + 8.0, y, pw, 34.0));
            if renaming {
                self.ghost(cv, Act::Friend(FriendDo::Rename), "Annuler", &Rect::new(b.right() + pw + 16.0, y, cw, 34.0));
            }
            y += 34.0;
        } else if let Some(p) = pseudo.filter(|p| !p.is_empty()) {
            let me = Rect::new(c.x, y, 44.0, 44.0);
            self.face(cv, ME, &p, &me);
            self.button(cv, Act::Friend(FriendDo::Photo), &me);
            let mut right = c.right();
            for (label, d) in [("Modifier", FriendDo::Rename), ("Copier mon code", FriendDo::Code)] {
                let bw = cv.width(label, &BUTTON) + 24.0;
                self.ghost(cv, Act::Friend(d), label, &Rect::new(right - bw, y + 7.0, bw, 30.0));
                right -= bw + 6.0;
            }
            cv.text(&at(&p), &text(15.0, 650), c.x + 56.0, y + 2.0, right - c.x - 62.0, self.t.fg);
            let mut x = c.x + 56.0;
            let has = self.m.face(ME).is_some();
            let links = [(if has { "Changer la photo" } else { "Ajouter une photo" }, FriendDo::Photo), ("Enlever", FriendDo::NoPhoto)];
            for (label, d) in links.into_iter().take(1 + has as usize) {
                let a = Act::Friend(d);
                let color = self.t.fg.mix(self.hover(&a), self.lead_color());
                let w = cv.text(label, &SMALL, x, y + 25.0, 160.0, color);
                self.button(cv, a, &Rect::new(x - 3.0, y + 22.0, w + 6.0, 22.0));
                x += w + 14.0;
            }
        }
        if let Some((e, bad)) = err {
            cv.text(&e, &HINT, c.x, y + 7.0, c.w, if bad { RED } else { self.t.fg2 });
        }
        if !named {
            return h;
        }
        let note = if form { None } else { note };
        h + 12.0 + self.friends_list(cv, &Rect::new(r.x, r.y + h + 12.0, r.w, r.h), note)
    }

    fn friends_list(&mut self, cv: &mut Canvas, r: &Rect, note: Option<(String, bool)>) -> f32 {
        type Line = (Person, String, bool, Vec<(&'static str, FriendDo)>, Vec<Moving>);
        let parcel = match &self.friends.parcel[..] {
            [] => None,
            [p] => Some(super::shelf::short(&crate::shelf::names(&p.to_string_lossy()).0)),
            l => Some(format!("{} fichiers", l.len())),
        };
        let giving = parcel.is_some();
        let Some(c) = &self.friends.circle else { return 0.0 };
        let mut rows: Vec<Line> = Vec::new();
        for p in &c.requests {
            let u = || p.uid.clone();
            let acts = vec![("Bloquer", FriendDo::Block(u())), ("Refuser", FriendDo::Refuse(u())), ("Accepter", FriendDo::Accept(u()))];
            rows.push((p.clone(), "Veut être ton ami".into(), true, acts, vec![]));
        }
        for p in &c.friends {
            let (say, lit) = self.about(p);
            let mut acts = vec![("Bloquer", FriendDo::Block(p.uid.clone())), ("Retirer", FriendDo::Remove(p.uid.clone()))];
            if !p.odd {
                acts.push((if self.coming(&p.uid).is_some() { "Arrive" } else { "Toquer" }, FriendDo::Knock(p.uid.clone())));
            }
            if giving {
                acts = if p.odd { vec![] } else { vec![("Envoyer", FriendDo::Give(p.uid.clone()))] };
            }
            rows.push((p.clone(), say, lit, acts, self.moving(&p.uid)));
        }
        for p in &c.sent {
            rows.push((p.clone(), "Demande envoyée".into(), false, vec![("Annuler", FriendDo::Remove(p.uid.clone()))], vec![]));
        }
        for p in &c.blocked {
            rows.push((p.clone(), "Bloqué".into(), false, vec![("Débloquer", FriendDo::Unblock(p.uid.clone()))], vec![]));
        }
        let note_h = if note.is_some() { 24.0 } else { 0.0 };
        let moving: f32 = rows.iter().flat_map(|r| &r.4).map(Moving::h).sum();
        let h = 42.4 + 34.0 + note_h + 8.0 + rows.len() as f32 * ROW + moving + 40.0 + FOOT;
        let c = self.section(cv, Rect::new(r.x, r.y, r.w, h), "Amis");
        let mut y = r.y + 42.4;
        let label = if self.friends.busy { "Un instant…" } else { "Ajouter" };
        let pw = cv.width("Un instant…", &text(13.0, 600)) + 24.0;
        if let Some(p) = parcel {
            let cw = cv.width("Annuler", &BUTTON) + 24.0;
            cv.text(&format!("À qui envoyer {p} ?"), &NAME, c.x, y + 17.0 - NAME.line / 2.0, c.w - cw - 8.0, self.t.fg);
            self.ghost(cv, Act::Friend(FriendDo::GiveUp), "Annuler", &Rect::new(c.right() - cw, y + 2.0, cw, 30.0));
        } else {
            let b = Rect::new(c.x, y, (c.w - pw - 8.0).min(300.0), 34.0);
            self.field_box(cv, &b, FRIEND, self.focus == Some(FRIEND));
            self.input(cv, FRIEND, &Rect::new(b.x + 11.0, b.y + 8.0, b.w - 22.0, b.h - 16.0), &text(12.5, 400));
            self.primary_text(cv, Act::Friend(FriendDo::Ask), label, &Rect::new(b.right() + 8.0, y, pw, 34.0));
        }
        y += 34.0;
        if let Some((e, bad)) = note {
            cv.text(&e, &HINT, c.x, y + 7.0, c.w, if bad { RED } else { self.t.fg2 });
        }
        y += note_h + 8.0;
        let confirm = self.friends.confirm.clone();
        for (i, (p, say, lit, acts, moving)) in rows.into_iter().enumerate() {
            if i > 0 {
                cv.rule(c.x, y, c.w, self.t.stroke);
            }
            let cy = y + ROW / 2.0;
            self.face(cv, &p.uid, &p.pseudo, &Rect::new(c.x, cy - 14.0, 28.0, 28.0));
            let mut right = c.right();
            for (label, d) in acts {
                let sure = confirm.as_ref().is_some_and(|x| x.0 == d && self.now < x.1);
                let left = match &d {
                    FriendDo::Knock(u) if self.coming(u).is_none() => self.countdown(u),
                    _ => None,
                };
                // Largeur gardée pendant le compte : les boutons voisins ne bougent pas.
                let bw = cv.width(if sure { "Sûr ?" } else { label }, &BUTTON) + 18.0;
                let label = if sure { "Sûr ?" } else { left.as_deref().unwrap_or(label) };
                self.ghost(cv, Act::Friend(d), label, &Rect::new(right - bw, cy - 15.0, bw, 30.0));
                right -= bw + 5.0;
            }
            let (bx, room) = (c.x + 38.0, right - c.x - 42.0);
            if say.is_empty() {
                cv.text(&p.pseudo, &NAME, bx, cy - NAME.line / 2.0, room, self.t.fg);
            } else {
                cv.text(&p.pseudo, &NAME, bx, cy - 18.0, room, self.t.fg);
                cv.text(&say, &SMALL, bx, cy + 1.0, room, if lit { self.lead_color() } else { self.t.fg3 });
            }
            y = self.moving_rows(cv, &moving, c.x, y + ROW, c.w);
        }
        let hint = "désactivé : tu vois seulement qu'ils sont passés ; leurs fichiers te sont toujours proposés";
        self.switch(cv, "friendKnock", "Laisser mes amis toquer", hint, self.m.settings.friend_knock, &c, y);
        h
    }
}

/// « 24 s », arrondi au-dessus : jamais « 0 s ».
fn secs(ms: f64) -> String {
    format!("{} s", (ms / 1000.0).ceil())
}

/// Première lettre en majuscule.
fn sentence(s: &str) -> String {
    let mut c = s.chars();
    c.next().map_or(String::new(), |f| f.to_uppercase().collect::<String>() + c.as_str())
}

#[cfg(any(test, feature = "shot"))]
fn demo_files(id: &str, l: &[(&str, u64)]) -> Bundle {
    let files = l.iter().map(|f| pass::Item { name: f.0.into(), size: f.1 }).collect();
    Bundle { id: id.repeat(32), key: [5; 32], files }
}

/// Amis inventés, pour les captures et les tests.
#[cfg(any(test, feature = "shot"))]
impl Ui {
    pub fn friends_demo(&mut self, name: &str, now: f64) {
        let me = [1u8; 32];
        if self.friends.keys.is_none() {
            self.friends_start(Keys::of(&me));
        }
        self.sync.online = Some(true);
        let mine = read_key(&Keys::of(&me).public()).unwrap();
        let wall = crate::clock::now_ms();
        let who = |uid: &str, pseudo: &str, n: u8| json!({"uid": uid, "pseudo": pseudo, "key": Keys::of(&[n; 32]).public(), "t": wall});
        let mail = |id: &str, from: &str, n: u8, m: Msg, ago: i64| {
            json!({"id": id, "from": from, "t": wall - ago, "blob": Keys::of(&[n; 32]).seal(&mine, m.json().as_bytes())})
        };
        let friends = json!([who("ca", "camille", 2), who("no", "noe_44", 3), who("in", "ines", 4)]);
        let mut v = json!({"ver": 9, "pseudo": "leo", "friends": friends, "requests": [], "sent": [], "blocked": [], "mail": []});
        match name {
            "friends-photos" => {
                self.m.set_face(ME, Some(&crate::photo::demo(300, 300, false)));
                self.m.set_face("ca", Some(&crate::photo::demo(200, 300, false)));
                v["mail"] = json!([mail("m1", "ca", 2, Msg::Knock, 2000)]);
            }
            "friends-new" => v = json!({"ver": 0, "pseudo": null}),
            "friends-ask" => v["requests"] = json!([who("sa", "sacha", 5)]),
            "friends-knock" => v["mail"] = json!([mail("m1", "ca", 2, Msg::Knock, 2000)]),
            "friends-offer" => v["mail"] = json!([mail("m3", "ca", 2, Msg::Offer(demo_files("a", &[("Photos du lac.zip", 38_400_000)])), 2000)]),
            "friends-files" => {
                let out = |id: &str, to: &str, on: bool, f: &[(&str, u64)]| {
                    let bundle = demo_files(id, f);
                    let paths = f.iter().map(|f| (PathBuf::from(f.0), 0)).collect();
                    Out { bundle, to: to.into(), t: wall, on, paths }
                };
                self.friends.outs = vec![out("b", "in", true, &[("Exposé final.pptx", 52_000_000)]), out("c", "no", false, &[("a", 1), ("b", 2), ("c", 3)])];
                self.friends.pct.insert("b".repeat(32), 62);
                v["mail"] = json!([mail("m3", "ca", 2, Msg::Offer(demo_files("a", &[("Photos du lac.zip", 38_400_000)])), 2000)]);
            }
            "friends-answer" => v["mail"] = json!([mail("m2", "ca", 2, Msg::Answer(Answer::Soon), 1000)]),
            // Il a répondu : encore quelques secondes avant de retoquer.
            "friends-answered" => {
                self.friends_demo("friends", now);
                self.friend_do(FriendDo::Knock("ca".into()));
                v["mail"] = json!([mail("m4", "ca", 2, Msg::Answer(Answer::Yes), 1000)]);
            }
            "friends-page" => {
                v["requests"] = json!([who("sa", "sacha", 5)]);
                v["sent"] = json!([who("ma", "malo", 6)]);
                v["blocked"] = json!([{"uid": "x", "pseudo": "relou"}]);
                self.friends.missed.insert("no".into(), wall - 7_200_000);
                self.friends.told.insert("ca".into(), (Answer::Yes, wall - 60_000));
            }
            _ => {}
        }
        self.friends_news(&v, now);
        if name == "friends-wait" {
            self.friend_do(FriendDo::Knock("ca".into()));
            self.now += 18_000.0;
            self.friend_do(FriendDo::Knock("ca".into()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gfx::{Px, Surface};
    use crate::store::Store;

    struct Bench {
        ui: Ui,
        cv: Canvas,
        s: Surface,
        now: f64,
        dir: std::path::PathBuf,
    }
    impl Bench {
        fn new(name: &str) -> Bench {
            let dir = std::env::temp_dir().join(format!("aeria-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            let mut ui = Ui::new(Model::load(Store::at(dir.clone())));
            ui.m.sync_start(false);
            // Photos déjà demandées : elles ont leur propre test.
            let t = crate::clock::now_ms();
            ui.m.save_key("friendLooked", &json!({"ca": t, "no": t, "in": t}));
            ui.set_state(State::Mini, 1e5);
            Bench { ui, cv: Canvas::new(1.0).unwrap(), s: Surface::new(1000, 1400).unwrap(), now: 1e5, dir }
        }
        fn draw(&mut self) {
            for _ in 0..8 {
                self.now += 200.0;
                self.ui.measure_mini(&mut self.cv);
                self.cv.begin(&self.s, &Px { left: 0, top: 0, right: 1000, bottom: 1400 }).unwrap();
                self.ui.draw(&mut self.cv, 0.0, 0.0, self.now);
                self.cv.end().unwrap();
            }
        }
        fn has(&self, d: &FriendDo) -> bool {
            self.ui.hits.iter().any(|h| h.act == Act::Friend(d.clone()))
        }
        fn click(&mut self, d: FriendDo) {
            self.draw();
            let r = self.ui.hits.iter().find(|h| h.act == Act::Friend(d.clone())).unwrap_or_else(|| panic!("{d:?} absent")).rect;
            self.ui.mouse_move(r.cx(), r.cy());
            self.ui.mouse_down(false);
            self.ui.mouse_up();
        }
        /// Demandes parties vers le relais.
        fn asked(&mut self) -> Vec<String> {
            let c = std::mem::take(&mut self.ui.cmds);
            c.into_iter().filter_map(|c| if let Cmd::Social { method, path, .. } = c { Some(format!("{method} {path}")) } else { None }).collect()
        }
        fn news(&mut self, name: &str) {
            self.ui.friends_demo(name, self.now);
        }
        fn page(&mut self) {
            self.ui.friend_do(FriendDo::Page);
            self.ui.set_state(State::Panel, self.now);
            self.draw();
        }
    }
    impl Drop for Bench {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    #[test]
    fn toc_toc_dans_la_pastille() {
        let mut b = Bench::new("toctoc");
        b.news("friends");
        assert!(!b.ui.wants_mini() && !b.ui.has_notice());
        b.news("friends-knock");
        assert!(b.ui.cmds.contains(&Cmd::Knock) && !b.ui.cmds.contains(&Cmd::Chime));
        assert!(b.ui.wants_mini() && b.ui.pill_has_buttons() && b.ui.has_notice());
        b.asked();
        // Le même état, reçu encore : pas de second son. Plein écran : plus rien après quelques secondes.
        b.news("friends-knock");
        assert!(!b.ui.cmds.contains(&Cmd::Knock));
        b.now += 10_000.0;
        b.ui.tick(b.now);
        assert!(b.ui.wants_mini() && !b.ui.has_notice());
        // Répondre efface le message, prévient l'ami et laisse le dock rangé.
        b.click(FriendDo::Reply("m1".into(), Answer::Soon));
        assert_eq!(b.asked(), ["DELETE /v1/mail/m1", "POST /v1/mail/ca"]);
        assert!(!b.ui.wants_mini() && b.ui.state == State::Mini);
        // Le relais ne l'a pas encore effacé : il ne revient pas.
        b.news("friends-knock");
        assert!(!b.ui.wants_mini() && b.asked().is_empty());
    }

    #[test]
    fn toc_toc_manque_ou_coupe() {
        let mut b = Bench::new("toctoc-manque");
        b.news("friends-knock");
        b.asked();
        // Personne n'a répondu en 10 minutes : il reste une trace.
        for m in &mut b.ui.friends.circle.as_mut().unwrap().mail {
            m.t -= FRESH;
        }
        b.ui.tick(b.now);
        assert_eq!(b.asked(), ["DELETE /v1/mail/m1"]);
        assert!(b.ui.friends.missed.contains_key("ca") && b.ui.knocks().is_empty());
        assert!(b.ui.m.load_key("friendMissed").unwrap()["ca"].is_i64());
        // Coupé dans les réglages : une trace, sans bruit.
        let mut b = Bench::new("toctoc-coupe");
        b.ui.m.set("friendKnock", false);
        b.news("friends-knock");
        assert!(!b.ui.wants_mini() && !b.ui.cmds.contains(&Cmd::Chime) && b.ui.friends.missed.contains_key("ca"));
    }

    #[test]
    fn toquer_et_reponse() {
        let mut b = Bench::new("toquer");
        b.news("friends");
        b.ui.open_tab(Tab::Today);
        b.ui.set_state(State::Panel, b.now);
        b.asked();
        b.click(FriendDo::Knock("ca".into()));
        b.click(FriendDo::Knock("ca".into()));
        assert_eq!(b.asked(), ["POST /v1/mail/ca"], "un seul toc toc en 30 s");
        b.now += AGAIN;
        b.click(FriendDo::Knock("ca".into()));
        assert_eq!(b.asked().len(), 1);
        // Échec : on peut réessayer tout de suite.
        b.ui.friends_done(Want::Knock("ca".into()), Err("serveur injoignable".into()), b.now);
        assert!(b.ui.rests("ca").is_none());
        // Sa réponse s'affiche dans la pastille du dock rangé, puis dans la carte.
        b.click(FriendDo::Knock("ca".into()));
        assert!(b.ui.rests("ca").is_some());
        b.asked();
        b.ui.set_state(State::Mini, b.now);
        b.news("friends-answer");
        assert!(b.ui.has_notice() && !b.ui.pill_has_buttons());
        assert_eq!(b.asked(), ["DELETE /v1/mail/m2"]);
        let ca = b.ui.friends.circle.as_ref().unwrap().friend("ca").unwrap().clone();
        assert!(b.ui.about(&ca).0.starts_with("Arrive dans 5 min") && b.ui.rests("ca").is_none());
        // Il a dit « 5 min » : on ne retoque pas avant, sauf s'il toque lui-même.
        b.ui.set_state(State::Panel, b.now);
        b.click(FriendDo::Knock("ca".into()));
        assert!(b.asked().is_empty() && b.ui.coming("ca") == Some(5));
        let t = b.ui.wall;
        b.ui.friends.told.insert("ca".into(), (Answer::Soon, t - 200_000));
        assert_eq!(b.ui.about(&ca).0, "Arrive dans 2 min");
        b.news("friends-knock");
        assert!(b.ui.coming("ca").is_none());
        b.news("friends");
        b.asked();
        b.ui.friends.told.insert("ca".into(), (Answer::Soon, t - SOON));
        assert!(b.ui.about(&ca).0.starts_with("Avait dit 5 min"));
        b.click(FriendDo::Knock("ca".into()));
        assert_eq!(b.asked(), ["POST /v1/mail/ca"]);
        assert!(b.ui.about(&ca).0.starts_with("Toqué"));
        // Après toute autre réponse, 30 s de repos, comptées sur le bouton et redessinées chaque seconde.
        b.now += 20_000.0;
        b.news("friends-answered");
        b.asked();
        b.draw();
        let left = b.ui.rests("ca").unwrap();
        assert!((27_000.0..=29_000.0).contains(&left), "{left}");
        assert!(b.ui.next <= b.now + 1000.0);
        b.click(FriendDo::Knock("ca".into()));
        assert!(b.asked().is_empty());
        b.now += b.ui.rests("ca").unwrap() + 1.0;
        b.click(FriendDo::Knock("ca".into()));
        assert_eq!(b.asked(), ["POST /v1/mail/ca"]);
    }

    #[test]
    fn secondes_restantes() {
        assert_eq!([30_000.0, 29_000.5, 29_000.0, 1.0].map(secs), ["30 s", "30 s", "29 s", "1 s"]);
    }

    #[test]
    fn demande_d_ami() {
        let mut b = Bench::new("demande");
        b.news("friends-ask");
        assert!(b.ui.pill_has_buttons());
        b.asked();
        b.click(FriendDo::Accept("sa".into()));
        assert_eq!(b.asked(), ["POST /v1/friends/sa/accept"]);
        // Sans réponse, elle quitte la pastille mais reste dans la page Compte.
        b.now += REQUEST + 1000.0;
        b.ui.tick(b.now);
        assert!(!b.ui.wants_mini());
        b.page();
        assert!(b.has(&FriendDo::Accept("sa".into())) && b.has(&FriendDo::Knock("no".into())));
        // Retirer un ami demande deux pressions, au même endroit.
        b.asked();
        b.click(FriendDo::Remove("no".into()));
        assert!(b.asked().is_empty());
        b.ui.friend_do(FriendDo::Remove("no".into()));
        assert_eq!(b.asked(), ["DELETE /v1/friends/no"]);
    }

    impl Bench {
        /// Messages en attente d'envoi.
        fn queued(&self) -> Vec<String> {
            self.ui.friends.queue.iter().map(|q| serde_json::from_str::<Value>(&q.text).unwrap()["k"].as_str().unwrap().into()).collect()
        }
        fn passes(&mut self) -> Vec<pass::Do> {
            let c = std::mem::take(&mut self.ui.cmds);
            c.into_iter().filter_map(|c| if let Cmd::Pass(d) = c { Some(d) } else { None }).collect()
        }
        /// Camille envoie ces messages.
        fn mail(&mut self, l: &[(&str, Msg)]) {
            if self.ui.friends.keys.is_none() {
                self.ui.friends_start(Keys::of(&[1; 32]));
            }
            let mine = read_key(&Keys::of(&[1; 32]).public()).unwrap();
            let his = Keys::of(&[2; 32]);
            let t = crate::clock::now_ms();
            let mail: Vec<Value> = l.iter().map(|(id, m)| json!({"id": id, "from": "ca", "t": t, "blob": his.seal(&mine, m.json().as_bytes())})).collect();
            let friends = json!([{"uid": "ca", "pseudo": "camille", "key": his.public(), "t": 1}]);
            self.ui.friends_news(&json!({"ver": 3, "pseudo": "leo", "friends": friends, "mail": mail}), self.now);
        }
    }

    /// Même si le dock de l'ami laisse passer des rafales, le nôtre ne sonne qu'une fois.
    #[test]
    fn toc_toc_en_rafale() {
        let mut b = Bench::new("rafale");
        let rings = |b: &mut Bench| std::mem::take(&mut b.ui.cmds).iter().filter(|c| **c == Cmd::Knock).count();
        let shown = |b: &Bench| b.ui.knocks().iter().map(|l| l.id.clone()).collect::<Vec<_>>();
        let k = |id| (id, Msg::Knock);
        b.mail(&[k("k1"), k("k2")]);
        assert_eq!((rings(&mut b), shown(&b)), (1, vec!["k1".to_string()]));
        b.mail(&[k("k1"), k("k3")]);
        assert_eq!((rings(&mut b), shown(&b)), (0, vec!["k1".to_string()]), "le premier reste affiché");
        // Passé le délai, il peut insister.
        b.ui.friends.calls.get_mut("ca").unwrap().1 = 0;
        b.mail(&[k("k1"), k("k4")]);
        assert_eq!((rings(&mut b), shown(&b)), (1, vec!["k4".to_string()]));
        // Après une réponse : 30 s, ou 5 min si c'est ce qu'on a dit.
        for (id, next, a, ms) in [("k4", "k5", Answer::Yes, AGAIN as i64), ("k6", "k7", Answer::Soon, SOON)] {
            b.ui.friend_do(FriendDo::Reply(id.into(), a));
            let left = b.ui.friends.calls["ca"].1 - crate::clock::now_ms();
            assert!((ms - SLACK - 2_000..=ms - SLACK).contains(&left), "{left}");
            rings(&mut b);
            b.mail(&[k(next)]);
            assert_eq!((rings(&mut b), shown(&b).len()), (0, 0));
            assert!(b.ui.friends.missed.is_empty());
            if a == Answer::Yes {
                b.ui.friends.calls.get_mut("ca").unwrap().1 = 0;
                b.mail(&[k("k6")]);
                assert_eq!(rings(&mut b), 1);
            }
        }
        // On toque chez lui : il peut toquer à son tour.
        b.ui.friend_do(FriendDo::Knock("ca".into()));
        rings(&mut b);
        b.mail(&[k("k8")]);
        assert_eq!(rings(&mut b), 1);
    }

    #[test]
    fn photos_du_compte_et_des_amis() {
        let mut b = Bench::new("photos");
        b.ui.m.save_key("friendLooked", &json!({}));
        let (mine, hers) = (crate::photo::demo(200, 200, false), crate::photo::demo(90, 90, true));
        // Nouvel ami : sa photo est demandée une fois, pas à chaque nouvelle du relais.
        b.mail(&[]);
        assert_eq!(b.queued(), ["look"]);
        b.mail(&[]);
        b.ui.friends_start(Keys::of(&[1; 32]));
        b.mail(&[]);
        assert_eq!(b.queued(), ["look"]);
        b.ui.friends.queue.clear();
        b.asked();
        // Elle arrive : rangée dans le compte, donc transmise à ses autres PC, et le message est effacé.
        b.ui.m.sync_fresh();
        b.mail(&[("p1", Msg::Photo(hers.clone()))]);
        assert_eq!(b.asked(), ["DELETE /v1/mail/p1"]);
        assert_eq!(b.ui.m.face("ca"), Some(&hers[..]));
        assert!(matches!(&b.ui.m.sync_fresh()[..], [c] if c.kind == "faces" && c.id == "ca" && c.data.is_some()));
        assert!(b.ui.photo("ca", false).is_some_and(|i| i.w == i.h && i.w <= 68));
        // Sans photo ici, rien à répondre ; ensuite, elle part à ceux qui la demandent.
        b.mail(&[("l1", Msg::Look)]);
        assert!(b.queued().is_empty());
        b.ui.friend_photo(Err("Ce fichier n'est pas une image".into()), b.now);
        assert!(b.ui.m.face(ME).is_none());
        b.page();
        assert!(!b.has(&FriendDo::NoPhoto));
        b.click(FriendDo::Photo);
        assert!(b.ui.cmds.contains(&Cmd::Photo));
        b.ui.friend_photo(Ok(mine.clone()), b.now);
        assert_eq!((b.queued(), b.ui.m.face(ME)), (vec!["photo".to_string()], Some(&mine[..])));
        // Changée avant d'être partie : une seule est envoyée.
        b.ui.friend_photo(Ok(hers.clone()), b.now);
        b.mail(&[("l2", Msg::Look)]);
        assert_eq!(b.queued(), ["photo"]);
        // Enlevée ici, puis par l'ami.
        b.click(FriendDo::NoPhoto);
        assert!(b.ui.m.face(ME).is_none() && b.ui.friends.queue[0].text.len() < 30);
        b.mail(&[("p2", Msg::Photo(String::new()))]);
        assert!(b.ui.m.face("ca").is_none() && b.ui.photo("ca", false).is_none());
        // Plus ami : sa photo s'en va. Compte quitté : toutes, sans les effacer du compte.
        b.mail(&[("p3", Msg::Photo(hers.clone()))]);
        b.ui.friends_news(&json!({"ver": 9, "pseudo": "leo"}), b.now);
        assert!(b.ui.m.face("ca").is_none());
        b.mail(&[]);
        b.ui.friend_photo(Ok(mine), b.now);
        b.ui.m.sync_stop();
        b.ui.friends_stop();
        assert!(b.ui.m.face(ME).is_none() && b.ui.m.sync_fresh().is_empty());
    }

    #[test]
    fn fichiers_recus() {
        let mut b = Bench::new("fichier-recu");
        b.news("friends-offer");
        assert!(b.ui.cmds.contains(&Cmd::Chime) && b.ui.has_notice() && b.ui.pill_has_buttons());
        // Sans réponse, la proposition quitte la pastille et reste dans la carte.
        b.now += REQUEST + 1000.0;
        b.ui.tick(b.now);
        assert!(!b.ui.wants_mini());
        b.ui.open_tab(Tab::Today);
        b.ui.set_state(State::Panel, b.now);
        b.ui.cmds.clear();
        b.click(FriendDo::Take("m3".into()));
        let id = "a".repeat(32);
        assert_eq!(b.queued(), ["take"]);
        assert_eq!(b.ui.friends.ins.len(), 1);
        assert!(matches!(&b.passes()[..], [pass::Do::Get(i)] if i.bundle.id == id && i.from == "ca"));
        b.draw();
        assert!(b.has(&FriendDo::Cancel(id.clone())) && !b.has(&FriendDo::Take("m3".into())));
        // Dock relancé : la réception reprend, et la réponse non remise repart.
        b.ui.friends_start(Keys::of(&[1; 32]));
        assert!(matches!(&b.passes()[..], [pass::Do::Get(_)]));
        assert_eq!(b.queued(), ["take"]);
        b.news("friends");
        let n = b.ui.friends.queue[0].n;
        assert_eq!(b.asked(), ["POST /v1/mail/ca"]);
        b.ui.friends_done(Want::Out(n), Err("coupure".into()), b.now);
        b.now += RETRY + 1.0;
        b.ui.tick(b.now);
        assert_eq!(b.asked(), ["POST /v1/mail/ca"]);
        b.ui.friends_done(Want::Out(n), Ok(json!({})), b.now);
        assert!(b.queued().is_empty());
        // Tout est là : l'ami le sait, et les fichiers sont rendus à l'étagère.
        b.ui.friends_pass(&id, pass::News::Pct(40), b.now);
        let got = b.ui.friends_pass(&id, pass::News::Done(vec!["x".into()]), b.now);
        assert_eq!((got.len(), b.queued()), (1, vec!["got".to_string()]));
        assert!(b.ui.friends.ins.is_empty() && b.ui.m.load_key("friendIns") == Some(json!([])));

        // Toc toc refusés dans les réglages : aucun son ni pastille pour eux, mais les fichiers sont proposés comme avant.
        let mut b = Bench::new("fichier-seulement");
        b.ui.m.set("friendKnock", false);
        b.news("friends-knock");
        assert!(!b.ui.cmds.contains(&Cmd::Knock) && !b.ui.friend_shown() && b.ui.friends.missed.contains_key("ca"));
        b.news("friends-offer");
        assert!(b.ui.cmds.contains(&Cmd::Chime) && b.ui.friend_shown() && b.ui.pill_has_buttons());

        // Refusé ; puis annulé par lui avant toute réponse : plus rien à l'écran.
        let mut b = Bench::new("fichier-refus");
        b.news("friends-offer");
        b.click(FriendDo::Decline("m3".into()));
        assert_eq!(b.queued(), ["refuse"]);
        let mut b = Bench::new("fichier-annule");
        let offer = ("o1", Msg::Offer(demo_files("d", &[("a.txt", 3)])));
        b.mail(&[offer.clone()]);
        assert!(b.ui.wants_mini());
        b.asked();
        b.mail(&[offer, ("o2", Msg::Stop("d".repeat(32)))]);
        assert!(!b.ui.friend_shown());
        assert_eq!(b.asked(), ["DELETE /v1/mail/o1", "DELETE /v1/mail/o2"]);
    }

    #[test]
    fn fichiers_envoyes() {
        let mut b = Bench::new("fichier-envoye");
        b.mail(&[]);
        let path = b.dir.join("devis.pdf");
        std::fs::write(&path, "abc").unwrap();
        // Une carte à son nom pendant le glisser ; à côté, rien ne part chez lui.
        b.ui.open_tab(Tab::Today);
        b.ui.set_state(State::Panel, b.now);
        b.ui.set_dropping(true, b.now);
        b.draw();
        let zone = |ui: &Ui| (0..1000).step_by(10).flat_map(|x| (0..900).step_by(10).map(move |y| (x as f32, y as f32))).find(|p| ui.drop_to(*p) == DropTo::Friend(0));
        assert!(zone(&b.ui).is_some());
        assert!(!matches!(b.ui.drop_to((400.0, 2.0)), DropTo::Friend(_) | DropTo::Friends));
        b.ui.set_dropping(false, b.now);
        b.ui.friend_drop(Some(0), vec![path.clone()], b.now);
        assert_eq!(b.asked(), ["POST /v1/mail/ca"]);
        let id = b.ui.friends.outs[0].bundle.id.clone();
        // Rien ne part avant son accord. La réponse d'un autre n'y change rien.
        b.ui.friends_start(Keys::of(&[1; 32]));
        assert!(b.passes().is_empty() && b.ui.friends.outs.len() == 1);
        b.mail(&[("t0", Msg::Take("e".repeat(32)))]);
        assert!(b.passes().is_empty() && b.asked().is_empty(), "un message pour un autre PC du compte reste en attente");
        b.mail(&[("t1", Msg::Take(id.clone()))]);
        assert!(matches!(&b.passes()[..], [pass::Do::Send(o)] if o.bundle.id == id && o.on));
        b.ui.friends_pass(&id, pass::News::Pct(50), b.now);
        assert_eq!(b.ui.moving("ca")[0].pct, Some(50));
        b.mail(&[("t2", Msg::Got(id.clone()))]);
        assert!(matches!(&b.passes()[..], [pass::Do::Stop(_)]) && b.ui.friends.outs.is_empty());
        // Annulé ici en cours de route.
        b.ui.friend_drop(Some(0), vec![path.clone()], b.now);
        let id = b.ui.friends.outs[0].bundle.id.clone();
        b.mail(&[("t3", Msg::Take(id.clone()))]);
        b.asked();
        b.ui.friend_do(FriendDo::Cancel(id.clone()));
        assert_eq!((b.queued(), b.ui.friends.outs.len()), (vec!["stop".to_string()], 0));
        // Refus du relais : la proposition est oubliée.
        b.ui.friend_drop(Some(0), vec![path.clone()], b.now);
        let id = b.ui.friends.outs[0].bundle.id.clone();
        b.ui.friends_done(Want::Offer(id), Err("sa boîte est pleine".into()), b.now);
        assert!(b.ui.friends.outs.is_empty());
        // « Amis… » : on choisit dans la page Compte.
        b.ui.friend_drop(None, vec![path], b.now);
        b.click(FriendDo::Give("ca".into()));
        assert!(b.ui.friends.parcel.is_empty() && b.ui.friends.outs.len() == 1);
        // Il n'est plus ami : l'envoi n'a plus de sens.
        b.ui.friends_news(&json!({"ver": 4, "pseudo": "leo"}), b.now);
        assert!(b.ui.friends.outs.is_empty());
    }

    #[test]
    fn pseudo_et_code() {
        let mut b = Bench::new("pseudo");
        b.news("friends-new");
        b.page();
        assert!(b.has(&FriendDo::Name) && !b.has(&FriendDo::Ask));
        b.asked();
        b.ui.fields[PSEUDO].set_text("é");
        b.ui.friend_do(FriendDo::Name);
        assert!(b.asked().is_empty() && b.ui.friends.note.as_ref().unwrap().1);
        b.ui.fields[PSEUDO].set_text("@Leo");
        b.ui.friend_do(FriendDo::Name);
        assert_eq!(b.asked(), ["PUT /v1/profile"]);
        b.ui.friends_done(Want::Name, Err("ce pseudo est déjà pris".into()), b.now);
        assert_eq!(b.ui.friends.note.as_ref().unwrap().0, "Ce pseudo est déjà pris");
        b.news("friends");
        // Code complet : la clé donnée par le relais doit être la bonne, sinon la demande est annulée.
        let key = Keys::of(&[7; 32]).public();
        b.ui.fields[FRIEND].set_text(&code("zoe", &key));
        b.ui.friend_do(FriendDo::Ask);
        let asked = std::mem::take(&mut b.ui.cmds);
        let Some(Cmd::Social { want, .. }) = asked.into_iter().find(|c| matches!(c, Cmd::Social { .. })) else { panic!() };
        b.ui.friends_done(want.clone(), Ok(json!({"uid": "aa", "pseudo": "zoe", "key": Keys::of(&[8; 32]).public()})), b.now);
        assert_eq!(b.asked(), ["DELETE /v1/friends/aa"]);
        assert!(!b.ui.friends.pins.contains_key("aa"));
        b.ui.friends_done(want, Ok(json!({"uid": "aa", "pseudo": "zoe", "key": key})), b.now);
        assert_eq!((b.asked().len(), b.ui.friends.pins["aa"].as_str()), (0, key.as_str()));
        b.ui.friends_stop();
        assert!(b.ui.friends.circle.is_none());
    }

    use crate::feed::{Feed, News};
    use crate::relay::{self, Event, Relay};
    struct Dock {
        ui: Ui,
        feed: Feed,
        news: std::sync::mpsc::Receiver<News>,
        relay: Option<Relay>,
        now: f64,
        passes: pass::Runner,
        inbox: PathBuf,
        got: Vec<PathBuf>,
    }
    impl Dock {
        /// Comme la boucle du dock : exécute les demandes, lit les nouvelles, jusqu'à ce que `ok` soit vrai.
        #[track_caller]
        fn until(&mut self, what: &str, ok: impl Fn(&Ui) -> bool) {
            for _ in 0..200 {
                for c in std::mem::take(&mut self.ui.cmds) {
                    let a = Account::load(self.ui.m.keys_dir());
                    match c {
                        Cmd::Social { method, path, body, want } => relay::social(&self.feed, a.unwrap(), method, path, body, want),
                        Cmd::Pass(d) => self.passes.run(&self.feed, a, Some(self.inbox.clone()), d),
                        _ => {}
                    }
                }
                while let Ok(n) = self.news.try_recv() {
                    match n {
                        News::Sync(Event::Joined(r, _)) => {
                            let a = r.unwrap();
                            assert!(a.save(self.ui.m.keys_dir()));
                            self.ui.m.sync_start(false);
                            self.ui.m.sync_sent(&[]); // enregistre l'activation
                            self.ui.friends_start(a.keys());
                            self.relay = Some(Relay::start(a, 0, false, self.feed.clone()));
                        }
                        News::Sync(Event::Circle(v)) => self.ui.friends_news(&v, self.now),
                        News::Sync(Event::Pass(id, n)) => {
                            if !matches!(n, pass::News::Pct(_)) {
                                self.passes.stop(&id);
                            }
                            self.got.extend(self.ui.friends_pass(&id, n, self.now));
                        }
                        News::Sync(Event::Social(w, r)) => self.ui.friends_done(w, r, self.now),
                        _ => {}
                    }
                }
                if ok(&self.ui) {
                    return;
                }
                self.now += 50.0;
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            panic!("rien au bout de 10 s : {what} ({:?})", self.ui.friends.note);
        }
    }

    /// Suite de `deux_docks` fait sur un relais **d'avant la 2.6.2**, les mêmes données servies par le nouveau : les
    /// clés tirées du mot de passe sont remplacées, sans qu'aucun ami ne se perde, même absent à ce moment-là.
    #[test]
    #[ignore]
    fn anciennes_cles_remplacees() {
        let root = std::path::PathBuf::from(std::env::var_os("AERIA_DATA").expect("AERIA_DATA"));
        let open = |name: &str| {
            let (feed, news) = Feed::new(std::sync::Arc::new(|| {}));
            let mut ui = Ui::new(Model::load(Store::at(root.join(name))));
            ui.set_state(State::Mini, 1e5);
            let a = Account::load(ui.m.keys_dir()).unwrap();
            assert!(a.host.starts_with("127.0.0.1:"), "relais local seulement");
            ui.friends_start(a.keys());
            let relay = Some(Relay::start(a.clone(), 0, false, feed.clone()));
            (Dock { ui, feed, news, relay, now: 1e5, passes: Default::default(), inbox: root.join("recu"), got: vec![] }, a)
        };
        let mine = |d: &Dock| Account::load(d.ui.m.keys_dir()).unwrap();
        let fine = |ui: &Ui| ui.friends.circle.as_ref().is_some_and(|c| c.friends.len() == 1 && !c.friends[0].odd);
        // Second PC de Léa, éteint pendant le changement.
        let _ = std::fs::remove_dir_all(root.join("lea2"));
        std::fs::create_dir_all(root.join("lea2")).unwrap();
        for f in std::fs::read_dir(root.join("lea")).unwrap().flatten().filter(|f| f.path().is_file()) {
            std::fs::copy(f.path(), root.join("lea2").join(f.file_name())).unwrap();
        }
        let (mut lea, before) = open("lea");
        assert!(before.friends.is_none(), "compte d'avant");
        lea.until("clé de Léa publiée", |ui| fine(ui) && ui.cmds.is_empty());
        let a = mine(&lea);
        assert_ne!(a.keys().public(), before.keys().public());
        std::thread::sleep(std::time::Duration::from_millis(500));

        // Bob arrive après : il croit la nouvelle clé grâce à la preuve, puis change la sienne.
        let (mut bob, old) = open("bob");
        bob.until("Léa reconnue", |ui| fine(ui) && ui.cmds.is_empty());
        assert!(old.friends.is_none() && mine(&bob).friends.is_some());
        let uid = |d: &Dock| d.ui.friends.circle.as_ref().unwrap().friends[0].uid.clone();
        assert_eq!(bob.ui.friends.circle.as_ref().unwrap().friends[0].key, a.keys().public());
        let his = mine(&bob).keys().public();
        lea.until("Bob reconnu", |ui| fine(ui) && ui.friends.circle.as_ref().unwrap().friends[0].key == his);

        // Les messages passent dans les deux sens, et le second PC de Léa a repris la même clé.
        let (mut two, _) = open("lea2");
        two.until("clé reprise", |ui| fine(ui) && ui.friends.keys.as_ref().unwrap().public() == a.keys().public());
        assert_eq!(mine(&two).friends, a.friends);
        two.ui.friend_do(FriendDo::Knock(uid(&two)));
        two.until("toc toc parti", |ui| ui.cmds.is_empty());
        bob.until("toc toc reçu", |ui| !ui.knocks().is_empty());
        let act = bob.ui.friend_ask().unwrap().buttons[0].1.clone();
        bob.ui.click(act);
        bob.until("réponse partie", |ui| ui.cmds.is_empty());
        let him = uid(&lea);
        lea.until("réponse reçue", |ui| ui.friends.told.get(&him).is_some_and(|t| t.0 == Answer::Yes));
    }

    /// Deux docks (sans fenêtre) avec les vrais fils réseau, sur un relais local :
    /// `AERIA_RELAY_TEST=127.0.0.1:8480 AERIA_DATA=<dossier> cargo test deux_docks -- --ignored`.
    /// Laisse les deux comptes dans `<dossier>/lea` et `<dossier>/bob`, prêts pour de vrais docks d'essai.
    #[test]
    #[ignore]
    fn deux_docks_sur_un_relais() {
        let host = std::env::var("AERIA_RELAY_TEST").expect("AERIA_RELAY_TEST");
        assert!(host.starts_with("127.0.0.1:"), "relais local seulement");
        let root = std::path::PathBuf::from(std::env::var_os("AERIA_DATA").expect("AERIA_DATA"));
        let run: String = crate::sync::random::<3>().iter().map(|b| format!("{b:02x}")).collect();
        let dock = |name: &str| {
            let (feed, news) = Feed::new(std::sync::Arc::new(|| {}));
            let ui = Ui::new(Model::load(Store::at(root.join(name))));
            let mut d = Dock { ui, feed, news, relay: None, now: 1e5, passes: Default::default(), inbox: root.join(format!("{name}-recu")), got: vec![] };
            d.ui.set_state(State::Mini, 1e5);
            relay::join(&d.feed, host.clone(), format!("{name}.{run}@exemple.fr"), "mot de passe fictif".into(), true);
            d.until("page sans pseudo", |ui| ui.friends.circle.as_ref().is_some_and(|c| c.pseudo.is_empty()));
            d.ui.fields[PSEUDO].set_text(&format!("{name}_{run}"));
            d.ui.friend_do(FriendDo::Name);
            d.until("pseudo", |ui| ui.friends.circle.as_ref().is_some_and(|c| !c.pseudo.is_empty()) && !ui.friends.busy);
            d
        };
        let (mut lea, mut bob) = (dock("lea"), dock("bob"));
        let mine = bob.ui.friends.keys.as_ref().unwrap().public();
        lea.ui.fields[FRIEND].set_text(&code(&format!("bob_{run}"), &mine));
        lea.ui.friend_do(FriendDo::Ask);
        lea.until("demande partie", |ui| ui.friends.note.as_ref().is_some_and(|n| !n.1));
        bob.until("demande reçue", |ui| ui.friend_shown());
        let act = bob.ui.friend_ask().unwrap().buttons[0].1.clone();
        bob.ui.click(act);
        bob.until("ami", |ui| !ui.friends.circle.as_ref().unwrap().friends.is_empty());
        lea.until("ami aussi", |ui| !ui.friends.circle.as_ref().unwrap().friends.is_empty());
        let uid = lea.ui.friends.circle.as_ref().unwrap().friends[0].uid.clone();
        lea.ui.friend_do(FriendDo::Knock(uid.clone()));
        let start = std::time::Instant::now();
        lea.until("toc toc parti", |ui| ui.cmds.is_empty());
        bob.until("toc toc reçu", |ui| !ui.knocks().is_empty());
        println!("toc toc arrivé en {} ms", start.elapsed().as_millis());
        assert!(bob.ui.friend_ask().unwrap().title.starts_with("@lea_"));
        let act = bob.ui.friend_ask().unwrap().buttons[1].1.clone();
        bob.ui.click(act);
        bob.until("réponse partie", |ui| ui.friends.circle.as_ref().unwrap().mail.is_empty());
        lea.until("réponse reçue", |ui| ui.friends.told.get(&uid).is_some_and(|t| t.0 == Answer::Soon));
        assert!(!bob.ui.friend_shown() && lea.ui.has_notice());

        // Deux fichiers, dont un de 30 Mo : proposés, acceptés, reçus à l'identique.
        let (big, small) = (root.join("Gros.bin"), root.join("é.txt"));
        let data: Vec<u8> = (0..30_000_000u32).map(|i| (i.wrapping_mul(2_654_435_761) >> 24) as u8).collect();
        std::fs::write(&big, &data).unwrap();
        std::fs::write(&small, "salut").unwrap();
        lea.ui.drop_notice();
        lea.ui.offer_files(&uid, &[big.clone(), small]);
        lea.until("proposition partie", |ui| ui.cmds.is_empty());
        bob.until("proposition reçue", |ui| !ui.offers().is_empty());
        let mail = bob.ui.offers()[0].0.id.clone();
        bob.ui.friend_do(FriendDo::Take(mail));
        let start = std::time::Instant::now();
        // Les deux docks tournent tour à tour.
        let both = |lea: &mut Dock, bob: &mut Dock, what: &str, ok: &dyn Fn(&Dock, &Dock) -> bool| {
            for _ in 0..600 {
                lea.until("", |_| true);
                bob.until("", |_| true);
                if ok(lea, bob) {
                    return;
                }
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            panic!("rien au bout de 30 s : {what}");
        };
        both(&mut lea, &mut bob, "fichiers reçus", &|_, b| !b.got.is_empty());
        println!("30 Mo arrivés en {} ms", start.elapsed().as_millis());
        assert!(std::fs::read(&bob.got[0]).unwrap() == data);
        assert_eq!(std::fs::read_to_string(&bob.got[1]).unwrap(), "salut");
        both(&mut lea, &mut bob, "accusé", &|l, _| l.ui.friends.outs.is_empty());

        // Photo changée : l'ami la voit, et la garde.
        let photo = crate::photo::demo(500, 400, false);
        lea.ui.friend_photo(Ok(photo.clone()), lea.now);
        let lea_uid = bob.ui.friends.circle.as_ref().unwrap().friends[0].uid.clone();
        both(&mut lea, &mut bob, "photo", &|_, b| b.ui.m.face(&lea_uid) == Some(&photo));

        // Annulé par l'expéditeur : rien ne reste chez l'autre.
        lea.ui.offer_files(&uid, &[big.clone()]);
        both(&mut lea, &mut bob, "2e proposition", &|_, b| !b.ui.offers().is_empty());
        let mail = bob.ui.offers()[0].0.id.clone();
        bob.ui.friend_do(FriendDo::Take(mail));
        both(&mut lea, &mut bob, "2e envoi en route", &|l, _| l.ui.friends.outs.iter().any(|o| o.on));
        let id = lea.ui.friends.outs[0].bundle.id.clone();
        lea.ui.friend_do(FriendDo::Cancel(id));
        both(&mut lea, &mut bob, "annulation", &|_, b| b.ui.friends.ins.is_empty() && std::fs::read_dir(&b.inbox).unwrap().count() == 2);

        // `AERIA_BIG_MB=1000` : un fichier de cette taille passe aussi, comparé morceau par morceau (long : pas par défaut).
        if let Some(mb) = std::env::var("AERIA_BIG_MB").ok().and_then(|v| v.parse::<usize>().ok()) {
            use std::io::{Read, Write};
            let path = root.join("Enorme.bin");
            let mut f = std::fs::File::create(&path).unwrap();
            for n in 0..mb {
                let mut block = data[..1_000_000].to_vec();
                block[..8].copy_from_slice(&(n as u64).to_le_bytes());
                f.write_all(&block).unwrap();
            }
            drop(f);
            bob.got.clear();
            lea.ui.offer_files(&uid, &[path.clone()]);
            both(&mut lea, &mut bob, "gros : proposition", &|_, b| !b.ui.offers().is_empty());
            let mail = bob.ui.offers()[0].0.id.clone();
            bob.ui.friend_do(FriendDo::Take(mail));
            let start = std::time::Instant::now();
            while bob.got.is_empty() && start.elapsed().as_secs() < 400 {
                lea.until("", |_| true);
                bob.until("", |_| true);
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            println!("{mb} Mo arrivés en {} ms", start.elapsed().as_millis());
            let (mut a, mut b) = (std::fs::File::open(&path).unwrap(), std::fs::File::open(&bob.got[0]).unwrap());
            assert_eq!(a.metadata().unwrap().len(), b.metadata().unwrap().len());
            let (mut x, mut y) = (vec![0; 1_000_000], vec![0; 1_000_000]);
            for n in 0..mb {
                a.read_exact(&mut x).unwrap();
                b.read_exact(&mut y).unwrap();
                assert!(x == y, "différent au bloc {n}");
            }
            println!("fichier arrivé identique");
            return;
        }

        // Laisse un envoi de 100 Mo tout juste accepté, que de vrais docks d'essai feront passer.
        let cent = root.join("Cent.bin");
        std::fs::write(&cent, data.iter().cycle().take(100_000_000).copied().collect::<Vec<u8>>()).unwrap();
        lea.ui.offer_files(&uid, &[cent]);
        both(&mut lea, &mut bob, "3e proposition", &|_, b| !b.ui.offers().is_empty());
        let mail = bob.ui.offers()[0].0.id.clone();
        bob.ui.friend_do(FriendDo::Take(mail)); // les demandes au relais, elles, ne partent pas d'ici
    }
}
