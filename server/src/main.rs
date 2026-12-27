//! Serveur relais de la synchro d'Aeria. Il garde, par espace, un journal de blocs chiffrés numérotés et les
//! redonne aux appareils de l'espace ; il n'a pas la clé et ne sait pas les lire. Derrière Caddy (HTTPS), il
//! n'écoute qu'en local, en HTTP/1.1 simple : une requête par connexion.
//!
//! Réglages (variables d'environnement) :
//! - `AERIA_RELAY_ADDR` : adresse d'écoute (127.0.0.1:8480)
//! - `AERIA_RELAY_DATA` : dossier des données (./data)
//! - `AERIA_RELAY_MAX_ACCOUNTS` : nombre de comptes au plus (500)
//!
//! Chacun crée son compte (e-mail + mot de passe) depuis Aeria ; un compte = un espace. Le mot de passe ne
//! vient jamais ici : l'appareil en tire une preuve de connexion (seule envoyée) et la clé de chiffrement (gardée).
//!
//! Administration, sur le serveur seulement : `sudo aeria-relay admin list | revoke | allow | delete <e-mail>`.
//! Protocole : voir README.md.

#[path = "../../src/sha256.rs"]
mod sha256;
mod pass;
mod social;

use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Corps de requête au plus.
const MAX_BODY: usize = 8 << 20;
/// Réponse au plus (les blocs suivants viennent à la requête d'après).
const MAX_REPLY: usize = 4 << 20;
/// Taille d'un espace au plus.
const MAX_SPACE: usize = 256 << 20;
/// Attente d'une requête longue au plus (s) : le téléphone, appli fermée, en demande 240 (`LinkService.kt`).
const MAX_WAIT: u64 = 300;
/// Appareils par espace au plus.
const MAX_DEVICES: usize = 16;
/// Comptes créés depuis une même adresse IP, par heure, au plus.
const SIGNUPS_PER_HOUR: usize = 3;
/// Essais de connexion ratés pour une adresse e-mail, par quart d'heure, au plus.
const FAILS_PER_QUARTER: usize = 10;
/// Fichiers envoyés au téléphone : morceaux par fichier, place par espace et en tout, durée de garde.
const MAX_PARTS: usize = 64;
const MAX_FILES: u64 = 300 << 20;
const MAX_ALL_FILES: u64 = 5 << 30;
const KEEP_FILES: Duration = Duration::from_secs(7 * 86_400);
const HOUR: i64 = 3_600_000;
const QUARTER: i64 = 900_000;

fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

fn hash(s: &str) -> String {
    let mut h = sha256::Sha256::default();
    h.update(s.as_bytes());
    h.hex()
}

/// `n` octets aléatoires du système, en hexadécimal.
fn random_hex(n: usize) -> String {
    let mut b = vec![0u8; n];
    File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut b)).expect("aléa du système indisponible");
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// Garde les dates de moins de `window` ms et dit combien il en reste.
fn recent(list: &mut Vec<i64>, window: i64) -> usize {
    let now = now_ms();
    list.retain(|t| now - t < window);
    list.len()
}

/// Adresse e-mail normalisée, si elle en a la forme.
fn email(v: &Value) -> Option<String> {
    let e = v.as_str()?.trim().to_lowercase();
    let (user, domain) = e.split_once('@')?;
    let ok = e.len() <= 254 && !user.is_empty() && domain.contains('.') && !domain.contains('@');
    (ok && !e.chars().any(|c| c.is_whitespace() || c.is_control())).then_some(e)
}

/// Preuve de connexion : 32 octets en hexadécimal.
fn proof(v: &Value) -> Option<String> {
    v.as_str().filter(|s| s.len() == 64 && valid_id(s)).map(str::to_lowercase)
}

fn valid_id(s: &str) -> bool {
    !s.is_empty() && s.len() <= 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

struct Entry {
    seq: u64,
    dev: String,
    blob: String,
}

#[derive(Clone)]
struct Device {
    space: String,
    id: String,
    name: String,
    created: i64,
}

#[derive(Default)]
struct Space {
    log: Vec<Entry>,
    size: usize,
    /// date du dernier bloc reçu (ms)
    last: i64,
}

#[derive(Clone)]
struct Account {
    space: String,
    salt: String,
    /// empreinte de sel + preuve de connexion
    check: String,
    created: i64,
    revoked: bool,
}

struct State {
    dir: PathBuf,
    /// clé de la commande d'administration (`admin.key`)
    admin: String,
    max_accounts: usize,
    /// adresse e-mail → compte
    accounts: HashMap<String, Account>,
    /// empreinte du jeton → appareil
    devices: HashMap<String, Device>,
    spaces: HashMap<String, Space>,
    /// créations de compte récentes, par adresse IP
    signups: HashMap<String, Vec<i64>>,
    /// connexions ratées récentes, par adresse e-mail
    fails: HashMap<String, Vec<i64>>,
    /// pseudos, amis et messages
    social: social::Social,
    /// fichiers entre amis, en train de passer
    pass: Arc<pass::Pass>,
}

/// Requête lue.
pub struct Req {
    method: String,
    target: String,
    token: String,
    body: Vec<u8>,
    /// adresse du client transmise par Caddy (`X-Forwarded-For`)
    from: Option<String>,
    /// connexion ouverte depuis la machine même
    local: bool,
}

pub struct Reply {
    status: u16,
    body: Value,
    /// morceau de fichier, rendu tel quel à la place de `body`
    raw: Option<Vec<u8>>,
}

fn reply(status: u16, body: Value) -> Reply {
    Reply { status, body, raw: None }
}
fn error(status: u16, msg: &str) -> Reply {
    reply(status, json!({"error": msg}))
}

/// Écrit un fichier en entier, sans jamais laisser une version à moitié écrite.
fn write_in(dir: &Path, name: &str, v: Value) -> std::io::Result<()> {
    let tmp = dir.join(format!("{name}.tmp"));
    fs::write(&tmp, v.to_string())?;
    fs::rename(tmp, dir.join(name))
}

/// Taille des fichiers d'un dossier.
fn folder_size(dir: &Path) -> u64 {
    fs::read_dir(dir).into_iter().flatten().flatten().filter_map(|e| e.metadata().ok()).map(|m| m.len()).sum()
}

/// Retire les morceaux de fichier que personne n'est venu chercher.
fn purge_files(root: &Path, keep: Duration) {
    for space in fs::read_dir(root).into_iter().flatten().flatten() {
        for f in fs::read_dir(space.path()).into_iter().flatten().flatten() {
            let age = f.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok());
            if age.is_some_and(|a| a >= keep) {
                let _ = fs::remove_file(f.path());
            }
        }
        let _ = fs::remove_dir(space.path()); // seulement s'il est vide
    }
}

/// Ce que demande une requête : une réponse tout de suite, ou une attente de nouveaux blocs.
enum Route {
    Now(Reply),
    /// `mail` : dernière version connue des amis et messages ; absent, l'appareil n'en veut pas (téléphone, vieux dock)
    Wait { space: String, since: u64, wait: u64, mail: Option<u64> },
    /// fichier entre amis : traité hors de l'état commun, qui ne reste pas bloqué pendant l'attente
    Pass(pass::Ask),
}

