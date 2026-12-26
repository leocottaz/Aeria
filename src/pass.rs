//! Fichiers envoyés en direct à un ami (« Toc toc »). Rien ne part avant son accord, et le relais ne garde rien
//! (`server/src/pass.rs`) : celui qui reçoit demande les morceaux un par un, l'autre les dépose dans l'ordre.
//! Coupure ou dock relancé : la réception reprend après le dernier morceau écrit sur le disque, l'envoi suit.
//!
//! Un dépôt = un envoi (`Bundle`), même à plusieurs fichiers : leurs morceaux se suivent. Le contenu est chiffré avec
//! une clé tirée au hasard pour cet envoi, donnée à l'ami dans la proposition (elle-même chiffrée, voir `friends`).

use crate::feed::{Feed, News as Feeds};
use crate::relay::{self, Account, Event};
use crate::sync;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

/// Fichiers par envoi, taille d'un fichier et de l'envoi, au plus.
const MAX_FILES: usize = 20;
const MAX_FILE: u64 = 100_000_000;
const MAX_SIZE: u64 = 500_000_000;
/// Taille d'un morceau avant chiffrement (le relais en refuse de plus gros).
const PART: u64 = 2 << 20;

#[derive(Clone, PartialEq, Debug)]
pub struct Item {
    pub name: String,
    pub size: u64,
}

/// Ce qui est proposé à un ami.
#[derive(Clone, PartialEq, Debug)]
pub struct Bundle {
    pub id: String,
    pub key: [u8; 32],
    pub files: Vec<Item>,
}

/// Envoi proposé ou en cours, gardé jusqu'à ce que l'ami ait tout reçu ou refusé.
#[derive(Clone, PartialEq, Debug)]
pub struct Out {
    pub bundle: Bundle,
    /// `uid` de l'ami
    pub to: String,
    pub t: i64,
    /// il a accepté
    pub on: bool,
    /// fichiers, et leur date de modification à la proposition
    pub paths: Vec<(PathBuf, i64)>,
}

/// Envoi accepté ici.
#[derive(Clone, PartialEq, Debug)]
pub struct In {
    pub bundle: Bundle,
    pub from: String,
    pub t: i64,
}

fn text(v: &Value, k: &str) -> Option<String> {
    v[k].as_str().map(String::from)
}

impl Bundle {
    pub fn json(&self) -> Value {
        let files: Vec<Value> = self.files.iter().map(|f| json!({"n": f.name, "s": f.size})).collect();
        json!({"id": self.id, "key": sync::b64(&self.key), "files": files})
    }
    /// Vient d'un autre ordinateur : tout est vérifié.
    pub fn read(v: &Value) -> Option<Bundle> {
        let id = text(v, "id").filter(|i| i.len() == 32 && i.bytes().all(|b| b.is_ascii_hexdigit()))?;
        let read = |f: &Value| Some(Item { name: relay::safe_name(f["n"].as_str()?), size: f["s"].as_u64().filter(|s| *s <= MAX_FILE)? });
        let files: Vec<Item> = v["files"].as_array()?.iter().map(read).collect::<Option<_>>()?;
        let b = Bundle { id, key: sync::unb64(v["key"].as_str()?)?.try_into().ok()?, files };
        ((1..=MAX_FILES).contains(&b.files.len()) && b.size() <= MAX_SIZE).then_some(b)
    }
    pub fn size(&self) -> u64 {
        self.files.iter().map(|f| f.size).sum()
    }
    /// « devis.pdf », ou « 3 fichiers ».
    pub fn label(&self) -> String {
        match &self.files[..] {
            [f] => f.name.clone(),
            l => format!("{} fichiers", l.len()),
        }
    }
    /// Morceaux dans l'ordre : fichier, début, longueur. Un fichier vide a quand même le sien.
    fn parts(&self) -> Vec<(usize, u64, u64)> {
        let of = |(i, f): (usize, &Item)| {
            let size = f.size;
            (0..size.div_ceil(PART).max(1)).map(move |n| (i, n * PART, PART.min(size - n * PART)))
        };
        self.files.iter().enumerate().flat_map(of).collect()
    }
    /// Un morceau ne se déchiffre qu'à sa place.
    fn aad(&self, n: usize) -> String {
        format!("aeria-fichier:{}:{n}", self.id)
    }
}

