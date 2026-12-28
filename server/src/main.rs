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

mod gate;
mod live;
mod pass;
mod social;

use aeria_core::sha256;
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::net::{IpAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Corps de requête au plus.
const MAX_BODY: usize = 8 << 20;
/// Corps au plus sans jeton connu (création de compte, connexion, administration).
const MAX_SMALL: usize = 64 << 10;
/// Temps pour envoyer les en-têtes, puis le corps ou la réponse : un peu plus s'il est gros (16 Kio/s au moins).
const HEAD_TIME: Duration = Duration::from_secs(20);
const DATA_TIME: Duration = Duration::from_secs(30);
const MIN_RATE: usize = 16 << 10;
/// Connexions ouvertes en tout, et depuis une même adresse IP.
const MAX_CONNS: usize = 4000;
const MAX_CONNS_IP: usize = 128;
/// Octets de requêtes et de réponses en mémoire, par espace et en tout (le service a 512 Mio, `pass` en prend 128).
const MAX_ROOM: usize = 64 << 20;
const MAX_ALL_ROOM: usize = 224 << 20;
/// Réponse au plus (les blocs suivants viennent à la requête d'après).
const MAX_REPLY: usize = 4 << 20;
/// Taille d'un espace au plus.
const MAX_SPACE: usize = 256 << 20;
/// Journaux sur le disque, tous espaces confondus.
const MAX_ALL_SPACES: u64 = 5 << 30;
/// Blocs envoyés par un espace en dix minutes, au plus (une réponse de Claude en direct en fait 1000).
const MAX_SENDS: usize = 3000;
const SENDS_WINDOW: i64 = 600_000;
/// Attente d'une requête longue au plus (s) : le téléphone, appli fermée, en demande 240 (`LinkService.kt`).
const MAX_WAIT: u64 = 300;
/// Appareils par espace au plus.
const MAX_DEVICES: usize = 16;
/// Comptes créés depuis une même adresse IP, par heure, au plus.
const SIGNUPS_PER_HOUR: usize = 3;
/// Essais de connexion ratés par quart d'heure, au plus : d'une même IP sur un compte, d'une même IP sur tous, et de
/// partout sur un compte. Le premier est bas ; le dernier l'est moins, sinon n'importe qui fermerait la porte à un autre.
const FAILS_PER_QUARTER: usize = 10;
const FAILS_IP: usize = 40;
const FAILS_ACCOUNT: usize = 200;
/// Fichiers envoyés au téléphone : morceaux par fichier, place par espace et en tout, durée de garde.
const MAX_PARTS: usize = 64;
const MAX_FILES: u64 = 300 << 20;
const MAX_ALL_FILES: u64 = 5 << 30;
/// Place par espace quand la moitié du total est prise : quelques comptes ne bloquent pas les autres.
const FAIR_FILES: u64 = 101 << 20;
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

/// Bloc du journal : seule sa place est en mémoire, son contenu reste sur le disque.
struct Entry {
    seq: u64,
    /// place de sa ligne dans le fichier, sans le saut de ligne
    at: u64,
    len: usize,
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
    /// taille du fichier, jusqu'à la dernière ligne complète
    disk: u64,
    /// début de la période et blocs reçus depuis
    sends: (i64, usize),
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
    /// nombre de changements de clé : chacun commence un nouveau journal
    gen: u64,
    /// clés d'amis chiffrées par l'appareil, gardées d'une clé à l'autre (vide : jamais changé)
    friends: String,
}

/// Fichier du journal d'un espace.
fn log_name(space: &str, gen: u64) -> String {
    if gen == 0 { format!("{space}.log") } else { format!("{space}-{gen}.log") }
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
    /// connexions ratées récentes, par « IP e-mail », « IP » et « e-mail »
    fails: HashMap<String, Vec<i64>>,
    /// pseudos, amis et messages
    social: social::Social,
    /// fichiers entre amis, en train de passer
    pass: Arc<pass::Pass>,
    /// notifications et codes en route, jamais écrits
    live: live::Live,
    /// connexions ouvertes, par adresse IP
    conns: Arc<gate::Gate>,
    /// octets en mémoire, par espace
    room: Arc<gate::Gate>,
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
    /// blocs du journal à lire sur le disque, ajoutés à `body` sous le nom `items`
    blocks: Option<Blocks>,
}

struct Blocks {
    /// ouvert avec l'état commun : un journal raccourci entre-temps ne change pas celui-ci
    file: File,
    /// place et longueur de chaque ligne
    lines: Vec<(u64, usize)>,
}

impl Blocks {
    fn size(&self) -> usize {
        self.lines.iter().map(|l| l.1 + 1).sum()
    }
    /// Les lignes du journal sont déjà le JSON attendu : elles passent telles quelles.
    fn read(&mut self, body: &Value) -> std::io::Result<Vec<u8>> {
        let rest = body.to_string();
        let mut out = Vec::with_capacity(self.size() + rest.len() + 16);
        out.extend_from_slice(b"{\"items\":[");
        let f = &mut self.file;
        for (i, &(at, len)) in self.lines.iter().enumerate() {
            if i > 0 {
                out.push(b',');
            }
            let from = out.len();
            out.resize(from + len, 0);
            f.seek(SeekFrom::Start(at))?;
            f.read_exact(&mut out[from..])?;
        }
        out.extend_from_slice(b"],");
        out.extend_from_slice(&rest.as_bytes()[1..]);
        Ok(out)
    }
}

fn reply(status: u16, body: Value) -> Reply {
    Reply { status, body, raw: None, blocks: None }
}
fn bytes(b: Vec<u8>) -> Reply {
    Reply { status: 200, body: Value::Null, raw: Some(b), blocks: None }
}
fn error(status: u16, msg: &str) -> Reply {
    reply(status, json!({"error": msg}))
}

/// Écrit un fichier en entier, sans jamais laisser une version à moitié écrite.
fn write_in(dir: &Path, name: &str, v: Value) -> std::io::Result<()> {
    let tmp = dir.join(format!("{name}.tmp"));
    let mut f = File::create(&tmp)?;
    f.write_all(v.to_string().as_bytes())?;
    // Sur le disque avant de prendre la place de l'ancien : une coupure de courant laisse l'un ou l'autre.
    f.sync_all()?;
    fs::rename(tmp, dir.join(name))?;
    sync_dir(dir);
    Ok(())
}

/// Un nouveau nom dans un dossier n'est sûr qu'une fois le dossier écrit.
fn sync_dir(dir: &Path) {
    let _ = File::open(dir).and_then(|d| d.sync_all());
}

/// Fichier de comptes ou d'appareils. Illisible : mieux vaut s'arrêter que repartir de zéro et l'écraser.
fn load(dir: &Path, name: &str) -> Map<String, Value> {
    let text = match fs::read_to_string(dir.join(name)) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Map::new(),
        Err(e) => panic!("{name} illisible : {e}"),
    };
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("{name} abîmé : {e}"))
}

