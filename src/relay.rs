//! Client du serveur relais de synchro (`server/`). Deux fils de fond : l'un envoie les changements faits ici dès
//! qu'il y en a, l'autre attend ceux des autres appareils (requête longue). Tout ce qui sort est chiffré
//! (voir `sync`) ; le serveur ne voit que des blocs illisibles. Les nouvelles reviennent par `News::Sync`.

use crate::feed::{Feed, News};
use crate::friends::Keys;
use crate::http::{self, End};
use crate::stop::Stop;
use crate::sync::{self, Change};
use serde_json::{json, Map, Value};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::time::Duration;

/// Serveur par défaut.
pub const HOST: &str = "aeria.leocottaz.fr";
/// Taille d'un envoi au plus (avant chiffrement).
const MAX_SEND: usize = 1 << 20;
/// Élément le plus gros que le serveur accepte (8 Mio une fois chiffré et mis en base64).
const MAX_ITEM: usize = 5 << 20;
/// Attente d'une requête longue (s) : assez pour ne pas rouvrir une connexion chiffrée à tout bout de champ.
const WAIT: u32 = 120;
/// Journal du serveur à partir duquel on le résume.
const LONG_LOG: u64 = 8 << 20;
/// Fichier envoyé au téléphone : taille au plus, et taille d'un morceau (avant chiffrement ; 64 morceaux au plus
/// côté serveur).
pub const MAX_FILE: u64 = 100_000_000;
const PART: usize = 2 << 20;
/// Le serveur efface au bout de 7 jours un fichier que personne n'est venu chercher (ms).
pub const KEEP_FILES: i64 = 7 * 86_400_000;
/// Tours de PBKDF2 sur le mot de passe. Changer ce nombre (ou les préfixes de `derive`) rend les comptes
/// existants inaccessibles ; Android fait le même calcul (`AeriaSync.kt`).
const ROUNDS: u32 = 200_000;

/// Du mot de passe : la preuve de connexion (seule envoyée au serveur) et la clé de chiffrement (gardée ici).
/// Le serveur ne voit jamais le mot de passe et ne peut donc pas en tirer la clé.
pub fn derive(email: &str, password: &str) -> (String, [u8; 32]) {
    let e = email.trim().to_lowercase();
    let pbkdf2 = |what: &str| crate::sha256::pbkdf2(password.as_bytes(), format!("aeria-sync-{what}:{e}").as_bytes(), ROUNDS);
    let auth = pbkdf2("auth").iter().map(|b| format!("{b:02x}")).collect();
    (auth, pbkdf2("key"))
}

/// Nom de cet appareil, pour la liste des appareils du compte.
pub fn device_name() -> String {
    let n = std::env::var("COMPUTERNAME").or_else(|_| std::env::var("HOSTNAME")).unwrap_or_default();
    let n = n.trim();
    if n.is_empty() { "pc".into() } else { n.chars().take(40).collect() }
}

/// Accès à un espace de synchro. Gardé chiffré comme une clé API (`keys::SYNC`).
#[derive(Clone, Debug, PartialEq)]
pub struct Account {
    pub host: String,
    pub space: String,
    /// jeton de cet appareil
    pub token: String,
    /// clé de chiffrement de l'espace, qui ne quitte jamais les appareils
    pub key: [u8; 32],
    /// nom de cet appareil dans les envois
    pub dev: String,
    /// adresse du compte (vide si jumelé par QR code)
    pub email: String,
    /// départ des clés d'amis, tiré au hasard (`None` : pas encore, c'est la clé de l'espace qui sert)
    pub friends: Option<[u8; 32]>,
    /// départ d'avant celui-là
    pub past: Option<[u8; 32]>,
}

/// Ce que l'état des amis demande de faire des clés (`Account::renew`).
#[derive(Debug, PartialEq)]
pub enum Renew {
    Keep,
    /// clés choisies ici ou reçues d'un autre PC du compte : à enregistrer
    Save(Account),
    /// à enregistrer, puis à publier à la place de l'ancienne
    Publish(Account),
}

impl Account {
    fn json(&self) -> Value {
        json!({"host": self.host, "space": self.space, "token": self.token, "key": sync::b64(&self.key), "dev": self.dev, "email": self.email,
            "friends": self.friends.map(|k| sync::b64(&k)), "past": self.past.map(|k| sync::b64(&k))})
    }
    fn read(v: &Value) -> Option<Account> {
        let s = |k: &str| v.get(k).and_then(Value::as_str).filter(|s| !s.is_empty()).map(String::from);
        Some(Account {
            host: s("host")?,
            space: s("space")?,
            token: s("token")?,
            key: sync::unb64(&s("key")?)?.try_into().ok()?,
            dev: s("dev").unwrap_or_else(|| "pc".into()),
            email: s("email").unwrap_or_default(),
            friends: s("friends").and_then(|k| sync::unb64(&k)?.try_into().ok()),
            past: s("past").and_then(|k| sync::unb64(&k)?.try_into().ok()),
        })
    }
    /// Clés d'amis. Elles survivent à un changement de mot de passe, sinon chaque ami verrait un inconnu.
    pub fn keys(&self) -> Keys {
        Keys::of(&self.friends.unwrap_or(self.key)).with_past(self.past)
    }
    /// Celles tirées du mot de passe, d'avant la 2.6.2.
    pub fn first_keys(&self) -> Keys {
        Keys::of(&self.past.unwrap_or(self.key))
    }

    /// Départ des clés d'amis, chiffré pour les autres PC du compte.
    pub fn seal(&self) -> Option<String> {
        let plain = [&self.friends?[..], self.past.as_ref().map_or(&[], |p| &p[..])].concat();
        Some(sync::seal(&self.key, &circle_aad(&self.space), &plain))
    }
    fn unseal(&mut self, blob: &str) -> bool {
        let plain = sync::open(&self.key, &circle_aad(&self.space), blob).unwrap_or_default();
        let (start, past) = plain.split_at(plain.len().min(32));
        let Ok(start) = start.try_into() else { return false };
        (self.friends, self.past) = (Some(start), past.try_into().ok());
        true
    }

    /// `v` : état des amis donné par le relais. Une clé tirée du mot de passe laisse essayer des mots de passe à qui la
    /// reçoit : elle est remplacée par une clé au hasard, la même sur tous les PC du compte.
    pub fn renew(mut self, v: &Value) -> Renew {
        // Relais d'avant : il ne saurait pas la garder.
        let Some(seal) = v["seal"].as_str() else { return Renew::Keep };
        let Some(published) = v["key"].as_str() else {
            if self.friends.is_some() {
                return Renew::Keep;
            }
            self.friends = Some(sync::random());
            return Renew::Save(self);
        };
        if self.friends.is_some() && self.keys().public() == published {
            return if seal.is_empty() { Renew::Publish(self) } else { Renew::Keep };
        }
        if self.first_keys().public() == published {
            self.past = Some(self.past.unwrap_or(self.key));
            self.friends = Some(self.friends.unwrap_or_else(sync::random));
            return Renew::Publish(self);
        }
        if self.unseal(seal) && self.keys().public() == published { Renew::Save(self) } else { Renew::Keep }
    }
    pub fn load(keys: &Path) -> Option<Account> {
        let mut text = crate::keys::get(keys, crate::keys::SYNC)?;
        let a = serde_json::from_str(&text).ok().as_ref().and_then(Account::read);
        crate::keys::wipe(unsafe { text.as_bytes_mut() });
        a
    }
    pub fn save(&self, keys: &Path) -> bool {
        crate::keys::save(keys, crate::keys::SYNC, &self.json().to_string())
    }
    pub fn forget(keys: &Path) {
        crate::keys::remove(keys, crate::keys::SYNC);
    }

