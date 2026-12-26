//! « Toc toc » : profil et amis dans Réglages › Compte, carte Amis d'Aujourd'hui, toc toc et demandes dans la pastille.
//! L'état vient du relais en entier à chaque changement (`Circle`) ; ce module en tire ce qu'il y a de nouveau.

use super::mini::Ask;
use super::settings::{FOOT, HINT};
use super::*;
use crate::friends::{code, read_code, read_key, valid_name, Answer, Circle, Keys, Letter, Msg, Person};
use crate::relay::Want;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashSet};

/// Un toc toc attend une réponse 10 minutes ; ensuite il n'en reste qu'une trace.
const FRESH: i64 = 600_000;
/// Une réponse plus vieille n'intéresse plus personne.
const STALE: i64 = 3_600_000;
/// Trace d'un passage manqué.
const TRACE: i64 = 86_400_000;
/// Entre deux toc toc chez le même ami.
const AGAIN: f64 = 30_000.0;
/// Une demande d'ami reste dans la pastille ce temps-là, puis attend dans la page Compte.
const REQUEST: f64 = 30_000.0;
/// Un nouveau venu se montre aussi devant une appli en plein écran, un court instant.
const NEW: f64 = 8_000.0;
/// Temps pour confirmer un retrait ou un blocage.
const CONFIRM: f64 = 3_000.0;

