//! Requêtes HTTPS par libcurl (certificats et proxy du système). Même interface que `http.rs` (WinHTTP).
//! Bloquant : à n'appeler que d'un fil de fond.

use crate::linux::ffi::*;
use crate::stop::Stop;
use std::ffi::{c_char, c_int, c_long, c_void};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Once};

pub struct Reply {
    pub status: u32,
    /// délai demandé par le serveur avant de revenir (s)
    pub retry_after: Option<f32>,
    pub body: Vec<u8>,
}

pub type Result<T> = std::result::Result<T, String>;

/// Réponse lue au plus : des paroles, pas un fichier.
const MAX: usize = 4 << 20;

/// Ce que reçoit la fonction d'écriture de libcurl.
struct Sink<'a> {
    curl: *mut CURL,
    /// morceau reçu et code HTTP de la réponse ; `false` arrête la requête
    on: &'a mut dyn FnMut(&[u8], u32) -> bool,
    /// en-têtes reçus (pour Retry-After)
    headers: Vec<u8>,
}

extern "C" fn write_cb(data: *const c_char, size: usize, n: usize, user: *mut c_void) -> usize {
    let sink = unsafe { &mut *(user as *mut Sink) };
    let bytes = unsafe { std::slice::from_raw_parts(data as *const u8, size * n) };
    let mut status: c_long = 0;
    unsafe { curl_easy_getinfo(sink.curl, CURLINFO_RESPONSE_CODE, &mut status as *mut c_long) };
    if (sink.on)(bytes, status as u32) { size * n } else { 0 }
}

extern "C" fn header_cb(data: *const c_char, size: usize, n: usize, user: *mut c_void) -> usize {
    let sink = unsafe { &mut *(user as *mut Sink) };
    let bytes = unsafe { std::slice::from_raw_parts(data as *const u8, size * n) };
    if sink.headers.len() < 64 << 10 {
        sink.headers.extend_from_slice(bytes);
    }
    size * n
}

extern "C" fn progress_cb(user: *mut c_void, _: i64, _: i64, _: i64, _: i64) -> c_int {
    let stop = unsafe { &*(user as *const AtomicBool) };
    stop.load(Ordering::Relaxed) as c_int
}

const CURLOPT_HEADERFUNCTION: c_int = 20079;
const CURLOPT_HEADERDATA: c_int = 10029;

/// Une requête : `headers` = lignes « Nom: valeur » séparées par `\r\n`. Renvoie le code HTTP, ou le code de libcurl
/// en erreur. `timeout` en ms (0 = aucun) ; `cancel` interrompt la requête au plus vite.
fn perform(
    method: &str, url: &str, headers: &str, body: &[u8], timeout: c_long, cancel: &AtomicBool, on: &mut dyn FnMut(&[u8], u32) -> bool,
) -> (std::result::Result<u32, c_int>, Vec<u8>) {
    let c = start();
    if c.is_null() {
        return (Err(2), Vec::new());
    }
    let r = perform_on(c, method, url, headers, body, timeout, cancel, on);
    unsafe { curl_easy_cleanup(c) };
    r
}

fn start() -> *mut CURL {
    static INIT: Once = Once::new();
    INIT.call_once(|| unsafe {
        curl_global_init(CURL_GLOBAL_DEFAULT);
    });
    unsafe { curl_easy_init() }
}