    /// Lien de jumelage d'un autre appareil, à montrer en QR code : il contient son jeton et la clé de l'espace.
    pub fn link(&self, token: &str) -> String {
        let v = json!({"h": self.host, "s": self.space, "t": token, "k": sync::b64(&self.key)}).to_string();
        let b = sync::b64(v.as_bytes()).replace('+', "-").replace('/', "_");
        format!("aeria://pair#{}", b.trim_end_matches('='))
    }
}

/// Un appareil du compte, tel que le serveur le connaît.
#[derive(Clone, Debug, PartialEq)]
pub struct Device {
    pub id: String,
    pub name: String,
    /// date d'ajout (ms)
    pub created: i64,
    /// cet appareil-ci
    pub me: bool,
}

/// Réponse de `GET /v1/devices` ; `None` si elle est illisible. Cet appareil vient en premier.
fn devices_in(v: &Value) -> Option<Vec<Device>> {
    let read = |d: &Value| {
        // L'identifiant repart dans une adresse : rien d'autre que des lettres et des chiffres.
        let id = d["id"].as_str().filter(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric()))?;
        let name = d["name"].as_str().unwrap_or("").trim();
        Some(Device {
            id: id.into(),
            name: if name.is_empty() { "Sans nom".into() } else { name.into() },
            created: d["created"].as_i64().unwrap_or(0),
            me: d["self"].as_bool().unwrap_or(false),
        })
    };
    let mut l: Vec<Device> = v["devices"].as_array()?.iter().filter_map(read).collect();
    l.sort_by_key(|d| !d.me);
    Some(l)
}

/// Nouvelles des fils de synchro.
#[derive(Debug)]
pub enum Event {
    /// le serveur a reçu ces changements
    Sent(Vec<Change>),
    /// changements des appareils (les siens compris), et numéro du dernier
    Got(Vec<Change>, u64),
    /// serveur joignable ou non
    Online(bool),
    /// serveur joignable, mais il refuse ces changements : pourquoi ; `None` quand c'est réglé
    Stuck(Option<String>),
    /// mot de passe changé
    Rekeyed(Result<Account, String>),
    /// jeton refusé : appareil retiré de l'espace
    Refused,
    /// compte créé (`true`) ou rejoint
    Joined(Result<Account, String>, bool),
    /// lien de jumelage d'un nouvel appareil
    Invite(Result<String, String>),
    /// appareils du compte
    Devices(Result<Vec<Device>, String>),
    /// appareil retiré (son identifiant)
    Removed(Result<String, String>),
    /// fichier en route vers le téléphone : son nom, et où en est l'envoi (0-100)
    Sending(String, u8),
    /// fichier déposé sur le serveur (à annoncer au téléphone), ou pourquoi il ne l'est pas
    FileSent(Result<Map<String, Value>, String>),
    /// fichier du téléphone (son identifiant) : où il est rangé, ou pourquoi il est perdu
    FileGot(String, Result<PathBuf, String>),
    /// ce fichier du téléphone n'a pas pu être pris pour l'instant ; il reste sur le serveur
    FileLater(String),
    /// amis, demandes et messages en attente, tels que le relais les donne (voir `friends::Circle`)
    Circle(Value),
    /// où en est un fichier échangé avec un ami (son identifiant)
    Pass(String, crate::pass::News),
    /// réponse à une demande de `social`
    Social(Want, Result<Value, String>),
}

/// Ce que l'interface attend d'une demande au relais sur les amis.
#[derive(Clone, PartialEq, Debug)]
pub enum Want {
    /// pseudo choisi
    Name,
    /// nouvelle clé publiée
    Keys,
    /// demande d'ami ; début de clé attendu, si un code complet a été donné
    Ask(Option<String>),
    /// toc toc envoyé à cet ami (`uid`)
    Knock(String),
    /// fichiers proposés (identifiant de l'envoi)
    Offer(String),
    /// message de la file d'attente (son numéro)
    Out(u64),
    /// message effacé : un échec est sans gravité, il sera repris
    Quiet,
    Other,
}

enum Fail {
    /// refus du serveur (jeton ou mot de passe), avec son message
    Refused(String),
    Net(String),
}

/// Requête JSON au serveur.
fn call(host: &str, token: &str, method: &str, path: &str, body: &Value) -> Result<Value, Fail> {
    let body = if body.is_null() { String::new() } else { body.to_string() };
    call_raw(host, token, method, path, "application/json", body.as_bytes())
}

fn call_raw(host: &str, token: &str, method: &str, path: &str, kind: &str, body: &[u8]) -> Result<Value, Fail> {
    let headers = format!("Authorization: Bearer {token}\r\nContent-Type: {kind}\r\n");
    if crate::store::trial() && host.starts_with("127.0.0.1:") {
        return call_local(host, method, path, &headers, body);
    }
    let mut text = String::new();
    match http::stream(host, method, path, &headers, body, &Stop::default(), |l| text += &l) {
        End::Done => serde_json::from_str(&text).map_err(|_| Fail::Net("réponse illisible".into())),
        End::Status(s, b) => {
            let v: Value = serde_json::from_str(&b).unwrap_or_default();
            let msg = v["error"].as_str().map_or_else(|| format!("erreur {s}"), String::from);
            Err(if matches!(s, 401 | 403) { Fail::Refused(msg) } else { Fail::Net(msg) })
        }
        End::Network(c) => Err(Fail::Net(format!("serveur injoignable (code {c})"))),
        End::Cancelled => Err(Fail::Net("annulé".into())),
    }
}

/// Relais lancé sur cet ordinateur, sans HTTPS : dock d'essai (`AERIA_DATA`) seulement.
fn call_local(host: &str, method: &str, path: &str, headers: &str, body: &[u8]) -> Result<Value, Fail> {
    let (status, out) = raw_local(host, method, path, headers, body).map_err(|e| Fail::Net(e.to_string()))?;
    let v: Value = serde_json::from_slice(&out).map_err(|_| Fail::Net("réponse illisible".into()))?;
    match (status, v["error"].as_str()) {
        (200, _) => Ok(v),
        (401 | 403, e) => Err(Fail::Refused(e.unwrap_or("refusé").into())),
        (_, e) => Err(Fail::Net(e.unwrap_or("erreur").into())),
    }
}