/// Relit un journal. Une dernière ligne coupée (arrêt brutal) est retirée : la suivante s'y collerait.
fn read_log(p: &Path) -> std::io::Result<Space> {
    let mut sp = Space::default();
    let (mut r, mut line, mut end) = (BufReader::new(File::open(p)?), Vec::new(), 0);
    loop {
        line.clear();
        let n = r.read_until(b'\n', &mut line)?;
        end += n as u64;
        if line.last() != Some(&b'\n') {
            break;
        }
        let at = sp.disk;
        sp.disk = end;
        let Ok(v) = serde_json::from_slice::<Value>(&line) else { continue };
        let (Some(seq), Some(blob)) = (v["seq"].as_u64(), v["blob"].as_str()) else { continue };
        sp.size += blob.len();
        sp.last = v["t"].as_i64().unwrap_or(sp.last);
        sp.log.push(Entry { seq, at, len: n - 1 });
    }
    if end > sp.disk {
        eprintln!("{} : dernière ligne coupée, retirée", p.display());
        let f = OpenOptions::new().write(true).open(p)?;
        f.set_len(sp.disk)?;
        f.sync_all()?;
    }
    Ok(sp)
}

/// Ajoute une ligne à un journal de `disk` octets. Ce qu'un essai raté a pu laisser après est retiré d'abord.
fn append(dir: &Path, name: &str, disk: u64, line: &[u8]) -> std::io::Result<()> {
    let mut f = OpenOptions::new().create(true).append(true).open(dir.join(name))?;
    let len = f.metadata()?.len();
    if len < disk {
        return Err(std::io::Error::other("journal plus court que prévu"));
    }
    if len > disk {
        f.set_len(disk)?;
    }
    let done = f.write_all(line).and_then(|_| f.sync_data());
    if done.is_err() {
        let _ = f.set_len(disk);
    } else if disk == 0 {
        sync_dir(dir);
    }
    done
}

