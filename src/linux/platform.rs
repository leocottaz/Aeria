//! Petits services du système, Linux : presse-papiers (GTK), dossiers XDG, lancement à l'ouverture de session
//! (`~/.config/autostart`), son de notification. Même interface que `platform.rs` (Windows).

use crate::linux::ffi::*;
use std::path::PathBuf;

/// Chaîne UTF-16 terminée par un zéro.
#[allow(dead_code)]
pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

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

/// Copie faite dans une autre appli : pas suivi sous Linux (`offer::ON`), jamais appelé.
pub enum Copy {
    #[allow(dead_code)]
    Text(String),
    #[allow(dead_code)]
    Busy,
    Nothing,
}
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

/// Rend au système les pages libres du tas.
pub fn trim() {
    unsafe {
        malloc_trim(0);
    }
}

/// Fichiers propres à ce PC (`~/.local/share/Aeria`), à part pour une instance d'essai.
pub fn local_dir() -> PathBuf {
    let dir = match std::env::var_os("AERIA_DATA") {
        Some(d) => PathBuf::from(d).join("local"),
        None => xdg("XDG_DATA_HOME", ".local/share").join("Aeria"),
    };
    let _ = std::fs::create_dir_all(&dir);
    dir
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

/// Orbe de l'icône, en RVBA non prémultiplié.
pub fn orb_icon(size: i32) -> Vec<u8> {
    let n = size as f64;
    let mut px = Vec::with_capacity((size * size * 4) as usize);
    for i in 0..size * size {
        let (x, y) = ((i % size) as f64, (i / size) as f64);
        let (dx, dy) = (x + 0.5 - n / 2.0, y + 0.5 - n / 2.0);
        let cov = (n / 2.0 - dx.hypot(dy)).clamp(0.0, 1.0);
        let t = (x + y) / (2.0 * n);
        let shine = (1.0 - (x - n * 0.34).hypot(y - n * 0.3) / (n * 0.38)).max(0.0) * 0.65;
        let c = |a: f64, b: f64| {
            let v = a + (b - a) * t;
            (v + (255.0 - v) * shine) as u8
        };
        px.extend([c(150.0, 80.0), c(110.0, 210.0), c(255.0, 250.0), (cov * 255.0) as u8]);
    }
    px
}

/// Dossier Téléchargements de l'utilisateur, tel que le bureau le connaît.
pub fn downloads() -> Option<std::path::PathBuf> {
    let home = std::path::PathBuf::from(std::env::var_os("HOME")?);
    let out = std::process::Command::new("xdg-user-dir").arg("DOWNLOAD").output().ok();
    let dir = out.map(|o| std::path::PathBuf::from(String::from_utf8_lossy(&o.stdout).trim()));
    // Sans réglage, `xdg-user-dir` répond le dossier personnel.
    Some(dir.filter(|d| d.is_absolute() && *d != home).unwrap_or_else(|| home.join("Downloads")))
}