/// La même, avec une poignée déjà ouverte : elle garde ses connexions pour la requête suivante.
#[allow(clippy::too_many_arguments)]
fn perform_on(
    c: *mut CURL, method: &str, url: &str, headers: &str, body: &[u8], timeout: c_long, cancel: &AtomicBool, on: &mut dyn FnMut(&[u8], u32) -> bool,
) -> (std::result::Result<u32, c_int>, Vec<u8>) {
    let m = cstr(method);
    unsafe {
        curl_easy_reset(c); // les réglages seulement, pas les connexions
        let url = cstr(url);
        let agent = cstr("Aeria/1.0");
        curl_easy_setopt(c, CURLOPT_URL, url.as_ptr());
        curl_easy_setopt(c, CURLOPT_USERAGENT, agent.as_ptr());
        curl_easy_setopt(c, CURLOPT_NOSIGNAL, 1 as c_long);
        curl_easy_setopt(c, CURLOPT_CONNECTTIMEOUT_MS, 30_000 as c_long);
        if timeout > 0 {
            curl_easy_setopt(c, CURLOPT_TIMEOUT_MS, timeout);
        } else {
            // Réponse lue au fil de l'eau : abandon seulement si plus rien n'arrive pendant 5 minutes.
            curl_easy_setopt(c, CURLOPT_LOW_SPEED_LIMIT, 1 as c_long);
            curl_easy_setopt(c, CURLOPT_LOW_SPEED_TIME, 300 as c_long);
        }
        curl_easy_setopt(c, CURLOPT_FOLLOWLOCATION, 1 as c_long);
        curl_easy_setopt(c, CURLOPT_MAXREDIRS, 8 as c_long);
        // Jamais de HTTP en clair, même si un serveur y renvoie.
        curl_easy_setopt(c, CURLOPT_REDIR_PROTOCOLS, CURLPROTO_HTTPS);
        let mut list: *mut curl_slist = std::ptr::null_mut();
        for h in headers.split("\r\n").filter(|h| !h.trim().is_empty()) {
            let h = cstr(h);
            list = curl_slist_append(list, h.as_ptr());
        }
        if !list.is_null() {
            curl_easy_setopt(c, CURLOPT_HTTPHEADER, list);
        }
        if method != "GET" {
            curl_easy_setopt(c, CURLOPT_CUSTOMREQUEST, m.as_ptr());
            curl_easy_setopt(c, CURLOPT_POSTFIELDSIZE_LARGE, body.len() as i64);
            curl_easy_setopt(c, CURLOPT_POSTFIELDS, body.as_ptr());
        }
        let mut sink = Sink { curl: c, on, headers: Vec::new() };
        curl_easy_setopt(c, CURLOPT_WRITEFUNCTION, write_cb as *const c_void);
        curl_easy_setopt(c, CURLOPT_WRITEDATA, &mut sink as *mut Sink as *mut c_void);
        curl_easy_setopt(c, CURLOPT_HEADERFUNCTION, header_cb as *const c_void);
        curl_easy_setopt(c, CURLOPT_HEADERDATA, &mut sink as *mut Sink as *mut c_void);
        curl_easy_setopt(c, CURLOPT_NOPROGRESS, 0 as c_long);
        curl_easy_setopt(c, CURLOPT_XFERINFOFUNCTION, progress_cb as *const c_void);
        curl_easy_setopt(c, CURLOPT_XFERINFODATA, cancel as *const AtomicBool as *mut c_void);
        let code = curl_easy_perform(c);
        let mut status: c_long = 0;
        curl_easy_getinfo(c, CURLINFO_RESPONSE_CODE, &mut status as *mut c_long);
        curl_slist_free_all(list);
        let headers = std::mem::take(&mut sink.headers);
        // Une fonction d'écriture qui refuse la suite (réponse trop longue) n'est pas une panne.
        if code == CURLE_OK || (code == CURLE_WRITE_ERROR && status > 0) {
            (Ok(status as u32), headers)
        } else {
            (Err(code), headers)
        }
    }
}

fn retry_after(headers: &[u8]) -> Option<f32> {
    let text = String::from_utf8_lossy(headers);
    text.lines().filter_map(|l| l.split_once(':')).find(|(k, _)| k.trim().eq_ignore_ascii_case("retry-after")).and_then(|(_, v)| v.trim().parse().ok())
}

fn describe(code: c_int) -> String {
    unsafe { text(curl_easy_strerror(code)) }
}

/// `GET https://host/path` ; `headers` = lignes « Nom: valeur » séparées par `\r\n`, ou rien.
pub fn get(host: &str, path: &str, headers: &str, timeout: i32) -> Result<Reply> {
    let mut body = Vec::new();
    let (r, head) = perform("GET", &format!("https://{host}{path}"), headers, &[], timeout as c_long, &AtomicBool::new(false), &mut |b, _| {
        body.extend_from_slice(b);
        body.len() <= MAX
    });
    let status = r.map_err(describe)?;
    Ok(Reply { status, retry_after: retry_after(&head), body })
}

