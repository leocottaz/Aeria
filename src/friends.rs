//! « Toc toc » : clés et messages entre amis. Chaque compte a une paire de clés X25519 ; deux amis en tirent une
//! clé commune que le relais ne peut pas calculer. Il ne voit donc que des messages illisibles (voir `server/`).
#![allow(dead_code)] // branché sur le dock à l'étape suivante

use crate::{sha256, sync};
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

/// Clés d'un compte. Tirées de la clé de l'espace : tous ses appareils ont les mêmes, sans rien échanger.
/// Changer ce calcul couperait chacun de ses amis.
pub struct Keys {
    secret: StaticSecret,
    public: [u8; 32],
}

impl Keys {
    pub fn of(space_key: &[u8; 32]) -> Keys {
        let secret = StaticSecret::from(sha256::pbkdf2(space_key, b"aeria-amis-secret", 1));
        let public = PublicKey::from(&secret).to_bytes();
        Keys { secret, public }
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
        sync::open(&self.shared(friend)?, &format!("{}>{}", hex(friend), self.public()), blob)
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

    /// Avec un vrai relais local : `AERIA_RELAY_TEST=127.0.0.1:8480 cargo test vrai_relais -- --ignored`.
    /// Crée deux comptes fictifs ; jamais contre le relais public.
    #[test]
    #[ignore]
    fn echange_par_un_vrai_relais() {
        use serde_json::{json, Value};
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
