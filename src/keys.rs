//! Clés API : chiffrées par Windows (DPAPI) pour le compte de l'utilisateur, un fichier par service, au même format
//! que la version C++. Une clé n'est déchiffrée que le temps d'une requête et n'est jamais
//! affichée : l'interface ne connaît que ses quatre derniers caractères.

use std::path::{Path, PathBuf};
#[cfg(windows)]
use windows::{
    core::PCWSTR,
    Win32::Foundation::{LocalFree, HLOCAL},
    Win32::Security::Cryptography::{CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB},
};

pub const ANTHROPIC: &str = "anthropic";
pub const SLOTS: [&str; 4] = [ANTHROPIC, "groq", "gemini", "openai"];
/// Accès au serveur de synchro (adresse, jeton de l'appareil, clé de chiffrement) : gardé comme une clé API.
pub const SYNC: &str = "sync";

/// Même nom que la version C++ : `apikey.bin` (Windows) ou `apikey` (Linux, texte brut en 0600).
fn file(dir: &Path, slot: &str) -> PathBuf {
    let ext = if cfg!(windows) { ".bin" } else { "" };
    dir.join(if slot == ANTHROPIC { format!("apikey{ext}") } else { format!("{slot}key{ext}") })
}

/// `seal` : chiffrer, sinon déchiffrer.
#[cfg(windows)]
fn dpapi(data: &[u8], seal: bool) -> Option<Vec<u8>> {
    let mut copy = data.to_vec();
    let input = CRYPT_INTEGER_BLOB { cbData: copy.len() as u32, pbData: copy.as_mut_ptr() };
    let mut out = CRYPT_INTEGER_BLOB::default();
    let label = crate::platform::wide("Aeria API key");
    unsafe {
        let done = if seal {
            CryptProtectData(&input, PCWSTR(label.as_ptr()), None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out)
        } else {
            CryptUnprotectData(&input, None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out)
        };
        wipe(&mut copy);
        done.ok()?;
        let bytes = std::slice::from_raw_parts_mut(out.pbData, out.cbData as usize);
        let v = bytes.to_vec();
        wipe(bytes);
        LocalFree(Some(HLOCAL(out.pbData as _)));
        Some(v)
    }
}

/// Linux : pas de coffre commun à tous les bureaux ; comme la version C++, la clé est gardée dans un fichier que
/// seul l'utilisateur peut lire (0600).
#[cfg(not(windows))]
fn dpapi(data: &[u8], _seal: bool) -> Option<Vec<u8>> {
    Some(data.to_vec())
}

/// Écrit un fichier lisible par l'utilisateur seul.
fn write_private(path: &Path, bytes: &[u8]) -> bool {
    #[cfg(unix)]
    {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        let _ = std::fs::remove_file(path);
        let f = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(path);
        f.and_then(|mut f| f.write_all(bytes)).is_ok()
    }
    #[cfg(not(unix))]
    {
        std::fs::write(path, bytes).is_ok()
    }
}

/// Efface une copie en clair ; l'écriture ne peut pas être retirée par le compilateur.
pub fn wipe(b: &mut [u8]) {
    for x in b {
        unsafe { std::ptr::write_volatile(x, 0) };
    }
}

pub fn get(dir: &Path, slot: &str) -> Option<String> {
    let blob = std::fs::read(file(dir, slot)).ok()?;
    String::from_utf8(dpapi(&blob, false)?).ok().filter(|k| !k.is_empty())
}

/// Quatre derniers caractères de la clé ; `None` s'il n'y en a pas.
pub fn hint(dir: &Path, slot: &str) -> Option<String> {
    let mut k = get(dir, slot)?;
    let n = k.chars().count();
    let hint = if n > 4 { k.chars().skip(n - 4).collect() } else { String::new() };
    wipe(unsafe { k.as_bytes_mut() });
    Some(hint)
}

pub fn save(dir: &Path, slot: &str, key: &str) -> bool {
    (SLOTS.contains(&slot) || slot == SYNC) && dpapi(key.as_bytes(), true).is_some_and(|b| write_private(&file(dir, slot), &b))
}

pub fn remove(dir: &Path, slot: &str) {
    if SLOTS.contains(&slot) || slot == SYNC {
        let _ = std::fs::remove_file(file(dir, slot));
    }
}

/// Reprend les clés d'un autre dossier du même compte (la version C++), sans les déchiffrer ni les retirer.
pub fn import(from: &Path, to: &Path) {
    for s in SLOTS {
        if !file(to, s).exists() {
            let _ = std::fs::copy(file(from, s), file(to, s));
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn cle_chiffree_puis_relue() {
        let dir = std::env::temp_dir().join(format!("aeria-cles-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(super::save(&dir, "groq", "cle-de-test-1234"));
        #[cfg(windows)]
        assert!(!std::fs::read(dir.join("groqkey.bin")).unwrap().windows(4).any(|w| w == b"1234"));
        assert_eq!(super::get(&dir, "groq").as_deref(), Some("cle-de-test-1234"));
        assert_eq!(super::hint(&dir, "groq").as_deref(), Some("1234"));
        assert!(!super::save(&dir, "inconnu", "x"));
        super::remove(&dir, "groq");
        assert!(super::get(&dir, "groq").is_none());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
