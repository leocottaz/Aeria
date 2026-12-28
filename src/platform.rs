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

#[cfg(test)]
mod tests {
    /// À lancer seul (`-- --ignored`), sous Linux dans `xvfb-run`. Sous Windows, une station à part a son propre
    /// presse-papiers : celui de l'utilisateur n'est pas touché.
    #[test]
    #[ignore]
    fn copie_confidentielle() {
        #[cfg(windows)]
        unsafe {
            #[link(name = "user32")]
            unsafe extern "system" {
                fn CreateWindowStationW(name: *const u16, flags: u32, access: u32, sec: *const u8) -> *mut u8;
                fn SetProcessWindowStation(s: *mut u8) -> i32;
            }
            let s = CreateWindowStationW(std::ptr::null(), 0, 0x37f, std::ptr::null());
            assert!(!s.is_null() && SetProcessWindowStation(s) != 0, "pas de station à part");
            assert!(super::clipboard().is_none(), "ce presse-papiers devrait être vide");
        }
        #[cfg(not(windows))]
        assert!(unsafe { crate::linux::ffi::gtk_init_check(std::ptr::null_mut(), std::ptr::null_mut()) } != 0);
        let t = |s: &str| s.encode_utf16().collect::<Vec<_>>();
        super::set_secret(&t("482913"));
        assert_eq!(super::clipboard(), Some(t("482913")));
        assert!(matches!(super::copied(), super::Copy::Nothing));
        // Autre chose copié entre-temps : on n'y touche pas.
        super::set_clipboard(&t("exemple"));
        assert!(super::clear_secret(&t("482913")));
        assert_eq!(super::clipboard(), Some(t("exemple")));
        super::set_secret(&t("482913"));
        assert!(super::clear_secret(&t("482913")));
        assert_eq!(super::clipboard().unwrap_or_default(), t(""));
        assert!(!super::locked());
    }
}