const BODY: Style = text(12.0, 400);
const NAME: Style = text(13.0, 550);
const SMALL: Style = text(11.5, 400);
const BUTTON: Style = text(13.0, 400);
const HEAD: Style = text(11.0, 700).spaced(0.6);
const ROW: f32 = 46.0;
/// ligne de la carte d'Aujourd'hui, et ses boutons de réponse
const CARD_ROW: f32 = 42.0;
const REPLY: f32 = 34.0;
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
    /// dernière réponse de chacun
    told: HashMap<String, (Answer, i64)>,
    /// messages traités, que le relais n'a pas encore effacés
    done: HashSet<String>,
    /// demandes et toc toc déjà annoncés (id) → quand
    seen: HashMap<String, f64>,
    /// demandes qui ont quitté la pastille
    hushed: HashSet<String>,
    confirm: Option<(FriendDo, f64)>,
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
        self.friends = Friends { keys: Some(keys), pins, missed, ..Default::default() };
    }
    pub fn friends_stop(&mut self) {
        self.friends = Friends::default();
        for k in ["friendKeys", "friendMissed"] {
            self.m.save_key(k, &json!({}));
        }
        self.cmds.push(Cmd::Mini);
    }

    /// Le relais envoie l'état des amis, demandes et messages.
    pub fn friends_news(&mut self, v: &Value, now: f64) {
        self.now = now;
        let f = &mut self.friends;
        let Some(keys) = &f.keys else { return };
        let before = f.pins.len();
        let c = Circle::read(v, keys, &mut f.pins);
        f.done.retain(|id| c.mail.iter().any(|m| m.id == *id));
        f.hushed.retain(|id| c.requests.iter().any(|p| p.uid == *id));
        f.seen.retain(|id, _| c.mail.iter().any(|m| m.id == *id) || c.requests.iter().any(|p| p.uid == *id));
        let news: Vec<(String, String)> = c.requests.iter().map(|p| (p.uid.clone(), at(&p.pseudo))).collect();
        f.circle = Some(c);
        if f.pins.len() != before {
            self.m.save_key("friendKeys", &json!(self.friends.pins));
        }
        for (uid, who) in news {
            self.announce(&uid, format!("{who} veut être ton ami"));
        }
        self.read_mail();
        self.cmds.push(Cmd::Mini);
        self.next = now;
    }

    /// Traite les messages en attente : un toc toc récent reste jusqu'à la réponse, le reste s'efface aussitôt.
    fn read_mail(&mut self) {
        let wall = crate::clock::now_ms();
        let Some(c) = &self.friends.circle else { return };
        let todo: Vec<(String, String, String, i64, Msg)> = (c.mail.iter().filter(|m| !self.friends.done.contains(&m.id)))
            .filter_map(|m| Some((m.id.clone(), m.from.clone(), at(&c.friend(&m.from)?.pseudo), m.t, m.msg)))
            .collect();
        for (i, (id, from, who, t, msg)) in todo.iter().enumerate() {
            match msg {
                Msg::Answer(a) => {
                    self.erase(id);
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
                        self.announce(id, format!("Toc toc ! C'est {who}"));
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

    /// Demande ou toc toc : un son et la pastille la première fois ; dock ouvert, un message.
    fn announce(&mut self, id: &str, text: String) {
        if self.friends.seen.contains_key(id) {
            return;
        }
        self.friends.seen.insert(id.into(), self.now);
        self.cmds.push(Cmd::Chime);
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
        let f = &self.friends;
        let blob = (|| {
            let him = f.circle.as_ref()?.friend(uid).filter(|p| !p.odd)?;
            f.keys.as_ref()?.seal(&read_key(&him.key)?, msg.json().as_bytes())
        })();
        let Some(blob) = blob else { return false };
        self.social("POST", format!("/v1/mail/{uid}"), json!({"blob": blob}), want);
        true
    }

    /// Chaque seconde : un toc toc sans réponse devient une trace, une demande quitte la pastille.
    pub(super) fn friends_tick(&mut self) {
        if self.friends.circle.is_none() {
            return;
        }
        self.read_mail();
        let f = &mut self.friends;
        let now = self.now;
        let old = f.circle.iter().flat_map(|c| &c.requests).filter(|p| f.seen.get(&p.uid).is_some_and(|t| now - t > REQUEST));
        f.hushed.extend(old.map(|p| p.uid.clone()));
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
            (Want::Quiet | Want::Other | Want::Knock(_), Ok(_)) => {}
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
                self.social("PUT", "/v1/profile".into(), json!({"pseudo": name, "key": key}), Want::Name);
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
                self.m.save_key("friendKeys", &json!(self.friends.pins));
                self.social("DELETE", format!("/v1/friends/{uid}"), Value::Null, Want::Other);
            }
            FriendDo::Block(uid) => {
                self.friends.hushed.insert(uid.clone());
                self.social("POST", verb(&uid, "block"), Value::Null, Want::Other);
            }
            FriendDo::Unblock(uid) => self.social("POST", verb(&uid, "unblock"), Value::Null, Want::Other),
            FriendDo::Knock(uid) => {
                if self.waits(&uid) {
                    return;
                }
                if !self.write_to(&uid, Msg::Knock, Want::Knock(uid.clone())) {
                    return self.say("Sa clé a changé : retire cet ami, puis rajoute-le");
                }
                self.friends.told.remove(&uid);
                if self.friends.missed.remove(&uid).is_some() {
                    self.save_missed();
                }
                self.friends.knocked.insert(uid, self.now);
            }
            FriendDo::Reply(id, a) => {
                let from = self.knocks().into_iter().find(|l| l.id == id).map(|l| l.from.clone());
                let Some(from) = from else { return };
                self.erase(&id);
                self.write_to(&from, Msg::Answer(a), Want::Other);
            }
        }
        self.cmds.push(Cmd::Mini);
    }

    /// A-t-on toqué chez lui il y a moins de 30 s ?
    fn waits(&self, uid: &str) -> bool {
        self.friends.knocked.get(uid).is_some_and(|t| self.now - t < AGAIN)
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

    /// La pastille montre un ami qui toque ou une demande.
    pub(super) fn friend_shown(&self) -> bool {
        self.notice.is_none() && !self.writing() && (!self.knocks().is_empty() || !self.callers().is_empty())
    }
    /// Il vient d'arriver : la pastille se montre même devant une appli en plein écran.
    pub(super) fn friend_new(&self) -> bool {
        let ids = self.knocks().into_iter().map(|l| &l.id).chain(self.callers().into_iter().map(|p| &p.uid));
        self.friend_shown() && ids.filter_map(|id| self.friends.seen.get(id)).any(|t| self.now - t < NEW)
    }

    pub(super) fn friend_ask(&self) -> Option<Ask> {
        let (knocks, callers) = (self.knocks(), self.callers());
        let more = match knocks.len() + callers.len() {
            0 | 1 => String::new(),
            2 => " · + 1 autre".into(),
            n => format!(" · + {} autres", n - 1),
        };
        let ask = |id: &str, icon, title, detail: &str, buttons| {
            Some(Ask { key: key("alarm-in", id), icon, title, detail: format!("{detail}{more}"), red: false, buttons, left: None, level: None })
        };
        if let Some(l) = knocks.first() {
            let who = at(&self.friends.circle.as_ref()?.friend(&l.from)?.pseudo);
            let buttons = Answer::ALL.map(|a| (a.label(), Act::Friend(FriendDo::Reply(l.id.clone(), a)))).to_vec();
            return ask(&l.id, "users", who, "Toc toc !", buttons);
        }
        let p = callers.first()?;
        let buttons = vec![("Accepter", FriendDo::Accept(p.uid.clone())), ("Refuser", FriendDo::Refuse(p.uid.clone()))];
        ask(&p.uid, "user", at(&p.pseudo), "Veut être ton ami", buttons.into_iter().map(|(t, d)| (t, Act::Friend(d))).collect())
    }

    /// Clic à côté des boutons : le dock s'ouvre là où l'on peut répondre plus tard.
    pub(super) fn friend_click(&mut self) {
        if !self.knocks().is_empty() {
            return self.open_tab(Tab::Today);
        }
        let ids: Vec<String> = self.callers().iter().map(|p| p.uid.clone()).collect();
        self.friends.hushed.extend(ids);
        self.friend_do(FriendDo::Page);
    }

    // -------------------------------------------------------------- dessin

    /// Rond de couleur avec l'initiale.
    fn face(&self, cv: &mut Canvas, p: &str, r: &Rect) {
        let n = p.bytes().fold(7usize, |h, b| h.wrapping_mul(31).wrapping_add(b as usize)) % FACES.len();
        let (a, b) = FACES[n];
        cv.fill(r, r.w / 2.0, linear(*r, 135.0, Color::hex(a), Color::hex(b)));
        let size = r.w * 0.46;
        cv.text_in(&p.chars().next().unwrap_or('?').to_uppercase().to_string(), &display(size, 700, size), r, Color::WHITE);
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
        let fresh = |t: i64, max: i64| self.wall - t < max;
        if let Some((a, t)) = f.told.get(&p.uid).filter(|x| fresh(x.1, FRESH)) {
            let say = match a {
                Answer::Yes => "Est là 👍",
                Answer::Soon => "Arrive dans 5 min",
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
        let mut rows: Vec<(Person, String, bool, Option<String>)> = (c.friends.iter())
            .map(|p| {
                let (say, lit) = self.about(p);
                let knock = self.knocks().iter().find(|l| l.from == p.uid).map(|l| l.id.clone());
                (p.clone(), say, lit, knock)
            })
            .collect();
        let asked = c.requests.len();
        if rows.is_empty() && asked == 0 {
            return None;
        }
        // Ceux qui toquent, puis ceux dont il y a quelque chose à dire, puis les autres.
        rows.sort_by_key(|r| (r.3.is_none(), !r.2, r.1.is_empty()));
        let extra = rows.len().saturating_sub(MAX_ROWS);
        rows.truncate(MAX_ROWS);
        let body: f32 = rows.iter().map(|r| CARD_ROW + if r.3.is_some() { REPLY } else { 0.0 }).sum();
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
        for (p, say, lit, knock) in rows {
            let cy = top + CARD_ROW / 2.0;
            self.face(cv, &p.pseudo, &Rect::new(ix, cy - 14.0, 28.0, 28.0));
            let mut right = ix + iw;
            if knock.is_none() && !p.odd {
                let b = Rect::new(right - 30.0, cy - 15.0, 30.0, 30.0);
                let sent = self.waits(&p.uid);
                self.icon_button(cv, Act::Friend(FriendDo::Knock(p.uid.clone())), &b, if sent { "check" } else { "bell" }, 0.0);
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
            self.face(cv, &p, &Rect::new(c.x, y, 44.0, 44.0));
            let mut right = c.right();
            for (label, d) in [("Modifier", FriendDo::Rename), ("Copier mon code", FriendDo::Code)] {
                let bw = cv.width(label, &BUTTON) + 24.0;
                self.ghost(cv, Act::Friend(d), label, &Rect::new(right - bw, y + 7.0, bw, 30.0));
                right -= bw + 6.0;
            }
            cv.text(&at(&p), &text(15.0, 650), c.x + 56.0, y + 22.0 - text(15.0, 650).line / 2.0, right - c.x - 62.0, self.t.fg);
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
        type Line = (Person, String, bool, Vec<(&'static str, FriendDo)>);
        let Some(c) = &self.friends.circle else { return 0.0 };
        let mut rows: Vec<Line> = Vec::new();
        for p in &c.requests {
            let u = || p.uid.clone();
            let acts = vec![("Bloquer", FriendDo::Block(u())), ("Refuser", FriendDo::Refuse(u())), ("Accepter", FriendDo::Accept(u()))];
            rows.push((p.clone(), "Veut être ton ami".into(), true, acts));
        }
        for p in &c.friends {
            let (say, lit) = self.about(p);
            let mut acts = vec![("Bloquer", FriendDo::Block(p.uid.clone())), ("Retirer", FriendDo::Remove(p.uid.clone()))];
            if !p.odd {
                acts.push((if self.waits(&p.uid) { "Toqué" } else { "Toquer" }, FriendDo::Knock(p.uid.clone())));
            }
            rows.push((p.clone(), say, lit, acts));
        }
        for p in &c.sent {
            rows.push((p.clone(), "Demande envoyée".into(), false, vec![("Annuler", FriendDo::Remove(p.uid.clone()))]));
        }
        for p in &c.blocked {
            rows.push((p.clone(), "Bloqué".into(), false, vec![("Débloquer", FriendDo::Unblock(p.uid.clone()))]));
        }
        let note_h = if note.is_some() { 24.0 } else { 0.0 };
        let h = 42.4 + 34.0 + note_h + 8.0 + rows.len() as f32 * ROW + 40.0 + FOOT;
        let c = self.section(cv, Rect::new(r.x, r.y, r.w, h), "Amis");
        let mut y = r.y + 42.4;
        let label = if self.friends.busy { "Un instant…" } else { "Ajouter" };
        let pw = cv.width("Un instant…", &text(13.0, 600)) + 24.0;
        let b = Rect::new(c.x, y, (c.w - pw - 8.0).min(300.0), 34.0);
        self.field_box(cv, &b, FRIEND, self.focus == Some(FRIEND));
        self.input(cv, FRIEND, &Rect::new(b.x + 11.0, b.y + 8.0, b.w - 22.0, b.h - 16.0), &text(12.5, 400));
        self.primary_text(cv, Act::Friend(FriendDo::Ask), label, &Rect::new(b.right() + 8.0, y, pw, 34.0));
        y += 34.0;
        if let Some((e, bad)) = note {
            cv.text(&e, &HINT, c.x, y + 7.0, c.w, if bad { RED } else { self.t.fg2 });
        }
        y += note_h + 8.0;
        let confirm = self.friends.confirm.clone();
        for (i, (p, say, lit, acts)) in rows.into_iter().enumerate() {
            if i > 0 {
                cv.rule(c.x, y, c.w, self.t.stroke);
            }
            let cy = y + ROW / 2.0;
            self.face(cv, &p.pseudo, &Rect::new(c.x, cy - 14.0, 28.0, 28.0));
            let mut right = c.right();
            for (label, d) in acts {
                let sure = confirm.as_ref().is_some_and(|x| x.0 == d && self.now < x.1);
                let label = if sure { "Sûr ?" } else { label };
                let bw = cv.width(label, &BUTTON) + 18.0;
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
            y += ROW;
        }
        let hint = "désactivé : tu vois seulement qu'ils sont passés";
        self.switch(cv, "friendKnock", "Laisser mes amis toquer", hint, self.m.settings.friend_knock, &c, y);
        h
    }
}

/// Première lettre en majuscule.
fn sentence(s: &str) -> String {
    let mut c = s.chars();
    c.next().map_or(String::new(), |f| f.to_uppercase().collect::<String>() + c.as_str())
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
            "friends-new" => v = json!({"ver": 0, "pseudo": null}),
            "friends-ask" => v["requests"] = json!([who("sa", "sacha", 5)]),
            "friends-knock" => v["mail"] = json!([mail("m1", "ca", 2, Msg::Knock, 2000)]),
            "friends-answer" => v["mail"] = json!([mail("m2", "ca", 2, Msg::Answer(Answer::Soon), 1000)]),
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
        assert!(b.ui.cmds.contains(&Cmd::Chime));
        assert!(b.ui.wants_mini() && b.ui.pill_has_buttons() && b.ui.has_notice());
        b.asked();
        // Le même état, reçu encore : pas de second son. Plein écran : plus rien après quelques secondes.
        b.news("friends-knock");
        assert!(!b.ui.cmds.contains(&Cmd::Chime));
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
        assert!(!b.ui.waits("ca"));
        // Sa réponse s'affiche dans la pastille du dock rangé, puis dans la carte.
        b.ui.set_state(State::Mini, b.now);
        b.news("friends-answer");
        assert!(b.ui.has_notice() && !b.ui.pill_has_buttons());
        assert_eq!(b.asked(), ["DELETE /v1/mail/m2"]);
        let ca = b.ui.friends.circle.as_ref().unwrap().friend("ca").unwrap().clone();
        assert!(b.ui.about(&ca).0.starts_with("Arrive dans 5 min"));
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

    /// Deux docks (sans fenêtre) avec les vrais fils réseau, sur un relais local :
    /// `AERIA_RELAY_TEST=127.0.0.1:8480 AERIA_DATA=<dossier> cargo test deux_docks -- --ignored`.
    /// Laisse les deux comptes dans `<dossier>/lea` et `<dossier>/bob`, prêts pour de vrais docks d'essai.
    #[test]
    #[ignore]
    fn deux_docks_sur_un_relais() {
        use crate::feed::{Feed, News};
        use crate::relay::{self, Account, Event, Relay};
        let host = std::env::var("AERIA_RELAY_TEST").expect("AERIA_RELAY_TEST");
        assert!(host.starts_with("127.0.0.1:"), "relais local seulement");
        let root = std::path::PathBuf::from(std::env::var_os("AERIA_DATA").expect("AERIA_DATA"));
        struct Dock {
            ui: Ui,
            feed: Feed,
            news: std::sync::mpsc::Receiver<News>,
            relay: Option<Relay>,
            now: f64,
        }
        impl Dock {
            /// Comme la boucle du dock : exécute les demandes, lit les nouvelles, jusqu'à ce que `ok` soit vrai.
            #[track_caller]
            fn until(&mut self, what: &str, ok: impl Fn(&Ui) -> bool) {
                for _ in 0..200 {
                    for c in std::mem::take(&mut self.ui.cmds) {
                        if let Cmd::Social { method, path, body, want } = c {
                            relay::social(&self.feed, Account::load(self.ui.m.keys_dir()).unwrap(), method, path, body, want);
                        }
                    }
                    while let Ok(n) = self.news.try_recv() {
                        match n {
                            News::Sync(Event::Joined(r, _)) => {
                                let a = r.unwrap();
                                assert!(a.save(self.ui.m.keys_dir()));
                                self.ui.m.sync_start(false);
                                self.ui.m.sync_sent(&[]); // enregistre l'activation
                                self.ui.friends_start(Keys::of(&a.key));
                                self.relay = Some(Relay::start(a, 0, self.feed.clone()));
                            }
                            News::Sync(Event::Circle(v)) => self.ui.friends_news(&v, self.now),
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
        let run: String = crate::sync::random::<3>().iter().map(|b| format!("{b:02x}")).collect();
        let dock = |name: &str| {
            let (feed, news) = Feed::new(std::sync::Arc::new(|| {}));
            let ui = Ui::new(Model::load(Store::at(root.join(name))));
            let mut d = Dock { ui, feed, news, relay: None, now: 1e5 };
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
    }
}
