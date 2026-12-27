//! « Toc toc » : clés et messages entre amis. Chaque compte a une paire de clés X25519 ; deux amis en tirent une
//! clé commune que le relais ne peut pas calculer. Il ne voit donc que des messages illisibles (voir `server/`).
//! Ce module ne touche ni au réseau (`relay::social`) ni à l'écran (`ui::friends`).

use crate::pass::Bundle;
use crate::{sha256, sync};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use x25519_dalek::{PublicKey, StaticSecret};

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// Clé reçue du relais ; `None` si ce n'en est pas une.
pub fn read_key(s: &str) -> Option<[u8; 32]> {
    if s.len() != 64 || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let mut k = [0; 32];
    for (i, b) in k.iter_mut().enumerate() {
        *b = u8::from_str_radix(&s[2 * i..2 * i + 2], 16).ok()?;
    }
    Some(k)
}

/// Clés d'un compte, tirées d'un départ au hasard gardé chiffré dans le compte (`relay::Account::keys`). Avant la
/// 2.6.2, ce départ était la clé de l'espace : la clé publique permettait alors d'essayer des mots de passe.
/// Changer ce calcul couperait chacun de ses amis.
pub struct Keys {
    secret: StaticSecret,
    public: [u8; 32],
    /// celles d'avant : des messages leur sont encore adressés
    past: Option<Box<Keys>>,
}

impl Keys {
    pub fn of(space_key: &[u8; 32]) -> Keys {
        let secret = StaticSecret::from(sha256::pbkdf2(space_key, b"aeria-amis-secret", 1));
        let public = PublicKey::from(&secret).to_bytes();
        Keys { secret, public, past: None }
    }
    pub fn with_past(self, start: Option<[u8; 32]>) -> Keys {
        Keys { past: start.map(|s| Box::new(Keys::of(&s))), ..self }
    }

    /// Preuve pour un ami que `new` remplace cette clé : lui seul peut la lire, et elle seule a pu l'écrire.
    pub fn hand_over(&self, friend: &[u8; 32], new: &str) -> Option<String> {
        self.seal(friend, json!({"k": "key", "key": new}).to_string().as_bytes())
    }
    /// Clé publique, telle que donnée au relais.
    pub fn public(&self) -> String {
        hex(&self.public)
    }

    /// Clé commune avec un ami, la même des deux côtés. `None` : clé publique piégée (le secret serait connu d'avance).
    fn shared(&self, friend: &[u8; 32]) -> Option<[u8; 32]> {
        let s = self.secret.diffie_hellman(&PublicKey::from(*friend));
        if !s.was_contributory() {
            return None;
        }
        let (a, b) = if self.public < *friend { (&self.public, friend) } else { (friend, &self.public) };
        Some(sha256::pbkdf2(s.as_bytes(), &[&b"aeria-amis-commun"[..], a, b].concat(), 1))
    }

    /// Message pour un ami. Le sens est lié au chiffrement : le relais ne peut pas renvoyer à quelqu'un son propre message.
    pub fn seal(&self, friend: &[u8; 32], plain: &[u8]) -> Option<String> {
        Some(sync::seal(&self.shared(friend)?, &format!("{}>{}", self.public(), hex(friend)), plain))
    }
    /// Message d'un ami ; `None` s'il a été modifié ou ne vient pas de lui.
    pub fn open(&self, friend: &[u8; 32], blob: &str) -> Option<Vec<u8>> {
        let mine = self.shared(friend).and_then(|k| sync::open(&k, &format!("{}>{}", hex(friend), self.public()), blob));
        mine.or_else(|| self.past.as_ref()?.open(friend, blob))
    }
}

/// Début de la clé publique, joint au pseudo dans un code ami : le relais ne peut pas donner la clé d'un autre à la place.
const PRINT: usize = 20;

/// Code à donner à un ami : `@pseudo#début_de_clé`.
pub fn code(pseudo: &str, key: &str) -> String {
    format!("@{pseudo}#{}", &key[..PRINT.min(key.len())])
}