impl State {
    fn open(dir: &Path, max_accounts: usize) -> State {
        let _ = fs::create_dir_all(dir);
        let admin = fs::read_to_string(dir.join("admin.key")).map(|k| k.trim().to_string()).unwrap_or_default();
        let admin = if admin.len() >= 32 { admin } else { new_admin_key(dir) };
        let mut s = State {
            dir: dir.into(),
            admin,
            max_accounts,
            accounts: HashMap::new(),
            devices: HashMap::new(),
            spaces: HashMap::new(),
            signups: HashMap::new(),
            fails: HashMap::new(),
            social: social::Social::open(dir),
            pass: Arc::default(),
        };
        if let Ok(text) = fs::read_to_string(dir.join("accounts.json")) {
            let v: Value = serde_json::from_str(&text).unwrap_or_default();
            for (e, a) in v.as_object().into_iter().flatten() {
                let g = |k: &str| a[k].as_str().unwrap_or("").to_string();
                let acc = Account {
                    space: g("space"),
                    salt: g("salt"),
                    check: g("check"),
                    created: a["created"].as_i64().unwrap_or(0),
                    revoked: a["revoked"].as_bool().unwrap_or(false),
                };
                s.accounts.insert(e.clone(), acc);
            }
        }
        if let Ok(text) = fs::read_to_string(dir.join("devices.json")) {
            let v: Value = serde_json::from_str(&text).unwrap_or_default();
            for (h, d) in v.as_object().into_iter().flatten() {
                let g = |k: &str| d[k].as_str().unwrap_or("").to_string();
                let dev = Device { space: g("space"), id: g("id"), name: g("name"), created: d["created"].as_i64().unwrap_or(0) };
                s.devices.insert(h.clone(), dev);
            }
        }
        for e in fs::read_dir(dir).into_iter().flatten().flatten() {
            let p = e.path();
            let Some(id) = p.file_stem().and_then(|s| s.to_str()).filter(|s| valid_id(s)) else { continue };
            if p.extension().and_then(|e| e.to_str()) != Some("log") {
                continue;
            }
            let mut sp = Space::default();
            for line in BufReader::new(File::open(&p).expect("journal illisible")).lines().map_while(Result::ok) {
                // Une dernière ligne coupée (arrêt brutal) est ignorée.
                let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
                let (Some(seq), Some(blob)) = (v["seq"].as_u64(), v["blob"].as_str()) else { continue };
                sp.size += blob.len();
                sp.last = v["t"].as_i64().unwrap_or(sp.last);
                sp.log.push(Entry { seq, dev: v["dev"].as_str().unwrap_or("").into(), blob: blob.into() });
            }
            s.spaces.insert(id.into(), sp);
        }
        s
    }

    fn write(&self, name: &str, v: Value) -> std::io::Result<()> {
        write_in(&self.dir, name, v)
    }

    fn save_devices(&self) -> std::io::Result<()> {
        let m: Map<String, Value> = (self.devices.iter())
            .map(|(h, d)| (h.clone(), json!({"space": d.space, "id": d.id, "name": d.name, "created": d.created})))
            .collect();
        self.write("devices.json", Value::Object(m))
    }

    fn save_accounts(&self) -> std::io::Result<()> {
        let m: Map<String, Value> = (self.accounts.iter())
            .map(|(e, a)| {
                let v = json!({"space": a.space, "salt": a.salt, "check": a.check, "created": a.created, "revoked": a.revoked});
                (e.clone(), v)
            })
            .collect();
        self.write("accounts.json", Value::Object(m))
    }

    fn device(&self, token: &str) -> Option<Device> {
        (!token.is_empty()).then(|| self.devices.get(&hash(token)).cloned()).flatten()
    }

    /// Nouvel appareil de l'espace ; renvoie son jeton.
    fn add_device(&mut self, space: &str, name: &str) -> Result<String, Reply> {
        if self.devices.values().filter(|d| d.space == space).count() >= MAX_DEVICES {
            return Err(error(409, "trop d'appareils dans cet espace"));
        }
        let token = random_hex(16);
        let name: String = name.chars().filter(|c| !c.is_control()).take(40).collect();
        let dev = Device { space: space.into(), id: random_hex(4), name, created: now_ms() };
        self.devices.insert(hash(&token), dev);
        self.save_devices().map_err(|_| error(500, "enregistrement impossible"))?;
        Ok(token)
    }

    /// Nouveau compte, avec son espace et un premier appareil.
    fn signup(&mut self, body: &Value, from: &str) -> Reply {
        let (Some(email), Some(proof)) = (email(&body["email"]), proof(&body["auth"])) else {
            return error(400, "adresse e-mail invalide");
        };
        if let Some(a) = self.accounts.get(&email) {
            return if a.revoked { error(403, "ce compte a été désactivé") } else { error(409, "un compte existe déjà avec cette adresse") };
        }
        if self.accounts.len() >= self.max_accounts {
            return error(503, "le serveur n'accepte plus de nouveaux comptes");
        }
        if recent(self.signups.entry(from.into()).or_default(), HOUR) >= SIGNUPS_PER_HOUR {
            return error(429, "trop de comptes créés depuis cette connexion, réessaie dans une heure");
        }
        let (space, salt) = (random_hex(8), random_hex(16));
        let check = hash(&(salt.clone() + &proof));
        self.accounts.insert(email.clone(), Account { space: space.clone(), salt, check, created: now_ms(), revoked: false });
        if self.save_accounts().is_err() {
            self.accounts.remove(&email);
            return error(500, "enregistrement impossible");
        }
        self.signups.entry(from.into()).or_default().push(now_ms());
        self.spaces.insert(space.clone(), Space::default());
        match self.add_device(&space, body["name"].as_str().unwrap_or("")) {
            Ok(t) => reply(200, json!({"space": space, "token": t})),
            Err(r) => r,
        }
    }

    /// Connexion d'un nouvel appareil à un compte existant.
    fn login(&mut self, body: &Value) -> Reply {
        let (Some(email), Some(proof)) = (email(&body["email"]), proof(&body["auth"])) else {
            return error(400, "adresse e-mail invalide");
        };
        if recent(self.fails.entry(email.clone()).or_default(), QUARTER) >= FAILS_PER_QUARTER {
            return error(429, "trop d'essais, réessaie dans un quart d'heure");
        }
        let space = match self.accounts.get(&email) {
            Some(a) if a.revoked => return error(403, "ce compte a été désactivé"),
            Some(a) if hash(&(a.salt.clone() + &proof)) == a.check => a.space.clone(),
            _ => {
                self.fails.entry(email).or_default().push(now_ms());
                return error(401, "e-mail ou mot de passe incorrect");
            }
        };
        self.fails.remove(&email);
        match self.add_device(&space, body["name"].as_str().unwrap_or("")) {
            Ok(t) => reply(200, json!({"space": space, "token": t})),
            Err(r) => r,
        }
    }

    /// Commandes d'administration (`aeria-relay admin …`).
    fn admin(&mut self, method: &str, path: &str, body: &Value) -> Reply {
        if (method, path) == ("GET", "/v1/admin/accounts") {
            let mut list: Vec<(&String, &Account)> = self.accounts.iter().collect();
            list.sort_by_key(|(_, a)| a.created);
            let l: Vec<Value> = (list.iter())
                .map(|(e, a)| {
                    let sp = self.spaces.get(&a.space);
                    json!({
                        "email": e,
                        "created": a.created,
                        "revoked": a.revoked,
                        "devices": self.devices.values().filter(|d| d.space == a.space).count(),
                        "size": sp.map_or(0, |s| s.size),
                        "last": sp.map_or(0, |s| s.last),
                    })
                })
                .collect();
            return reply(200, json!({"accounts": l}));
        }
        let Some(email) = email(&body["email"]) else { return error(400, "adresse e-mail invalide") };
        let Some(a) = self.accounts.get_mut(&email) else { return error(404, "compte inconnu") };
        let space = a.space.clone();
        match (method, path) {
            ("POST", "/v1/admin/revoke") => {
                a.revoked = true;
                self.devices.retain(|_, d| d.space != space);
            }
            ("POST", "/v1/admin/allow") => a.revoked = false,
            ("POST", "/v1/admin/delete") => {
                self.accounts.remove(&email);
                self.devices.retain(|_, d| d.space != space);
                self.spaces.remove(&space);
                let _ = fs::remove_file(self.dir.join(format!("{space}.log")));
                let _ = fs::remove_dir_all(self.dir.join("files").join(&space));
                if self.social.forget(&space).is_err() {
                    return error(500, "enregistrement impossible");
                }
            }
            _ => return error(404, "inconnu"),
        }
        match self.save_accounts().and_then(|_| self.save_devices()) {
            Ok(_) => reply(200, json!({"ok": true})),
            Err(_) => error(500, "enregistrement impossible"),
        }
    }