/// Requêtes d'octets d'un même transfert, avec l'accès de ce compte : la connexion reste ouverte de l'une à l'autre.
pub struct Wire {
    a: Account,
    link: Option<http::Link>,
}

impl Wire {
    pub fn new(a: Account) -> Wire {
        Wire { a, link: None }
    }
    /// Code et contenu de la réponse ; erreur si le serveur est injoignable (la prochaine requête se reconnecte).
    pub fn ask(&mut self, method: &str, path: &str, body: &[u8]) -> Result<(u16, Vec<u8>), String> {
        let headers = format!("Authorization: Bearer {}\r\nContent-Type: application/octet-stream\r\n", self.a.token);
        if crate::store::trial() && self.a.host.starts_with("127.0.0.1:") {
            return raw_local(&self.a.host, method, path, &headers, body).map_err(|e| e.to_string());
        }
        let mut link = match self.link.take() {
            Some(l) => l,
            None => http::Link::open(&self.a.host)?,
        };
        let (status, got) = link.ask(method, path, &headers, body)?;
        self.link = Some(link);
        Ok((status as u16, got))
    }
}

fn raw_local(host: &str, method: &str, path: &str, headers: &str, body: &[u8]) -> std::io::Result<(u16, Vec<u8>)> {
    use std::io::Write;
    let mut c = std::net::TcpStream::connect(host)?;
    c.write_all(format!("{method} {path} HTTP/1.1\r\nHost: {host}\r\n{headers}Content-Length: {}\r\n\r\n", body.len()).as_bytes())?;
    c.write_all(body)?;
    let mut out = Vec::new();
    c.read_to_end(&mut out)?;
    let cut = || std::io::Error::other("réponse coupée");
    let end = out.windows(4).position(|w| w == b"\r\n\r\n").ok_or_else(cut)?;
    let head = String::from_utf8_lossy(&out[..end]).to_lowercase();
    let len = head.lines().find_map(|l| l.strip_prefix("content-length:")?.trim().parse::<usize>().ok());
    let status = head.split(' ').nth(1).and_then(|s| s.parse().ok()).ok_or_else(cut)?;
    let body = out.split_off(end + 4);
    if len != Some(body.len()) { Err(cut()) } else { Ok((status, body)) }
}

/// Demande au relais sur le profil ou les amis. Fil de fond ; l'état qui en résulte arrive à part (`Event::Circle`).
pub fn social(feed: &Feed, a: Account, method: &'static str, path: String, body: Value, want: Want) {
    let feed = feed.clone();
    std::thread::spawn(move || {
        let r = call(&a.host, &a.token, method, &path, &body).map_err(|e| match e {
            // Un relais d'avant cette fonction ne connaît pas l'adresse.
            Fail::Net(e) if e == "inconnu" => "le serveur ne gère pas encore les amis".into(),
            Fail::Refused(e) | Fail::Net(e) => e,
        });
        feed.send(News::Sync(Event::Social(want, r)));
    });
}

/// Crée un compte (`new`) ou s'y connecte, avec l'adresse e-mail et le mot de passe. Fil de fond.
pub fn join(feed: &Feed, host: String, email: String, mut password: String, new: bool) {
    let feed = feed.clone();
    std::thread::spawn(move || {
        let (auth, key) = derive(&email, &password);
        crate::keys::wipe(unsafe { password.as_bytes_mut() });
        let email = email.trim().to_lowercase();
        let dev = device_name();
        let path = if new { "/v1/accounts" } else { "/v1/login" };
        let r = match call(&host, "", "POST", path, &json!({"email": email, "auth": auth, "name": dev})) {
            Ok(v) => match (v["space"].as_str(), v["token"].as_str()) {
                (Some(space), Some(token)) => {
                    let mut a = Account { host, space: space.into(), token: token.into(), key, dev, email, friends: None, past: None };
                    if v["friends"].as_str().is_none_or(|f| a.unseal(f)) { Ok(a) } else { Err("réponse illisible".into()) }
                }
                _ => Err("réponse illisible".into()),
            },
            Err(Fail::Refused(e) | Fail::Net(e)) => Err(e),
        };
        feed.send(News::Sync(Event::Joined(r, new)));
    });
}

fn circle_aad(space: &str) -> String {
    format!("{space}:amis")
}

type Ask<'a> = &'a dyn Fn(&str, &str, &Value) -> Result<Value, Fail>;

/// Tout le journal du serveur, réduit au dernier état de chaque élément, et le numéro du dernier bloc.
fn whole(a: &Account, ask: Ask) -> Result<(sync::Whole, u64), Fail> {
    let (mut all, mut seen) = (sync::Whole::new(), 0);
    loop {
        let v = ask("GET", &format!("/v1/changes?since={seen}"), &Value::Null)?;
        let items = v["items"].as_array().filter(|l| !l.is_empty());
        let (Some(items), Some(last)) = (items, v["last"].as_u64()) else { return Ok((all, seen)) };
        for it in items {
            let read = sync::open(&a.key, &a.space, it["blob"].as_str().unwrap_or("")).is_some_and(|p| sync::merge(&mut all, &p));
            if !read {
                return Err(Fail::Net("un ancien envoi est illisible".into()));
            }
        }
        if last <= seen {
            return Err(Fail::Net("réponse illisible".into()));
        }
        seen = last;
    }
}

/// Résume le journal du serveur : le dernier état de tout est renvoyé, puis ce qui précédait est effacé. Un autre
/// appareil en retard retrouve tout dans le résumé ; ce qui arrive pendant ce temps reste. Renvoie la taille gardée.
fn squash(a: &Account, log: u64, ask: Ask) -> Result<u64, Fail> {
    let (all, upto) = whole(a, ask)?;
    let parts = sync::repack(&a.dev, &all, MAX_SEND);
    let size = parts.iter().map(|p| p.len() as u64 * 4 / 3).sum::<u64>();
    // Presque rien à gagner : le journal est déjà fait de choses utiles.
    if parts.is_empty() || size > log / 5 * 3 {
        return Ok(log);
    }
    for p in &parts {
        ask("POST", "/v1/changes", &json!({"blob": sync::seal(&a.key, &a.space, p)}))?;
    }
    ask("DELETE", &format!("/v1/changes?upto={upto}"), &Value::Null)?;
    Ok(size)
}

/// Nouveau mot de passe, donc nouvelle clé : tout est repris du serveur, rechiffré et remis d'un coup. Les autres
/// appareils sont déconnectés. La synchro doit être arrêtée ici pendant ce temps. Fil de fond.
pub fn rekey(feed: &Feed, a: Account, mut old: String, mut new: String) {
    let feed = feed.clone();
    std::thread::spawn(move || {
        let (was, now) = (derive(&a.email, &old), derive(&a.email, &new));
        unsafe {
            crate::keys::wipe(old.as_bytes_mut());
            crate::keys::wipe(new.as_bytes_mut());
        }
        let r = change_key(&a, &was, &now, &|m, p, b| call(&a.host, &a.token, m, p, b));
        feed.send(News::Sync(Event::Rekeyed(r)));
    });
}

