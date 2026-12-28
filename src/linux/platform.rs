//! Petits services du système, Linux : presse-papiers (GTK), dossiers XDG, lancement à l'ouverture de session
//! (`~/.config/autostart`), son de notification. Même interface que `platform.rs` (Windows).

use super::Copy;
use crate::linux::ffi::*;
use std::path::PathBuf;

fn xdg(var: &str, home: &str) -> PathBuf {
    std::env::var_os(var)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(home))
}

/// Inconnu ici : le dock se fie aux mouvements de la souris.
pub fn idle_ms() -> Option<f64> {
    None
}

/// Texte du presse-papiers (fil de l'interface seulement).
pub fn clipboard() -> Option<Vec<u16>> {
    unsafe {
        let c = gtk_clipboard_get_default(gdk_display_get_default());
        if c.is_null() {
            return None;
        }
        let t = gtk_clipboard_wait_for_text(c);
        if t.is_null() {
            return None;
        }
        let s = text(t);
        g_free(t as _);
        Some(s.encode_utf16().collect())
    }
}

/// Pas suivi sous Linux (`offer::ON`), jamais appelé.
pub fn copied() -> Copy {
    Copy::Nothing
}

pub fn set_clipboard(t: &[u16]) {
    let s = cstr(&String::from_utf16_lossy(t));
    unsafe {
        let c = gtk_clipboard_get_default(gdk_display_get_default());
        if !c.is_null() {
            gtk_clipboard_set_text(c, s.as_ptr(), -1);
            gtk_clipboard_store(c);
        }
    }
}

thread_local! {
    /// Code copié, fourni aux applis qui le demandent.
    static SECRET: std::cell::RefCell<Vec<u8>> = const { std::cell::RefCell::new(Vec::new()) };
}
/// Marque de KDE, que suivent aussi d'autres historiques de presse-papiers.
const KDE: u32 = 1;

unsafe extern "C" fn give_secret(_: Obj, data: Obj, info: u32, _: Obj) {
    unsafe {
        if info == KDE {
            let kind = gdk_atom_intern(c"x-kde-passwordManagerHint".as_ptr(), 0);
            return gtk_selection_data_set(data, kind, 8, b"secret".as_ptr(), 6);
        }
        SECRET.with_borrow(|t| {
            gtk_selection_data_set_text(data, t.as_ptr() as _, t.len() as _);
        });
    }
}
unsafe extern "C" fn drop_secret(_: Obj, _: Obj) {
    SECRET.with_borrow_mut(|t| t.clear());
}

/// Copie confidentielle : marquée pour les historiques qui le respectent, et jamais confiée au gestionnaire du bureau.
pub fn set_secret(t: &[u16]) {
    let text = String::from_utf16_lossy(t).into_bytes();
    let kind = |name: &'static std::ffi::CStr, info| TargetEntry { target: name.as_ptr() as _, flags: 0, info };
    let kinds = [kind(c"UTF8_STRING", 0), kind(c"text/plain;charset=utf-8", 0), kind(c"STRING", 0), kind(c"x-kde-passwordManagerHint", KDE)];
    unsafe {
        let c = gtk_clipboard_get_default(gdk_display_get_default());
        if !c.is_null() {
            // GTK rend d'abord l'ancien contenu (`drop_secret`) : le nouveau n'est posé qu'après.
            gtk_clipboard_set_with_data(c, kinds.as_ptr(), kinds.len() as _, give_secret, drop_secret, std::ptr::null_mut());
            SECRET.with_borrow_mut(|s| *s = text);
        }
    }
}

/// Vide le presse-papiers s'il contient encore `t`.
pub fn clear_secret(t: &[u16]) -> bool {
    if clipboard().is_some_and(|now| now == t) {
        unsafe {
            let c = gtk_clipboard_get_default(gdk_display_get_default());
            // `clear` ne vaut que pour ce qui vient d'ici ; un texte vide remplace ce qu'un gestionnaire aurait repris.
            gtk_clipboard_set_text(c, c"".as_ptr(), 0);
            gtk_clipboard_clear(c);
        }
    }
    true
}