    /// Fichiers envoyés au téléphone : `/v1/files/<id>/<n>` (un morceau chiffré) et `/v1/files/<id>` (à effacer).
    fn files(&self, method: &str, rest: &str, space: &str, body: &[u8]) -> Reply {
        let root = self.dir.join("files");
        let dir = root.join(space);
        let (id, part) = rest.split_once('/').map_or((rest, None), |(i, n)| (i, Some(n)));
        if !valid_id(id) {
            return error(400, "fichier invalide");
        }
        let part = match part.map(str::parse::<usize>) {
            None => None,
            Some(Ok(n)) if n < MAX_PARTS => Some(n),
            _ => return error(400, "morceau invalide"),
        };
        match (method, part) {
            ("POST", Some(_)) if body.is_empty() => error(400, "morceau vide"),
            ("POST", Some(n)) => {
                let new = body.len() as u64;
                if folder_size(&dir) + new > MAX_FILES {
                    return error(507, "trop de fichiers attendent déjà le téléphone");
                }
                let all: u64 = fs::read_dir(&root).into_iter().flatten().flatten().map(|d| folder_size(&d.path())).sum();
                if all + new > MAX_ALL_FILES {
                    return error(507, "le serveur est plein, réessaie plus tard");
                }
                let tmp = dir.join(format!("{id}.{n}.tmp"));
                let done = fs::create_dir_all(&dir)
                    .and_then(|_| fs::write(&tmp, body))
                    .and_then(|_| fs::rename(&tmp, dir.join(format!("{id}.{n}"))));
                match done {
                    Ok(_) => reply(200, json!({"ok": true})),
                    Err(_) => {
                        let _ = fs::remove_file(tmp);
                        error(500, "enregistrement impossible")
                    }
                }
            }
            ("GET", Some(n)) => match fs::read(dir.join(format!("{id}.{n}"))) {
                Ok(b) => Reply { status: 200, body: Value::Null, raw: Some(b) },
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => error(404, "fichier absent"),
                Err(_) => error(500, "lecture impossible"),
            },
            ("DELETE", None) => {
                for n in 0..MAX_PARTS {
                    let _ = fs::remove_file(dir.join(format!("{id}.{n}")));
                }
                reply(200, json!({"ok": true}))
            }
            _ => error(404, "inconnu"),
        }
    }

    fn route(&mut self, r: &Req) -> Route {
        let (method, token) = (r.method.as_str(), r.token.as_str());
        let (path, query) = r.target.split_once('?').unwrap_or((&r.target, ""));
        let param = |k: &str| query.split('&').find_map(|p| p.strip_prefix(k)?.strip_prefix('=')).unwrap_or("");
        let body: Value = serde_json::from_slice(&r.body).unwrap_or_default();
        let now = |r| Route::Now(r);
        match (method, path) {
            ("GET", "/v1/health") => return now(reply(200, json!({"ok": true}))),
            ("POST", "/v1/accounts") => return now(self.signup(&body, r.from.as_deref().unwrap_or(""))),
            ("POST", "/v1/login") => return now(self.login(&body)),
            (_, p) if p.starts_with("/v1/admin/") => {
                // Seulement depuis le serveur même (pas par Caddy), avec la clé d'administration.
                let ok = r.local && r.from.is_none() && !token.is_empty() && hash(token) == hash(&self.admin);
                return now(if ok { self.admin(method, path, &body) } else { error(404, "inconnu") });
            }
            _ => {}
        }
        let Some(me) = self.device(token) else { return now(error(401, "jeton inconnu")) };
        if let Some(rest) = path.strip_prefix("/v1/files/") {
            return now(self.files(method, rest, &me.space, &r.body));
        }
        if let Some(rest) = path.strip_prefix("/v1/pass/") {
            let (id, part) = rest.split_once('/').map_or((rest, None), |(i, n)| (i, Some(n)));
            let part = part.map(str::parse::<usize>).transpose();
            let (true, Ok(part)) = (valid_id(id), part) else { return now(error(400, "fichier invalide")) };
            return Route::Pass(pass::Ask {
                friends: self.social.friends(&me.space),
                other: body["uid"].as_str().and_then(|u| self.social.space_of(u)),
                me: me.space,
                dev: me.id,
                own: body["own"] == true,
                method: method.into(),
                id: id.to_lowercase(),
                part,
                next: body["next"].as_u64().unwrap_or(0) as usize,
                have: param("have").parse().ok(),
                wait: param("wait").parse().unwrap_or(0),
            });
        }
        if let Some(r) = self.social.route(method, path, &me.space, &body) {
            return now(r);
        }
        match (method, path) {
            ("POST", "/v1/devices") => now(match self.add_device(&me.space, body["name"].as_str().unwrap_or("")) {
                Ok(t) => reply(200, json!({"token": t})),
                Err(r) => r,
            }),
            ("GET", "/v1/devices") => {
                let mut list: Vec<&Device> = self.devices.values().filter(|d| d.space == me.space).collect();
                list.sort_by_key(|d| d.created);
                let l: Vec<Value> = (list.iter())
                    .map(|d| json!({"id": d.id, "name": d.name, "created": d.created, "self": d.id == me.id}))
                    .collect();
                now(reply(200, json!({"devices": l})))
            }
            ("DELETE", p) if p.starts_with("/v1/devices/") => {
                let id = &p["/v1/devices/".len()..];
                let before = self.devices.len();
                self.devices.retain(|_, d| !(d.space == me.space && d.id == id));
                if before == self.devices.len() {
                    return now(error(404, "appareil inconnu"));
                }
                now(match self.save_devices() {
                    Ok(_) => reply(200, json!({"ok": true})),
                    Err(_) => error(500, "enregistrement impossible"),
                })
            }
            ("POST", "/v1/changes") => {
                let Some(blob) = body["blob"].as_str().filter(|b| !b.is_empty()) else {
                    return now(error(400, "bloc manquant"));
                };
                let sp = self.spaces.entry(me.space.clone()).or_default();
                if sp.size + blob.len() > MAX_SPACE {
                    return now(error(507, "espace plein"));
                }
                let seq = sp.log.last().map_or(0, |e| e.seq) + 1;
                let line = json!({"seq": seq, "dev": me.id, "blob": blob, "t": now_ms()}).to_string() + "\n";
                let file = self.dir.join(format!("{}.log", me.space));
                let written = OpenOptions::new().create(true).append(true).open(file).and_then(|mut f| {
                    f.write_all(line.as_bytes())?;
                    f.sync_data()
                });
                if written.is_err() {
                    return now(error(500, "enregistrement impossible"));
                }
                sp.size += blob.len();
                sp.last = now_ms();
                sp.log.push(Entry { seq, dev: me.id, blob: blob.into() });
                now(reply(200, json!({"seq": seq})))
            }
            ("GET", "/v1/changes") => {
                let since = param("since").parse().unwrap_or(0);
                let wait = param("wait").parse::<u64>().unwrap_or(0).min(MAX_WAIT);
                Route::Wait { space: me.space, since, wait, mail: param("mail").parse().ok() }
            }
            _ => now(error(404, "inconnu")),
        }
    }