fn change_key(a: &Account, was: &(String, [u8; 32]), now: &(String, [u8; 32]), ask: Ask) -> Result<Account, String> {
    if was.1 != a.key {
        return Err("Mot de passe actuel incorrect".into());
    }
    let say = |e| match e {
        Fail::Refused(_) => "Ce PC n'a plus accès au compte".to_string(),
        Fail::Net(e) if e == "inconnu" => "Le serveur ne sait pas encore changer un mot de passe".into(),
        Fail::Net(e) => format!("Mot de passe non changé : {e}"),
    };
    // Sinon, la clé donnée aux amis serait perdue avec l'ancien mot de passe.
    if a.friends.is_none() {
        return Err("Synchro pas encore prête : réessaie dans un instant".into());
    }
    let mut tries = 0;
    loop {
        let (all, upto) = whole(a, ask).map_err(say)?;
        let blobs: Vec<String> = sync::repack(&a.dev, &all, MAX_SEND).iter().map(|p| sync::seal(&now.1, &a.space, p)).collect();
        if blobs.iter().map(String::len).sum::<usize>() > 7 << 20 {
            return Err("Trop de données pour changer le mot de passe : supprime de grosses notes d'abord".into());
        }
        let mut b = Account { key: now.1, ..a.clone() };
        let friends = b.seal();
        match ask("POST", "/v1/rekey", &json!({"auth": was.0, "new": now.0, "upto": upto, "blobs": blobs, "friends": friends})) {
            Ok(v) => {
                let token = v["token"].as_str().ok_or("Réponse illisible : reconnecte-toi avec le nouveau mot de passe")?;
                b.token = token.into();
                return Ok(b);
            }
            // Un autre appareil vient d'écrire : on reprend avec ses changements.
            Err(Fail::Net(e)) if e.starts_with("des changements") && tries < 4 => tries += 1,
            // La demande est peut-être passée quand même : ne pas dire que rien n'a changé.
            Err(Fail::Net(e)) if e.starts_with("serveur injoignable") || e == "réponse illisible" => {
                return Err("Connexion coupée : si ce PC est déconnecté, reconnecte-toi avec le nouveau mot de passe".into());
            }
            Err(e) => return Err(say(e)),
        }
    }
}

/// Demande un jeton pour un nouvel appareil et renvoie son lien de jumelage. Fil de fond.
pub fn invite(feed: &Feed, a: Account, name: &str) {
    let (feed, name) = (feed.clone(), name.to_string());
    std::thread::spawn(move || {
        let r = match call(&a.host, &a.token, "POST", "/v1/devices", &json!({"name": name})) {
            Ok(v) => v["token"].as_str().map(|t| a.link(t)).ok_or_else(|| "réponse illisible".into()),
            Err(Fail::Refused(_)) => Err("cet appareil n'a plus accès au compte".into()),
            Err(Fail::Net(e)) => Err(e),
        };
        feed.send(News::Sync(Event::Invite(r)));
    });
}

/// Demande la liste des appareils du compte, après avoir retiré `remove` s'il est donné. Fil de fond.
pub fn devices(feed: &Feed, a: Account, remove: Option<String>) {
    let feed = feed.clone();
    std::thread::spawn(move || {
        let ask = |method: &str, path: &str| call(&a.host, &a.token, method, path, &Value::Null);
        if let Some(id) = remove {
            let r = match ask("DELETE", &format!("/v1/devices/{id}")) {
                Ok(_) => Ok(id),
                Err(Fail::Refused(_)) => return feed.send(News::Sync(Event::Refused)),
                Err(Fail::Net(e)) => Err(e),
            };
            feed.send(News::Sync(Event::Removed(r)));
        }
        feed.send(News::Sync(match ask("GET", "/v1/devices") {
            Ok(v) => Event::Devices(devices_in(&v).ok_or_else(|| "réponse illisible".into())),
            Err(Fail::Refused(_)) => Event::Refused,
            Err(Fail::Net(e)) => Event::Devices(Err(e)),
        }));
    });
}

/// Retire cet appareil-ci du compte (synchro désactivée) : son jeton ne vaut plus rien, il faudra se reconnecter.
/// Fil de fond ; sans réseau, quelques essais, puis l'appareil reste à retirer depuis un autre.
pub fn leave(a: Account) {
    std::thread::spawn(move || {
        let ask = |method: &str, path: &str| call(&a.host, &a.token, method, path, &Value::Null);
        let quit = || {
            let list = devices_in(&ask("GET", "/v1/devices")?).unwrap_or_default();
            match list.iter().find(|d| d.me) {
                Some(d) => ask("DELETE", &format!("/v1/devices/{}", d.id)).map(|_| ()),
                None => Err(Fail::Net("réponse illisible".into())),
            }
        };
        for pause in [5, 30, 120, 0] {
            match quit() {
                // Jeton refusé : déjà retiré.
                Ok(()) | Err(Fail::Refused(_)) => return,
                Err(Fail::Net(e)) => eprintln!("Synchro : appareil non retiré du compte : {e}"),
            }
            std::thread::sleep(Duration::from_secs(pause));
        }
    });
}

/// Dépose des fichiers sur le serveur pour le téléphone, l'un après l'autre, chiffrés par morceaux. Fil de fond.
pub fn send_files(feed: &Feed, a: Account, paths: Vec<PathBuf>) {
    let feed = feed.clone();
    std::thread::spawn(move || {
        for p in paths {
            let r = send_file(&a, &p, &mut |name, pct| feed.send(News::Sync(Event::Sending(name.into(), pct))), &mut |path, body| {
                let (method, kind) = if body.is_empty() { ("DELETE", "application/json") } else { ("POST", "application/octet-stream") };
                call_raw(&a.host, &a.token, method, path, kind, body).map(|_| ())
            });
            feed.send(News::Sync(Event::FileSent(r)));
        }
    });
}

/// Donnée associée d'un morceau : il ne se déchiffre qu'à sa place, dans son fichier (même calcul sur Android).
fn part_aad(space: &str, id: &str, n: usize) -> String {
    format!("{space}:{id}:{n}")
}

