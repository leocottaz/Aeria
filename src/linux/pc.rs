//! PC sous Linux : recherche de fichiers en parcourant le dossier personnel,
//! ouverture par `xdg-open`, volume par `wpctl` ou `pactl`, verrouillage par `loginctl`, sélecteur de fichiers GTK,
//! applis lancées lues dans `/proc`.

use super::{fold, open, read_files, score, Do, Feed, Found, News, Query, MAX_RESULTS};
use crate::linux::ffi::*;
use std::collections::HashSet;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant, UNIX_EPOCH};

const MAX_VISITED: usize = 200_000;
const MAX_TIME: Duration = Duration::from_secs(6);

/// Parcourt le dossier personnel (sans suivre les liens ni entrer dans les dossiers cachés).
pub(super) fn search_all(q: &Query) -> Vec<Found> {
    let home = std::env::var_os("HOME").map(std::path::PathBuf::from).unwrap_or_default();
    let words: Vec<String> = q.words.iter().map(|w| fold(w)).collect();
    let day = |s: &Option<String>, end: bool| {
        let s = s.as_ref()?;
        let (y, m, d) = (s[..4].parse().ok()?, s[5..7].parse().ok()?, s[8..10].parse().ok()?);
        let start = crate::clock::from_local(y, m, d, 0, 0)?;
        Some(if end { start + crate::clock::DAY_MS } else { start })
    };
    let (from, to) = (day(&q.from, false), day(&q.to, true));
    let (deadline, mut visited) = (Instant::now() + MAX_TIME, 0usize);
    let mut hits: Vec<(Found, i32, bool)> = Vec::new();
    let mut stack = vec![home];
    while let Some(dir) = stack.pop() {
        let Ok(list) = std::fs::read_dir(&dir) else { continue };
        for e in list.flatten() {
            visited += 1;
            if visited > MAX_VISITED || (visited & 0x3ff == 0 && Instant::now() > deadline) {
                stack.clear();
                break;
            }
            let name = e.file_name().to_string_lossy().into_owned();
            let Ok(kind) = e.file_type() else { continue };
            if name.starts_with('.') || kind.is_symlink() {
                continue;
            }
            if kind.is_dir() {
                if name != "node_modules" {
                    stack.push(e.path());
                }
                continue;
            }
            let ext = name.rsplit_once('.').map_or(String::new(), |e| e.1.to_lowercase());
            if !q.exts.is_empty() && !q.exts.contains(&ext) {
                continue;
            }
            let low = fold(&name);
            let named = words.iter().filter(|w| low.contains(w.as_str())).count();
            if !words.is_empty() && named == 0 {
                continue;
            }
            let all = named == words.len();
            if !all && hits.len() > 400 {
                continue;
            }
            let Ok(meta) = e.metadata() else { continue };
            let modified = meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_millis() as i64);
            if from.is_some_and(|f| modified < f) || to.is_some_and(|t| modified >= t) {
                continue;
            }
            let path = e.path().display().to_string();
            let s = score(&path, &words);
            hits.push((Found { path, modified, size: meta.len() as i64 }, s, all));
        }
    }
    // Des fichiers avec tous les mots : on ne garde qu'eux, sinon les approchants.
    if hits.iter().any(|h| h.2) {
        hits.retain(|h| h.2);
    }
    hits.sort_by_key(|h| (-h.1, -h.0.modified));
    hits.truncate(MAX_RESULTS);
    hits.into_iter().map(|h| h.0).collect()
}

fn spawn(cmd: &str, args: &[&str]) -> bool {
    let c = Command::new(cmd).args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
    // Attendu sur un fil à part : pas de processus zombie.
    c.map(|mut c| drop(std::thread::spawn(move || c.wait()))).is_ok()
}

fn run_quiet(cmd: &str, args: &[&str]) -> bool {
    Command::new(cmd).args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success())
}

