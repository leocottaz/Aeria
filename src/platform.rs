//! Petits services du système : presse-papiers, son, démarrage automatique, dossiers. Ici : ce qui est commun ;
//! chaque système fournit les mêmes fonctions dans `windows/platform.rs` et `linux/platform.rs`.

use std::path::PathBuf;

#[cfg(windows)]
#[path = "windows/platform.rs"]
mod sys;
#[cfg(not(windows))]
#[path = "linux/platform.rs"]
mod sys;
pub use sys::*;

/// Chaîne UTF-16 terminée par un zéro.
pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

/// Ce que donne une copie faite dans une autre appli.
#[cfg_attr(not(windows), allow(dead_code))]
pub enum Copy {
    Text(String),
    /// presse-papiers tenu par une autre appli : réessayer
    Busy,
    /// rien à lire, ou rien qu'on ait le droit de lire
    Nothing,
}

/// Fichiers propres à ce PC, à part pour une instance d'essai.
pub fn local_dir() -> PathBuf {
    let dir = std::env::var_os("AERIA_DATA").map_or_else(sys::local_base, |d| PathBuf::from(d).join("local"));
    let _ = std::fs::create_dir_all(&dir);
    dir
}