/// `put` envoie un morceau à cette adresse ; sans contenu, il efface le fichier. Renvoie l'annonce pour le téléphone.
fn send_file(
    a: &Account, path: &Path, step: &mut dyn FnMut(&str, u8), put: &mut dyn FnMut(&str, &[u8]) -> Result<(), Fail>,
) -> Result<Map<String, Value>, String> {
    let name = crate::shelf::names(&path.to_string_lossy()).0;
    let unreadable = |_| format!("{name} : fichier illisible");
    let meta = std::fs::metadata(path).map_err(unreadable)?;
    if meta.is_dir() {
        return Err(format!("{name} : un dossier ne s'envoie pas, compresse-le d'abord"));
    }
    if meta.len() > MAX_FILE {
        return Err(format!("{name} : trop gros ({} au plus)", crate::shelf::size(MAX_FILE as i64)));
    }
    step(&name, 0);
    let mut file = std::fs::File::open(path).map_err(unreadable)?;
    let id: String = sync::random::<16>().iter().map(|b| format!("{b:02x}")).collect();
    let (mut n, mut size) = (0, 0u64);
    let mut run = || -> Result<(), String> {
        loop {
            let mut part = Vec::new();
            file.by_ref().take(PART as u64).read_to_end(&mut part).map_err(unreadable)?;
            // Un fichier vide a quand même un morceau.
            if part.is_empty() && n > 0 {
                return Ok(());
            }
            size += part.len() as u64;
            if size > MAX_FILE {
                return Err(format!("{name} : le fichier grossit pendant l'envoi"));
            }
            let blob = sync::seal_raw(&a.key, &part_aad(&a.space, &id, n), &part);
            let mut pauses = [2, 10].into_iter();
            loop {
                match put(&format!("/v1/files/{id}/{n}"), &blob) {
                    Ok(()) => break,
                    Err(Fail::Refused(_)) => return Err("Ce PC n'a plus accès au compte".into()),
                    // Un relais d'avant cette fonction ne connaît pas l'adresse.
                    Err(Fail::Net(e)) if e == "inconnu" => return Err("Le serveur ne prend pas encore les fichiers".into()),
                    Err(Fail::Net(e)) => match pauses.next() {
                        Some(s) if !cfg!(test) => std::thread::sleep(Duration::from_secs(s)),
                        Some(_) => {}
                        None => return Err(format!("{name} non envoyé : {e}")),
                    },
                }
            }
            n += 1;
            step(&name, (size * 100 / meta.len().max(1)).min(100) as u8);
            if part.len() < PART {
                return Ok(());
            }
        }
    };
    if let Err(e) = run() {
        let _ = put(&format!("/v1/files/{id}"), &[]);
        return Err(e);
    }
    let v = json!({"id": id, "name": name, "size": size, "parts": n, "created": crate::clock::now_ms(), "from": a.dev});
    Ok(v.as_object().cloned().unwrap_or_default())
}

/// Récupère les fichiers partagés sur le téléphone (annonces de la liste `pcFiles`) et les range dans `dir`. Fil de fond.
pub fn get_files(feed: &Feed, a: Account, dir: PathBuf, items: Vec<Map<String, Value>>) {
    let feed = feed.clone();
    std::thread::spawn(move || {
        for f in items {
            let id = f.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
            let mut pauses = [5, 30, 120].into_iter();
            let e = loop {
                let get = &mut |path: &str| {
                    let r = http::get(&a.host, path, &format!("Authorization: Bearer {}", a.token), 120_000).map_err(|e| Get::Later(e.to_string()))?;
                    match r.status {
                        200 => Ok(r.body),
                        404 => Err(Get::Lost("il n'est plus sur le serveur".into())),
                        s => Err(Get::Later(format!("erreur {s}"))),
                    }
                };
                match get_file(&a, &f, &dir, get) {
                    Ok(p) => break Event::FileGot(id.clone(), Ok(p)),
                    Err(Get::Lost(e)) => break Event::FileGot(id.clone(), Err(e)),
                    Err(Get::Later(e)) => {
                        eprintln!("Fichier du téléphone en attente : {e}");
                        match pauses.next() {
                            Some(s) => std::thread::sleep(Duration::from_secs(s)),
                            None => break Event::FileLater(id.clone()),
                        }
                    }
                }
            };
            let done = matches!(e, Event::FileGot(..));
            feed.send(News::Sync(e));
            if done && valid_file_id(&id) {
                let _ = call(&a.host, &a.token, "DELETE", &format!("/v1/files/{id}"), &Value::Null);
            }
        }
    });
}

/// Pourquoi un fichier n'est pas là : perdu pour de bon, ou à redemander plus tard.
#[derive(Debug)]
enum Get {
    Lost(String),
    Later(String),
}

/// Il repart dans une adresse : de l'hexadécimal seulement.
fn valid_file_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Caractères invisibles qui changent le sens de lecture : « facture\u{202E}fdp.exe » se lirait « factureexe.pdf ».
fn hidden(c: char) -> bool {
    matches!(c, '\u{61C}' | '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2069}' | '\u{FEFF}')
}

/// Nom utilisable sous Windows comme sous Linux, sans chemin.
pub fn safe_name(name: &str) -> String {
    let last = name.rsplit(['/', '\\']).next().unwrap_or("");
    let n: String = last.chars().map(|c| if c.is_control() || hidden(c) || "<>:\"|?*".contains(c) { '_' } else { c }).collect();
    let n = n.trim().trim_end_matches(['.', ' ']);
    // 255 octets au plus sous Linux : on garde la fin, donc l'extension.
    let mut from = n.len().saturating_sub(180);
    while !n.is_char_boundary(from) {
        from += 1;
    }
    let n = &n[from..];
    let stem = n.split('.').next().unwrap_or("").trim().to_uppercase();
    let port = |p: &str| stem.strip_prefix(p).is_some_and(|d| d.chars().count() == 1 && d.chars().all(|c| "123456789¹²³".contains(c)));
    match n {
        "" => "fichier".into(),
        _ if ["CON", "PRN", "AUX", "NUL"].contains(&stem.as_str()) || port("COM") || port("LPT") => format!("_{n}"),
        _ => n.into(),
    }
}

/// Crée un fichier de ce nom, ou « nom (2).ext »… s'il est pris : rien n'est jamais remplacé.
pub fn create_new(dir: &Path, name: &str) -> std::io::Result<(PathBuf, std::fs::File)> {
    let (stem, ext) = match name.rfind('.') {
        Some(i) if i > 0 => name.split_at(i),
        _ => (name, ""),
    };
    let mut n = 1;
    loop {
        let p = dir.join(if n == 1 { name.to_string() } else { format!("{stem} ({n}){ext}") });
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&p) {
            Ok(f) => return Ok((p, f)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && n < 1000 => n += 1,
            Err(e) => return Err(e),
        }
    }
}