fn mtime(m: &std::fs::Metadata) -> i64 {
    let t = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok());
    t.map_or(0, |d| d.as_millis() as i64)
}

impl Out {
    /// Prépare l'envoi de ces fichiers ; sinon, pourquoi ils ne peuvent pas partir. `tag` : début d'identifiant propre à ce PC.
    pub fn new(tag: &str, to: &str, paths: &[PathBuf]) -> Result<Out, String> {
        if paths.is_empty() || paths.len() > MAX_FILES {
            return Err(format!("{MAX_FILES} fichiers au plus à la fois"));
        }
        let (mut files, mut kept) = (Vec::new(), Vec::new());
        for p in paths {
            let name = crate::shelf::names(&p.to_string_lossy()).0;
            let m = std::fs::metadata(p).map_err(|_| format!("{name} : fichier illisible"))?;
            if m.is_dir() {
                return Err(format!("{name} : un dossier ne s'envoie pas, compresse-le d'abord"));
            }
            if m.len() > MAX_FILE {
                return Err(format!("{name} : trop gros ({} au plus)", crate::shelf::size(MAX_FILE as i64)));
            }
            files.push(Item { name, size: m.len() });
            kept.push((p.clone(), mtime(&m)));
        }
        let rest: String = sync::random::<12>().iter().map(|b| format!("{b:02x}")).collect();
        let bundle = Bundle { id: format!("{tag}{rest}"), key: sync::random(), files };
        if bundle.size() > MAX_SIZE {
            return Err(format!("Trop gros : {} au plus à la fois", crate::shelf::size(MAX_SIZE as i64)));
        }
        Ok(Out { bundle, to: to.into(), t: crate::clock::now_ms(), on: false, paths: kept })
    }
    pub fn json(&self) -> Value {
        let paths: Vec<Value> = self.paths.iter().map(|(p, t)| json!([p.to_string_lossy(), t])).collect();
        json!({"b": self.bundle.json(), "to": self.to, "t": self.t, "on": self.on, "paths": paths})
    }
    pub fn read(v: &Value) -> Option<Out> {
        let paths = v["paths"].as_array()?.iter().map(|p| Some((PathBuf::from(p[0].as_str()?), p[1].as_i64()?))).collect::<Option<Vec<_>>>()?;
        let o = Out { bundle: Bundle::read(&v["b"])?, to: text(v, "to")?, t: v["t"].as_i64()?, on: v["on"].as_bool()?, paths };
        (o.paths.len() == o.bundle.files.len()).then_some(o)
    }
}

impl In {
    pub fn json(&self) -> Value {
        json!({"b": self.bundle.json(), "from": self.from, "t": self.t})
    }
    pub fn read(v: &Value) -> Option<In> {
        Some(In { bundle: Bundle::read(&v["b"])?, from: text(v, "from")?, t: v["t"].as_i64()? })
    }
}

/// Où en est un envoi.
#[derive(Debug)]
pub enum News {
    /// 0 à 100
    Pct(u8),
    /// tout est reçu et rangé
    Done(Vec<PathBuf>),
    /// abandonné pour de bon, et pourquoi
    Failed(String),
}

/// Ce que demande l'interface.
#[derive(Clone, PartialEq, Debug)]
pub enum Do {
    Send(Out),
    Get(In),
    Stop(String),
}

/// Fils en cours, un par envoi.
#[derive(Default)]
pub struct Runner(HashMap<String, Arc<AtomicBool>>);