fn runnable(path: &str) -> bool {
    const EXT: [&str; 22] = [
        ".sh", ".bash", ".zsh", ".fish", ".py", ".pl", ".rb", ".js", ".desktop", ".appimage", ".run", ".bin", ".jar", ".exe", ".bat",
        ".cmd", ".ps1", ".msi", ".deb", ".rpm", ".flatpakref", ".command",
    ];
    let low = path.to_lowercase();
    if EXT.iter().any(|e| low.ends_with(e)) {
        return true;
    }
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

/// Ouvre un fichier trouvé. Un programme ou un script n'est jamais lancé : on montre son dossier.
pub fn open_file(path: &str) {
    if crate::store::trial() {
        return;
    }
    if !runnable(path) {
        return open(path);
    }
    if let Some(dir) = Path::new(path).parent() {
        spawn("xdg-open", &[&dir.display().to_string()]);
    }
}

/// Étape « open » d'un mode : adresse, fichier, dossier, programme ou nom de commande.
fn open_target(v: &str) {
    if v.starts_with("http://") || v.starts_with("https://") {
        spawn("xdg-open", &[v]);
    } else if Path::new(v).exists() {
        if v.to_lowercase().ends_with(".desktop") {
            spawn("gtk-launch", &[Path::new(v).file_stem().map_or("", |s| s.to_str().unwrap_or(""))]);
        } else if runnable(v) && !v.to_lowercase().ends_with(".sh") && Path::new(v).is_file() {
            spawn(v, &[]); // programme choisi par l'utilisateur pour son mode
        } else {
            spawn("xdg-open", &[v]);
        }
    } else if !v.contains('/') {
        spawn(v, &[]); // nom de commande dans le PATH (ex. firefox)
    }
}

/// Sélecteur de fichiers GTK, sur le fil de l'interface (GTK n'en a qu'un) ; renvoie les chemins choisis.
fn choose(owner: isize, title: &str, many: bool, images: bool) -> Vec<std::path::PathBuf> {
    unsafe {
        let t = cstr(title);
        let (cancel, ok) = (cstr("_Annuler"), cstr("_Ouvrir"));
        let d = gtk_file_chooser_dialog_new(t.as_ptr(), owner as Obj, 0, cancel.as_ptr(), -6i32, ok.as_ptr(), -3i32, std::ptr::null::<i8>());
        gtk_file_chooser_set_select_multiple(d, many as gboolean);
        if images {
            let f = gtk_file_filter_new();
            let name = cstr("Images");
            gtk_file_filter_set_name(f, name.as_ptr());
            for m in ["jpeg", "png", "webp", "bmp", "gif", "heic", "avif", "tiff"] {
                let m = cstr(&format!("image/{m}"));
                gtk_file_filter_add_mime_type(f, m.as_ptr());
            }
            gtk_file_chooser_add_filter(d, f);
        }
        let mut out = Vec::new();
        if gtk_dialog_run(d) == -3 {
            let list = gtk_file_chooser_get_filenames(d);
            let mut at = list;
            while !at.is_null() {
                let p = (*at).data as *mut std::ffi::c_char;
                out.push(std::path::PathBuf::from(text(p)));
                g_free(p as _);
                at = (*at).next;
            }
            g_slist_free(list);
        }
        gtk_widget_destroy(d);
        out
    }
}

/// Fenêtre de choix d'une appli ou d'un fichier, pour une étape d'un mode.
pub fn pick(feed: &Feed, owner: isize) {
    let p = choose(owner, "Choisir une application ou un fichier", false, false);
    feed.send(News::Picked(p.first().map(|p| p.display().to_string()).unwrap_or_default()));
}

/// Fenêtre de choix des fichiers à joindre à un message ; ils sont lus sur un fil de fond.
pub fn pick_files(feed: &Feed, owner: isize) {
    let paths = choose(owner, "Joindre un fichier (image, PDF, texte)", true, false);
    if !paths.is_empty() {
        let feed = feed.clone();
        std::thread::spawn(move || feed.send(News::Files(read_files(&paths))));
    }
}

/// Fenêtre de choix de la photo de profil ; elle est lue et réduite sur un fil de fond.
pub fn pick_photo(feed: &Feed, owner: isize) {
    if let Some(p) = choose(owner, "Choisir ta photo de profil", false, true).into_iter().next() {
        let feed = feed.clone();
        std::thread::spawn(move || feed.send(News::Photo(crate::photo::load(&p))));
    }
}

/// Sortie audio par défaut : PipeWire/WirePlumber (wpctl), à défaut PulseAudio (pactl).
fn set_volume(percent: i32) {
    let percent = percent.clamp(0, 100);
    let mute = if percent == 0 { "1" } else { "0" };
    if run_quiet("wpctl", &["set-volume", "@DEFAULT_AUDIO_SINK@", &format!("{:.2}", percent as f32 / 100.0)]) {
        run_quiet("wpctl", &["set-mute", "@DEFAULT_AUDIO_SINK@", mute]);
    } else if run_quiet("pactl", &["set-sink-volume", "@DEFAULT_SINK@", &format!("{percent}%")]) {
        run_quiet("pactl", &["set-sink-mute", "@DEFAULT_SINK@", mute]);
    }
}

fn set_mute(how: &str) {
    let v = match how {
        "toggle" => "toggle",
        "off" => "0",
        _ => "1",
    };
    if !run_quiet("wpctl", &["set-mute", "@DEFAULT_AUDIO_SINK@", v]) {
        run_quiet("pactl", &["set-sink-mute", "@DEFAULT_SINK@", v]);
    }
}

/// Lance les étapes l'une après l'autre. `playing` : la musique joue au départ ; `music` transmet un ordre au lecteur.
pub fn run_steps(steps: Vec<(String, String)>, mut playing: bool, music: impl Fn(Do) + Send + 'static) {
    if crate::store::trial() {
        return;
    }
    std::thread::spawn(move || {
        for (kind, value) in &steps {
            match (kind.as_str(), value.as_str()) {
                ("open", v) if !v.is_empty() => open_target(v),
                ("volume", v) => set_volume(v.parse().unwrap_or(0)),
                ("music", "play" | "pause") => {
                    if (value == "play") != playing {
                        music(Do::Toggle);
                        playing = !playing;
                    }
                }
                ("music", "next") => music(Do::Next),
                ("music", "previous") => music(Do::Prev),
                ("mute", v) => set_mute(v),
                ("lock", _) => {
                    if !run_quiet("loginctl", &["lock-session"]) {
                        run_quiet("xdg-screensaver", &["lock"]);
                    }
                }
                ("wait", v) => std::thread::sleep(Duration::from_secs(v.parse::<u64>().unwrap_or(0).min(60))),
                _ => {}
            }
        }
    });
}

/// Surveille l'ouverture de quelques applis, par leur nom de programme (en minuscules).
#[derive(Default)]
pub struct AppWatch {
    names: Vec<String>,
    running: HashSet<String>,
}

impl AppWatch {
    pub fn set(&mut self, names: Vec<String>) {
        if names != self.names {
            self.names = names;
            self.running = self.look(); // ce qui tourne déjà ne déclenche rien
        }
    }

    /// Un processus correspond par son nom court (`comm`) ou par celui de son exécutable ; « firefox.exe » compte
    /// aussi pour « firefox ».
    fn look(&self) -> HashSet<String> {
        let mut out = HashSet::new();
        if self.names.is_empty() || crate::store::trial() {
            return out;
        }
        let Ok(all) = std::fs::read_dir("/proc") else { return out };
        for e in all.flatten() {
            let pid = e.file_name();
            if !pid.to_string_lossy().bytes().all(|b| b.is_ascii_digit()) {
                continue;
            }
            let comm = std::fs::read_to_string(e.path().join("comm")).unwrap_or_default().trim().to_lowercase();
            let exe = std::fs::read_link(e.path().join("exe"))
                .ok()
                .and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_lowercase()))
                .unwrap_or_default();
            for n in &self.names {
                let short = n.strip_suffix(".exe").unwrap_or(n);
                if [&comm, &exe].iter().any(|c| !c.is_empty() && (c.as_str() == n || c.as_str() == short)) {
                    out.insert(n.clone());
                }
            }
        }
        out
    }

    /// Applis ouvertes depuis le dernier appel.
    pub fn started(&mut self) -> Vec<String> {
        if self.names.is_empty() {
            return Vec::new();
        }
        let now = self.look();
        let new = now.difference(&self.running).cloned().collect();
        self.running = now;
        new
    }
}
