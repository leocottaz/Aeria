//! Requêtes HTTPS par WinHTTP : certificats et proxy de Windows, aucune bibliothèque à embarquer.
//! Bloquant : à n'appeler que d'un fil de fond.

use crate::platform::wide;
use crate::stop::Stop;
use std::ffi::c_void;
use windows::core::{w, Error, Result, PCWSTR};
use windows::Win32::Networking::WinHttp::*;

pub struct Reply {
    pub status: u32,
    /// délai demandé par le serveur avant de revenir (s)
    pub retry_after: Option<f32>,
    pub body: Vec<u8>,
}

/// Réponse lue au plus : des paroles, pas un fichier.
const MAX: usize = 4 << 20;

struct Handle(*mut c_void);

impl Handle {
    fn new(h: *mut c_void) -> Result<Handle> {
        if h.is_null() { Err(Error::from_thread()) } else { Ok(Handle(h)) }
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            let _ = WinHttpCloseHandle(self.0);
        }
    }
}

/// `GET https://host/path` ; `headers` = lignes « Nom: valeur » séparées par `\r\n`, ou rien.
pub fn get(host: &str, path: &str, headers: &str, timeout: i32) -> Result<Reply> {
    let (host, path, headers) = (wide(host), wide(path), wide(headers));
    unsafe {
        let proxy = WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY;
        let session = Handle::new(WinHttpOpen(w!("Aeria"), proxy, PCWSTR::null(), PCWSTR::null(), 0))?;
        WinHttpSetTimeouts(session.0, timeout, timeout, timeout, timeout)?;
        let server = Handle::new(WinHttpConnect(session.0, PCWSTR(host.as_ptr()), 443, 0))?;
        let request = Handle::new(WinHttpOpenRequest(
            server.0,
            w!("GET"),
            PCWSTR(path.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            WINHTTP_FLAG_SECURE,
        ))?;
        let extra = &headers[..headers.len() - 1];
        WinHttpSendRequest(request.0, (!extra.is_empty()).then_some(extra), None, 0, 0, 0)?;
        WinHttpReceiveResponse(request.0, std::ptr::null_mut())?;

        let number = |what: u32| {
            let (mut v, mut size) = (0u32, 4u32);
            let ask = what | WINHTTP_QUERY_FLAG_NUMBER;
            let out = Some(&mut v as *mut u32 as *mut c_void);
            WinHttpQueryHeaders(request.0, ask, PCWSTR::null(), out, &mut size, std::ptr::null_mut()).ok().map(|()| v)
        };
        let status = number(WINHTTP_QUERY_STATUS_CODE).unwrap_or(0);
        let retry_after = number(WINHTTP_QUERY_RETRY_AFTER).map(|v| v as f32);
        let mut body = Vec::new();
        let mut part = vec![0u8; 16 << 10];
        loop {
            let mut n = 0;
            WinHttpReadData(request.0, part.as_mut_ptr() as _, part.len() as u32, &mut n)?;
            if n == 0 || body.len() > MAX {
                break;
            }
            body.extend_from_slice(&part[..n as usize]);
        }
        Ok(Reply { status, retry_after, body })
    }
}

/// Connexion gardée d'une requête à l'autre : seule la première paie son ouverture. Pour une suite de requêtes au
/// même serveur ; à garder dans un seul fil.
pub struct Link {
    // Dans cet ordre : le serveur se ferme avant la session.
    server: Handle,
    _session: Handle,
    /// port local de la dernière requête, pour vérifier que la connexion est bien la même
    #[cfg(test)]
    port: u16,
}

impl Link {
    pub fn open(host: &str) -> std::result::Result<Link, String> {
        let host = wide(host);
        let open = || unsafe {
            let session = Handle::new(WinHttpOpen(w!("Aeria/1.0"), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, PCWSTR::null(), PCWSTR::null(), 0))?;
            WinHttpSetTimeouts(session.0, 0, 30_000, 60_000, 120_000)?;
            let server = Handle::new(WinHttpConnect(session.0, PCWSTR(host.as_ptr()), 443, 0))?;
            Ok(Link { server, _session: session, #[cfg(test)] port: 0 })
        };
        open().map_err(|e: Error| e.to_string())
    }

    /// Code et contenu de la réponse. `headers` : lignes terminées par `\r\n`.
    pub fn ask(&mut self, method: &str, path: &str, headers: &str, body: &[u8]) -> std::result::Result<(u32, Vec<u8>), String> {
        let (method, path, headers) = (wide(method), wide(path), wide(headers));
        #[cfg_attr(not(test), allow(unused_mut))]
        let mut run = || unsafe {
            let (verb, target, nul) = (PCWSTR(method.as_ptr()), PCWSTR(path.as_ptr()), PCWSTR::null());
            let request = Handle::new(WinHttpOpenRequest(self.server.0, verb, target, nul, nul, std::ptr::null(), WINHTTP_FLAG_SECURE))?;
            let (extra, n) = (&headers[..headers.len() - 1], body.len() as u32);
            let data = (n > 0).then_some(body.as_ptr() as *const c_void);
            WinHttpSendRequest(request.0, (!extra.is_empty()).then_some(extra), data, n, n, 0)?;
            WinHttpReceiveResponse(request.0, std::ptr::null_mut())?;
            #[cfg(test)]
            {
                // WINHTTP_CONNECTION_INFO, absente de la bibliothèque : sa taille, puis à 8 octets l'adresse locale
                // (famille, port) et l'adresse distante, 128 octets chacune.
                let mut info = [0u64; 33];
                let mut size = size_of_val(&info) as u32;
                info[0] = size as u64;
                WinHttpQueryOption(request.0, WINHTTP_OPTION_CONNECTION_INFO, Some(info.as_mut_ptr() as *mut c_void), &mut size)?;
                let local = info[1].to_ne_bytes();
                self.port = u16::from_be_bytes([local[2], local[3]]);
            }
            let (mut status, mut size) = (0u32, 4u32);
            let out = Some(&mut status as *mut u32 as *mut c_void);
            WinHttpQueryHeaders(request.0, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER, nul, out, &mut size, std::ptr::null_mut())?;
            // Lue jusqu'au bout : sinon la connexion ne peut pas resservir.
            let (mut got, mut part) = (Vec::new(), vec![0u8; 64 << 10]);
            loop {
                let mut n = 0;
                WinHttpReadData(request.0, part.as_mut_ptr() as _, part.len() as u32, &mut n)?;
                if n == 0 || got.len() > MAX {
                    return Ok((status, got));
                }
                got.extend_from_slice(&part[..n as usize]);
            }
        };
        run().map_err(|e: Error| format!("serveur injoignable (code {})", e.code().0 as u32 & 0xFFFF))
    }
}

/// Télécharge `https://host/path` dans `dest` (redirections suivies), en vérifiant le SHA-256 et sans dépasser
/// `max` octets. `progress` reçoit 0-100. Le fichier n'existe à la fin que si tout est bon.
pub fn download(host: &str, path: &str, dest: &std::path::Path, max: u64, sha256: &str, progress: &mut dyn FnMut(u8)) -> std::result::Result<(), String> {
    use std::io::Write;
    let tmp = dest.with_extension("part");
    let r = (|| -> std::result::Result<(), String> {
        let mut out = std::fs::File::create(&tmp).map_err(|e| format!("Impossible d'écrire le fichier : {e}"))?;
        let (h, p) = (wide(host), wide(path));
        let mut hash = crate::sha256::Sha256::default();
        unsafe {
            let net = |e: Error| format!("Impossible de joindre le serveur ({}).", e.code().0 & 0xffff);
            let session = Handle::new(WinHttpOpen(w!("Aeria"), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, PCWSTR::null(), PCWSTR::null(), 0)).map_err(net)?;
            WinHttpSetTimeouts(session.0, 0, 30000, 30000, 60000).map_err(net)?;
            let server = Handle::new(WinHttpConnect(session.0, PCWSTR(h.as_ptr()), 443, 0)).map_err(net)?;
            let request = Handle::new(WinHttpOpenRequest(server.0, w!("GET"), PCWSTR(p.as_ptr()), PCWSTR::null(), PCWSTR::null(), std::ptr::null(), WINHTTP_FLAG_SECURE)).map_err(net)?;
            WinHttpSendRequest(request.0, None, None, 0, 0, 0).map_err(net)?;
            WinHttpReceiveResponse(request.0, std::ptr::null_mut()).map_err(net)?;
            let (mut status, mut size) = (0u32, 4u32);
            let _ = WinHttpQueryHeaders(request.0, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER, PCWSTR::null(), Some(&mut status as *mut u32 as *mut c_void), &mut size, std::ptr::null_mut());
            if status == 404 {
                return Err("Fichier introuvable sur le serveur (HTTP 404).".into());
            }
            if status != 200 {
                return Err(format!("Réponse inattendue du serveur (HTTP {status})."));
            }
            let mut text = [0u16; 32];
            let mut size = 64u32;
            let length = WinHttpQueryHeaders(request.0, WINHTTP_QUERY_CONTENT_LENGTH, PCWSTR::null(), Some(text.as_mut_ptr() as *mut c_void), &mut size, std::ptr::null_mut())
                .ok()
                .and_then(|()| String::from_utf16_lossy(&text[..size as usize / 2]).trim().parse::<u64>().ok())
                .unwrap_or(0);
            let mut part = vec![0u8; 64 << 10];
            let mut got = 0u64;
            loop {
                let mut n = 0;
                WinHttpReadData(request.0, part.as_mut_ptr() as _, part.len() as u32, &mut n).map_err(|_| "Connexion interrompue.".to_string())?;
                if n == 0 {
                    break;
                }
                got += n as u64;
                if got > max {
                    return Err("Fichier plus gros que prévu : abandon.".into());
                }
                out.write_all(&part[..n as usize]).map_err(|_| "Écriture impossible sur le disque.".to_string())?;
                hash.update(&part[..n as usize]);
                if length > 0 {
                    progress((got * 100 / length).min(99) as u8);
                }
            }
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
    /// pas de réponse : code de Windows
    Network(u32),
}

/// Requête HTTPS dont la réponse arrive par morceaux : `on` ne reçoit que des lignes complètes, jamais un
/// caractère coupé en deux. `headers` : lignes terminées par `\r\n`. Bloquant.
pub fn stream(host: &str, method: &str, path: &str, headers: &str, body: &[u8], stop: &Stop, mut on: impl FnMut(String)) -> End {
    let (host, method, path, headers) = (wide(host), wide(method), wide(path), wide(headers));
    let failed = |e: Error| if stop.asked() { End::Cancelled } else { End::Network(e.code().0 as u32 & 0xFFFF) };
    let mut part = vec![0u8; 16 << 10];
    let mut pending: Vec<u8> = Vec::new();
    let mut run = || -> Result<End> {
        unsafe {
            let proxy = WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY;
            let session = Handle::new(WinHttpOpen(w!("Aeria/1.0"), proxy, PCWSTR::null(), PCWSTR::null(), 0))?;
            let server = Handle::new(WinHttpConnect(session.0, PCWSTR(host.as_ptr()), 443, 0))?;
            let verb = PCWSTR(method.as_ptr());
            let target = PCWSTR(path.as_ptr());
            let nul = PCWSTR::null();
            let request = WinHttpOpenRequest(server.0, verb, target, nul, nul, std::ptr::null(), WINHTTP_FLAG_SECURE);
            let request = std::mem::ManuallyDrop::new(Handle::new(request)?);
            // Fermer la requête est la seule façon d'interrompre une lecture en attente.
            let raw = request.0 as isize;
            stop.arm(move || {
                let _ = WinHttpCloseHandle(raw as _);
            });
            let out = exchange(request.0, &headers[..headers.len() - 1], body, &mut part, &mut pending, &mut on);
            if stop.disarm() {
                let _ = WinHttpCloseHandle(request.0);
            }
            out
        }
    };
    let end = run().unwrap_or_else(failed);
    if stop.asked() { End::Cancelled } else { end }
}

unsafe fn exchange(
    h: *mut c_void, headers: &[u16], body: &[u8], part: &mut [u8], pending: &mut Vec<u8>, on: &mut impl FnMut(String),
) -> Result<End> {
    WinHttpSetTimeouts(h, 0, 30_000, 60_000, 300_000)?;
    let n = body.len() as u32;
    let data = (n > 0).then_some(body.as_ptr() as *const c_void);
    WinHttpSendRequest(h, (!headers.is_empty()).then_some(headers), data, n, n, 0)?;
    WinHttpReceiveResponse(h, std::ptr::null_mut())?;
    let (mut status, mut size) = (0u32, 4u32);
    let ask = WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER;
    let out = Some(&mut status as *mut u32 as *mut c_void);
    WinHttpQueryHeaders(h, ask, PCWSTR::null(), out, &mut size, std::ptr::null_mut())?;
    loop {
        let mut n = 0;
        WinHttpReadData(h, part.as_mut_ptr() as _, part.len() as u32, &mut n)?;
        if n == 0 {
            break;
        }
        let new = pending.len();
        pending.extend_from_slice(&part[..n as usize]);
        if status != 200 {
            if pending.len() > MAX {
                break;
            }
        } else if let Some(cut) = pending[new..].iter().rposition(|&b| b == b'\n').map(|i| new + i) {
            let rest = pending.split_off(cut + 1);
            on(String::from_utf8_lossy(&std::mem::replace(pending, rest)).into_owned());
        }
    }
    let rest = String::from_utf8_lossy(pending).into_owned();
    if status != 200 {
        return Ok(End::Status(status, rest));
    }
    if !rest.is_empty() {
        on(rest + "\n");
    }
    Ok(End::Done)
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