impl Runner {
    /// `dir` : dossier où ranger ce qui arrive.
    pub fn run(&mut self, feed: &Feed, a: Option<Account>, dir: Option<PathBuf>, what: Do) {
        let id = match &what {
            Do::Stop(id) => return self.stop(id),
            Do::Send(o) => o.bundle.id.clone(),
            Do::Get(i) => i.bundle.id.clone(),
        };
        if self.0.contains_key(&id) {
            return;
        }
        let Some(a) = a else { return };
        let stop = Arc::new(AtomicBool::new(false));
        self.0.insert(id.clone(), stop.clone());
        let feed = feed.clone();
        std::thread::spawn(move || {
            let tell = |n: News| {
                if !stop.load(Ordering::SeqCst) {
                    feed.send(Feeds::Sync(Event::Pass(id.clone(), n)));
                }
            };
            let mut wire = relay::Wire::new(a);
            let mut net = |method: &str, path: &str, body: &[u8]| match wire.ask(method, path, body) {
                Ok((200, b)) => Ok(b),
                Ok((s, b)) => {
                    let v: Value = serde_json::from_slice(&b).unwrap_or_default();
                    Err(No::read(s, v["error"].as_str().unwrap_or("")))
                }
                Err(e) => Err(No::Later(e)),
            };
            let mut job = Job { stop: &stop, step: &mut |p| tell(News::Pct(p)), net: &mut net };
            match &what {
                Do::Send(o) => {
                    if let Err(e) = job.upload(o) {
                        tell(News::Failed(e));
                    }
                }
                Do::Get(i) => match dir.ok_or_else(|| "dossier Téléchargements introuvable".to_string()).and_then(|d| job.download(i, &d)) {
                    Ok(Some(paths)) => tell(News::Done(paths)),
                    Ok(None) => {}
                    Err(e) => tell(News::Failed(e)),
                },
                Do::Stop(_) => {}
            }
        });
    }
    /// Terminé ou annulé. Une réception annulée efface ce qu'elle avait commencé.
    pub fn stop(&mut self, id: &str) {
        if let Some(s) = self.0.remove(id) {
            s.store(true, Ordering::SeqCst);
        }
    }
}

/// Réponse négative du relais.
#[derive(Debug)]
enum No {
    /// pas de passage ouvert en ce moment
    Closed,
    /// morceau pas encore déposé
    Wait,
    /// panne passagère
    Later(String),
    /// inutile d'insister
    Never(String),
}

impl No {
    fn read(status: u16, e: &str) -> No {
        match (status, e) {
            (404, "passage fermé") => No::Closed,
            (404, "pas encore") => No::Wait,
            (404, "inconnu") => No::Never("le serveur ne gère pas encore les fichiers entre amis".into()),
            (400 | 401 | 403 | 409 | 413, _) => No::Never(if e.is_empty() { format!("erreur {status}") } else { e.into() }),
            _ => No::Later(format!("erreur {status} {e}")),
        }
    }
}

type Net<'a> = &'a mut dyn FnMut(&str, &str, &[u8]) -> Result<Vec<u8>, No>;

struct Job<'a> {
    stop: &'a AtomicBool,
    step: &'a mut dyn FnMut(u8),
    /// méthode, adresse, contenu
    net: Net<'a>,
}