    /// Blocs après `since`, dans la limite d'une réponse ; `None` s'il n'y en a pas.
    fn changes(&self, space: &str, since: u64) -> Option<Reply> {
        let sp = self.spaces.get(space)?;
        let last = sp.log.last().map_or(0, |e| e.seq);
        // Le journal a été perdu ou remis à zéro : l'appareil repart du début.
        let since = if since > last { 0 } else { since };
        let start = sp.log.partition_point(|e| e.seq <= since);
        if start == sp.log.len() {
            return None;
        }
        let (mut items, mut size, mut upto) = (Vec::new(), 0, since);
        for e in &sp.log[start..] {
            if !items.is_empty() && size + e.blob.len() > MAX_REPLY {
                break;
            }
            size += e.blob.len();
            upto = e.seq;
            items.push(json!({"seq": e.seq, "dev": e.dev, "blob": e.blob}));
        }
        Some(reply(200, json!({"items": items, "last": upto})))
    }

    /// Ce qu'il y a de neuf pour un appareil : des blocs, et ses amis et messages s'ils ont changé depuis `mail`.
    fn news(&self, space: &str, since: u64, mail: Option<u64>) -> Option<Reply> {
        let social = mail.is_some_and(|m| m != self.social.version(space)).then(|| self.social.view(space));
        let blocks = self.changes(space, since);
        let Some(social) = social else { return blocks };
        let mut r = blocks.unwrap_or_else(|| self.nothing(space));
        r.body["social"] = social;
        Some(r)
    }

    fn nothing(&self, space: &str) -> Reply {
        reply(200, json!({"items": [], "last": self.head(space)}))
    }

    fn head(&self, space: &str) -> u64 {
        self.spaces.get(space).and_then(|s| s.log.last()).map_or(0, |e| e.seq)
    }
}

type Shared = Arc<(Mutex<State>, Condvar)>;

fn read_request(s: &mut TcpStream) -> Result<Req, u16> {
    let mut buf = Vec::new();
    let mut part = [0u8; 8192];
    let head_end = loop {
        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break i;
        }
        if buf.len() > 32 << 10 {
            return Err(431);
        }
        let n = s.read(&mut part).map_err(|_| 408u16)?;
        if n == 0 {
            return Err(400);
        }
        buf.extend_from_slice(&part[..n]);
    };
    let head = String::from_utf8_lossy(&buf[..head_end]).into_owned();
    let mut lines = head.split("\r\n");
    let mut first = lines.next().unwrap_or("").split(' ');
    let (method, target) = (first.next().unwrap_or("").to_string(), first.next().unwrap_or("").to_string());
    let (mut len, mut token, mut from) = (0usize, String::new(), None);
    for l in lines {
        let Some((k, v)) = l.split_once(':') else { continue };
        let v = v.trim();
        match k.trim().to_ascii_lowercase().as_str() {
            "content-length" => len = v.parse().map_err(|_| 400u16)?,
            "authorization" => token = v.strip_prefix("Bearer ").unwrap_or("").trim().into(),
            "x-forwarded-for" => from = Some(v.split(',').next().unwrap_or("").trim().to_string()),
            "transfer-encoding" => return Err(411),
            _ => {}
        }
    }
    if len > MAX_BODY {
        return Err(413);
    }
    let mut body = buf[head_end + 4..].to_vec();
    while body.len() < len {
        let n = s.read(&mut part).map_err(|_| 408u16)?;
        if n == 0 {
            return Err(400);
        }
        body.extend_from_slice(&part[..n]);
    }
    body.truncate(len);
    let local = s.peer_addr().is_ok_and(|a| a.ip().is_loopback());
    Ok(Req { method, target, token, body, from, local })
}

fn write_reply(s: &mut TcpStream, r: &Reply) {
    let (kind, body) = match &r.raw {
        Some(b) => ("application/octet-stream", b.clone()),
        None => ("application/json", (r.body.to_string() + "\n").into_bytes()),
    };
    let reason = match r.status {
        200 => "OK",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        409 => "Conflict",
        429 => "Too Many Requests",
        _ => "Error",
    };
    let head = format!(
        "HTTP/1.1 {} {reason}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        r.status,
        body.len()
    );
    let _ = s.write_all(head.as_bytes()).and_then(|_| s.write_all(&body));
}

fn serve(mut s: TcpStream, shared: Shared) {
    let _ = s.set_read_timeout(Some(Duration::from_secs(30)));
    let _ = s.set_write_timeout(Some(Duration::from_secs(30)));
    let req = match read_request(&mut s) {
        Ok(r) => r,
        Err(code) => return write_reply(&mut s, &error(code, "requête illisible")),
    };
    let (method, target) = (req.method.as_str(), req.target.as_str());
    let (lock, cv) = &*shared;
    let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
    let r = match st.route(&req) {
        Route::Pass(ask) => {
            let pass = st.pass.clone();
            drop(st);
            let r = pass.serve(ask, req.body);
            return write_reply(&mut s, &r);
        }
        Route::Now(r) => {
            if method != "GET" && r.status == 200 && !target.starts_with("/v1/files/") {
                cv.notify_all();
            }
            r
        }
        Route::Wait { space, since, wait, mail } => {
            let end = Instant::now() + Duration::from_secs(wait);
            loop {
                if let Some(r) = st.news(&space, since, mail) {
                    break r;
                }
                let left = end.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    break st.nothing(&space);
                }
                st = cv.wait_timeout(st, left).unwrap_or_else(|e| e.into_inner()).0;
            }
        }
    };
    drop(st);
    if r.status >= 400 && r.status != 404 {
        eprintln!("{method} {} → {}", target.split('?').next().unwrap_or(""), r.status);
    }
    write_reply(&mut s, &r);
}

/// Crée la clé d'administration, lisible par le seul propriétaire.
fn new_admin_key(dir: &Path) -> String {
    let key = random_hex(32);
    let mut o = OpenOptions::new();
    o.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
    if let Err(e) = o.open(dir.join("admin.key")).and_then(|mut f| f.write_all(key.as_bytes())) {
        eprintln!("Clé d'administration non enregistrée : {e}");
    }
    key
}

/// Réglage : variable d'environnement, sinon `/etc/aeria-relay.env` (lu par la commande d'administration).
fn setting(name: &str, default: &str) -> String {
    if let Ok(v) = std::env::var(name) {
        return v;
    }
    let file = fs::read_to_string("/etc/aeria-relay.env").unwrap_or_default();
    let found = file.lines().find_map(|l| l.trim().strip_prefix(name)?.strip_prefix('=').map(|v| v.trim().to_string()));
    found.unwrap_or_else(|| default.into())
}

/// Date (UTC) d'un instant en ms.
fn day(ms: i64) -> String {
    if ms <= 0 {
        return "—".into();
    }
    // Jours depuis 1970 → date civile (algorithme de H. Hinnant).
    let z = ms.div_euclid(86_400_000) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    format!("{:04}-{m:02}-{d:02}", yoe + era * 400 + i64::from(m <= 2))
}