/// `get` rend le contenu d'une adresse du serveur. Le fichier n'apparaît sous son nom que complet.
fn get_file(a: &Account, f: &Map<String, Value>, dir: &Path, get: &mut dyn FnMut(&str) -> Result<Vec<u8>, Get>) -> Result<PathBuf, Get> {
    use std::io::Write;
    let s = |k: &str| f.get(k).and_then(Value::as_str).unwrap_or_default();
    let n = |k: &str| f.get(k).and_then(Value::as_u64).unwrap_or(0);
    let (id, parts) = (s("id"), n("parts"));
    if !valid_file_id(id) || !(1..=64).contains(&parts) {
        return Err(Get::Lost("annonce illisible".into()));
    }
    let disk = |e: std::io::Error| Get::Later(format!("écriture impossible : {e}"));
    std::fs::create_dir_all(dir).map_err(disk)?;
    let tmp = dir.join(format!("{id}.part"));
    let r = (|| {
        let mut out = std::fs::File::create(&tmp).map_err(disk)?;
        let mut size = 0;
        for i in 0..parts as usize {
            let raw = get(&format!("/v1/files/{id}/{i}"))?;
            let plain = sync::open_raw(&a.key, &part_aad(&a.space, id, i), &raw).ok_or_else(|| Get::Lost("contenu illisible".into()))?;
            size += plain.len() as u64;
            out.write_all(&plain).map_err(disk)?;
        }
        if size != n("size") {
            return Err(Get::Lost("fichier incomplet".into()));
        }
        drop(out);
        // La place est réservée (sans rien remplacer), puis le fichier complet la prend.
        let (path, place) = create_new(dir, &safe_name(s("name"))).map_err(disk)?;
        drop(place);
        std::fs::rename(&tmp, &path).map_err(|e| {
            let _ = std::fs::remove_file(&path);
            disk(e)
        })?;
        crate::pass::mark(&path);
        Ok(path)
    })();
    if r.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    r
}

/// Fils d'envoi et de réception ; s'arrêtent quand on lâche la valeur.
pub struct Relay {
    tx: Sender<Vec<Change>>,
    alive: Arc<AtomicBool>,
}

impl Drop for Relay {
    fn drop(&mut self) {
        self.alive.store(false, Ordering::SeqCst);
    }
}

impl Relay {
    pub fn start(a: Account, seen: u64, feed: Feed) -> Relay {
        let alive = Arc::new(AtomicBool::new(true));
        let (tx, rx) = channel::<Vec<Change>>();

        // Envoi : ce qui arrive est ajouté à la file ; une nouvelle version d'un élément remplace l'ancienne.
        let (a2, feed2, live) = (a.clone(), feed.clone(), alive.clone());
        std::thread::spawn(move || {
            let mut queue: Vec<Change> = Vec::new();
            let add = |q: &mut Vec<Change>, new: Vec<Change>| {
                for c in new {
                    q.retain(|o| !(o.kind == c.kind && o.id == c.id));
                    q.push(c);
                }
            };
            let (mut pause, mut stuck) = (2, false);
            loop {
                // Trop gros pour le serveur : il bloquerait tout ce qui le suit.
                let before = queue.len();
                queue.retain(|c| c.json().to_string().len() <= MAX_ITEM);
                if queue.len() < before {
                    stuck = true;
                    feed2.send(News::Sync(Event::Stuck(Some("un élément trop gros reste sur ce PC".into()))));
                }
                if queue.is_empty() {
                    match rx.recv() {
                        Ok(c) => add(&mut queue, c),
                        Err(_) => return,
                    }
                }
                while let Ok(c) = rx.try_recv() {
                    add(&mut queue, c);
                }
                if !live.load(Ordering::SeqCst) {
                    return;
                }
                let (mut n, mut size) = (0, 0);
                while n < queue.len() && n < sync::BATCH && (n == 0 || size < MAX_SEND) {
                    size += queue[n].json().to_string().len();
                    n += 1;
                }
                let batch: Vec<Change> = queue[..n].to_vec();
                let blob = sync::seal(&a2.key, &a2.space, &sync::pack(&a2.dev, &batch));
                match call(&a2.host, &a2.token, "POST", "/v1/changes", &json!({"blob": blob})) {
                    Ok(_) => {
                        queue.drain(..n);
                        pause = 2;
                        if std::mem::take(&mut stuck) {
                            feed2.send(News::Sync(Event::Stuck(None)));
                        }
                        feed2.send(News::Sync(Event::Sent(batch)));
                    }
                    Err(Fail::Refused(_)) if !live.load(Ordering::SeqCst) => return,
                    Err(Fail::Refused(_)) => return feed2.send(News::Sync(Event::Refused)),
                    Err(Fail::Net(e)) => {
                        stuck = true;
                        feed2.send(News::Sync(Event::Stuck(Some(e))));
                        match rx.recv_timeout(Duration::from_secs(pause)) {
                            Ok(c) => add(&mut queue, c),
                            Err(RecvTimeoutError::Disconnected) => return,
                            Err(RecvTimeoutError::Timeout) => {}
                        }
                        pause = (pause * 2).min(60);
                    }
                }
            }
        });

        // Réception : requête longue ; le serveur répond dès qu'un changement arrive, sinon au bout de `WAIT`.
        let live = alive.clone();
        std::thread::spawn(move || {
            // Version connue des amis et messages. 1 n'est jamais la bonne : le relais répond tout de suite, même à un
            // compte qui n'a pas encore de pseudo.
            let mut mail = 1;
            let (mut seen, mut pause, mut online) = (seen, 2, None);
            // Taille du journal après le dernier résumé ; un seul à la fois, à part : la réception continue.
            let kept = Arc::new(std::sync::Mutex::new(0u64));
            while live.load(Ordering::SeqCst) {
                let path = format!("/v1/changes?since={seen}&wait={WAIT}&mail={mail}");
                match call(&a.host, &a.token, "GET", &path, &Value::Null) {
                    Ok(v) => {
                        pause = 2;
                        if online != Some(true) {
                            online = Some(true);
                            feed.send(News::Sync(Event::Online(true)));
                        }
                        if let Some(ver) = v["social"]["ver"].as_u64() {
                            mail = ver;
                            if live.load(Ordering::SeqCst) {
                                feed.send(News::Sync(Event::Circle(v["social"].clone())));
                            }
                        }
                        let mut got = Vec::new();
                        for it in v["items"].as_array().into_iter().flatten() {
                            match sync::open(&a.key, &a.space, it["blob"].as_str().unwrap_or("")) {
                                Some(p) => got.extend(sync::unpack(&p)),
                                None => eprintln!("Synchro : envoi n° {} illisible (autre clé ?)", it["seq"]),
                            }
                        }
                        let log = v["log"].as_u64().unwrap_or(0);
                        if let Ok(k) = kept.try_lock().map(|k| *k).as_ref() {
                            if log > LONG_LOG.max(k.saturating_mul(2)) {
                                let (a, kept) = (a.clone(), kept.clone());
                                std::thread::spawn(move || {
                                    let Ok(mut k) = kept.try_lock() else { return };
                                    *k = squash(&a, log, &|m, p, b| call(&a.host, &a.token, m, p, b)).unwrap_or_else(|e| {
                                        let (Fail::Net(e) | Fail::Refused(e)) = e;
                                        eprintln!("Synchro : journal non résumé : {e}");
                                        log
                                    });
                                });
                            }
                        }
                        let last = v["last"].as_u64().unwrap_or(seen);
                        if last != seen || !got.is_empty() {
                            seen = last;
                            if live.load(Ordering::SeqCst) {
                                feed.send(News::Sync(Event::Got(got, last)));
                            }
                        }
                    }
                    // Synchro désactivée entre-temps : ce refus est attendu.
                    Err(Fail::Refused(_)) if !live.load(Ordering::SeqCst) => return,
                    Err(Fail::Refused(_)) => return feed.send(News::Sync(Event::Refused)),
                    Err(Fail::Net(e)) => {
                        if online != Some(false) {
                            online = Some(false);
                            eprintln!("Synchro : {e}");
                            feed.send(News::Sync(Event::Online(false)));
                        }
                        std::thread::sleep(Duration::from_secs(pause));
                        pause = (pause * 2).min(60);
                    }
                }
            }
        });
        Relay { tx, alive }
    }