/// Pseudo ou code tapé : le pseudo, et le début de clé s'il est donné. `None` si ce n'est ni l'un ni l'autre.
pub fn read_code(s: &str) -> Option<(String, Option<String>)> {
    let s = s.trim().to_lowercase();
    let (name, print) = s.split_once('#').map_or((s.as_str(), None), |(n, p)| (n, Some(p)));
    let name = name.strip_prefix('@').unwrap_or(name);
    let good = |p: &str| p.len() == PRINT && p.bytes().all(|b| b.is_ascii_hexdigit());
    (valid_name(name) && print.is_none_or(good)).then(|| (name.to_string(), print.map(str::to_string)))
}

/// Même règle que le relais (`server/src/social.rs`), qui réserve en plus quelques noms.
pub fn valid_name(s: &str) -> bool {
    (3..=20).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

/// Réponse à un toc toc.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Answer {
    Yes,
    Soon,
    Busy,
}

impl Answer {
    pub const ALL: [Answer; 3] = [Answer::Yes, Answer::Soon, Answer::Busy];
    pub fn label(self) -> &'static str {
        match self {
            Answer::Yes => "👍 OK",
            Answer::Soon => "5 min",
            Answer::Busy => "Pas dispo",
        }
    }
    fn id(self) -> &'static str {
        ["yes", "soon", "busy"][self as usize]
    }
    /// Telle que la lit celui qui a toqué.
    pub fn told(self) -> &'static str {
        match self {
            Answer::Yes => "est là 👍",
            Answer::Soon => "arrive dans 5 min",
            Answer::Busy => "n'est pas dispo",
        }
    }
}

/// Contenu d'un message.
#[derive(Clone, PartialEq, Debug)]
pub enum Msg {
    Knock,
    Answer(Answer),
    /// fichiers proposés ; les messages suivants portent l'identifiant de l'envoi
    Offer(Bundle),
    /// accepté : l'envoi peut commencer
    Take(String),
    Refuse(String),
    /// annulé, par l'un ou l'autre
    Stop(String),
    /// tout est arrivé
    Got(String),
    /// sa photo de profil ; vide : enlevée
    Photo(String),
    /// demande la photo de l'autre
    Look,
}

impl Msg {
    pub fn json(&self) -> String {
        match self {
            Msg::Offer(b) => json!({"k": "offer", "b": b.json()}),
            Msg::Take(id) => json!({"k": "take", "id": id}),
            Msg::Refuse(id) => json!({"k": "refuse", "id": id}),
            Msg::Stop(id) => json!({"k": "stop", "id": id}),
            Msg::Got(id) => json!({"k": "got", "id": id}),
            Msg::Photo(d) => json!({"k": "photo", "d": d}),
            Msg::Look => json!({"k": "look"}),
            Msg::Knock => json!({"k": "knock"}),
            Msg::Answer(a) => json!({"k": "answer", "a": a.id()}),
        }
        .to_string()
    }
    /// `None` : genre inconnu, d'une version plus récente. Le message reste chez le relais, qui l'oubliera.
    fn read(plain: &[u8]) -> Option<Msg> {
        let v: Value = serde_json::from_slice(plain).ok()?;
        let id = || v["id"].as_str().map(String::from);
        match v["k"].as_str()? {
            "offer" => Bundle::read(&v["b"]).map(Msg::Offer),
            "take" => id().map(Msg::Take),
            "refuse" => id().map(Msg::Refuse),
            "stop" => id().map(Msg::Stop),
            "got" => id().map(Msg::Got),
            "photo" => v["d"].as_str().filter(|d| d.is_empty() || crate::photo::valid(d)).map(|d| Msg::Photo(d.into())),
            "look" => Some(Msg::Look),
            "knock" => Some(Msg::Knock),
            "answer" => Answer::ALL.into_iter().find(|a| Some(a.id()) == v["a"].as_str()).map(Msg::Answer),
            _ => None,
        }
    }
}