/// Connexion gardée d'une requête à l'autre : seule la première paie son ouverture. Pour une suite de requêtes au
/// même serveur ; à garder dans un seul fil.
pub struct Link {
    curl: *mut CURL,
    host: String,
    /// port local de la dernière requête, pour vérifier que la connexion est bien la même
    #[cfg(test)]
    port: c_long,
}

impl Drop for Link {
    fn drop(&mut self) {
        unsafe { curl_easy_cleanup(self.curl) };
    }
}

impl Link {
    pub fn open(host: &str) -> Result<Link> {
        let curl = start();
        if curl.is_null() {
            return Err("libcurl indisponible".into());
        }
        Ok(Link { curl, host: host.into(), #[cfg(test)] port: 0 })
    }

    /// Code et contenu de la réponse. `headers` : lignes terminées par `\r\n`.
    pub fn ask(&mut self, method: &str, path: &str, headers: &str, body: &[u8]) -> Result<(u32, Vec<u8>)> {
        // Sans `Expect`, le contenu part tout de suite au lieu d'attendre un accord du serveur.
        let headers = format!("{headers}Expect:");
        let mut got = Vec::new();
        let url = format!("https://{}{path}", self.host);
        let (r, _) = perform_on(self.curl, method, &url, &headers, body, 120_000, &AtomicBool::new(false), &mut |b, _| {
            got.extend_from_slice(b);
            got.len() <= MAX
        });
        #[cfg(test)]
        unsafe {
            const CURLINFO_LOCAL_PORT: c_int = 0x200000 + 42;
            curl_easy_getinfo(self.curl, CURLINFO_LOCAL_PORT, &mut self.port as *mut c_long);
        }
        Ok((r.map_err(|c| format!("serveur injoignable ({})", describe(c)))?, got))
    }
}

/// Télécharge `https://host/path` dans `dest` (redirections suivies), en vérifiant le SHA-256 et sans dépasser
/// `max` octets. `progress` reçoit 0-100. Le fichier n'existe à la fin que si tout est bon.
pub fn download(host: &str, path: &str, dest: &std::path::Path, max: u64, sha256: &str, progress: &mut dyn FnMut(u8)) -> Result<()> {
    use std::io::Write;
    let tmp = dest.with_extension("part");
    let r = (|| -> Result<()> {
        let mut out = std::fs::File::create(&tmp).map_err(|e| format!("Impossible d'écrire le fichier : {e}"))?;
        let mut hash = crate::sha256::Sha256::default();
        let (mut got, mut failed) = (0u64, None::<String>);
        let length = None::<u64>;
        let (r, _) = perform("GET", &format!("https://{host}{path}"), "", &[], 0, &AtomicBool::new(false), &mut |b, status| {
            if status != 200 {
                return true;
            }
            got += b.len() as u64;
            if got > max {
                failed = Some("Fichier plus gros que prévu : abandon.".into());
                return false;
            }
            if out.write_all(b).is_err() {
                failed = Some("Écriture impossible sur le disque.".into());
                return false;
            }
            hash.update(b);
            if let Some(l) = length.filter(|l| *l > 0) {
                progress((got * 100 / l).min(99) as u8);
            } else {
                // Taille inconnue : la barre avance par Mo reçus.
                progress(((got >> 20) as u8).min(99));
            }
            true
        });
        if let Some(e) = failed {
            return Err(e);
        }
        match r {
            Ok(404) => return Err("Fichier introuvable sur le serveur (HTTP 404).".into()),
            Ok(200) => {}
            Ok(s) => return Err(format!("Réponse inattendue du serveur (HTTP {s}).")),
            Err(c) => return Err(format!("Impossible de joindre le serveur ({}).", describe(c))),
        }
        drop(out);
        if hash.hex() != sha256 {
            return Err("L'empreinte SHA-256 ne correspond pas : fichier non fiable, supprimé.".into());
        }
        std::fs::rename(&tmp, dest).map_err(|e| format!("Impossible d'enregistrer le fichier : {e}"))
    })();
    if r.is_err() {
        let _ = std::fs::remove_file(&tmp);
    } else {
        progress(100);
    }
    r
}

/// Comment s'est terminée une requête lue au fil de l'eau.
pub enum End {
    Done,
    /// arrêtée par l'utilisateur
    Cancelled,
    /// réponse autre que 200, avec son contenu
    Status(u32, String),
    /// pas de réponse : code de libcurl
    Network(u32),
}

/// Requête HTTPS dont la réponse arrive par morceaux : `on` ne reçoit que des lignes complètes, jamais un
/// caractère coupé en deux. `headers` : lignes terminées par `\r\n`. Bloquant.
pub fn stream(host: &str, method: &str, path: &str, headers: &str, body: &[u8], stop: &Stop, mut on: impl FnMut(String)) -> End {
    let cancel = Arc::new(AtomicBool::new(false));
    let flag = cancel.clone();
    stop.arm(move || flag.store(true, Ordering::Relaxed));
    let mut pending = Vec::<u8>::new();
    let (r, _) = perform(method, &format!("https://{host}{path}"), headers, body, 0, &cancel, &mut |b, status| {
        if cancel.load(Ordering::Relaxed) {
            return false;
        }
        let new = pending.len();
        pending.extend_from_slice(b);
        if status != 200 {
            // Réponse d'erreur : gardée entière (dans la limite) pour son message.
            return pending.len() <= MAX;
        }
        if let Some(cut) = pending[new..].iter().rposition(|&b| b == b'\n').map(|i| new + i) {
            let rest = pending.split_off(cut + 1);
            on(String::from_utf8_lossy(&std::mem::replace(&mut pending, rest)).into_owned());
        }
        true
    });
    stop.disarm();
    if stop.asked() || cancel.load(Ordering::Relaxed) {
        return End::Cancelled;
    }
    let status = match r {
        Ok(s) => s,
        Err(c) => return End::Network(c as u32),
    };
    if status != 200 {
        pending.truncate(MAX);
        return End::Status(status, String::from_utf8_lossy(&pending).into_owned());
    }
    if !pending.is_empty() {
        on(String::from_utf8_lossy(&pending).into_owned() + "\n");
    }
    End::Done
}

/// `a=b&c=d`, valeurs encodées.
pub fn query(params: &[(&str, String)]) -> String {
    let code = |s: &str| {
        s.bytes().fold(String::new(), |mut out, b| {
            match b {
                b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'*' => out.push(b as char),
                b' ' => out.push('+'),
                _ => out.push_str(&format!("%{b:02X}")),
            }
            out
        })
    };
    params.iter().map(|(k, v)| format!("{k}={}", code(v))).collect::<Vec<_>>().join("&")
}

#[cfg(test)]
mod tests {
    /// Avec Internet : `cargo test connexion_gardee -- --ignored --nocapture`. Même port local = même connexion.
    #[test]
    #[ignore]
    fn connexion_gardee() {
        let mut l = super::Link::open("example.com").unwrap();
        let mut ports = Vec::new();
        for (method, body) in [("GET", vec![]), ("POST", vec![7u8; 20_000]), ("GET", vec![]), ("GET", vec![])] {
            let start = std::time::Instant::now();
            let (status, got) = l.ask(method, "/", "", &body).unwrap();
            println!("{method} {status} {} octets, {} ms, port {}", got.len(), start.elapsed().as_millis(), l.port);
            ports.push(l.port);
        }
        assert!(ports[0] != 0 && ports.iter().all(|p| *p == ports[0]), "{ports:?}");
    }

    #[test]
    fn requete_encodee() {
        let q = super::query(&[("q", "Été & nuit".into()), ("duration", "214".into())]);
        assert_eq!(q, "q=%C3%89t%C3%A9+%26+nuit&duration=214");
    }
}