/// Écrit un journal entier (lignes complètes) sous ce nom, et le relit.
fn write_log(dir: &Path, name: &str, lines: impl Iterator<Item = std::io::Result<Vec<u8>>>) -> std::io::Result<Space> {
    let tmp = dir.join(format!("{name}.tmp"));
    let done = (|| {
        let mut f = std::io::BufWriter::new(File::create(&tmp)?);
        for l in lines {
            f.write_all(&l?)?;
        }
        f.into_inner().map_err(|e| e.into_error())?.sync_all()?;
        let sp = read_log(&tmp)?;
        fs::rename(&tmp, dir.join(name))?;
        sync_dir(dir);
        Ok(sp)
    })();
    if done.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    done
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

/// Fichiers envoyés au téléphone : `/v1/files/<id>/<n>` (un morceau chiffré) et `/v1/files/<id>` (à effacer).
fn files(root: &Path, method: &str, rest: &str, space: &str, body: &[u8]) -> Reply {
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
            let (new, mine) = (body.len() as u64, folder_size(&dir));
            let all: u64 = fs::read_dir(root).into_iter().flatten().flatten().map(|d| folder_size(&d.path())).sum();
            if mine + new > if all > MAX_ALL_FILES / 2 { FAIR_FILES } else { MAX_FILES } {
                return error(507, "trop de fichiers attendent déjà le téléphone");
            }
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
            Ok(b) => bytes(b),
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

/// Ce que demande une requête : une réponse tout de suite, ou une attente de nouveaux blocs.
enum Route {
    Now(Reply),
    /// `mail` : dernière version connue des amis et messages ; absent, l'appareil n'en veut pas (téléphone, vieux dock)
    /// `key` : empreinte du jeton, revérifiée à chaque réveil
    /// `live` : dernier bloc éphémère reçu ; absent, de même (voir `live.rs`)
    Wait { key: String, me: Device, since: u64, wait: u64, mail: Option<u64>, live: Option<u64> },
    /// fichier entre amis : traité hors de l'état commun, qui ne reste pas bloqué pendant l'attente
    Pass(pass::Ask),
    /// fichiers du téléphone : dossier de tous, espace, suite de l'adresse. Hors de l'état commun aussi : le disque
    /// ne fait attendre personne
    Files(PathBuf, String, String),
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
            live: live::Live::default(),
            conns: gate::Gate::new(MAX_CONNS_IP, MAX_CONNS),
            room: gate::Gate::new(MAX_ROOM, MAX_ALL_ROOM),
        };
        for (e, a) in load(dir, "accounts.json") {
            let g = |k: &str| a[k].as_str().unwrap_or("").to_string();
            let acc = Account {
                space: g("space"),
                salt: g("salt"),
                check: g("check"),
                created: a["created"].as_i64().unwrap_or(0),
                revoked: a["revoked"].as_bool().unwrap_or(false),
                gen: a["gen"].as_u64().unwrap_or(0),
                friends: g("friends"),
            };
            s.accounts.insert(e, acc);
        }
        for (h, d) in load(dir, "devices.json") {
            let g = |k: &str| d[k].as_str().unwrap_or("").to_string();
            let dev = Device { space: g("space"), id: g("id"), name: g("name"), created: d["created"].as_i64().unwrap_or(0) };
            s.devices.insert(h, dev);
        }
        for e in fs::read_dir(dir).into_iter().flatten().flatten() {
            let p = e.path();
            if p.extension().and_then(|e| e.to_str()) != Some("log") {
                continue;
            }
            let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("");
            let (id, gen) = stem.split_once('-').map_or((stem, Some(0)), |(i, g)| (i, g.parse().ok()));
            let (true, Some(gen)) = (valid_id(id), gen) else { continue };
            let now = s.accounts.values().find(|a| a.space == id).map_or(0, |a| a.gen);
            if gen != now {
                // Reste d'un changement de clé : l'ancien journal, ou un nouveau jamais mis en place.
                eprintln!("{stem}.log : journal remplacé, retiré");
                let _ = fs::remove_file(&p);
                continue;
            }
            let sp = read_log(&p).unwrap_or_else(|e| panic!("journal {id} illisible : {e}"));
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
                let v = json!({"space": a.space, "salt": a.salt, "check": a.check, "created": a.created, "revoked": a.revoked, "gen": a.gen, "friends": a.friends});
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
        self.accounts.insert(email.clone(), Account { space: space.clone(), salt, check, created: now_ms(), revoked: false, gen: 0, friends: String::new() });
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

    /// Trop d'échecs récents pour cette adresse IP ou ce compte ?
    fn locked(&mut self, email: &str, from: &str) -> bool {
        let limits = [(format!("{from} {email}"), FAILS_PER_QUARTER), (from.to_string(), FAILS_IP), (email.to_string(), FAILS_ACCOUNT)];
        limits.iter().any(|(k, max)| self.fails.get_mut(k).is_some_and(|l| recent(l, QUARTER) >= *max))
    }
    fn failed(&mut self, email: &str, from: &str) {
        for k in [format!("{from} {email}"), from.to_string(), email.to_string()] {
            self.fails.entry(k).or_default().push(now_ms());
        }
    }

    /// Connexion d'un nouvel appareil à un compte existant.
    fn login(&mut self, body: &Value, from: &str) -> Reply {
        let (Some(email), Some(proof)) = (email(&body["email"]), proof(&body["auth"])) else {
            return error(400, "adresse e-mail invalide");
        };
        if self.locked(&email, from) {
            return error(429, "trop d'essais, réessaie dans un quart d'heure");
        }
        let (space, friends) = match self.accounts.get(&email) {
            Some(a) if a.revoked => return error(403, "ce compte a été désactivé"),
            Some(a) if hash(&(a.salt.clone() + &proof)) == a.check => (a.space.clone(), a.friends.clone()),
            _ => {
                self.failed(&email, from);
                return error(401, "e-mail ou mot de passe incorrect");
            }
        };
        self.fails.remove(&format!("{from} {email}"));
        match self.add_device(&space, body["name"].as_str().unwrap_or("")) {
            Ok(t) if friends.is_empty() => reply(200, json!({"space": space, "token": t})),
            Ok(t) => reply(200, json!({"space": space, "token": t, "friends": friends})),
            Err(r) => r,
        }
    }

    fn log_file(&self, space: &str) -> String {
        log_name(space, self.accounts.values().find(|a| a.space == space).map_or(0, |a| a.gen))
    }

    /// Nouveau mot de passe, donc nouvelle clé : l'appareil renvoie tout, rechiffré. L'ancien journal est remplacé
    /// et les autres appareils sont déconnectés. Coupé en route : soit rien n'a changé pour le compte, soit tout.
    fn rekey(&mut self, me: &Device, body: &Value, from: &str) -> Reply {
        let (Some(old), Some(new)) = (proof(&body["auth"]), proof(&body["new"])) else { return error(400, "demande incomplète") };
        let blobs: Vec<&str> = body["blobs"].as_array().into_iter().flatten().filter_map(Value::as_str).filter(|b| !b.is_empty()).collect();
        let friends = body["friends"].as_str().unwrap_or("");
        if friends.is_empty() || friends.len() > 1024 {
            return error(400, "demande incomplète");
        }
        let Some((mail, mut acc)) = self.accounts.iter().find(|(_, a)| a.space == me.space).map(|(e, a)| (e.clone(), a.clone())) else {
            return error(404, "compte inconnu");
        };
        if self.locked(&mail, from) {
            return error(429, "trop d'essais, réessaie dans un quart d'heure");
        }
        if hash(&(acc.salt.clone() + &old)) != acc.check {
            self.failed(&mail, from);
            // Pas 401 ni 403 : l'appareil, lui, a toujours accès.
            return error(400, "mot de passe actuel incorrect");
        }
        let head = self.head(&me.space);
        if body["upto"].as_u64() != Some(head) {
            return error(409, "des changements viennent d'arriver, réessaie");
        }
        if head > 0 && blobs.is_empty() {
            return error(400, "demande incomplète");
        }
        let t = now_ms();
        let line = |(i, b): (usize, &&str)| Ok((json!({"seq": head + 1 + i as u64, "dev": me.id, "blob": b, "t": t}).to_string() + "\n").into_bytes());
        let (before, name) = (self.log_file(&me.space), log_name(&me.space, acc.gen + 1));
        let mut sp = match write_log(&self.dir, &name, blobs.iter().enumerate().map(line)) {
            Ok(sp) => sp,
            Err(e) => {
                eprintln!("Changement de clé : {e}");
                return error(500, "enregistrement impossible");
            }
        };
        // Les autres d'abord : ils ne doivent jamais lire ni écrire avec l'ancienne clé dans le nouveau journal.
        // Celui-ci change de jeton : un envoi déjà en route, chiffré avec l'ancienne clé, n'entrera pas non plus.
        let (others, token) = (self.devices.clone(), random_hex(16));
        self.devices.retain(|_, d| d.space != me.space);
        self.devices.insert(hash(&token), me.clone());
        acc.salt = random_hex(16);
        acc.check = hash(&(acc.salt.clone() + &new));
        acc.gen += 1;
        acc.friends = friends.into();
        let was = self.accounts.insert(mail.clone(), acc);
        if self.save_devices().and_then(|_| self.save_accounts()).is_err() {
            self.accounts.extend(was.map(|a| (mail, a)));
            self.devices = others;
            let _ = self.save_devices();
            let _ = fs::remove_file(self.dir.join(name));
            return error(500, "enregistrement impossible");
        }
        sp.sends = self.spaces.get(&me.space).map_or((0, 0), |s| s.sends);
        self.spaces.insert(me.space.clone(), sp);
        let _ = fs::remove_file(self.dir.join(before));
        // Chiffrés avec l'ancienne clé : plus personne ne pourra les lire.
        let _ = fs::remove_dir_all(self.dir.join("files").join(&me.space));
        self.live.forget(&me.space);
        reply(200, json!({"token": token}))
    }

    /// Oublie les blocs jusqu'à `upto` : l'appareil vient d'en renvoyer l'essentiel, plus loin dans le journal.
    fn trim(&mut self, space: &str, upto: u64) -> Reply {
        let name = self.log_file(space);
        let Some(sp) = self.spaces.get(space) else { return error(400, "rien à retirer") };
        // Le dernier reste toujours : la numérotation en repart.
        if upto >= sp.log.last().map_or(0, |e| e.seq) {
            return error(400, "rien à retirer");
        }
        let start = sp.log.partition_point(|e| e.seq <= upto);
        let sends = sp.sends;
        let done = File::open(self.dir.join(&name)).and_then(|mut f| {
            let lines = sp.log[start..].iter().map(|e| {
                let mut l = vec![0; e.len + 1];
                f.seek(SeekFrom::Start(e.at))?;
                f.read_exact(&mut l)?;
                Ok(l)
            });
            write_log(&self.dir, &name, lines)
        });
        match done {
            Ok(mut new) => {
                new.sends = sends;
                self.spaces.insert(space.into(), new);
                reply(200, json!({"ok": true}))
            }
            Err(e) => {
                eprintln!("Journal {space} non raccourci : {e}");
                error(500, "enregistrement impossible")
            }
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
                self.live.forget(&space);
                self.devices.retain(|_, d| d.space != space);
            }
            ("POST", "/v1/admin/allow") => a.revoked = false,
            ("POST", "/v1/admin/delete") => {
                let log = self.log_file(&space);
                self.accounts.remove(&email);
                self.devices.retain(|_, d| d.space != space);
                self.spaces.remove(&space);
                self.live.forget(&space);
                let _ = fs::remove_file(self.dir.join(log));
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

    /// Départ des clés d'amis, chiffré par le dock : gardé s'il va avec la clé publiée. Une réponse seulement en cas d'erreur.
    fn keep_seal(&mut self, space: &str, body: &Value) -> Option<Reply> {
        let seal = body["seal"].as_str().filter(|s| !s.is_empty() && s.len() <= 1024)?;
        if !body["key"].as_str()?.eq_ignore_ascii_case(self.social.key(space)) {
            return None;
        }
        let acc = self.accounts.values_mut().find(|a| a.space == space)?;
        if acc.friends == seal {
            return None;
        }
        let was = std::mem::replace(&mut acc.friends, seal.into());
        if self.save_accounts().is_ok() {
            return None;
        }
        // Le dock voit qu'il manque et le renvoie.
        self.accounts.values_mut().filter(|a| a.space == space).for_each(|a| a.friends = was.clone());
        Some(error(500, "enregistrement impossible"))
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
            ("POST", "/v1/login") => return now(self.login(&body, r.from.as_deref().unwrap_or(""))),
            (_, p) if p.starts_with("/v1/admin/") => {
                // Seulement depuis le serveur même (pas par Caddy), avec la clé d'administration.
                let ok = r.local && r.from.is_none() && !token.is_empty() && hash(token) == hash(&self.admin);
                return now(if ok { self.admin(method, path, &body) } else { error(404, "inconnu") });
            }
            _ => {}
        }
        let Some(me) = self.device(token) else { return now(error(401, "jeton inconnu")) };
        if let Some(rest) = path.strip_prefix("/v1/files/") {
            return Route::Files(self.dir.join("files"), me.space, rest.into());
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
            if (method, path) == ("PUT", "/v1/profile") && r.status == 200 {
                return now(self.keep_seal(&me.space, &body).unwrap_or(r));
            }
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
            ("POST", "/v1/rekey") => now(self.rekey(&me, &body, r.from.as_deref().unwrap_or(""))),
            ("DELETE", "/v1/changes") => now(match param("upto").parse() {
                Ok(n) => self.trim(&me.space, n),
                Err(_) => error(400, "numéro manquant"),
            }),
            ("POST", "/v1/changes") => {
                let Some(blob) = body["blob"].as_str().filter(|b| !b.is_empty()) else {
                    return now(error(400, "bloc manquant"));
                };
                let all: u64 = self.spaces.values().map(|s| s.disk).sum();
                let name = self.log_file(&me.space);
                let (sp, t) = (self.spaces.entry(me.space.clone()).or_default(), now_ms());
                if sp.size + blob.len() > MAX_SPACE {
                    return now(error(507, "espace plein"));
                }
                if t - sp.sends.0 >= SENDS_WINDOW {
                    sp.sends = (t, 0);
                }
                if sp.sends.1 >= MAX_SENDS {
                    return now(error(429, "trop de changements à la fois, réessaie dans quelques minutes"));
                }
                let seq = sp.log.last().map_or(0, |e| e.seq) + 1;
                let line = json!({"seq": seq, "dev": me.id, "blob": blob, "t": t}).to_string() + "\n";
                if all + line.len() as u64 > MAX_ALL_SPACES {
                    return now(error(507, "le serveur est plein, réessaie plus tard"));
                }
                if let Err(e) = append(&self.dir, &name, sp.disk, line.as_bytes()) {
                    eprintln!("Journal {} : {e}", me.space);
                    return now(error(500, "enregistrement impossible"));
                }
                sp.log.push(Entry { seq, at: sp.disk, len: line.len() - 1 });
                sp.disk += line.len() as u64;
                sp.size += blob.len();
                sp.sends.1 += 1;
                sp.last = t;
                now(reply(200, json!({"seq": seq})))
            }
            ("POST", "/v1/live") => now(self.live.post(&me.space, &me.id, &body)),
            ("GET", "/v1/changes") => {
                let since = param("since").parse().unwrap_or(0);
                let wait = param("wait").parse::<u64>().unwrap_or(0).min(MAX_WAIT);
                let (mail, live) = (param("mail").parse().ok(), param("live").parse().ok());
                Route::Wait { key: hash(token), me, since, wait, mail, live }
            }
            _ => now(error(404, "inconnu")),
        }
    }

    /// Blocs après `since`, dans la limite d'une réponse ; `None` s'il n'y en a pas.
    fn blocks(&self, space: &str, since: u64) -> Option<Reply> {
        let sp = self.spaces.get(space)?;
        let last = sp.log.last().map_or(0, |e| e.seq);
        // Le journal a été perdu ou remis à zéro : l'appareil repart du début.
        let since = if since > last { 0 } else { since };
        let start = sp.log.partition_point(|e| e.seq <= since);
        if start == sp.log.len() {
            return None;
        }
        let (mut lines, mut size, mut upto) = (Vec::new(), 0, since);
        for e in &sp.log[start..] {
            if !lines.is_empty() && size + e.len > MAX_REPLY {
                break;
            }
            size += e.len;
            upto = e.seq;
            lines.push((e.at, e.len));
        }
        let file = match File::open(self.dir.join(self.log_file(space))) {
            Ok(f) => f,
            Err(e) => {
                eprintln!("Journal {space} : {e}");
                return Some(error(500, "lecture impossible"));
            }
        };
        // `log` : taille du journal, pour qu'un appareil sache quand le raccourcir.
        let mut r = reply(200, json!({"last": upto, "log": sp.disk}));
        r.blocks = Some(Blocks { file, lines });
        Some(r)
    }

    /// Les mêmes, déjà lus.
    #[cfg(test)]
    fn changes(&self, space: &str, since: u64) -> Option<Reply> {
        let mut r = self.blocks(space, since)?;
        Some(reply(200, serde_json::from_slice(&r.blocks.as_mut().unwrap().read(&r.body).unwrap()).unwrap()))
    }

    /// Ce qu'il y a de neuf pour un appareil : des blocs, ses amis et messages s'ils ont changé depuis `mail`, et les
    /// blocs éphémères des autres appareils depuis `live`.
    fn news(&self, me: &Device, since: u64, mail: Option<u64>, live: Option<u64>) -> Option<Reply> {
        let space = me.space.as_str();
        let social = mail.is_some_and(|m| m != self.social.version(space)).then(|| {
            let mut v = self.social.view(space);
            v["seal"] = self.accounts.values().find(|a| a.space == space).map_or("", |a| &a.friends).into();
            v
        });
        let blocks = self.blocks(space, since);
        let live = live.and_then(|n| self.live.after(space, &me.id, n));
        if social.is_none() && live.is_none() {
            return blocks;
        }
        let mut r = blocks.unwrap_or_else(|| self.nothing(space));
        for (k, v) in [("social", social), ("live", live)] {
            if let Some(v) = v {
                r.body[k] = v;
            }
        }
        Some(r)
    }

    fn nothing(&self, space: &str) -> Reply {
        reply(200, json!({"items": [], "last": self.head(space)}))
    }

    /// Oublie les vieux compteurs : leurs clés (adresses IP, e-mails) sont choisies par n'importe qui.
    fn tidy(&mut self) {
        self.signups.retain(|_, l| recent(l, HOUR) > 0);
        self.fails.retain(|_, l| recent(l, QUARTER) > 0);
        self.social.purge();
    }

    fn head(&self, space: &str) -> u64 {
        self.spaces.get(space).and_then(|s| s.log.last()).map_or(0, |e| e.seq)
    }
}

type Shared = Arc<(Mutex<State>, Condvar)>;

/// Lit ce qui arrive, sans dépasser `end` : un client qui donne un octet de temps en temps ne garde pas sa place.
fn read_some(s: &mut TcpStream, part: &mut [u8], end: Instant) -> Result<usize, u16> {
    let left = end.saturating_duration_since(Instant::now());
    if left.is_zero() || s.set_read_timeout(Some(left)).is_err() {
        return Err(408);
    }
    match s.read(part) {
        Ok(0) => Err(400),
        Ok(n) => Ok(n),
        Err(_) => Err(408),
    }
}

fn write_all(s: &mut TcpStream, mut b: &[u8], end: Instant) -> std::io::Result<()> {
    while !b.is_empty() {
        let left = end.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(std::io::ErrorKind::TimedOut.into());
        }
        s.set_write_timeout(Some(left))?;
        match s.write(b)? {
            0 => return Err(std::io::ErrorKind::WriteZero.into()),
            n => b = &b[n..],
        }
    }
    Ok(())
}

/// Temps laissé pour `len` octets.
fn time_for(len: usize) -> Instant {
    Instant::now() + DATA_TIME + Duration::from_secs((len / MIN_RATE) as u64)
}

/// Client vu par les limites : en IPv6, tout le réseau /64, qu'un même abonné parcourt librement.
fn source(ip: &str) -> String {
    match ip.parse::<IpAddr>().map(|a| a.to_canonical()) {
        Ok(IpAddr::V6(a)) => {
            let g = a.segments();
            format!("{:x}:{:x}:{:x}:{:x}::/64", g[0], g[1], g[2], g[3])
        }
        Ok(a) => a.to_string(),
        Err(_) => ip.chars().take(64).collect(),
    }
}

/// Lit les en-têtes ; `body` n'a que le début du corps, dont la longueur annoncée est rendue à part.
fn read_head(s: &mut TcpStream) -> Result<(Req, usize), u16> {
    let end = Instant::now() + HEAD_TIME;
    let mut buf = Vec::new();
    let mut part = [0u8; 8192];
    let head_end = loop {
        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break i;
        }
        if buf.len() > 32 << 10 {
            return Err(431);
        }
        let n = read_some(s, &mut part, end)?;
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
            "x-forwarded-for" => from = Some(source(v.split(',').next().unwrap_or("").trim())),
            "transfer-encoding" => return Err(411),
            _ => {}
        }
    }
    let body = buf[head_end + 4..].to_vec();
    let local = s.peer_addr().is_ok_and(|a| a.ip().is_loopback());
    Ok((Req { method, target, token, body, from, local }, len))
}