/// Quelqu'un, tel que le relais le décrit.
#[derive(Clone, PartialEq, Debug)]
pub struct Person {
    pub uid: String,
    pub pseudo: String,
    /// vide pour une personne bloquée
    pub key: String,
    pub t: i64,
    /// sa clé n'est plus celle retenue à l'ajout : plus rien ne lui est envoyé
    pub odd: bool,
}

#[derive(Clone)]
pub struct Letter {
    pub id: String,
    /// `uid` de l'ami
    pub from: String,
    pub t: i64,
    pub msg: Msg,
}

/// Où est retenue la clé précédente d'un ami.
pub fn before(uid: &str) -> String {
    format!("{uid}/avant")
}

/// Retient la nouvelle clé des amis qui en ont changé, s'ils le prouvent avec l'ancienne.
pub fn catch_up(v: &Value, keys: &Keys, pins: &mut BTreeMap<String, String>) {
    for p in v["friends"].as_array().into_iter().flatten() {
        let (Some(uid), Some(key), Some(proof)) = (p["uid"].as_str(), p["key"].as_str(), p["proof"].as_str()) else { continue };
        let Some(old) = pins.get(uid).filter(|p| *p != key).cloned() else { continue };
        let said = read_key(&old).and_then(|k| keys.open(&k, proof));
        let said: Value = said.and_then(|p| serde_json::from_slice(&p).ok()).unwrap_or_default();
        if said["k"] == "key" && said["key"] == key && read_key(key).is_some() {
            pins.insert(uid.into(), key.into());
            pins.insert(before(uid), old);
        }
    }
}

/// État envoyé par le relais, lu et déchiffré.
#[derive(Default)]
pub struct Circle {
    /// vide : pas encore de pseudo
    pub pseudo: String,
    pub friends: Vec<Person>,
    pub requests: Vec<Person>,
    pub sent: Vec<Person>,
    pub blocked: Vec<Person>,
    pub mail: Vec<Letter>,
}