impl Job<'_> {
    fn stopped(&self) -> bool {
        self.stop.load(Ordering::SeqCst)
    }
    fn nap(&self, secs: u64) {
        for _ in 0..secs * 5 {
            if self.stopped() {
                return;
            }
            std::thread::sleep(Duration::from_millis(if cfg!(test) { 1 } else { 200 }));
        }
    }

    /// Dépose les morceaux que le relais demande, jusqu'à ce qu'on l'arrête (l'ami a tout reçu). Erreur = abandon.
    fn upload(&mut self, o: &Out) -> Result<(), String> {
        let (b, parts) = (&o.bundle, o.bundle.parts());
        let base = format!("/v1/pass/{}", b.id);
        let want = |r: Vec<u8>| serde_json::from_slice::<Value>(&r).unwrap_or_default()["want"].as_u64();
        let mut pause = 2;
        while !self.stopped() {
            let mut r = (self.net)("GET", &format!("{base}?wait=25"), &[]).map(want);
            while let Ok(Some(n)) = r {
                let n = n as usize;
                let Some(&(file, from, len)) = parts.get(n) else {
                    self.nap(5); // tout est parti : l'ami peut encore redemander la fin
                    break;
                };
                if self.stopped() {
                    return Ok(());
                }
                pause = 2;
                let plain = read_part(o, file, from, len)?;
                r = (self.net)("POST", &format!("{base}/{n}"), &sync::seal_raw(&b.key, &b.aad(n), &plain)).map(want);
                if r.is_ok() {
                    (self.step)(((n + 1) * 100 / parts.len()).min(99) as u8);
                }
            }
            match r {
                Ok(_) => {}
                Err(No::Never(e)) => return Err(format!("{} non envoyé : {e}", b.label())),
                Err(e) => {
                    if let No::Later(e) = e {
                        eprintln!("Envoi à un ami en pause : {e}");
                    }
                    self.nap(pause);
                    pause = (pause * 2).min(30);
                }
            }
        }
        Ok(())
    }

    /// Reçoit tout, puis range les fichiers dans `dir`. `None` : annulé ; dans ce cas comme en cas d'erreur, rien ne reste.
    fn download(&mut self, i: &In, dir: &Path) -> Result<Option<Vec<PathBuf>>, String> {
        let r = self.receive(i, dir);
        if !matches!(r, Ok(Some(_))) {
            (0..i.bundle.files.len()).for_each(|f| drop(std::fs::remove_file(tmp(&i.bundle, dir, f))));
        }
        let _ = (self.net)("DELETE", &format!("/v1/pass/{}", i.bundle.id), &[]);
        r.map_err(|e| format!("{} non reçu : {e}", i.bundle.label()))
    }

    fn receive(&mut self, i: &In, dir: &Path) -> Result<Option<Vec<PathBuf>>, String> {
        let (b, parts) = (&i.bundle, i.bundle.parts());
        let base = format!("/v1/pass/{}", b.id);
        let disk = |e: std::io::Error| format!("écriture impossible ({e})");
        std::fs::create_dir_all(dir).map_err(disk)?;
        let mut n = resume(b, dir).map_err(disk)?;
        let (mut open, mut pause) = (false, 2);
        while n < parts.len() {
            if self.stopped() {
                return Ok(None);
            }
            let r = if open {
                (self.net)("GET", &format!("{base}/{n}?wait=25"), &[])
            } else {
                (self.net)("POST", &base, json!({"uid": i.from, "next": n}).to_string().as_bytes())
            };
            match r {
                Ok(_) if !open => open = true,
                Ok(raw) => {
                    let (file, from, len) = parts[n];
                    let plain = sync::open_raw(&b.key, &b.aad(n), &raw).filter(|p| p.len() as u64 == len).ok_or("contenu illisible")?;
                    let mut f = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(tmp(b, dir, file)).map_err(disk)?;
                    f.seek(SeekFrom::Start(from)).and_then(|_| f.write_all(&plain)).and_then(|_| f.sync_data()).map_err(disk)?;
                    (n, pause) = (n + 1, 2);
                    (self.step)((n * 100 / parts.len()) as u8);
                }
                Err(No::Wait) => {}
                Err(No::Never(e)) => return Err(e),
                Err(e) => {
                    if let No::Later(e) = e {
                        eprintln!("Fichier d'un ami en pause : {e}");
                    }
                    open = false;
                    self.nap(pause);
                    pause = (pause * 2).min(30);
                }
            }
        }
        if self.stopped() {
            return Ok(None);
        }
        // Tout est là : les fichiers prennent leur nom, sans rien remplacer.
        let mut done = Vec::new();
        for (f, item) in b.files.iter().enumerate() {
            let (path, place) = relay::create_new(dir, &item.name).map_err(disk)?;
            drop(place);
            std::fs::rename(tmp(b, dir, f), &path).map_err(|e| {
                let _ = std::fs::remove_file(&path);
                disk(e)
            })?;
            mark(&path);
            done.push(path);
        }
        Ok(Some(done))
    }
}

/// Lit un morceau, à condition que le fichier soit toujours celui qui a été proposé.
fn read_part(o: &Out, file: usize, from: u64, len: u64) -> Result<Vec<u8>, String> {
    let ((path, t), item) = (&o.paths[file], &o.bundle.files[file]);
    let same = std::fs::metadata(path).is_ok_and(|m| m.len() == item.size && mtime(&m) == *t);
    let read = || -> std::io::Result<Vec<u8>> {
        let mut f = std::fs::File::open(path)?;
        f.seek(SeekFrom::Start(from))?;
        let mut v = vec![0; len as usize];
        f.read_exact(&mut v)?;
        Ok(v)
    };
    let plain = if same { read().ok() } else { None };
    plain.ok_or_else(|| format!("{} a été modifié ou déplacé : envoi annulé", item.name))
}