fn read_body(s: &mut TcpStream, body: &mut Vec<u8>, len: usize) -> Result<(), u16> {
    let end = time_for(len);
    let mut part = [0u8; 8192];
    body.reserve_exact(len.saturating_sub(body.len()));
    while body.len() < len {
        let n = read_some(s, &mut part, end)?;
        body.extend_from_slice(&part[..n]);
    }
    body.truncate(len);
    Ok(())
}

/// Refus avant d'avoir lu le corps. Le reste est jeté un moment : fermer tout de suite couperait la réponse en route.
fn refuse(s: &mut TcpStream, r: Reply) {
    write_reply(s, &r);
    let _ = s.shutdown(std::net::Shutdown::Write);
    let end = Instant::now() + Duration::from_secs(5);
    let (mut part, mut left) = ([0u8; 8192], MAX_BODY);
    while let Ok(n) = read_some(s, &mut part, end) {
        left = left.saturating_sub(n);
        if left == 0 {
            break;
        }
    }
}

fn write_reply(s: &mut TcpStream, r: &Reply) {
    let text;
    let (kind, body) = match &r.raw {
        Some(b) => ("application/octet-stream", b.as_slice()),
        None => {
            text = r.body.to_string() + "\n";
            ("application/json", text.as_bytes())
        }
    };
    send(s, r.status, kind, body);
}