    /// Transmet des changements faits ici au fil d'envoi.
    pub fn send(&self, c: Vec<Change>) {
        if !c.is_empty() {
            let _ = self.tx.send(c);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compte_relu_et_lien() {
        let a = Account { host: "h.fr".into(), space: "s1".into(), token: "t1".into(), key: [7; 32], dev: "pc".into(), email: "a@b.fr".into(), friends: Some([9; 32]), past: Some([8; 32]) };
        assert_eq!(Account::read(&a.json()), Some(a.clone()));
        let link = a.link("t2");
        let b64 = link.strip_prefix("aeria://pair#").unwrap();
        assert!(!b64.contains(['+', '/', '=']));
        let v: Value = serde_json::from_slice(&sync::unb64(b64).unwrap()).unwrap();
        assert_eq!((v["h"].as_str(), v["s"].as_str(), v["t"].as_str()), (Some("h.fr"), Some("s1"), Some("t2")));
        assert_eq!(sync::unb64(v["k"].as_str().unwrap()).unwrap(), vec![7; 32]);
    }

    #[test]
    fn fichier_envoye_par_morceaux() {
        let a = Account { host: "h".into(), space: "s1".into(), token: "t".into(), key: [7; 32], dev: "pc".into(), email: String::new(), friends: None, past: None };
        let dir = std::env::temp_dir().join(format!("aeria-envoi-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("Été.bin");
        let data: Vec<u8> = (0..PART + 5).map(|i| (i % 251) as u8).collect();
        std::fs::write(&path, &data).unwrap();

        // Une coupure passagère ne fait pas perdre le fichier.
        let (mut got, mut fails, mut last) = (Vec::new(), 1, 0);
        let f = send_file(&a, &path, &mut |_, p| last = p, &mut |to, body| {
            if to.ends_with("/1") && fails > 0 {
                fails -= 1;
                return Err(Fail::Net("coupure".into()));
            }
            got.push((to.to_string(), body.to_vec()));
            Ok(())
        });
        let f = f.unwrap();
        let id = f["id"].as_str().unwrap();
        assert_eq!((f["name"].as_str(), f["size"].as_u64(), f["parts"].as_u64(), last), (Some("Été.bin"), Some(data.len() as u64), Some(2), 100));
        let mut back = Vec::new();
        for (n, (to, blob)) in got.iter().enumerate() {
            assert_eq!(*to, format!("/v1/files/{id}/{n}"));
            back.extend(sync::open(&a.key, &part_aad("s1", id, n), &sync::b64(blob)).unwrap());
            assert!(sync::open(&a.key, &part_aad("s1", id, n + 1), &sync::b64(blob)).is_none(), "à sa place seulement");
        }
        assert!(back == data);

        // Panne durable : ce qui était parti est effacé du serveur, rien n'est annoncé.
        let mut deleted = false;
        let r = send_file(&a, &path, &mut |_, _| {}, &mut |_, body| {
            deleted |= body.is_empty();
            Err(Fail::Net("panne".into()))
        });
        assert!(r.unwrap_err().contains("panne") && deleted);

        // Vide : un morceau quand même. Dossier : refusé.
        std::fs::write(&path, "").unwrap();
        assert_eq!(send_file(&a, &path, &mut |_, _| {}, &mut |_, _| Ok(())).unwrap()["parts"], 1);
        assert!(send_file(&a, &dir, &mut |_, _| {}, &mut |_, _| panic!()).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn fichier_recu_du_telephone() {
        let a = Account { host: "h".into(), space: "s1".into(), token: "t".into(), key: [7; 32], dev: "pc".into(), email: String::new(), friends: None, past: None };
        let dir = std::env::temp_dir().join(format!("aeria-recu-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let f = |name: &str, size: u64| json!({"id": "ab12", "name": name, "size": size, "parts": 2}).as_object().cloned().unwrap();
        let mut serve = |path: &str| {
            let n: usize = path.strip_prefix("/v1/files/ab12/").unwrap().parse().unwrap();
            Ok(sync::seal_raw(&[7; 32], &part_aad("s1", "ab12", n), [&b"bon"[..], b"jour"][n]))
        };
        // Le chemin annoncé est ignoré, et un fichier du même nom n'est pas remplacé.
        let one = get_file(&a, &f("../../Été.txt", 7), &dir, &mut serve).unwrap();
        let two = get_file(&a, &f("Été.txt", 7), &dir, &mut serve).unwrap();
        assert_eq!((one, two), (dir.join("Été.txt"), dir.join("Été (2).txt")));
        assert_eq!(std::fs::read(dir.join("Été (2).txt")).unwrap(), b"bonjour");

        // Tronqué, falsifié ou coupé : rien ne reste sur le disque.
        assert!(matches!(get_file(&a, &f("x", 9), &dir, &mut serve), Err(Get::Lost(_))));
        assert!(matches!(get_file(&a, &f("x", 7), &dir, &mut |_| Ok(vec![0; 60])), Err(Get::Lost(_))));
        assert!(matches!(get_file(&a, &f("x", 7), &dir, &mut |_| Err(Get::Later("coupure".into()))), Err(Get::Later(_))));
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2);
        let mut bad = f("x", 7);
        bad.insert("id".into(), "../x".into());
        assert!(matches!(get_file(&a, &bad, &dir, &mut |_| panic!()), Err(Get::Lost(_))));

        #[cfg(windows)]
        assert!(std::fs::read_to_string(dir.join("Été.txt:Zone.Identifier")).unwrap().contains("ZoneId=3"));

        assert_eq!(safe_name("facture\u{202E}fdp.exe"), "facture_fdp.exe");
        let names = ["C:\\a\\b?.txt", "..", "con.txt", "COM1", "Command.txt", "a. "].map(safe_name);
        assert_eq!(names, ["b_.txt", "fichier", "_con.txt", "_COM1", "Command.txt", "a"]);
        assert!(safe_name(&("é".repeat(300) + ".pdf")).ends_with(".pdf"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Avec un relais local : `AERIA_RELAY_TEST=127.0.0.1:8480 AERIA_DATA=<dossier> cargo test resume_et_mot_de_passe -- --ignored`.
    #[test]
    #[ignore]
    fn resume_et_mot_de_passe() {
        let host = std::env::var("AERIA_RELAY_TEST").expect("AERIA_RELAY_TEST");
        assert!(host.starts_with("127.0.0.1:") && crate::store::trial(), "relais local seulement");
        let ok = |r: Result<Value, Fail>| r.unwrap_or_else(|(Fail::Net(e) | Fail::Refused(e))| panic!("{e}"));
        let email = format!("cle.{}@exemple.fr", sync::random::<4>().iter().map(|b| format!("{b:02x}")).collect::<String>());
        let k = |n: u8| (format!("{n:02x}").repeat(32), [n; 32]);
        let v = ok(call(&host, "", "POST", "/v1/accounts", &json!({"email": email, "auth": k(1).0, "name": "pc"})));
        let s = |k: &str| v[k].as_str().unwrap().to_string();
        let a = Account { host: host.clone(), space: s("space"), token: s("token"), key: [1; 32], dev: "pc".into(), email, friends: Some([7; 32]), past: Some([1; 32]) };
        let ask = |m: &str, p: &str, b: &Value| call(&host, &a.token, m, p, b);
        let tel = ok(ask("POST", "/v1/devices", &json!({"name": "tel"})))["token"].as_str().unwrap().to_string();
        let c = |id: &str, t: i64, text: &str| Change { kind: "notes".into(), id: id.into(), t, data: Some(json!({"id": id, "text": text})) };
        for i in 0..60 {
            let list = [c("n", i, &"x".repeat(20_000)), c(&format!("u{i}"), i, "court")];
            ok(ask("POST", "/v1/changes", &json!({"blob": sync::seal(&a.key, &a.space, &sync::pack("pc", &list))})));
        }
        let full = |a: &Account, tok: &str| whole(a, &|m: &str, p: &str, b: &Value| call(&host, tok, m, p, b)).unwrap_or_else(|_| panic!("illisible"));
        let (before, at) = full(&a, &a.token);
        assert_eq!((before.len(), at), (61, 60));
        let log = |t: &str| ok(call(&host, t, "GET", "/v1/changes?since=0", &Value::Null))["log"].as_u64().unwrap();
        let big = log(&a.token);
        assert!(squash(&a, big, &ask).is_ok_and(|n| n < big / 10));
        assert!(log(&a.token) < big / 10);
        // Un appareil en retard, arrêté au milieu de ce qui est effacé, retrouve tout.
        let late = ok(call(&host, &tel, "GET", "/v1/changes?since=30", &Value::Null));
        assert_eq!((late["items"].as_array().unwrap().len(), late["last"].as_u64()), (1, Some(61)));
        assert_eq!(full(&a, &tel).0, before);

        assert!(change_key(&a, &k(3), &k(2), &ask).is_err_and(|e| e.contains("incorrect")));
        let b = change_key(&a, &k(1), &k(2), &ask).unwrap();
        assert_eq!((b.key, b.keys().public()), ([2; 32], a.keys().public()));
        assert_eq!(full(&b, &b.token).0, before);
        assert!([&tel, &a.token].iter().all(|t| matches!(call(&host, t, "GET", "/v1/changes?since=0", &Value::Null), Err(Fail::Refused(_)))));
        // Une seconde fois : les clés d'amis ne bougent toujours pas.
        let b2 = change_key(&b, &k(2), &k(4), &|m, p, v| call(&host, &b.token, m, p, v)).unwrap();
        assert_eq!((b2.keys().public(), full(&b2, &b2.token).0 == before), (a.keys().public(), true));
    }

    #[test]
    fn cle_d_amis_au_hasard() {
        let a = Account { host: "h".into(), space: "s".into(), token: "t".into(), key: [1; 32], dev: "pc".into(), email: String::new(), friends: None, past: None };
        let old = Keys::of(&[1; 32]).public();
        // Relais d'avant : rien ne change.
        assert_eq!(a.clone().renew(&json!({"key": old})), Renew::Keep);
        // Pas encore de pseudo : une clé au hasard, dès le début.
        let Renew::Save(new) = a.clone().renew(&json!({"pseudo": null, "seal": ""})) else { panic!() };
        assert!(new.friends.is_some() && new.past.is_none());
        assert_eq!(new.clone().renew(&json!({"pseudo": null, "seal": ""})), Renew::Keep);
        // Clé tirée du mot de passe : remplacée. Tant que le relais ne l'a pas, la même est proposée.
        let Renew::Publish(b) = a.clone().renew(&json!({"key": old, "seal": ""})) else { panic!() };
        assert_eq!((b.past, b.first_keys().public()), (Some([1; 32]), old.clone()));
        assert_ne!(b.keys().public(), old);
        assert_eq!(b.clone().renew(&json!({"key": old, "seal": ""})), Renew::Publish(b.clone()));
        let done = json!({"key": b.keys().public(), "seal": b.seal()});
        assert_eq!(b.clone().renew(&done), Renew::Keep);
        // Un autre PC du compte la reprend, même s'il en avait choisi une ; sans la clé de l'espace, impossible.
        for other in [a.clone(), Account { friends: Some([5; 32]), past: Some([1; 32]), ..a.clone() }] {
            assert_eq!(other.renew(&done), Renew::Save(b.clone()));
        }
        assert_eq!(Account { key: [6; 32], ..a }.renew(&done), Renew::Keep);
        // Clé publiée, mais départ perdu en route : renvoyé.
        assert!(matches!(b.clone().renew(&json!({"key": b.keys().public(), "seal": ""})), Renew::Publish(_)));
    }

    #[test]
    fn liste_des_appareils() {
        let v = json!({"devices": [
            {"id": "a1", "name": "téléphone", "created": 5, "self": false},
            {"id": "b2", "name": " ", "created": 7, "self": true},
            {"id": "../x", "name": "piégé"},
            {"name": "sans identifiant"},
        ]});
        let l = devices_in(&v).unwrap();
        let seen: Vec<_> = l.iter().map(|d| (d.id.as_str(), d.name.as_str(), d.created, d.me)).collect();
        assert_eq!(seen, [("b2", "Sans nom", 7, true), ("a1", "téléphone", 5, false)]);
        assert_eq!(devices_in(&json!({"error": "x"})), None);
    }

    #[test]
    #[ignore = "lent sans optimisation (2 × 200 000 tours)"]
    fn derivation_stable() {
        // Valeurs à retrouver telles quelles sur Android.
        let (auth, key) = derive(" Moi@Exemple.fr", "correct horse");
        assert_eq!(derive("moi@exemple.fr", "correct horse"), (auth.clone(), key));
        assert_ne!(derive("moi@exemple.fr", "correct horsE").1, key);
        // Mêmes valeurs que `KdfTest.kt` (Android) et que hashlib.pbkdf2_hmac de Python.
        assert_eq!(auth, "fe5c3e7d389ba172a3929ecaf2b40b8ced4645e49daf37587aa16adf9215a19f");
        let hex: String = key.iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(hex, "6a7f05c3f792a32869bd384d6fea83bb2db9c2bd54ad76d8a249cb4fa15fab8a");
    }
}