/// Fichier en train d'arriver.
fn tmp(b: &Bundle, dir: &Path, file: usize) -> PathBuf {
    dir.join(format!("{}-{file}.part", b.id))
}

/// Premier morceau qui manque sur le disque ; un morceau à moitié écrit est repris en entier.
fn resume(b: &Bundle, dir: &Path) -> std::io::Result<usize> {
    let mut n = 0;
    for (i, f) in b.files.iter().enumerate() {
        let path = tmp(b, dir, i);
        let Ok(m) = std::fs::metadata(&path) else { break };
        if m.len() == f.size {
            n += f.size.div_ceil(PART).max(1) as usize;
            continue;
        }
        let whole = m.len().min(f.size) / PART;
        std::fs::OpenOptions::new().write(true).open(&path)?.set_len(whole * PART)?;
        n += whole as usize;
        break;
    }
    Ok(n)
}

/// Marque un fichier reçu comme venu d'Internet : Windows prévient avant de lancer un programme.
fn mark(path: &Path) {
    #[cfg(windows)]
    {
        let mut p = path.as_os_str().to_owned();
        p.push(":Zone.Identifier");
        let _ = std::fs::write(p, "[ZoneTransfer]\r\nZoneId=3\r\n");
    }
    #[cfg(not(windows))]
    let _ = path;
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    /// Relais en mémoire : passage ouvert, premier morceau, morceaux ; une requête sur quatre échoue.
    #[derive(Default)]
    struct Fake {
        open: bool,
        base: usize,
        parts: Vec<Vec<u8>>,
        calls: usize,
        /// morceaux donnés au destinataire
        given: Vec<usize>,
    }
    impl Fake {
        fn call(&mut self, method: &str, path: &str, body: &[u8]) -> Result<Vec<u8>, No> {
            self.calls += 1;
            if self.calls % 4 == 0 {
                return Err(No::Later("coupure".into()));
            }
            let part = path.split('?').next().unwrap().split('/').nth(4).map(|n| n.parse::<usize>().unwrap());
            let end = self.base + self.parts.len();
            match (method, part) {
                ("POST", None) => {
                    let next = serde_json::from_slice::<Value>(body).unwrap()["next"].as_u64().unwrap() as usize;
                    // Comme le vrai : ce qui attend encore est gardé.
                    if (self.base..=end).contains(&next) {
                        self.parts.drain(..next - self.base);
                    } else {
                        self.parts.clear();
                    }
                    (self.open, self.base) = (true, next);
                }
                ("DELETE", _) => self.open = false,
                _ if !self.open => return Err(No::Closed),
                ("GET", None) => return Ok(json!({"want": if self.parts.len() < 4 { json!(end) } else { Value::Null }}).to_string().into()),
                ("POST", Some(n)) => {
                    if n == end && self.parts.len() < 4 {
                        self.parts.push(body.to_vec());
                    }
                    return Ok(json!({"want": null}).to_string().into());
                }
                ("GET", Some(n)) => {
                    self.parts.drain(..n - self.base);
                    self.base = n;
                    self.given.push(n);
                    return self.parts.first().cloned().ok_or(No::Wait);
                }
                _ => panic!(),
            }
            Ok(vec![])
        }
    }

    fn folder(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("aeria-passe-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn envoi_et_reception_malgre_les_coupures() {
        let dir = folder("direct");
        let (big, empty) = (dir.join("Été.bin"), dir.join("vide.txt"));
        let data: Vec<u8> = (0..3 * PART + 5).map(|i| (i % 251) as u8).collect();
        std::fs::write(&big, &data).unwrap();
        std::fs::write(&empty, "").unwrap();
        let o = Out::new("00c0ffee", "b0b", &[big.clone(), empty]).unwrap();
        assert_eq!(Out::read(&o.json()), Some(o.clone()));
        assert_eq!((o.bundle.parts().len(), o.bundle.label()), (5, "2 fichiers".into()));
        let i = In { bundle: Bundle::read(&o.bundle.json()).unwrap(), from: "ea".into(), t: 1 };
        assert_eq!(In::read(&i.json()), Some(i.clone()));

        // Le dock avait déjà deux morceaux et demi quand il s'est arrêté : il reprend au troisième.
        let got = dir.join("recu");
        std::fs::create_dir_all(&got).unwrap();
        std::fs::write(tmp(&i.bundle, &got, 0), &data[..(PART * 5 / 2) as usize]).unwrap();
        let (fake, stop) = (Mutex::new(Fake::default()), AtomicBool::new(false));
        let mut last = 0;
        let paths = std::thread::scope(|s| {
            s.spawn(|| Job { stop: &stop, step: &mut |_| {}, net: &mut |m, p, b| fake.lock().unwrap().call(m, p, b) }.upload(&o).unwrap());
            let r = Job { stop: &AtomicBool::new(false), step: &mut |p| last = p, net: &mut |m, p, b| fake.lock().unwrap().call(m, p, b) }.download(&i, &got);
            stop.store(true, Ordering::SeqCst);
            r.unwrap().unwrap()
        });
        assert_eq!((paths, last), (vec![got.join("Été.bin"), got.join("vide.txt")], 100));
        assert!(std::fs::read(got.join("Été.bin")).unwrap() == data);
        assert_eq!(fake.lock().unwrap().given.iter().min(), Some(&2));
        assert_eq!(std::fs::read_dir(&got).unwrap().count(), 2);
        #[cfg(windows)]
        assert!(std::fs::read_to_string(got.join("Été.bin:Zone.Identifier")).unwrap().contains("ZoneId=3"));

        // Modifié depuis la proposition : rien d'autre ne part.
        std::fs::write(&big, "autre").unwrap();
        let mut net = |m: &str, _: &str, _: &[u8]| if m == "GET" { Ok(br#"{"want":0}"#.to_vec()) } else { panic!("envoyé") };
        let e = Job { stop: &AtomicBool::new(false), step: &mut |_| {}, net: &mut net }.upload(&o).unwrap_err();
        assert!(e.contains("modifié"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn annule_ou_falsifie_rien_ne_reste() {
        let dir = folder("annule");
        let b = Bundle { id: "0".repeat(32), key: [7; 32], files: vec![Item { name: "a.txt".into(), size: 3 }] };
        let i = In { bundle: b.clone(), from: "ea".into(), t: 1 };
        let fetch = |stop: bool, blob: Vec<u8>| {
            std::fs::write(tmp(&b, &dir, 0), "x").unwrap();
            let mut net = |m: &str, _: &str, _: &[u8]| Ok(if m == "GET" { blob.clone() } else { vec![] });
            Job { stop: &AtomicBool::new(stop), step: &mut |_| {}, net: &mut net }.download(&i, &dir)
        };
        assert_eq!(fetch(true, vec![]), Ok(None));
        assert!(fetch(false, vec![0; 40]).unwrap_err().contains("illisible"));
        assert!(fetch(false, sync::seal_raw(&b.key, &b.aad(1), b"abc")).is_err(), "à sa place seulement");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
        assert_eq!(fetch(false, sync::seal_raw(&b.key, &b.aad(0), b"abc")), Ok(Some(vec![dir.join("a.txt")])));

        // Proposition piégée ou trop grosse.
        let mut v = b.json();
        v["files"][0]["n"] = json!("../../x.exe");
        assert_eq!(Bundle::read(&v).unwrap().files[0].name, "x.exe");
        v["files"][0]["s"] = json!(MAX_FILE + 1);
        assert_eq!(Bundle::read(&v), None);
        v["files"] = json!([]);
        assert_eq!(Bundle::read(&v), None);
        assert!(Out::new("", "b", &[dir.clone()]).unwrap_err().contains("dossier"));
        assert!(Out::new("", "b", &[dir.join("absent")]).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