fn send(s: &mut TcpStream, status: u16, kind: &str, body: &[u8]) {
    let reason = match status {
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
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let end = time_for(body.len());
    let _ = write_all(s, head.as_bytes(), end).and_then(|_| write_all(s, body, end));
}

/// Envoie la réponse ; ce qu'elle prend en mémoire compte pour l'espace jusqu'à la fin.
fn answer(s: &mut TcpStream, mut r: Reply, space: Option<&str>, room: &Arc<gate::Gate>) {
    let size = r.blocks.as_ref().map_or(0, Blocks::size) + r.raw.as_ref().map_or(0, Vec::len);
    let _held = match space.filter(|_| size > 0) {
        None => None,
        Some(sp) => match room.take(sp, size) {
            None => return write_reply(s, &error(503, "trop de transferts à la fois, réessaie")),
            held => held,
        },
    };
    let Some(b) = &mut r.blocks else { return write_reply(s, &r) };
    // Lu ici, hors de l'état commun : un gros rattrapage ne fait attendre personne.
    match b.read(&r.body) {
        Ok(text) => send(s, r.status, "application/json", &text),
        Err(e) => {
            eprintln!("Lecture d'un journal : {e}");
            write_reply(s, &error(500, "lecture impossible"))
        }
    }
}

fn serve(mut s: TcpStream, shared: Shared) {
    let (mut req, len) = match read_head(&mut s) {
        Ok(r) => r,
        Err(code) => return write_reply(&mut s, &error(code, "requête illisible")),
    };
    let (lock, cv) = &*shared;
    // Qui parle, avant de garder quoi que ce soit de plus.
    let (space, conns, room) = {
        let st = lock.lock().unwrap_or_else(|e| e.into_inner());
        (st.device(&req.token).map(|d| d.space), st.conns.clone(), st.room.clone())
    };
    let seat = req.from.as_deref().map(|ip| conns.take(ip, 1));
    if matches!(seat, Some(None)) {
        return refuse(&mut s, error(429, "trop de connexions à la fois"));
    }
    if len > MAX_BODY {
        return refuse(&mut s, error(413, "requête trop grosse"));
    }
    if space.is_none() && len > MAX_SMALL {
        return refuse(&mut s, error(401, "jeton inconnu"));
    }
    let body_room = space.as_deref().map(|sp| room.take(sp, len));
    if matches!(body_room, Some(None)) {
        return refuse(&mut s, error(503, "trop de transferts à la fois, réessaie"));
    }
    if let Err(code) = read_body(&mut s, &mut req.body, len) {
        return write_reply(&mut s, &error(code, "requête illisible"));
    }
    let (method, target) = (req.method.as_str(), req.target.as_str());
    let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
    let r = match st.route(&req) {
        Route::Pass(ask) => {
            let pass = st.pass.clone();
            drop(st);
            let r = pass.serve(ask, req.body);
            return answer(&mut s, r, space.as_deref(), &room);
        }
        Route::Files(root, space, rest) => {
            drop(st);
            let r = files(&root, method, &rest, &space, &req.body);
            if r.status >= 400 && r.status != 404 {
                eprintln!("{method} /v1/files → {}", r.status);
            }
            return answer(&mut s, r, Some(&space), &room);
        }
        Route::Now(r) => {
            if method != "GET" && r.status == 200 {
                cv.notify_all();
            }
            r
        }
        Route::Wait { key, me, since, wait, mail, live } => {
            let end = Instant::now() + Duration::from_secs(wait);
            if live.is_some() {
                st.live.listen(&me.space, &me.id, true);
            }
            let r = loop {
                // Retiré ou révoqué pendant l'attente : plus rien ne lui est donné.
                if !st.devices.contains_key(&key) {
                    break error(401, "jeton inconnu");
                }
                if let Some(r) = st.news(&me, since, mail, live) {
                    break r;
                }
                let left = end.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    break st.nothing(&me.space);
                }
                st = cv.wait_timeout(st, left).unwrap_or_else(|e| e.into_inner()).0;
            };
            if live.is_some() {
                st.live.listen(&me.space, &me.id, false);
            }
            r
        }
    };
    drop(st);
    if r.status >= 400 && r.status != 404 {
        eprintln!("{method} {} → {}", target.split('?').next().unwrap_or(""), r.status);
    }
    answer(&mut s, r, space.as_deref(), &room);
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
        tidy.0.lock().unwrap_or_else(|e| e.into_inner()).tidy();
        std::thread::sleep(Duration::from_secs(3600));
    });
    let pass = shared.0.lock().unwrap_or_else(|e| e.into_inner()).pass.clone();
    let live = shared.clone();
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_secs(30));
        pass.purge();
        live.0.lock().unwrap_or_else(|e| e.into_inner()).live.purge();
    });
    let listener = TcpListener::bind(&addr).expect("adresse d'écoute indisponible");
    let seats = gate::Gate::new(MAX_CONNS, MAX_CONNS);
    for s in listener.incoming() {
        // Plus de descripteurs libres : l'erreur revient aussitôt, sans cette pause la boucle tournerait à vide.
        let Ok(s) = s else {
            std::thread::sleep(Duration::from_millis(50));
            continue;
        };
        let Some(seat) = seats.take("", 1) else { continue };
        let shared = shared.clone();
        let _ = std::thread::Builder::new().spawn(move || {
            let _seat = seat;
            serve(s, shared)
        });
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
            Route::Files(..) => panic!("fichier inattendu"),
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
    fn canal_ephemere() {
        let (mut s, dir) = state();
        let b = signup(&mut s, "a@x.fr", A).body;
        let (space, pc) = (b["space"].as_str().unwrap().to_string(), b["token"].as_str().unwrap().to_string());
        let tel = go(&mut s, "POST", "/v1/devices", &pc, json!({"name": "tel"})).body["token"].as_str().unwrap().to_string();
        let other = signup(&mut s, "b@x.fr", A).body["token"].as_str().unwrap().to_string();
        let send = |s: &mut State| go(s, "POST", "/v1/live", &tel, json!({"blob": "secret482913"}));
        let news = |s: &State, tok: &str, live| s.news(&s.device(tok).unwrap(), 0, None, live).map(|r| r.body);

        assert_eq!(go(&mut s, "POST", "/v1/live", "", json!({"blob": "x"})).status, 401);
        let n = send(&mut s).body["n"].as_u64().unwrap();
        let v = news(&s, &pc, Some(0)).unwrap();
        assert_eq!((&v["live"]["items"][0]["blob"], &v["live"]["n"], &v["last"]), (&json!("secret482913"), &json!(n), &json!(0)));
        // Déjà reçu, autre compte, celui qui l'a envoyé, ancienne appli : rien.
        assert!(news(&s, &pc, Some(n)).is_none() && news(&s, &other, Some(0)).is_none());
        assert!(news(&s, &tel, Some(0)).is_none() && news(&s, &pc, None).is_none());
        // Avec un bloc du journal, les deux arrivent ensemble.
        go(&mut s, "POST", "/v1/changes", &tel, json!({"blob": "journal"}));
        let v = s.news(&s.device(&pc).unwrap(), 0, None, Some(0)).map(|mut r| {
            let text = r.blocks.as_mut().unwrap().read(&r.body).unwrap();
            serde_json::from_slice::<Value>(&text).unwrap()
        });
        let v = v.unwrap();
        assert_eq!((&v["items"][0]["blob"], &v["live"]["items"][0]["blob"]), (&json!("journal"), &json!("secret482913")));
        // Rien sur le disque, rien après un redémarrage.
        for f in fs::read_dir(&dir).unwrap().flatten().filter(|f| f.path().is_file()) {
            assert!(!fs::read_to_string(f.path()).unwrap().contains("secret482913"), "{:?}", f.path());
        }
        assert!(State::open(&dir, 50).live.after(&space, "", 0).is_none());
        // Accès coupé : les blocs partent avec.
        assert_eq!(admin(&mut s, "POST", "/v1/admin/revoke", json!({"email": "a@x.fr"})).status, 200);
        assert!(s.live.after(&space, "", 0).is_none());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn journal_apres_une_coupure() {
        let (mut s, dir) = state();
        let b = signup(&mut s, "a@x.fr", A).body;
        let (space, tok) = (b["space"].as_str().unwrap().to_string(), b["token"].as_str().unwrap().to_string());
        let put = |s: &mut State, blob: &str| go(s, "POST", "/v1/changes", &tok, json!({"blob": blob}));
        let blobs = |s: &State| -> Vec<String> {
            let r = s.changes(&space, 0).unwrap().body;
            r["items"].as_array().unwrap().iter().map(|i| format!("{}{}", i["seq"], i["blob"].as_str().unwrap())).collect()
        };
        for x in ["a", "b", "c"] {
            put(&mut s, x);
        }
        // Coupé au milieu de la dernière ligne : elle disparaît, les suivantes restent.
        let log = dir.join(format!("{space}.log"));
        let cut = |n: u64| OpenOptions::new().write(true).open(&log).unwrap().set_len(fs::metadata(&log).unwrap().len() - n).unwrap();
        cut(5);
        let mut s = State::open(&dir, 50);
        assert_eq!(blobs(&s), ["1a", "2b"]);
        assert_eq!(put(&mut s, "d").body["seq"], 3);
        put(&mut s, "e");
        assert_eq!(blobs(&s), ["1a", "2b", "3d", "4e"]);
        let mut s = State::open(&dir, 50);
        assert_eq!(blobs(&s), ["1a", "2b", "3d", "4e"]);
        // Reste d'une écriture ratée, relais en marche.
        OpenOptions::new().append(true).open(&log).unwrap().write_all(b"{\"seq\":5,\"bl").unwrap();
        put(&mut s, "f");
        assert_eq!(blobs(&State::open(&dir, 50)), ["1a", "2b", "3d", "4e", "5f"]);
        // Journal raccourci dans son dos : refusé, plutôt que mal rangé.
        cut(3);
        assert_eq!(put(&mut s, "g").status, 500);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn journal_raccourci() {
        let (mut s, dir) = state();
        let b = signup(&mut s, "a@x.fr", A).body;
        let (space, tok) = (b["space"].as_str().unwrap().to_string(), b["token"].as_str().unwrap().to_string());
        let put = |s: &mut State, blob: &str| go(s, "POST", "/v1/changes", &tok, json!({"blob": blob}));
        let cut = |s: &mut State, n: u64| go(s, "DELETE", &format!("/v1/changes?upto={n}"), &tok, Value::Null).status;
        assert_eq!(cut(&mut s, 0), 400);
        for x in ["a", "b", "c", "d"] {
            put(&mut s, x);
        }
        // Une réponse déjà préparée se lit encore après.
        let mut early = s.blocks(&space, 0).unwrap();
        assert_eq!(cut(&mut s, 4), 400, "le dernier reste");
        assert_eq!(cut(&mut s, 2), 200);
        let text = early.blocks.as_mut().unwrap().read(&early.body).unwrap();
        assert_eq!(serde_json::from_slice::<Value>(&text).unwrap()["items"].as_array().unwrap().len(), 4);
        put(&mut s, "e");
        for s in [&s, &State::open(&dir, 50)] {
            let r = s.changes(&space, 0).unwrap().body;
            let l: Vec<String> = r["items"].as_array().unwrap().iter().map(|i| format!("{}{}", i["seq"], i["blob"].as_str().unwrap())).collect();
            assert_eq!(l, ["3c", "4d", "5e"]);
            assert_eq!((r["last"].as_u64(), r["log"].as_u64()), (Some(5), Some(fs::metadata(dir.join(format!("{space}.log"))).unwrap().len())));
            assert_eq!(s.spaces[&space].size, 3);
        }
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn nouveau_mot_de_passe() {
        let (mut s, dir) = state();
        let b = signup(&mut s, "a@x.fr", A).body;
        let (space, pc) = (b["space"].as_str().unwrap().to_string(), b["token"].as_str().unwrap().to_string());
        let tel = go(&mut s, "POST", "/v1/devices", &pc, json!({"name": "tel"})).body["token"].as_str().unwrap().to_string();
        for x in ["a", "b", "c"] {
            go(&mut s, "POST", "/v1/changes", &pc, json!({"blob": x}));
        }
        let ask = |s: &mut State, auth: &str, upto: u64| go(s, "POST", "/v1/rekey", &pc, json!({"auth": auth, "new": B, "upto": upto, "blobs": ["neuf"], "friends": "f"}));
        // Mauvais mot de passe, ou changements arrivés entre-temps : rien ne bouge.
        assert_eq!((ask(&mut s, B, 3).status, ask(&mut s, A, 2).status), (400, 409));
        assert_eq!(State::open(&dir, 50).changes(&space, 0).unwrap().body["last"], 3);
        let done = ask(&mut s, A, 3);
        assert_eq!(done.status, 200);
        for old in [&tel, &pc] {
            assert_eq!(go(&mut s, "POST", "/v1/changes", old, json!({"blob": "ancienne clé"})).status, 401);
        }
        let pc = done.body["token"].as_str().unwrap().to_string();
        assert!(!dir.join(format!("{space}.log")).exists());
        assert_eq!(go(&mut s, "POST", "/v1/changes", &pc, json!({"blob": "suite"})).body["seq"], 5);
        // Reste d'un essai coupé avant la mise en place : ignoré et retiré.
        fs::write(dir.join(format!("{space}-2.log")), "{\"seq\":9,\"blob\":\"x\"}\n").unwrap();
        let mut s = State::open(&dir, 50);
        assert!(!dir.join(format!("{space}-2.log")).exists());
        let r = s.changes(&space, 3).unwrap().body;
        assert_eq!((r["items"][0]["blob"].as_str(), r["items"][1]["seq"].as_u64(), r["last"].as_u64()), (Some("neuf"), Some(5), Some(5)));
        let login = |s: &mut State, auth: &str| go(s, "POST", "/v1/login", "", json!({"email": "a@x.fr", "auth": auth}));
        assert_eq!(login(&mut s, A).status, 401);
        let r = login(&mut s, B);
        assert_eq!((r.status, r.body["friends"].as_str(), r.body["space"].as_str()), (200, Some("f"), Some(space.as_str())));
        admin(&mut s, "POST", "/v1/admin/delete", json!({"email": "a@x.fr"}));
        assert!(!dir.join(format!("{space}-1.log")).exists());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn comptes_abimes_jamais_ecrases() {
        for name in ["accounts.json", "devices.json"] {
            let (mut s, dir) = state();
            signup(&mut s, "a@x.fr", A);
            let whole = fs::read_to_string(dir.join(name)).unwrap();
            for bad in [&whole[..whole.len() - 3], "", "null"] {
                fs::write(dir.join(name), bad).unwrap();
                assert!(std::panic::catch_unwind(|| State::open(&dir, 50)).is_err(), "{name} : {bad:?}");
                assert_eq!(fs::read_to_string(dir.join(name)).unwrap(), bad);
            }
            fs::write(dir.join(name), whole).unwrap();
            assert_eq!(State::open(&dir, 50).devices.len(), 1);
            let _ = fs::remove_dir_all(dir);
        }
    }

    #[test]
    fn cadence_et_vieux_compteurs() {
        let (mut s, dir) = state();
        let b = signup(&mut s, "a@x.fr", A).body;
        let (space, tok) = (b["space"].as_str().unwrap().to_string(), b["token"].as_str().unwrap().to_string());
        s.spaces.get_mut(&space).unwrap().sends = (now_ms(), MAX_SENDS);
        let put = |s: &mut State| go(s, "POST", "/v1/changes", &tok, json!({"blob": "x"})).status;
        assert_eq!(put(&mut s), 429);
        s.spaces.get_mut(&space).unwrap().sends.0 -= SENDS_WINDOW;
        assert_eq!(put(&mut s), 200);
        s.fails.insert("vieux@x.fr".into(), vec![now_ms() - HOUR]);
        s.fails.insert("neuf@x.fr".into(), vec![now_ms()]);
        s.tidy();
        assert_eq!((s.fails.len(), s.signups.len()), (1, 1));
        assert_eq!(source("2001:db8:1:2:3:4:5:6"), source("2001:db8:1:2::9"));
        assert_eq!((source("::ffff:192.0.2.1"), source("192.0.2.1")), ("192.0.2.1".into(), "192.0.2.1".into()));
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
                Route::Files(root, space, rest) => files(&root, method, &rest, &space, body),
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
        let good = json!({"email": "0@x.fr", "auth": A});
        assert_eq!(go(&mut s, "POST", "/v1/login", "", good.clone()).status, 429);
        // Le propriétaire, lui, entre depuis chez lui ; et cette IP garde droit aux autres comptes.
        assert_eq!(s.login(&good, "198.51.100.1").status, 200);
        assert_eq!(go(&mut s, "POST", "/v1/login", "", json!({"email": "1@x.fr", "auth": A})).status, 200);
        for i in 0..FAILS_IP {
            s.login(&json!({"email": format!("{i}@y.fr"), "auth": B}), "198.51.100.2");
        }
        assert_eq!(s.login(&good, "198.51.100.2").status, 429);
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
        // Même profil : rien ne bouge ; un seul changement de pseudo par jour.
        let v = s.social.version(&sa);
        assert_eq!(set(&mut s, &a, "lea_1", A), 200);
        assert_eq!(s.social.version(&sa), v);
        assert_eq!(set(&mut s, &a, "lea_2", A), 429);
        // Un vieux dock ne remet pas sa clé par-dessus celle du compte.
        assert_eq!(set(&mut s, &a, "lea_1", B), 200);
        assert_eq!(s.social.key(&sa), A);
        assert_eq!(go(&mut s, "PUT", "/v1/profile", "", json!({"pseudo": "zoe", "key": A})).status, 401);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn cle_d_amis_changee() {
        let (mut s, dir) = state();
        let ((sa, a), (sb, b), (sc, c)) = (person(&mut s, "lea"), person(&mut s, "bob"), person(&mut s, "zoe"));
        ask(&mut s, &b, "lea");
        let v = s.social.view(&sa);
        let bob = v["requests"][0]["uid"].as_str().unwrap().to_string();
        assert_eq!(go(&mut s, "POST", &format!("/v1/friends/{bob}/accept"), &a, Value::Null).status, 200);
        ask(&mut s, &c, "lea");
        let zoe = s.social.view(&sa)["requests"][0]["uid"].as_str().unwrap().to_string();
        let put = |s: &mut State, was: &str, proofs: Value| {
            go(s, "PUT", "/v1/profile", &a, json!({"pseudo": "lea", "key": B, "was": was, "seal": "scelle", "proofs": proofs})).status
        };
        // Un ami oublié ne reconnaîtrait plus personne ; une autre clé de départ : rien ne bouge.
        assert_eq!(put(&mut s, A, json!({&bob: "preuve"})), 409);
        assert_eq!((put(&mut s, B, json!({})), s.social.key(&sa)), (200, A));
        assert!(s.accounts["lea@x.fr"].friends.is_empty());
        let ver = s.social.version(&sb);
        assert_eq!((put(&mut s, A, json!({&bob: "preuve", &zoe: "", "x": "y"})), s.social.key(&sa)), (200, B));
        assert!(s.social.version(&sb) > ver);
        let s = State::open(&dir, 50);
        let (vb, vc) = (s.social.view(&sb), s.social.view(&sc));
        assert_eq!((&vb["friends"][0]["key"], &vb["friends"][0]["proof"]), (&json!(B), &json!("preuve")));
        assert!(vc["sent"][0].get("proof").is_none());
        let me = s.news(&s.device(&a).unwrap(), 0, Some(1), None).unwrap();
        assert_eq!((&me.body["social"]["seal"], &me.body["social"]["key"]), (&json!("scelle"), &json!(B)));
        assert_eq!(s.news(&s.device(&b).unwrap(), 0, Some(1), None).unwrap().body["social"]["seal"], "");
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
        // Appareil retiré pendant son attente : il ne reçoit pas ce qui suit.
        let vole = ask("POST", "/v1/devices", &tok, r#"{"name":"vole"}"#)["token"].as_str().unwrap().to_string();
        let waiting = std::thread::spawn(move || ask("GET", "/v1/changes?since=1&wait=20", &vole, ""));
        std::thread::sleep(Duration::from_millis(300));
        let list = ask("GET", "/v1/devices", &tok, "");
        let id = list["devices"].as_array().unwrap().iter().find(|d| d["name"] == "vole").unwrap()["id"].as_str().unwrap().to_string();
        ask("DELETE", &format!("/v1/devices/{id}"), &tok, "");
        ask("POST", "/v1/changes", &tok, r#"{"blob":"apres"}"#);
        assert_eq!(waiting.join().unwrap(), json!({"error": "jeton inconnu"}));
        // Gros corps sans jeton : refusé sur les en-têtes, et la réponse arrive entière.
        assert_eq!(ask("POST", "/v1/changes", "faux", &"x".repeat(3 << 20))["error"], "jeton inconnu");
        assert_eq!(ask("POST", "/v1/changes", &tok, &json!({"blob": "y".repeat(3 << 20)}).to_string())["seq"], 3);
        assert_eq!(ask("GET", "/v1/changes?since=2", &tok, "")["items"][0]["blob"].as_str().unwrap().len(), 3 << 20);
        // Trop de transferts pour un espace : à réessayer, sans gêner les autres.
        let held = shared.0.lock().unwrap().room.clone().take(sp["space"].as_str().unwrap(), MAX_ROOM).unwrap();
        assert!(ask("GET", "/v1/changes?since=0", &tok, "")["error"].is_string());
        assert!(ask("GET", "/v1/devices", &other, "")["error"].is_null());
        drop(held);
        assert_eq!(ask("GET", "/v1/changes?since=0", &tok, "")["last"], 3);
        // Administration refusée quand la requête vient par Caddy.
        let key = shared.0.lock().unwrap().admin.clone();
        assert_eq!(ask("GET", "/v1/admin/accounts", &key, "")["error"], "inconnu");
        let _ = fs::remove_dir_all(dir);
    }
}
