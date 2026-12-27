//! Requêtes HTTPS. Ici : ce qui est commun (réponses, lignes au fil de l'eau, téléchargement vérifié) ; l'échange
//! lui-même est fait par le système, WinHTTP (`windows/http.rs`) ou libcurl (`linux/http.rs`), avec ses certificats
//! et son proxy. Bloquant : à n'appeler que d'un fil de fond.

use crate::stop::Stop;

#[cfg(windows)]
#[path = "windows/http.rs"]
mod sys;
#[cfg(not(windows))]
#[path = "linux/http.rs"]
mod sys;
pub use sys::{get, Link};

type Result<T> = std::result::Result<T, String>;

pub struct Reply {
    pub status: u32,
    /// délai demandé par le serveur avant de revenir (s)
    pub retry_after: Option<f32>,
    pub body: Vec<u8>,
}

/// Réponse lue au plus : des paroles, pas un fichier.
const MAX: usize = 4 << 20;

/// Télécharge `https://host/path` dans `dest` (redirections suivies), en vérifiant le SHA-256 et sans dépasser
/// `max` octets. `progress` reçoit 0-100. Le fichier n'existe à la fin que si tout est bon.
pub fn download(host: &str, path: &str, dest: &std::path::Path, max: u64, sha256: &str, progress: &mut dyn FnMut(u8)) -> Result<()> {
    use std::io::Write;
    let tmp = dest.with_extension("part");
    let r = (|| -> Result<()> {
        let mut out = std::fs::File::create(&tmp).map_err(|e| format!("Impossible d'écrire le fichier : {e}"))?;
        let mut hash = crate::sha256::Sha256::default();
        let (mut got, mut failed) = (0u64, None);
        let status = sys::fetch(host, path, &mut |b, length| {
            got += b.len() as u64;
            if got > max {
                failed = Some("Fichier plus gros que prévu : abandon.");
            } else if out.write_all(b).is_err() {
                failed = Some("Écriture impossible sur le disque.");
            } else {
                hash.update(b);
                if length > 0 {
                    progress((got * 100 / length).min(99) as u8);
                }
            }
            failed.is_none()
        });
        if let Some(e) = failed {
            return Err(e.into());
        }
        match status? {
            200 => {}
            404 => return Err("Fichier introuvable sur le serveur (HTTP 404).".into()),
            s => return Err(format!("Réponse inattendue du serveur (HTTP {s}).")),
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
    /// pas de réponse : code de Windows ou de libcurl
    Network(u32),
}

/// Requête HTTPS dont la réponse arrive par morceaux : `on` ne reçoit que des lignes complètes, jamais un
/// caractère coupé en deux. `headers` : lignes terminées par `\r\n`. Bloquant.
pub fn stream(host: &str, method: &str, path: &str, headers: &str, body: &[u8], stop: &Stop, mut on: impl FnMut(String)) -> End {
    let mut lines = Lines::default();
    let r = sys::stream(host, method, path, headers, body, stop, &mut |b, status| lines.push(b, status, &mut on));
    if stop.asked() {
        return End::Cancelled;
    }
    match r {
        Ok(status) => lines.end(status, &mut on),
        Err(code) => End::Network(code),
    }
}

/// Morceaux reçus, rendus par lignes entières.
#[derive(Default)]
struct Lines(Vec<u8>);

impl Lines {
    /// Faux : assez lu, la suite est inutile.
    fn push(&mut self, b: &[u8], status: u32, on: &mut impl FnMut(String)) -> bool {
        let new = self.0.len();
        self.0.extend_from_slice(b);
        if status != 200 {
            // Réponse d'erreur : gardée entière (dans la limite) pour son message.
            return self.0.len() <= MAX;
        }
        if let Some(cut) = self.0[new..].iter().rposition(|&b| b == b'\n').map(|i| new + i) {
            let rest = self.0.split_off(cut + 1);
            on(String::from_utf8_lossy(&std::mem::replace(&mut self.0, rest)).into_owned());
        }
        true
    }

    fn end(mut self, status: u32, on: &mut impl FnMut(String)) -> End {
        self.0.truncate(MAX);
        let rest = String::from_utf8_lossy(&self.0).into_owned();
        if status != 200 {
            return End::Status(status, rest);
        }
        if !rest.is_empty() {
            on(rest + "\n");
        }
        End::Done
    }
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
            println!("{method} {status} {} octets, {} ms, port {}", got.len(), start.elapsed().as_millis(), l.port());
            ports.push(l.port());
        }
        assert!(ports[0] != 0 && ports.iter().all(|p| *p == ports[0]), "{ports:?}");
    }

    #[test]
    fn requete_encodee() {
        let q = super::query(&[("q", "Été & nuit".into()), ("duration", "214".into())]);
        assert_eq!(q, "q=%C3%89t%C3%A9+%26+nuit&duration=214");
    }

    /// Avec Internet : `cargo test taille_annoncee -- --ignored`. Fichier publié du projet, derrière une redirection.
    #[test]
    #[ignore]
    fn taille_annoncee() {
        let (mut got, mut said) = (0, 0);
        let status = super::sys::fetch("github.com", "/leocottaz/Aeria/releases/download/v1.4.0/SHA256SUMS", &mut |b, length| {
            (got, said) = (got + b.len() as u64, length);
            true
        });
        assert_eq!(status, Ok(200));
        assert!(got > 0 && got == said, "{got} octets reçus, {said} annoncés");
        let status = super::sys::fetch("github.com", "/leocottaz/Aeria/releases/download/v1.4.0/absent", &mut |_, _| unreachable!());
        assert_eq!(status, Ok(404));
    }

    #[test]
    fn lignes_entieres() {
        let (mut l, mut got) = (super::Lines::default(), Vec::new());
        let text = "un\ndeux é\ntrois".as_bytes();
        // « é » arrive coupé en deux.
        for part in [&text[..5], &text[5..9], &text[9..]] {
            assert!(l.push(part, 200, &mut |s| got.push(s)));
        }
        assert!(matches!(l.end(200, &mut |s| got.push(s)), super::End::Done));
        assert_eq!(got, ["un\n", "deux é\n", "trois\n"]);
        let mut l = super::Lines::default();
        l.push(b"non\n", 500, &mut |_| unreachable!());
        assert!(matches!(l.end(500, &mut |_| unreachable!()), super::End::Status(500, t) if t == "non\n"));
    }
}
