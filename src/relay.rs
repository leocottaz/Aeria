//! Client du serveur relais de synchro (`server/`). Deux fils de fond : l'un envoie les changements faits ici dès
//! qu'il y en a, l'autre attend ceux des autres appareils (requête longue de 25 s). Tout ce qui sort est chiffré
//! (voir `sync`) ; le serveur ne voit que des blocs illisibles. Les nouvelles reviennent par `News::Sync`.

use crate::feed::{Feed, News};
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
fn device_name() -> String {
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
}

impl Account {
    fn json(&self) -> Value {
        json!({"host": self.host, "space": self.space, "token": self.token, "key": sync::b64(&self.key), "dev": self.dev, "email": self.email})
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
        })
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
                (Some(space), Some(token)) => Ok(Account { host, space: space.into(), token: token.into(), key, dev, email }),
                _ => Err("réponse illisible".into()),
            },
            Err(Fail::Refused(e) | Fail::Net(e)) => Err(e),
        };
        feed.send(News::Sync(Event::Joined(r, new)));
    });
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
            let mut pause = 2;
            loop {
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
                        feed2.send(News::Sync(Event::Sent(batch)));
                    }
                    Err(Fail::Refused(_)) if !live.load(Ordering::SeqCst) => return,
                    Err(Fail::Refused(_)) => return feed2.send(News::Sync(Event::Refused)),
                    Err(Fail::Net(_)) => {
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

        // Réception : requête longue ; le serveur répond dès qu'un changement arrive, sinon au bout de 25 s.
        let live = alive.clone();
        std::thread::spawn(move || {
            let (mut seen, mut pause, mut online) = (seen, 2, None);
            while live.load(Ordering::SeqCst) {
                let path = format!("/v1/changes?since={seen}&wait=25");
                match call(&a.host, &a.token, "GET", &path, &Value::Null) {
                    Ok(v) => {
                        pause = 2;
                        if online != Some(true) {
                            online = Some(true);
                            feed.send(News::Sync(Event::Online(true)));
                        }
                        let mut got = Vec::new();
                        for it in v["items"].as_array().into_iter().flatten() {
                            match sync::open(&a.key, &a.space, it["blob"].as_str().unwrap_or("")) {
                                Some(p) => got.extend(sync::unpack(&p)),
                                None => eprintln!("Synchro : envoi n° {} illisible (autre clé ?)", it["seq"]),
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
        let a = Account { host: "h.fr".into(), space: "s1".into(), token: "t1".into(), key: [7; 32], dev: "pc".into(), email: "a@b.fr".into() };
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
        let a = Account { host: "h".into(), space: "s1".into(), token: "t".into(), key: [7; 32], dev: "pc".into(), email: String::new() };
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
