//! Échanges HTTPS par libcurl (certificats et proxy du système). Voir `http.rs`.

use super::{Reply, Result, MAX};
use crate::linux::ffi::*;
use crate::stop::Stop;
use std::ffi::{c_char, c_int, c_long, c_void};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Once};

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

    #[cfg(test)]
    pub fn port(&self) -> c_long {
        self.port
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

/// Contenu de `https://host/path` par morceaux, avec sa taille annoncée (0 : inconnue), seulement si la réponse est
/// 200 ; `on` rend faux pour arrêter. Renvoie le code HTTP.
pub fn fetch(host: &str, path: &str, on: &mut dyn FnMut(&[u8], u64) -> bool) -> Result<u32> {
    let c = start();
    if c.is_null() {
        return Err("libcurl indisponible".into());
    }
    let (r, _) = perform_on(c, "GET", &format!("https://{host}{path}"), "", &[], 0, &AtomicBool::new(false), &mut |b, status| {
        let mut length = 0i64;
        unsafe { curl_easy_getinfo(c, CURLINFO_CONTENT_LENGTH_DOWNLOAD_T, &mut length as *mut i64) };
        status != 200 || on(b, length.max(0) as u64)
    });
    unsafe { curl_easy_cleanup(c) };
    r.map_err(|c| format!("Impossible de joindre le serveur ({}).", describe(c)))
}

/// Réponse par morceaux, avec le code HTTP ; `on` rend faux pour arrêter. Renvoie le code HTTP, ou celui de libcurl
/// en erreur. `stop` interrompt la requête au plus vite.
pub fn stream(
    host: &str, method: &str, path: &str, headers: &str, body: &[u8], stop: &Stop, on: &mut dyn FnMut(&[u8], u32) -> bool,
) -> std::result::Result<u32, u32> {
    let cancel = Arc::new(AtomicBool::new(false));
    let flag = cancel.clone();
    stop.arm(move || flag.store(true, Ordering::Relaxed));
    let (r, _) = perform(method, &format!("https://{host}{path}"), headers, body, 0, &cancel, &mut |b, status| {
        !cancel.load(Ordering::Relaxed) && on(b, status)
    });
    stop.disarm();
    r.map_err(|c| c as u32)
}