/// La session est verrouillée (systemd-logind). Faux si on ne sait pas.
pub fn locked() -> bool {
    let id = std::env::var("XDG_SESSION_ID").unwrap_or_else(|_| "auto".into());
    let out = std::process::Command::new("loginctl").args(["show-session", &id, "-p", "LockedHint", "--value"]).stderr(std::process::Stdio::null()).output();
    out.is_ok_and(|o| o.stdout.starts_with(b"yes"))
}

/// Rend au système les pages libres du tas.
pub fn trim() {
    unsafe {
        malloc_trim(0);
    }
}

/// `~/.local/share/Aeria`.
pub fn local_base() -> PathBuf {
    xdg("XDG_DATA_HOME", ".local/share").join("Aeria")
}

/// Même fichier que la version C++ : une seule entrée « Aeria » au démarrage.
fn desktop_file() -> PathBuf {
    xdg("XDG_CONFIG_HOME", ".config").join("autostart").join("aeria.desktop")
}

pub fn autostart() -> bool {
    desktop_file().exists()
}

/// Sans effet pour une instance d'essai : elle ne touche pas à la session de l'utilisateur.
pub fn set_autostart(on: bool) {
    let Ok(exe) = std::env::current_exe() else { return };
    if crate::store::trial() {
        return;
    }
    let file = desktop_file();
    if !on {
        let _ = std::fs::remove_file(file);
        return;
    }
    // Valeur de Exec entre guillemets, caractères spéciaux échappés (spécification Desktop Entry).
    let mut exec = String::from("\"");
    for c in exe.display().to_string().chars() {
        if matches!(c, '"' | '\\' | '`' | '$') {
            exec += "\\\\";
        }
        exec.push(c);
    }
    exec.push('"');
    if let Some(dir) = file.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(
        file,
        format!("[Desktop Entry]\nType=Application\nName=Aeria\nComment=Dock en verre\nExec={exec}\nTerminal=false\nX-GNOME-Autostart-enabled=true\n"),
    );
}

/// Son de notification du thème (libcanberra), sinon le son freedesktop par PulseAudio.
pub fn chime() {
    std::thread::spawn(|| {
        let quiet = |c: &mut std::process::Command| {
            c.stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status().is_ok_and(|s| s.success())
        };
        if !quiet(std::process::Command::new("canberra-gtk-play").args(["-i", "message-new-instant"])) {
            quiet(std::process::Command::new("paplay").arg("/usr/share/sounds/freedesktop/stereo/message.oga"));
        }
    });
}

/// Joue un son WAV, avec le premier lecteur présent (PulseAudio, PipeWire, ALSA). À défaut, le son de notification.
pub fn play(wav: &'static [u8]) {
    std::thread::spawn(move || {
        let dir = std::env::var_os("XDG_RUNTIME_DIR").map_or_else(std::env::temp_dir, std::path::PathBuf::from);
        let file = dir.join(format!("aeria-{}.wav", std::process::id()));
        let quiet = |c: &str| {
            let c = std::process::Command::new(c).arg(&file).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status();
            c.is_ok_and(|s| s.success())
        };
        let played = std::fs::write(&file, wav).is_ok() && ["paplay", "pw-play", "aplay"].into_iter().any(quiet);
        let _ = std::fs::remove_file(&file);
        if !played {
            chime();
        }
    });
}

/// Dossier Téléchargements de l'utilisateur, tel que le bureau le connaît.
pub fn downloads() -> Option<std::path::PathBuf> {
    let home = std::path::PathBuf::from(std::env::var_os("HOME")?);
    let out = std::process::Command::new("xdg-user-dir").arg("DOWNLOAD").output().ok();
    let dir = out.map(|o| std::path::PathBuf::from(String::from_utf8_lossy(&o.stdout).trim()));
    // Sans réglage, `xdg-user-dir` répond le dossier personnel.
    Some(dir.filter(|d| d.is_absolute() && *d != home).unwrap_or_else(|| home.join("Downloads")))
}