/// `aeria-relay admin …` : parle au relais en marche (il garde l'état en mémoire).
fn admin_cli(args: &[String]) -> i32 {
    let usage = "Usage : aeria-relay admin list | revoke <e-mail> | allow <e-mail> | delete <e-mail> --oui";
    let addr = setting("AERIA_RELAY_ADDR", "127.0.0.1:8480");
    let dir = PathBuf::from(setting("AERIA_RELAY_DATA", "data"));
    let Ok(key) = fs::read_to_string(dir.join("admin.key")) else {
        eprintln!("Clé d'administration illisible dans {} (lancer avec sudo).", dir.display());
        return 1;
    };
    let ask = |method: &str, path: &str, body: Value| -> Result<Value, String> {
        let body = if body.is_null() { String::new() } else { body.to_string() };
        let mut c = TcpStream::connect(&addr).map_err(|e| format!("relais injoignable sur {addr} : {e}"))?;
        let req = format!(
            "{method} {path} HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {}\r\nContent-Length: {}\r\n\r\n{body}",
            key.trim(),
            body.len()
        );
        let mut out = String::new();
        c.write_all(req.as_bytes()).and_then(|_| c.read_to_string(&mut out)).map_err(|e| e.to_string())?;
        let v: Value = serde_json::from_str(out.split("\r\n\r\n").nth(1).unwrap_or("")).unwrap_or_default();
        match v["error"].as_str() {
            Some(e) => Err(e.to_string()),
            None => Ok(v),
        }
    };
    let arg = |i: usize| args.get(i).map(String::as_str).unwrap_or("");
    let r = match (arg(0), arg(1)) {
        ("list", _) => ask("GET", "/v1/admin/accounts", Value::Null).map(|v| {
            let list = v["accounts"].as_array().cloned().unwrap_or_default();
            println!("{:<36} {:>9} {:>10} {:>12} {:>12}  état", "e-mail", "appareils", "taille", "créé", "activité");
            for a in &list {
                let size = a["size"].as_u64().unwrap_or(0);
                println!(
                    "{:<36} {:>9} {:>7} Ko {:>12} {:>12}  {}",
                    a["email"].as_str().unwrap_or(""),
                    a["devices"],
                    size.div_ceil(1024),
                    day(a["created"].as_i64().unwrap_or(0)),
                    day(a["last"].as_i64().unwrap_or(0)),
                    if a["revoked"].as_bool() == Some(true) { "révoqué" } else { "actif" }
                );
            }
            println!("{} compte(s)", list.len());
        }),
        ("revoke" | "allow", e) if !e.is_empty() => ask("POST", &format!("/v1/admin/{}", arg(0)), json!({"email": e})).map(|_| {
            if arg(0) == "revoke" {
                println!("{e} : accès révoqué, appareils déconnectés. Les données restent (« delete » pour les effacer).")
            } else {
                println!("{e} : compte réactivé ; ses appareils devront se reconnecter.")
            }
        }),
        ("delete", e) if !e.is_empty() && arg(2) == "--oui" => {
            ask("POST", "/v1/admin/delete", json!({"email": e})).map(|_| println!("{e} : compte et données effacés."))
        }
        ("delete", e) if !e.is_empty() => {
            println!("Efface le compte {e} et toutes ses données, sans retour possible. Ajouter --oui pour confirmer.");
            Ok(())
        }
        _ => {
            eprintln!("{usage}");
            return 2;
        }
    };
    match r {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("Erreur : {e}");
            1
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(String::as_str) == Some("admin") {
        std::process::exit(admin_cli(&args[2..]));
    }
    let addr = setting("AERIA_RELAY_ADDR", "127.0.0.1:8480");
    let dir = PathBuf::from(setting("AERIA_RELAY_DATA", "data"));
    let max = setting("AERIA_RELAY_MAX_ACCOUNTS", "500").parse().unwrap_or(500);
    let state = State::open(&dir, max);
    eprintln!(
        "Relais Aeria : {} compte(s), {} appareil(s), écoute sur {addr}",
        state.accounts.len(),
        state.devices.len()
    );
    let shared: Shared = Arc::new((Mutex::new(state), Condvar::new()));
    let (files, tidy) = (dir.join("files"), shared.clone());
    std::thread::spawn(move || loop {
        purge_files(&files, KEEP_FILES);
        tidy.0.lock().unwrap_or_else(|e| e.into_inner()).social.purge();
        std::thread::sleep(Duration::from_secs(3600));
    });
    let pass = shared.0.lock().unwrap_or_else(|e| e.into_inner()).pass.clone();
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_secs(30));
        pass.purge();
    });
    let listener = TcpListener::bind(&addr).expect("adresse d'écoute indisponible");
    for s in listener.incoming().flatten() {
        let shared = shared.clone();
        std::thread::spawn(move || serve(s, shared));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

    fn state() -> (State, PathBuf) {
        let dir = std::env::temp_dir().join(format!("aeria-relay-{}", random_hex(6)));
        (State::open(&dir, 50), dir)
    }
    /// Requête venue d'Internet, par Caddy.
    fn req(method: &str, target: &str, token: &str, body: Value) -> Req {
        let body = if body.is_null() { Vec::new() } else { body.to_string().into_bytes() };
        Req { method: method.into(), target: target.into(), token: token.into(), body, from: Some("203.0.113.7".into()), local: true }
    }
    fn go(s: &mut State, method: &str, target: &str, token: &str, body: Value) -> Reply {
        match s.route(&req(method, target, token, body)) {
            Route::Now(r) => r,
            Route::Pass(a) => s.pass.serve(a, Vec::new()),
            Route::Wait { .. } => panic!("attente inattendue"),
        }
    }
    fn signup(s: &mut State, email: &str, auth: &str) -> Reply {
        go(s, "POST", "/v1/accounts", "", json!({"email": email, "auth": auth, "name": "pc"}))
    }
    /// Commande d'administration, depuis le serveur même.
    fn admin(s: &mut State, method: &str, path: &str, body: Value) -> Reply {
        let mut r = req(method, path, &s.admin.clone(), body);
        r.from = None;
        match s.route(&r) {
            Route::Now(r) => r,
            _ => unreachable!(),
        }
    }

    #[test]
    fn comptes_appareils_et_journal() {
        let (mut s, dir) = state();
        let r = signup(&mut s, " Léo@Exemple.fr ", A);
        assert_eq!(r.status, 200);
        let (space, pc) = (r.body["space"].as_str().unwrap().to_string(), r.body["token"].as_str().unwrap().to_string());
        assert!(s.accounts.contains_key("léo@exemple.fr"));
        assert_eq!(signup(&mut s, "leo2@exemple.fr", "court").status, 400);
        assert_eq!(signup(&mut s, "pas-une-adresse", A).status, 400);
        assert_eq!(signup(&mut s, "léo@exemple.fr", B).status, 409);

        // Connexion d'un deuxième PC : bon mot de passe seulement.
        let login = |s: &mut State, auth: &str| go(s, "POST", "/v1/login", "", json!({"email": "LÉO@exemple.fr", "auth": auth}));
        assert_eq!(login(&mut s, B).status, 401);
        let r = login(&mut s, A);
        assert_eq!((r.status, r.body["space"].as_str()), (200, Some(space.as_str())));
        let pc2 = r.body["token"].as_str().unwrap().to_string();

        let tel = go(&mut s, "POST", "/v1/devices", &pc, json!({"name": "tel"})).body["token"].as_str().unwrap().to_string();
        for blob in ["un", "deux"] {
            assert_eq!(go(&mut s, "POST", "/v1/changes", &pc, json!({"blob": blob})).status, 200);
        }
        assert!(matches!(s.route(&req("GET", "/v1/changes?since=0&wait=5", &tel, Value::Null)), Route::Wait { wait: 5, .. }));
        assert!(matches!(s.route(&req("GET", "/v1/changes?since=0&wait=9999", &tel, Value::Null)), Route::Wait { wait: MAX_WAIT, .. }));
        let r = s.changes(&space, 0).unwrap();
        assert_eq!(r.body["last"], 2);
        assert_eq!(r.body["items"][1]["blob"], "deux");
        assert_eq!(s.changes(&space, 1).unwrap().body["items"].as_array().unwrap().len(), 1);
        assert!(s.changes(&space, 2).is_none());
        // Numéro plus grand que le journal : on repart du début.
        assert_eq!(s.changes(&space, 99).unwrap().body["last"], 2);

        // Relu depuis le disque à l'identique.
        let again = State::open(&dir, 50);
        assert_eq!(again.changes(&space, 0).unwrap().body, s.changes(&space, 0).unwrap().body);
        assert!(again.device(&tel).is_some() && again.accounts.contains_key("léo@exemple.fr"));
        assert_eq!(again.admin, s.admin);

        // Le téléphone retiré n'a plus accès.
        let list = go(&mut s, "GET", "/v1/devices", &pc, Value::Null).body;
        let tel_dev = list["devices"].as_array().unwrap().iter().find(|d| d["name"] == "tel").unwrap();
        let id = tel_dev["id"].as_str().unwrap().to_string();
        assert_eq!(go(&mut s, "DELETE", &format!("/v1/devices/{id}"), &pc, Value::Null).status, 200);
        assert_eq!(go(&mut s, "GET", "/v1/changes?since=0", &tel, Value::Null).status, 401);
        assert!(matches!(s.route(&req("GET", "/v1/changes?since=0", &pc2, Value::Null)), Route::Wait { .. }));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn espaces_separes() {
        let (mut s, dir) = state();
        let a = signup(&mut s, "a@x.fr", A).body;
        let b = signup(&mut s, "b@x.fr", A).body;
        assert_ne!(a["space"], b["space"]);
        go(&mut s, "POST", "/v1/changes", a["token"].as_str().unwrap(), json!({"blob": "secret"}));
        assert!(s.changes(b["space"].as_str().unwrap(), 0).is_none());
        assert_eq!(go(&mut s, "GET", "/v1/devices", "", Value::Null).status, 401);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn fichiers_du_telephone() {
        let (mut s, dir) = state();
        let a = signup(&mut s, "a@x.fr", A).body["token"].as_str().unwrap().to_string();
        let b = signup(&mut s, "b@x.fr", A).body["token"].as_str().unwrap().to_string();
        let raw = |s: &mut State, method: &str, target: &str, token: &str, body: &[u8]| {
            let mut r = req(method, target, token, Value::Null);
            r.body = body.to_vec();
            match s.route(&r) {
                Route::Now(r) => r,
                _ => unreachable!(),
            }
        };
        let bytes = [0u8, 255, 10, 13];
        assert_eq!(raw(&mut s, "POST", "/v1/files/ab12/0", &a, &bytes).status, 200);
        assert_eq!(raw(&mut s, "POST", "/v1/files/ab12/1", &a, b"suite").status, 200);
        assert_eq!(raw(&mut s, "GET", "/v1/files/ab12/0", &a, b"").raw.unwrap(), bytes);
        // Un autre compte, ou personne, n'y a pas accès.
        assert_eq!(raw(&mut s, "GET", "/v1/files/ab12/0", &b, b"").status, 404);
        assert_eq!(raw(&mut s, "GET", "/v1/files/ab12/0", "", b"").status, 401);
        for bad in ["../x/0", "ab12/64", "ab12/-1", "ab12/../0", "/0"] {
            assert_eq!(raw(&mut s, "POST", &format!("/v1/files/{bad}"), &a, b"x").status, 400, "{bad}");
        }
        // Le dossier des fichiers ne passe pas pour un journal au redémarrage.
        assert_eq!(State::open(&dir, 50).spaces.len(), 0);
        assert_eq!(raw(&mut s, "DELETE", "/v1/files/ab12", &a, b"").status, 200);
        assert_eq!(raw(&mut s, "GET", "/v1/files/ab12/1", &a, b"").status, 404);

        // Jamais réclamé : effacé après le délai, pas avant.
        raw(&mut s, "POST", "/v1/files/cd/0", &a, b"x");
        purge_files(&dir.join("files"), KEEP_FILES);
        assert_eq!(raw(&mut s, "GET", "/v1/files/cd/0", &a, b"").status, 200);
        purge_files(&dir.join("files"), Duration::ZERO);
        assert_eq!(raw(&mut s, "GET", "/v1/files/cd/0", &a, b"").status, 404);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn limites() {
        let (mut s, dir) = state();
        for i in 0..SIGNUPS_PER_HOUR {
            assert_eq!(signup(&mut s, &format!("{i}@x.fr"), A).status, 200);
        }
        assert_eq!(signup(&mut s, "encore@x.fr", A).status, 429);
        for _ in 0..FAILS_PER_QUARTER {
            assert_eq!(go(&mut s, "POST", "/v1/login", "", json!({"email": "0@x.fr", "auth": B})).status, 401);
        }
        // Même le bon mot de passe attend : on ne devine pas à la chaîne.
        assert_eq!(go(&mut s, "POST", "/v1/login", "", json!({"email": "0@x.fr", "auth": A})).status, 429);
        s.max_accounts = 3;
        s.signups.clear();
        assert_eq!(signup(&mut s, "plein@x.fr", A).status, 503);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn administration() {
        let (mut s, dir) = state();
        let pc = signup(&mut s, "pote@x.fr", A).body["token"].as_str().unwrap().to_string();
        go(&mut s, "POST", "/v1/changes", &pc, json!({"blob": "abc"}));
        // Par Caddy (adresse transmise), ou sans la clé : refusé comme une adresse inconnue.
        let key = s.admin.clone();
        assert_eq!(go(&mut s, "GET", "/v1/admin/accounts", &key, Value::Null).status, 404);
        let mut r = req("GET", "/v1/admin/accounts", "faux", Value::Null);
        r.from = None;
        assert!(matches!(s.route(&r), Route::Now(Reply { status: 404, .. })));

        let list = admin(&mut s, "GET", "/v1/admin/accounts", Value::Null).body;
        assert_eq!((list["accounts"][0]["email"].as_str(), list["accounts"][0]["devices"].as_u64()), (Some("pote@x.fr"), Some(1)));
        assert_eq!(list["accounts"][0]["size"], 3);

        assert_eq!(admin(&mut s, "POST", "/v1/admin/revoke", json!({"email": "pote@x.fr"})).status, 200);
        assert_eq!(go(&mut s, "GET", "/v1/changes?since=0", &pc, Value::Null).status, 401);
        assert_eq!(go(&mut s, "POST", "/v1/login", "", json!({"email": "pote@x.fr", "auth": A})).status, 403);
        assert_eq!(signup(&mut s, "pote@x.fr", A).status, 403);

        assert_eq!(admin(&mut s, "POST", "/v1/admin/allow", json!({"email": "pote@x.fr"})).status, 200);
        assert_eq!(go(&mut s, "POST", "/v1/login", "", json!({"email": "pote@x.fr", "auth": A})).status, 200);

        let space = s.accounts["pote@x.fr"].space.clone();
        assert_eq!(admin(&mut s, "POST", "/v1/admin/delete", json!({"email": "pote@x.fr"})).status, 200);
        assert!(!dir.join(format!("{space}.log")).exists() && s.devices.is_empty());
        assert_eq!(admin(&mut s, "POST", "/v1/admin/delete", json!({"email": "pote@x.fr"})).status, 404);
        assert_eq!(day(0), "—");
        assert_eq!(day(1_765_670_400_000), "2025-12-14");
        let _ = fs::remove_dir_all(dir);
    }

    /// Compte avec son pseudo : (espace, jeton).
    fn person(s: &mut State, name: &str) -> (String, String) {
        s.signups.clear();
        let b = signup(s, &format!("{name}@x.fr"), A).body;
        let (space, tok) = (b["space"].as_str().unwrap().to_string(), b["token"].as_str().unwrap().to_string());
        let r = go(s, "PUT", "/v1/profile", &tok, json!({"pseudo": name, "key": A}));
        assert_eq!(r.status, 200, "{}", r.body);
        (space, tok)
    }
    fn names(v: &Value) -> Vec<&str> {
        v.as_array().unwrap().iter().map(|p| p["pseudo"].as_str().unwrap()).collect()
    }
    /// Demande d'ami ; renvoie l'uid de l'autre.
    fn ask(s: &mut State, tok: &str, name: &str) -> String {
        let r = go(s, "POST", "/v1/friends", tok, json!({"pseudo": name}));
        assert_eq!(r.status, 200, "{}", r.body);
        r.body["uid"].as_str().unwrap().into()
    }

    #[test]
    fn pseudos() {
        let (mut s, dir) = state();
        let (sa, a) = person(&mut s, "lea_1");
        let b = signup(&mut s, "b@x.fr", A).body["token"].as_str().unwrap().to_string();
        let set = |s: &mut State, t: &str, p: &str, k: &str| go(s, "PUT", "/v1/profile", t, json!({"pseudo": p, "key": k})).status;
        // Sans pseudo, pas d'amis.
        assert_eq!(go(&mut s, "POST", "/v1/friends", &b, json!({"pseudo": "lea_1"})).status, 409);
        for bad in ["ab", "léa", "un pseudo", "aeria", "Claude", "abcdefghijklmnopqrstu", "a/b/c", ""] {
            assert_eq!(set(&mut s, &b, bad, A), 400, "{bad}");
        }
        assert_eq!(set(&mut s, &b, "bob", "abcd"), 400);
        assert_eq!(set(&mut s, &b, "@LEA_1", A), 409);
        assert_eq!(set(&mut s, &b, "@Bob", A), 200);
        // Même profil : rien ne bouge ; un seul changement de pseudo par jour, la clé quand on veut.
        let v = s.social.version(&sa);
        assert_eq!(set(&mut s, &a, "lea_1", A), 200);
        assert_eq!(s.social.version(&sa), v);
        assert_eq!(set(&mut s, &a, "lea_2", A), 429);
        assert_eq!(set(&mut s, &a, "lea_1", B), 200);
        assert_eq!(go(&mut s, "PUT", "/v1/profile", "", json!({"pseudo": "zoe", "key": A})).status, 401);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn amis_et_messages() {
        let (mut s, dir) = state();
        let ((sa, a), (sb, b), (sc, c)) = (person(&mut s, "lea"), person(&mut s, "bob"), person(&mut s, "zoe"));
        assert_eq!(go(&mut s, "POST", "/v1/friends", &a, json!({"pseudo": "inconnu"})).status, 404);
        assert_eq!(go(&mut s, "POST", "/v1/friends", &a, json!({"pseudo": "lea"})).status, 400);
        let bob = ask(&mut s, &a, "@Bob");
        assert_eq!(ask(&mut s, &a, "bob"), bob, "redemander ne change rien");
        let v = s.social.view(&sb);
        assert_eq!((names(&v["requests"]), names(&s.social.view(&sa)["sent"])), (vec!["lea"], vec!["bob"]));
        assert_eq!(v["requests"][0]["key"], A);
        let lea = v["requests"][0]["uid"].as_str().unwrap().to_string();
        assert!(!v.to_string().contains(&sa), "l'espace d'un autre ne sort pas");

        // Pas encore amis : aucun message. Et on n'accepte que ce qui a été demandé.
        let mail = |s: &mut State, t: &str, to: &str, blob: &str| go(s, "POST", &format!("/v1/mail/{to}"), t, json!({"blob": blob}));
        assert_eq!(mail(&mut s, &a, &bob, "toc").status, 403);
        assert_eq!(go(&mut s, "POST", &format!("/v1/friends/{bob}/accept"), &a, Value::Null).status, 404);
        assert_eq!(go(&mut s, "POST", &format!("/v1/friends/{lea}/accept"), &b, Value::Null).status, 200);
        assert_eq!((names(&s.social.view(&sa)["friends"]), names(&s.social.view(&sb)["friends"])), (vec!["bob"], vec!["lea"]));
        assert!(names(&s.social.view(&sb)["requests"]).is_empty() && names(&s.social.view(&sa)["sent"]).is_empty());

        // Message : reçu par lui seul, gardé au redémarrage, effacé pour de bon.
        let ver = s.social.version(&sb);
        assert_eq!(mail(&mut s, &a, &bob, "toc").status, 200);
        assert_eq!(mail(&mut s, &c, &bob, "pub").status, 403);
        assert!(s.social.version(&sb) > ver);
        let again = State::open(&dir, 50);
        let (v, w) = (s.social.view(&sb), again.social.view(&sb));
        assert_eq!((&v["mail"], &v["friends"]), (&w["mail"], &w["friends"]));
        assert_eq!((v["mail"][0]["from"].as_str(), v["mail"][0]["blob"].as_str()), (Some(lea.as_str()), Some("toc")));
        assert_eq!(s.social.view(&sa)["mail"], json!([]));
        assert_eq!(again.spaces.len(), 0, "les fichiers d'amis ne passent pas pour des journaux");
        let id = v["mail"][0]["id"].as_str().unwrap().to_string();
        go(&mut s, "DELETE", &format!("/v1/mail/{id}"), &a, Value::Null);
        assert_eq!(s.social.view(&sb)["mail"].as_array().unwrap().len(), 1, "seul le destinataire efface");
        assert_eq!(go(&mut s, "DELETE", &format!("/v1/mail/{id}"), &b, Value::Null).status, 200);
        assert_eq!(State::open(&dir, 50).social.view(&sb)["mail"], json!([]));

        // Un message oublié disparaît au bout de 7 jours.
        mail(&mut s, &a, &bob, "vieux");
        s.social.purge();
        assert_eq!(s.social.view(&sb)["mail"].as_array().unwrap().len(), 1);
        s.social.age(8 * 24 * HOUR);
        s.social.purge();
        assert_eq!(s.social.view(&sb)["mail"], json!([]));
        assert!(!dir.join("mail").join(format!("{sb}.json")).exists());

        // Demandes croisées : amis tout de suite.
        ask(&mut s, &c, "lea");
        ask(&mut s, &a, "zoe");
        assert_eq!(names(&s.social.view(&sc)["friends"]), ["lea"]);
        // Retiré : des deux côtés, messages compris.
        mail(&mut s, &a, &bob, "encore");
        assert_eq!(go(&mut s, "DELETE", &format!("/v1/friends/{lea}"), &b, Value::Null).status, 200);
        assert_eq!((names(&s.social.view(&sa)["friends"]), &s.social.view(&sb)["mail"]), (vec!["zoe"], &json!([])));
        // Compte effacé : il disparaît chez les autres.
        admin(&mut s, "POST", "/v1/admin/delete", json!({"email": "zoe@x.fr"}));
        assert!(names(&State::open(&dir, 50).social.view(&sa)["friends"]).is_empty());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn fichier_entre_amis() {
        let (mut s, dir) = state();
        let ((_, a), (_, b)) = (person(&mut s, "lea"), person(&mut s, "bob"));
        let bob = ask(&mut s, &a, "bob");
        let lea = go(&mut s, "POST", "/v1/friends", &b, json!({"pseudo": "lea"})).body["uid"].as_str().unwrap().to_string();
        assert_eq!(go(&mut s, "POST", "/v1/pass/f00d", "faux", json!({"uid": lea})).status, 401);
        assert_eq!(go(&mut s, "POST", "/v1/pass/../x", &b, json!({"uid": lea})).status, 400);
        assert_eq!(go(&mut s, "POST", "/v1/pass/f00d", &b, json!({"uid": "zz"})).status, 403);
        assert_eq!(go(&mut s, "POST", "/v1/pass/f00d", &b, json!({"uid": lea, "next": 2})).status, 200);
        assert_eq!(go(&mut s, "GET", "/v1/pass/f00d", &a, Value::Null).body["want"], 2);
        // Bloqué en cours de route : le passage se ferme.
        assert_eq!(go(&mut s, "POST", &format!("/v1/friends/{bob}/block"), &a, Value::Null).status, 200);
        assert_eq!(go(&mut s, "GET", "/v1/pass/f00d/2", &b, Value::Null).body["error"], "passage fermé");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn refus_et_blocage_discrets() {
        let (mut s, dir) = state();
        let ((sa, a), (sb, b)) = (person(&mut s, "lea"), person(&mut s, "bob"));
        let bob = ask(&mut s, &a, "bob");
        let lea = s.social.view(&sb)["requests"][0]["uid"].as_str().unwrap().to_string();
        let act = |s: &mut State, t: &str, uid: &str, verb: &str| go(s, "POST", &format!("/v1/friends/{uid}/{verb}"), t, Value::Null).status;
        // Refusé : Léa n'en sait rien, et insister ne redemande pas.
        let before = s.social.view(&sa);
        assert_eq!(act(&mut s, &b, &lea, "refuse"), 200);
        ask(&mut s, &a, "bob");
        assert_eq!(s.social.view(&sa), before);
        assert!(names(&s.social.view(&sb)["requests"]).is_empty());

        // Bloquée : même silence, même après avoir annulé et redemandé.
        assert_eq!(act(&mut s, &b, &lea, "block"), 200);
        assert_eq!(s.social.view(&sa), before);
        go(&mut s, "DELETE", &format!("/v1/friends/{bob}"), &a, Value::Null);
        ask(&mut s, &a, "bob");
        assert_eq!((names(&s.social.view(&sa)["sent"]), names(&s.social.view(&sb)["blocked"])), (vec!["bob"], vec!["lea"]));
        assert!(names(&s.social.view(&sb)["requests"]).is_empty());
        assert_eq!(go(&mut s, "POST", "/v1/friends", &b, json!({"pseudo": "lea"})).status, 409);
        // Débloquée, puis demandée : elle l'avait demandé aussi, les voilà amis.
        assert_eq!(act(&mut s, &b, &lea, "unblock"), 200);
        ask(&mut s, &b, "lea");
        assert_eq!(names(&s.social.view(&sa)["friends"]), ["bob"]);
        // Bloquer un ami le retire.
        assert_eq!(act(&mut s, &b, &lea, "block"), 200);
        assert!(names(&s.social.view(&sa)["friends"]).is_empty());
        assert_eq!(go(&mut s, "POST", &format!("/v1/mail/{bob}"), &a, json!({"blob": "x"})).status, 403);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn limites_des_amis() {
        let (mut s, dir) = state();
        let ((_, a), (sb, b)) = (person(&mut s, "lea"), person(&mut s, "bob"));
        let bob = ask(&mut s, &a, "bob");
        ask(&mut s, &b, "lea");
        let mail = |s: &mut State, blob: &str| go(s, "POST", &format!("/v1/mail/{bob}"), &a, json!({"blob": blob})).status;
        assert_eq!(mail(&mut s, &"x".repeat(40 << 10)), 413);
        assert_eq!(mail(&mut s, ""), 400);
        for _ in 0..20 {
            assert_eq!(mail(&mut s, "x"), 200);
        }
        assert_eq!(mail(&mut s, "x"), 507);
        // Boîte vidée à mesure : c'est la cadence qui limite.
        let empty = |s: &mut State| {
            for m in s.social.view(&sb)["mail"].as_array().unwrap() {
                go(s, "DELETE", &format!("/v1/mail/{}", m["id"].as_str().unwrap()), &b, Value::Null);
            }
        };
        for _ in 0..40 {
            empty(&mut s);
            assert_eq!(mail(&mut s, "x"), 200);
        }
        empty(&mut s);
        assert_eq!(mail(&mut s, "x"), 429);
        // Deviner des pseudos : 20 essais par heure, dont un déjà fait.
        for i in 0..19 {
            assert_eq!(go(&mut s, "POST", "/v1/friends", &a, json!({"pseudo": format!("essai{i}")})).status, 404);
        }
        assert_eq!(go(&mut s, "POST", "/v1/friends", &a, json!({"pseudo": "bob"})).status, 429);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn serveur_http() {
        let (s, dir) = state();
        let shared: Shared = Arc::new((Mutex::new(s), Condvar::new()));
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        let sh = shared.clone();
        std::thread::spawn(move || {
            for s in l.incoming().flatten() {
                let sh = sh.clone();
                std::thread::spawn(move || serve(s, sh));
            }
        });
        let ask = move |method: &str, path: &str, token: &str, body: &str| -> Value {
            let mut c = TcpStream::connect(addr).unwrap();
            let req = format!(
                "{method} {path} HTTP/1.1\r\nHost: x\r\nX-Forwarded-For: 203.0.113.9\r\nAuthorization: Bearer {token}\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            );
            c.write_all(req.as_bytes()).unwrap();
            let mut out = String::new();
            c.read_to_string(&mut out).unwrap();
            serde_json::from_str(out.split("\r\n\r\n").nth(1).unwrap()).unwrap()
        };
        let sp = ask("POST", "/v1/accounts", "", &json!({"email": "h@x.fr", "auth": A}).to_string());
        let tok = sp["token"].as_str().unwrap().to_string();
        // Requête longue : elle se termine dès qu'un bloc arrive.
        let t2 = tok.clone();
        let waiting = std::thread::spawn(move || ask("GET", "/v1/changes?since=0&wait=20", &t2, ""));
        std::thread::sleep(Duration::from_millis(300));
        let start = Instant::now();
        ask("POST", "/v1/changes", &tok, r#"{"blob":"abc"}"#);
        let got = waiting.join().unwrap();
        assert!(start.elapsed() < Duration::from_secs(5));
        assert_eq!(got["items"][0]["blob"], "abc");
        // Sans nouveauté : réponse vide au bout de l'attente.
        let empty = ask("GET", "/v1/changes?since=1&wait=1", &tok, "");
        assert_eq!((empty["items"].as_array().unwrap().len(), empty["last"].as_u64()), (0, Some(1)));
        // Sans `mail`, un vieux dock ou le téléphone ne voit rien de neuf ; avec, il est réveillé par une demande d'ami.
        assert!(ask("PUT", "/v1/profile", &tok, &json!({"pseudo": "hugo", "key": A}).to_string())["ok"] == true);
        assert!(ask("GET", "/v1/changes?since=1&wait=0", &tok, "").get("social").is_none());
        let ver = ask("GET", "/v1/changes?since=1&wait=0&mail=0", &tok, "")["social"]["ver"].as_u64().unwrap();
        let t2 = tok.clone();
        let waiting = std::thread::spawn(move || ask("GET", &format!("/v1/changes?since=1&wait=20&mail={ver}"), &t2, ""));
        let other = ask("POST", "/v1/accounts", "", &json!({"email": "i@x.fr", "auth": A}).to_string());
        let other = other["token"].as_str().unwrap().to_string();
        ask("PUT", "/v1/profile", &other, &json!({"pseudo": "ines", "key": B}).to_string());
        std::thread::sleep(Duration::from_millis(300));
        assert!(!waiting.is_finished(), "la vie des autres ne réveille personne");
        let start = Instant::now();
        ask("POST", "/v1/friends", &other, r#"{"pseudo":"hugo"}"#);
        let got = waiting.join().unwrap();
        assert!(start.elapsed() < Duration::from_secs(5));
        assert_eq!((got["social"]["requests"][0]["pseudo"].as_str(), got["last"].as_u64()), (Some("ines"), Some(1)));
        // Administration refusée quand la requête vient par Caddy.
        let key = shared.0.lock().unwrap().admin.clone();
        assert_eq!(ask("GET", "/v1/admin/accounts", &key, "")["error"], "inconnu");
        let _ = fs::remove_dir_all(dir);
    }
}