impl Circle {
    /// `pins` : clé retenue pour chacun ; celles des nouveaux amis s'y ajoutent. Une clé changée n'est crue qu'avec
    /// une preuve de l'ancienne, gardée ensuite sous `<uid>/avant` pour ce qui était en route.
    pub fn read(v: &Value, keys: &Keys, pins: &mut BTreeMap<String, String>) -> Circle {
        // Les identifiants repartent dans des adresses : rien d'autre que des lettres et des chiffres.
        let uid = |v: &Value| v.as_str().filter(|s| !s.is_empty() && s.len() <= 64 && s.bytes().all(|b| b.is_ascii_alphanumeric())).map(String::from);
        let list = |k: &str| -> Vec<Person> {
            let read = |p: &Value| {
                let pseudo = p["pseudo"].as_str().filter(|s| valid_name(s))?.to_string();
                let key = p["key"].as_str().unwrap_or("").to_string();
                Some(Person { uid: uid(&p["uid"])?, pseudo, key, t: p["t"].as_i64().unwrap_or(0), odd: false })
            };
            let mut l: Vec<Person> = v[k].as_array().into_iter().flatten().filter_map(read).collect();
            l.sort_by(|a, b| a.pseudo.cmp(&b.pseudo));
            l
        };
        let mut c = Circle {
            pseudo: v["pseudo"].as_str().filter(|s| valid_name(s)).unwrap_or("").into(),
            friends: list("friends"),
            requests: list("requests"),
            sent: list("sent"),
            blocked: list("blocked"),
            mail: Vec::new(),
        };
        catch_up(v, keys, pins);
        for f in &mut c.friends {
            f.odd = read_key(&f.key).is_none() || *pins.entry(f.uid.clone()).or_insert_with(|| f.key.clone()) != f.key;
        }
        for m in v["mail"].as_array().into_iter().flatten() {
            let read = || {
                let (id, from) = (uid(&m["id"])?, uid(&m["from"])?);
                let f = c.friends.iter().find(|f| f.uid == from && !f.odd)?;
                let open = |key: &String| keys.open(&read_key(key)?, m["blob"].as_str()?);
                let msg = Msg::read(&open(&f.key).or_else(|| open(pins.get(&before(&from))?))?)?;
                Some(Letter { id, from, t: m["t"].as_i64()?, msg })
            };
            let letter = read();
            c.mail.extend(letter);
        }
        c
    }
    pub fn friend(&self, uid: &str) -> Option<&Person> {
        self.friends.iter().find(|f| f.uid == uid)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn x25519_connu() {
        // RFC 7748, § 6.1.
        let k = |s: &str| read_key(s).unwrap();
        let a = StaticSecret::from(k("77076d0a7318a57d3c16c17251b26645df4c2f87ebc0992ab177fba51db92c2a"));
        let b = StaticSecret::from(k("5dab087e624a8a4b79e17f8b83800ee66f3bb1292618b6fd1c2f8b27ff88e0eb"));
        let pb = PublicKey::from(&b);
        assert_eq!(hex(pb.as_bytes()), "de9edb7d7b7dc1b4d35b61c2ece435373f8343c85b78674dadfc7e146f882b4f");
        let both = "4a5d9d5ba4ce2de1728e3bf480350f25e07e21c947d19e3376f09b3c1e161742";
        assert_eq!(hex(a.diffie_hellman(&pb).as_bytes()), both);
        assert_eq!(hex(b.diffie_hellman(&PublicKey::from(&a)).as_bytes()), both);
        assert!(read_key("zz").is_none() && read_key(&"é".repeat(32)).is_none());
    }

    #[test]
    fn message_entre_amis() {
        let (lea, bob, eve) = (Keys::of(&[1; 32]), Keys::of(&[2; 32]), Keys::of(&[3; 32]));
        assert_eq!(Keys::of(&[1; 32]).public(), lea.public(), "mêmes clés sur tous les appareils du compte");
        // Figées : si ce calcul change, les amis déjà ajoutés sont perdus.
        assert_eq!(lea.public(), "ea9066977bb9d48e392bdfff2f0d704ae1e3f2007907f1c398edd62cbd096a04");
        let blob = lea.seal(&bob.public, "toc toc".as_bytes()).unwrap();
        assert_eq!(bob.open(&lea.public, &blob).unwrap(), b"toc toc");
        assert!(eve.open(&lea.public, &blob).is_none());
        assert!(bob.open(&eve.public, &blob).is_none(), "l'expéditeur ne s'invente pas");
        assert!(lea.open(&bob.public, &blob).is_none(), "un message ne revient pas à son auteur");
        assert!(lea.seal(&[0; 32], b"x").is_none(), "clé piégée");
    }

    #[test]
    fn codes_et_messages() {
        let key = Keys::of(&[1; 32]).public();
        let c = code("lea_1", &key);
        assert_eq!(read_code(&format!("  {} ", c.to_uppercase())), Some(("lea_1".into(), Some(key[..20].into()))));
        assert_eq!(read_code("@Bob"), Some(("bob".into(), None)));
        for bad in ["", "ab", "léa", "bob#", "bob#1234", "a b c", "bob/../x"] {
            assert_eq!(read_code(bad), None, "{bad}");
        }
        let files = vec![crate::pass::Item { name: "é.txt".into(), size: 3 }];
        let id = || "ab".repeat(16);
        let b = Bundle { id: id(), key: [3; 32], files };
        for m in [Msg::Look, Msg::Photo(String::new()), Msg::Photo(crate::photo::demo(300, 200, true)), Msg::Offer(b), Msg::Take(id()), Msg::Refuse(id()), Msg::Stop(id()), Msg::Got(id()), Msg::Knock, Msg::Answer(Answer::Yes), Msg::Answer(Answer::Soon), Msg::Answer(Answer::Busy)] {
            assert_eq!(Msg::read(m.json().as_bytes()), Some(m));
        }
        assert_eq!(Msg::read(br#"{"k":"photo","d":"AAAA"}"#), None);
        assert_eq!(Msg::read(br#"{"k":"plus tard"}"#), None);
        // La plus lourde des photos tient dans un message du relais (32 Kio).
        let photo = Msg::Photo(sync::b64(&[7; 14_000])).json();
        assert!(Keys::of(&[1; 32]).seal(&Keys::of(&[2; 32]).public, photo.as_bytes()).unwrap().len() < 32 << 10);
    }

    #[test]
    fn cle_changee_reconnue() {
        let (old_a, old_b) = (Keys::of(&[1; 32]), Keys::of(&[2; 32]));
        let (new_a, new_b) = (Keys::of(&[3; 32]).with_past(Some([1; 32])), Keys::of(&[4; 32]).with_past(Some([2; 32])));
        let view = |key: &str, proof: Option<String>, blob: Option<String>| {
            json!({"ver": 5, "pseudo": "bob", "friends": [{"uid": "aa", "pseudo": "lea", "key": key, "proof": proof}],
                   "mail": [{"id": "1", "from": "aa", "t": 9, "blob": blob}]})
        };
        let pinned = || BTreeMap::from([("aa".to_string(), old_a.public())]);
        let knock = Msg::Knock.json();
        let proof = old_a.hand_over(&old_b.public, &new_a.public());
        // Bob pas encore passé, ou passé lui aussi depuis ; un message parti juste avant se lit encore.
        for bob in [&old_b, &new_b] {
            let mut pins = pinned();
            let c = Circle::read(&view(&new_a.public(), proof.clone(), old_a.seal(&old_b.public, knock.as_bytes())), bob, &mut pins);
            assert!(!c.friends[0].odd && c.mail.len() == 1);
            assert_eq!((&pins["aa"], &pins["aa/avant"]), (&new_a.public(), &old_a.public()));
            let c = Circle::read(&view(&new_a.public(), proof.clone(), new_a.seal(&bob.public, knock.as_bytes())), bob, &mut pins);
            assert!(!c.friends[0].odd && c.mail.len() == 1);
        }
        // Sans preuve, avec celle d'une autre clé, ou écrite par quelqu'un d'autre : on n'y croit pas.
        let eve = Keys::of(&[9; 32]);
        for (key, proof) in [(new_a.public(), None), (eve.public(), proof.clone()), (eve.public(), eve.hand_over(&old_b.public, &eve.public()))] {
            let mut pins = pinned();
            let c = Circle::read(&view(&key, proof, None), &old_b, &mut pins);
            assert!(c.friends[0].odd && pins == pinned());
        }
        // Une preuve remise comme message n'en est pas un.
        let c = Circle::read(&view(&old_a.public(), None, proof), &old_b, &mut pinned());
        assert!(c.mail.is_empty());
    }

    #[test]
    fn cercle_et_cle_retenue() {
        let (lea, bob) = (Keys::of(&[1; 32]), Keys::of(&[2; 32]));
        let blob = bob.seal(&lea.public, Msg::Knock.json().as_bytes()).unwrap();
        let v = |key: &str| {
            json!({"ver": 5, "pseudo": "lea", "friends": [{"uid": "b0b", "pseudo": "bob", "key": key, "t": 3}, {"uid": "../x", "pseudo": "pirate", "key": key}],
                   "requests": [{"uid": "e", "pseudo": "<b>", "key": key}],
                   "mail": [{"id": "1", "from": "b0b", "t": 9, "blob": blob}, {"id": "2", "from": "inconnu", "t": 9, "blob": blob}, {"id": "3", "from": "b0b", "t": 9, "blob": "AAAA"}]})
        };
        let mut pins = BTreeMap::new();
        let c = Circle::read(&v(&bob.public()), &lea, &mut pins);
        assert_eq!((c.friends.len(), c.requests.len(), c.mail.len()), (1, 0, 1));
        assert_eq!((c.mail[0].id.as_str(), &c.mail[0].msg), ("1", &Msg::Knock));
        assert_eq!(pins["b0b"], bob.public());
        // Le relais donne une autre clé pour Bob : on ne le croit pas.
        let c = Circle::read(&v(&Keys::of(&[9; 32]).public()), &lea, &mut pins);
        assert!(c.friends[0].odd && c.mail.is_empty() && pins["b0b"] == bob.public());
        assert_eq!(Circle::read(&json!({"ver": 0, "pseudo": null}), &lea, &mut pins).pseudo, "");
    }

    /// Avec un vrai relais local : `AERIA_RELAY_TEST=127.0.0.1:8480 cargo test vrai_relais -- --ignored`.
    /// Crée deux comptes fictifs ; jamais contre le relais public.
    #[test]
    #[ignore]
    fn echange_par_un_vrai_relais() {
        use std::io::{Read, Write};
        let addr = std::env::var("AERIA_RELAY_TEST").expect("AERIA_RELAY_TEST");
        assert!(addr.starts_with("127.0.0.1:"), "relais local seulement");
        let ask = |method: &str, path: &str, token: &str, body: Value| -> Value {
            let body = if body.is_null() { String::new() } else { body.to_string() };
            let mut c = std::net::TcpStream::connect(&addr).unwrap();
            let n = body.len();
            write!(c, "{method} {path} HTTP/1.1\r\nHost: x\r\nAuthorization: Bearer {token}\r\nContent-Length: {n}\r\n\r\n{body}").unwrap();
            let mut out = String::new();
            c.read_to_string(&mut out).unwrap();
            let v: Value = serde_json::from_str(out.split("\r\n\r\n").nth(1).unwrap()).unwrap();
            assert!(v.get("error").is_none(), "{method} {path} : {v}");
            v
        };
        let run = hex(&sync::random::<4>());
        let person = |name: &str| {
            let (email, name) = (format!("{name}.{run}@exemple.fr"), format!("{name}_{run}"));
            let (auth, key) = crate::relay::derive(&email, "mot de passe fictif");
            let tok = ask("POST", "/v1/accounts", "", json!({"email": email, "auth": auth}))["token"].as_str().unwrap().to_string();
            let keys = Keys::of(&key);
            ask("PUT", "/v1/profile", &tok, json!({"pseudo": name, "key": keys.public()}));
            (name, tok, keys)
        };
        let ((_, ta, ka), (bob, tb, kb)) = (person("lea"), person("bob"));
        let news = |t: &str| ask("GET", "/v1/changes?since=0&wait=5&mail=0", t, Value::Null)["social"].clone();
        ask("POST", "/v1/friends", &ta, json!({"pseudo": bob}));
        let lea = news(&tb)["requests"][0].clone();
        ask("POST", &format!("/v1/friends/{}/accept", lea["uid"].as_str().unwrap()), &tb, Value::Null);
        let him = news(&ta)["friends"][0].clone();
        let blob = ka.seal(&read_key(him["key"].as_str().unwrap()).unwrap(), "toc toc, c'est Léa".as_bytes()).unwrap();
        ask("POST", &format!("/v1/mail/{}", him["uid"].as_str().unwrap()), &ta, json!({"blob": blob}));
        let got = news(&tb)["mail"][0].clone();
        assert_eq!(got["from"], lea["uid"]);
        let text = kb.open(&read_key(lea["key"].as_str().unwrap()).unwrap(), got["blob"].as_str().unwrap()).unwrap();
        assert_eq!(text, "toc toc, c'est Léa".as_bytes());
        ask("DELETE", &format!("/v1/mail/{}", got["id"].as_str().unwrap()), &tb, Value::Null);
        assert_eq!(news(&tb)["mail"], json!([]));
    }
}
