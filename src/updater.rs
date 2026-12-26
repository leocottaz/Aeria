//! Mises à jour depuis les Releases GitHub.
//! On cherche la plus haute version stable `vX.Y.Z` (ou, si l'utilisateur l'a coché, préversions `vX.Y.Z-dev1`
//! comprises) ; au clic, l'installateur de CETTE version est téléchargé
//! dans le dépôt officiel, vérifié d'après le `SHA256SUMS` de la même release, puis lancé en silencieux
//! (`/VERYSILENT /RELAUNCH=1` : il arrête ce dock, remplace les fichiers et le relance).
//! Linux : copie portable (dossier de l'exécutable modifiable) → l'archive `tar.gz` est vérifiée, son `aeria`
//! remplace l'exécutable (renommage atomique) ; paquet `.deb` (`/usr/bin/aeria`) → `pkexec apt-get install`.
//! Puis le dock se ferme et `main` se relance (`relaunch`).

use crate::feed::{Feed, News};
use serde_json::Value;

/// Dépôt officiel, et seulement lui.
const HOST: &str = "github.com";
const API_HOST: &str = "api.github.com";
const RELEASES_API: &str = "/repos/leocottaz/Aeria/releases?per_page=30";
pub const RELEASES: &str = "https://github.com/leocottaz/Aeria/releases";
const DOWNLOAD: &str = "/leocottaz/Aeria/releases/download/";
const MAX_INSTALLER: u64 = 300 << 20;
/// Délai entre deux vérifications (ms).
pub const CHECK_EVERY: i64 = 6 * 3600 * 1000;

/// Numéro compilé dans l'exécutable (`AERIA_VERSION=0.4.0 cargo build`), « 0.0.0 » en développement :
/// l'updater est alors inactif.
pub fn version() -> &'static str {
    option_env!("AERIA_VERSION").unwrap_or("0.0.0")
}

pub fn is_dev() -> bool {
    version() == "0.0.0"
}

/// « v1.2.3 » ou « 1.2.3 » → [1, 2, 3] ; rien pour tout autre format (préversions comprises).
pub fn parse(text: &str) -> Option<[u32; 3]> {
    let t = text.trim();
    let t = t.strip_prefix('v').unwrap_or(t);
    let mut out = [0; 3];
    let mut parts = t.split('.');
    for v in &mut out {
        let p = parts.next()?;
        if p.is_empty() || p.len() > 5 || !p.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        *v = p.parse().ok()?;
    }
    parts.next().is_none().then_some(out)
}

/// Version complète, préversion comprise : « v1.5.0-dev1 » → ([1, 5, 0], « dev1 »). Le suffixe suit les règles de
/// `tools/package.ps1` (lettres, chiffres et points, 20 au plus).
fn parse_full(text: &str) -> Option<([u32; 3], &str)> {
    let t = text.trim();
    let (base, pre) = t.split_once('-').unwrap_or((t, ""));
    let ok = t.len() == base.len() || (!pre.is_empty() && pre.len() <= 20 && pre.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.'));
    ok.then_some(())?;
    Some((parse(base)?, pre))
}

/// Ordre des suffixes : « dev2 » < « dev10 » (nombres comparés comme des nombres), et une version stable passe
/// après toutes ses préversions.
fn pre_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    match (a.is_empty(), b.is_empty()) {
        (true, true) => return Ordering::Equal,
        (true, false) => return Ordering::Greater,
        (false, true) => return Ordering::Less,
        _ => {}
    }
    let chunks = |s: &str| {
        let mut out: Vec<(bool, String)> = Vec::new();
        for c in s.chars() {
            let d = c.is_ascii_digit();
            match out.last_mut() {
                Some((ld, t)) if *ld == d => t.push(c),
                _ => out.push((d, c.to_string())),
            }
        }
        out
    };
    let (ca, cb) = (chunks(a), chunks(b));
    for ((da, ta), (db, tb)) in ca.iter().zip(&cb) {
        let o = if *da && *db {
            let (x, y) = (ta.trim_start_matches('0'), tb.trim_start_matches('0'));
            x.len().cmp(&y.len()).then(x.cmp(y))
        } else {
            ta.cmp(tb)
        };
        if o != Ordering::Equal {
            return o;
        }
    }
    ca.len().cmp(&cb.len())
}

fn cmp_versions(a: &str, b: &str) -> Option<std::cmp::Ordering> {
    let ((va, pa), (vb, pb)) = (parse_full(a)?, parse_full(b)?);
    Some(va.cmp(&vb).then_with(|| pre_cmp(pa, pb)))
}

pub fn is_newer(candidate: &str, current: &str) -> bool {
    cmp_versions(candidate, current) == Some(std::cmp::Ordering::Greater)
}

/// Préversion (« v1.5.0-dev1 ») ?
pub fn is_prerelease(tag: &str) -> bool {
    parse_full(tag).is_some_and(|(_, pre)| !pre.is_empty())
}

/// « v1.2.3 » ou « v1.2.3-dev1 » uniquement : rejette tout le reste, notamment les chemins et URL.
pub fn is_valid_tag(tag: &str) -> bool {
    tag.starts_with('v') && parse_full(tag).is_some()
}

/// Fichier attendu dans la release (même nom que pour la version C++ : une copie C++ installée se met donc à
/// jour vers celle-ci, et inversement).
pub fn asset_name(tag: &str) -> String {
    format!("Aeria-{tag}-windows-x64-setup.exe")
}

/// Archive Linux de la release (`tools/package-linux.sh`) : `Aeria-v1.5.0-linux-x86_64.tar.gz`.
pub fn linux_archive(tag: &str) -> String {
    format!("Aeria-{tag}-linux-{}.tar.gz", std::env::consts::ARCH)
}

/// Paquet Debian de la release : « v1.5.0-dev1 » → `aeria_1.5.0~dev1_amd64.deb` (même règle que le script).
pub fn linux_deb(tag: &str) -> String {
    let arch = match std::env::consts::ARCH {
        "x86_64" => "amd64",
        "aarch64" => "arm64",
        a => a,
    };
    format!("aeria_{}_{arch}.deb", tag.trim_start_matches('v').replacen('-', "~", 1))
}

/// Façon de se mettre à jour sous Linux.
#[cfg_attr(windows, allow(dead_code))]
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LinuxKind {
    /// exécutable dans un dossier modifiable (archive décompressée, `~/.local/bin`…) : remplacé sur place
    Portable,
    /// paquet `.deb` installé dans `/usr/bin` : `pkexec` (mot de passe demandé par le bureau) + apt/dpkg
    Deb,
}

/// Dossier de l'exécutable modifiable ? On y crée (et retire) un fichier témoin.
#[cfg(not(windows))]
fn dir_writable(dir: &std::path::Path) -> bool {
    let probe = dir.join(format!(".aeria-probe-{}", std::process::id()));
    let ok = std::fs::OpenOptions::new().write(true).create_new(true).open(&probe).is_ok();
    let _ = std::fs::remove_file(&probe);
    ok
}

#[cfg(not(windows))]
fn in_path(cmd: &str) -> Option<std::path::PathBuf> {
    // Chemins système d'abord : jamais un `pkexec` ou un `apt-get` posé dans un dossier de l'utilisateur.
    ["/usr/bin", "/bin", "/usr/sbin", "/sbin"].iter().map(|d| std::path::Path::new(d).join(cmd)).find(|p| p.is_file())
}

#[cfg(not(windows))]
fn linux_kind() -> Option<LinuxKind> {
    static KIND: std::sync::OnceLock<Option<LinuxKind>> = std::sync::OnceLock::new();
    *KIND.get_or_init(|| {
        let exe = std::env::current_exe().ok()?;
        let dir = exe.parent()?;
        if exe == std::path::Path::new("/usr/bin/aeria") {
            let packaged = std::path::Path::new("/var/lib/dpkg/info/aeria.list").exists();
            return (packaged && in_path("pkexec").is_some() && in_path("dpkg").is_some()).then_some(LinuxKind::Deb);
        }
        dir_writable(dir).then_some(LinuxKind::Portable)
    })
}

#[cfg(windows)]
fn linux_kind() -> Option<LinuxKind> {
    None
}

/// Exécutable à relancer une fois le dock fermé (Linux, après une mise à jour réussie).
static RELAUNCH: std::sync::Mutex<Option<std::path::PathBuf>> = std::sync::Mutex::new(None);

/// Appelé par `main` à la sortie : remplace ce processus par la nouvelle version, si une mise à jour l'a demandé.
/// `exec` plutôt qu'un processus fils : la socket d'instance unique est fermée (CLOEXEC), le nouveau dock la reprend.
pub fn relaunch() {
    #[cfg(not(windows))]
    if let Some(exe) = RELAUNCH.lock().ok().and_then(|mut r| r.take()) {
        use std::os::unix::process::CommandExt;
        let e = std::process::Command::new(&exe).args(std::env::args_os().skip(1)).exec();
        eprintln!("Relance impossible ({}) : {e}", exe.display());
    }
}

/// Lien de téléchargement de l'appli Android pour le QR code de l'annonce : l'APK de la même release que ce dock
/// (`release.yml`), ou la page des releases pour une version de développement.
pub fn android_apk_url() -> String {
    if is_dev() {
        return format!("{RELEASES}/latest");
    }
    let tag = format!("v{}", version());
    format!("https://{HOST}{DOWNLOAD}{tag}/Aeria-{tag}-android.apk")
}

/// Contenu d'un SHA256SUMS (« <sha256>  <nom> » par ligne) → empreinte du fichier en minuscules.
pub fn expected_hash(sums: &str, file: &str) -> Option<String> {
    sums.lines().find_map(|line| {
        let line = line.trim_end();
        let (hash, rest) = (line.get(..64)?, line.get(64..)?);
        if !hash.bytes().all(|b| b.is_ascii_hexdigit()) || !rest.starts_with(' ') {
            return None;
        }
        let name = rest.trim_start_matches(' ');
        let name = name.strip_prefix('*').unwrap_or(name); // mode binaire de sha256sum
        (name == file).then(|| hash.to_ascii_lowercase())
    })
}

/// Copie installée par le programme d'installation (`unins000.exe` à côté) : seule celle-là se met à jour
/// toute seule ; les autres renvoient vers GitHub.
pub fn can_self_update() -> bool {
    // Linux : copie portable dans un dossier modifiable, ou paquet .deb (voir `LinuxKind`).
    if cfg!(not(windows)) {
        return linux_kind().is_some();
    }
    std::env::current_exe().ok().and_then(|e| e.parent().map(|d| d.join("unins000.exe").exists())).unwrap_or(false)
}

/// Une release publiée.
#[derive(Clone, Debug)]
pub struct Release {
    pub tag: String,
    pub version: String,
    pub url: String,
    /// nouveautés : le texte Markdown de la release (section de CHANGELOG.md), sans le lien de comparaison
    pub notes: String,
}

/// Texte d'une release → nouveautés affichées : fins de ligne unifiées, sans la ligne « **Full Changelog**: … »
/// que le workflow ajoute pour GitHub.
fn notes(body: &str) -> String {
    let body = body.replace("\r\n", "\n");
    let lines: Vec<&str> = body.lines().filter(|l| !l.trim_start().starts_with("**Full Changelog**")).collect();
    lines.join("\n").trim().to_string()
}

/// Sections de CHANGELOG.md compilées dans l'exécutable : les nouveautés s'affichent dès le lancement, sans GitHub.
pub fn embedded() -> Vec<Release> {
    let log = include_str!("../CHANGELOG.md").replace("\r\n", "\n");
    log.split("\n## ")
        .skip(1)
        .filter_map(|s| {
            let (v, text) = s.split_once('\n')?;
            let v = v.trim();
            parse_full(v)?;
            Some(Release { tag: format!("v{v}"), version: v.into(), url: RELEASES.into(), notes: notes(text) })
        })
        .collect()
}

/// Nouveautés entre la version d'avant (`seen`, vide : inconnue) et celle installée : (version, texte Markdown), la
/// plus récente d'abord. Les notes d'une version reprennent celles de ses préversions (2.0.3 = 2.0.3-dev1, dev2…) :
/// ce que `seen` ou une version antérieure annonçait déjà est retiré, et rien n'est affiché deux fois.
pub fn whats_new(list: &[Release], seen: &str, current: &str) -> Vec<(String, String)> {
    let mut known = std::collections::HashSet::new();
    if !seen.is_empty() {
        for r in list.iter().filter(|r| !is_newer(&r.tag, seen)) {
            fresh(&r.notes, &mut known);
        }
    }
    list.iter()
        .filter(|r| if seen.is_empty() { r.version == current } else { is_newer(&r.tag, seen) && !is_newer(&r.tag, current) })
        .map(|r| (r.version.clone(), fresh(&r.notes, &mut known)))
        .filter(|(_, n)| !n.is_empty())
        .collect()
}

/// `notes` sans les points déjà dans `known` (qui reçoit les autres), ni les titres restés vides. Un point : une puce
/// et ses lignes en retrait, ou un paragraphe (ou tableau) entier.
fn fresh(notes: &str, known: &mut std::collections::HashSet<String>) -> String {
    let title = |l: &str| l.starts_with('#') || (l.len() > 4 && l.starts_with("**") && l.trim_end().ends_with("**"));
    let bullet = |l: &str| l.starts_with("- ") || l.starts_with("* ");
    // (titre ?, précédé d'une ligne vide ?, texte)
    let mut blocks: Vec<(bool, bool, String)> = Vec::new();
    let mut blank = false;
    for l in notes.lines() {
        if l.trim().is_empty() {
            blank = true;
            continue;
        }
        match blocks.last_mut() {
            Some((false, _, t)) if !title(l) && !bullet(l) && (!blank || l.starts_with([' ', '\t'])) => {
                t.push_str(if blank { "\n\n" } else { "\n" });
                t.push_str(l);
            }
            _ => blocks.push((title(l), blank, l.into())),
        }
        blank = false;
    }
    // Un point final ajouté ou retiré entre deux versions ne compte pas.
    blocks.retain(|(title, _, t)| *title || known.insert(t.trim_start_matches(['-', '*', ' ']).trim_end_matches(['.', ' ']).to_string()));
    let mut out = String::new();
    for (i, (title, blank, t)) in blocks.iter().enumerate() {
        if *title && blocks.get(i + 1).is_none_or(|n| n.0) {
            continue;
        }
        if !out.is_empty() {
            out.push_str(if *blank || *title { "\n\n" } else { "\n" });
        }
        out.push_str(t);
    }
    out
}

/// Releases publiées, la plus récente d'abord : les stables seulement, ou aussi les préversions (`dev`).
fn releases(json: &Value, dev: bool) -> Vec<Release> {
    let mut out: Vec<Release> = json
        .as_array()
        .into_iter()
        .flatten()
        .filter(|r| !r["draft"].as_bool().unwrap_or(false))
        .filter_map(|r| {
            let tag = r["tag_name"].as_str()?;
            // Une préversion n'est retenue que cochée, et seulement si GitHub la marque « pre-release » (sinon,
            // numéro et marque se contredisent : ignorée).
            let pre = r["prerelease"].as_bool().unwrap_or(false);
            if !is_valid_tag(tag) || pre != is_prerelease(tag) || (pre && !dev) {
                return None;
            }
            Some(Release {
                tag: tag.into(),
                version: tag.trim_start_matches('v').into(),
                url: r["html_url"].as_str().unwrap_or(RELEASES).into(),
                notes: notes(r["body"].as_str().unwrap_or("")),
            })
        })
        .collect();
    out.sort_by(|a, b| cmp_versions(&b.tag, &a.tag).unwrap_or(std::cmp::Ordering::Equal));
    out
}

/// Liste des releases (fil de fond) → `News::Releases` ; `None` : GitHub injoignable. `dev` : préversions comprises.
pub fn check(feed: &Feed, dev: bool) {
    let feed = feed.clone();
    std::thread::spawn(move || {
        let reply = crate::http::get(API_HOST, RELEASES_API, "Accept: application/vnd.github+json\r\n", 15000);
        let list = reply.ok().filter(|r| r.status == 200).and_then(|r| serde_json::from_slice::<Value>(&r.body).ok()).map(|j| releases(&j, dev));
        feed.send(News::Releases(list));
    });
}

/// Avancement d'une installation.
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    Downloading(u8),
    Verifying,
    Installing,
    Restarting,
    Error(String),
}

/// Télécharge, vérifie et lance l'installateur de `tag` (fil de fond) → `News::Update`.
pub fn install(feed: &Feed, tag: &str) {
    let post = {
        let feed = feed.clone();
        move |s: Step| feed.send(News::Update(s))
    };
    if !is_valid_tag(tag) {
        return post(Step::Error("Numéro de version invalide.".into()));
    }
    if !can_self_update() {
        return post(Step::Error(
            "Cette copie n'a pas été installée par le programme d'installation : télécharge la nouvelle version depuis GitHub.".into(),
        ));
    }
    let tag = tag.to_string();
    std::thread::spawn(move || {
        if let Err(e) = run(&tag, &post) {
            post(Step::Error(e));
        }
    });
}

fn run(tag: &str, post: &dyn Fn(Step)) -> Result<(), String> {
    let kind = linux_kind();
    let asset = match kind {
        Some(LinuxKind::Portable) => linux_archive(tag),
        Some(LinuxKind::Deb) => linux_deb(tag),
        None => asset_name(tag),
    };
    let base = format!("{DOWNLOAD}{tag}/");
    // 1. L'empreinte attendue, dans le SHA256SUMS de la même release.
    post(Step::Downloading(0));
    let sums = crate::http::get(HOST, &format!("{base}SHA256SUMS"), "", 30000)
        .ok()
        .filter(|r| r.status == 200)
        .ok_or("SHA256SUMS introuvable dans la release.")?;
    let sums = String::from_utf8_lossy(&sums.body[..sums.body.len().min(64 << 10)]).into_owned();
    let hash = expected_hash(&sums, &asset).ok_or(format!("L'empreinte de {asset} est absente de SHA256SUMS : mise à jour annulée."))?;

    // 2. Le fichier, dans un dossier dédié, vérifié en le recevant.
    let dir = download_dir()?;
    let file = dir.join(&asset);
    let _ = std::fs::remove_file(&file);
    let mut last = 0u8;
    crate::http::download(HOST, &format!("{base}{asset}"), &file, MAX_INSTALLER, &hash, &mut |p| {
        if p >= last + 3 && p < 100 {
            last = p;
            post(Step::Downloading(p));
        }
    })?;
    post(Step::Verifying);

    // 3. Installation. Windows : silencieuse par-dessus, l'installateur arrête ce dock puis le relance.
    //    Linux : remplacement, puis le dock se ferme et `main` le relance (`relaunch`).
    post(Step::Installing);
    match kind {
        None => launch(&file)?,
        Some(k) => {
            let exe = install_linux(k, &file, &dir);
            let _ = std::fs::remove_file(&file);
            *RELAUNCH.lock().map_err(|_| "Erreur interne.")? = Some(exe?);
        }
    }
    post(Step::Restarting);
    Ok(())
}

/// Dossier des téléchargements. Linux : dans le cache de l'utilisateur, en 0700 (pas `/tmp`, partagé : un autre
/// compte pourrait y préparer le dossier).
fn download_dir() -> Result<std::path::PathBuf, String> {
    #[cfg(windows)]
    let dir = std::env::temp_dir().join("Aeria-update");
    #[cfg(not(windows))]
    let dir = {
        let cache = std::env::var_os("XDG_CACHE_HOME")
            .map(std::path::PathBuf::from)
            .filter(|p| p.is_absolute())
            .or_else(|| std::env::var_os("HOME").map(|h| std::path::Path::new(&h).join(".cache")))
            .ok_or("Dossier personnel introuvable.")?;
        cache.join("aeria-update")
    };
    let err = |e: std::io::Error| format!("Impossible d'écrire dans {} : {e}", dir.display());
    #[cfg(not(windows))]
    {
        use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
        std::fs::DirBuilder::new().recursive(true).mode(0o700).create(&dir).map_err(err)?;
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).map_err(err)?;
    }
    #[cfg(windows)]
    std::fs::create_dir_all(&dir).map_err(err)?;
    Ok(dir)
}

/// Installe le fichier vérifié ; rend l'exécutable à relancer.
#[cfg(not(windows))]
fn install_linux(kind: LinuxKind, file: &std::path::Path, dir: &std::path::Path) -> Result<std::path::PathBuf, String> {
    use std::process::Command;
    // Avant tout remplacement : ensuite, /proc/self/exe désigne l'ancien fichier, « (deleted) ».
    let exe = std::env::current_exe().map_err(|e| format!("Exécutable introuvable ({e})."))?;
    match kind {
        LinuxKind::Portable => install_archive(file, dir, &exe)?,
        LinuxKind::Deb => {
            // pkexec : le bureau demande le mot de passe. apt-get résout d'éventuelles nouvelles dépendances.
            let pkexec = in_path("pkexec").ok_or("pkexec est introuvable.")?;
            let mut cmd = Command::new(pkexec);
            match in_path("apt-get") {
                Some(apt) => cmd.arg(apt).args(["install", "-y", "--allow-downgrades"]).arg(file),
                None => cmd.arg(in_path("dpkg").ok_or("dpkg est introuvable.")?).arg("-i").arg(file),
            };
            let status = cmd.status().map_err(|e| format!("Impossible de lancer pkexec ({e})."))?;
            match status.code() {
                Some(0) => {}
                Some(126) | Some(127) => return Err("Installation annulée : mot de passe refusé ou non saisi.".into()),
                _ => return Err("Le paquet n'a pas pu être installé.".into()),
            }
        }
    }
    Ok(exe)
}

/// Archive `tar.gz` vérifiée → son `aeria` remplace `exe`. Seul `aeria` est extrait, dans un sous-dossier vide.
#[cfg(not(windows))]
fn install_archive(file: &std::path::Path, dir: &std::path::Path, exe: &std::path::Path) -> Result<(), String> {
    let out = dir.join("extract");
    let _ = std::fs::remove_dir_all(&out);
    std::fs::create_dir_all(&out).map_err(|e| format!("Impossible de préparer l'extraction ({e})."))?;
    let tar = in_path("tar").ok_or("La commande « tar » est introuvable.")?;
    let ok = std::process::Command::new(tar).arg("-xzf").arg(file).arg("-C").arg(&out).arg("--no-same-owner").arg("aeria").stderr(std::process::Stdio::null()).status();
    let new = out.join("aeria");
    let r = if ok.is_ok_and(|s| s.success()) && new.symlink_metadata().is_ok_and(|m| m.is_file()) {
        replace_exe(&new, exe)
    } else {
        Err("Archive illisible : mise à jour annulée.".into())
    };
    let _ = std::fs::remove_dir_all(&out);
    r
}

#[cfg(windows)]
fn install_linux(_: LinuxKind, _: &std::path::Path, _: &std::path::Path) -> Result<std::path::PathBuf, String> {
    Err("Réservé à Linux.".into())
}

/// Remplace `exe` par `new` : copie à côté (même système de fichiers), droits 755, puis renommage atomique
/// (l'ancien fichier reste ouvert par ce processus jusqu'à sa fin).
#[cfg(not(windows))]
fn replace_exe(new: &std::path::Path, exe: &std::path::Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    let dir = exe.parent().ok_or("Dossier de l'exécutable introuvable.")?;
    let tmp = dir.join(".aeria.new");
    let _ = std::fs::remove_file(&tmp);
    let r = (|| {
        std::fs::copy(new, &tmp)?;
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755))?;
        std::fs::rename(&tmp, exe)
    })();
    if let Err(e) = r {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("Impossible de remplacer {} : {e}", exe.display()));
    }
    Ok(())
}

#[cfg(not(windows))]
fn launch(_: &std::path::Path) -> Result<(), String> {
    Err("Pas d'installateur sous Linux.".into())
}

#[cfg(windows)]
fn launch(file: &std::path::Path) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    std::process::Command::new(file)
        .args(["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/RELAUNCH=1"])
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map(drop)
        .map_err(|e| format!("Impossible de lancer l'installateur ({e})."))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions() {
        assert_eq!(parse("v1.2.3"), Some([1, 2, 3]));
        assert_eq!(parse("0.10.0"), Some([0, 10, 0]));
        for bad in ["v1.2", "v1.2.3-dev", "v1.2.3.4", "v1..3", "x1.2.3", "v123456.0.0", "../v1.2.3"] {
            assert_eq!(parse(bad), None, "{bad}");
        }
        assert!(is_newer("v0.10.0", "0.9.9"));
        assert!(is_newer("v0.3.1-dev", "0.3.0"));
        assert!(!is_newer("v0.3.0", "0.3.0"));
        assert!(is_valid_tag("v1.2.3") && !is_valid_tag("1.2.3") && !is_valid_tag("v1.2.3/x"));
        // Préversions
        assert!(is_newer("v1.5.0", "1.5.0-dev3") && !is_newer("v1.5.0-dev3", "1.5.0"));
        assert!(is_newer("v1.5.0-dev10", "1.5.0-dev2") && is_newer("v1.5.0-dev1", "1.4.0"));
        assert!(is_newer("v1.5.0-rc1", "1.5.0-dev9") && !is_newer("v1.5.0-dev1", "1.5.0-dev1"));
        assert!(is_valid_tag("v1.5.0-dev1") && is_prerelease("v1.5.0-dev1") && !is_prerelease("v1.5.0"));
        for bad in ["v1.5.0-", "v1.5.0-dev/x", "v1.5.0-../a", "v1.5.0-dev 1", "v1.5.0-aaaaaaaaaaaaaaaaaaaaa"] {
            assert!(!is_valid_tag(bad), "{bad}");
        }
    }

    #[test]
    fn sums() {
        let h = "A".repeat(64);
        let sums = format!("{}  autre.exe\r\n{h} *Aeria-v1.2.3-windows-x64-setup.exe\nbad line\n", "b".repeat(64));
        assert_eq!(expected_hash(&sums, "Aeria-v1.2.3-windows-x64-setup.exe"), Some("a".repeat(64)));
        assert_eq!(expected_hash(&sums, "Aeria-v1.2.4-windows-x64-setup.exe"), None);
    }

    #[test]
    fn linux_assets() {
        let arch = std::env::consts::ARCH;
        assert_eq!(linux_archive("v1.5.0"), format!("Aeria-v1.5.0-linux-{arch}.tar.gz"));
        if arch == "x86_64" {
            assert_eq!(linux_deb("v1.5.0"), "aeria_1.5.0_amd64.deb");
            assert_eq!(linux_deb("v1.5.0-dev1"), "aeria_1.5.0~dev1_amd64.deb");
        }
    }

    #[cfg(not(windows))]
    #[test]
    fn replace_in_place() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("aeria-replace-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (exe, new) = (dir.join("aeria"), dir.join("nouveau"));
        std::fs::write(&exe, "ancien").unwrap();
        std::fs::write(&new, "nouveau").unwrap();
        replace_exe(&new, &exe).unwrap();
        assert_eq!(std::fs::read_to_string(&exe).unwrap(), "nouveau");
        assert_eq!(std::fs::metadata(&exe).unwrap().permissions().mode() & 0o777, 0o755);
        assert!(!dir.join(".aeria.new").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(not(windows))]
    #[test]
    fn archive_installee() {
        let dir = std::env::temp_dir().join(format!("aeria-archive-{}", std::process::id()));
        let (src, work) = (dir.join("src"), dir.join("work"));
        std::fs::create_dir_all(&src).unwrap();
        std::fs::write(src.join("aeria"), "v2").unwrap();
        std::fs::write(src.join("aeria.svg"), "<svg/>").unwrap();
        let tgz = dir.join("a.tar.gz");
        let st = std::process::Command::new("tar").arg("-czf").arg(&tgz).arg("-C").arg(&src).args(["aeria", "aeria.svg"]).status().unwrap();
        assert!(st.success());
        let exe = dir.join("aeria");
        std::fs::write(&exe, "v1").unwrap();
        install_archive(&tgz, &work, &exe).unwrap();
        assert_eq!(std::fs::read_to_string(&exe).unwrap(), "v2");
        assert!(!work.join("extract").exists());
        // Archive sans `aeria` : rien n'est remplacé.
        std::fs::write(&exe, "v1").unwrap();
        let st = std::process::Command::new("tar").arg("-czf").arg(&tgz).arg("-C").arg(&src).arg("aeria.svg").status().unwrap();
        assert!(st.success());
        assert!(install_archive(&tgz, &work, &exe).is_err());
        assert_eq!(std::fs::read_to_string(&exe).unwrap(), "v1");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn nouveautes_depuis_la_version_precedente() {
        let r = |v: &str, n: &str| Release { tag: format!("v{v}"), version: v.into(), url: String::new(), notes: n.into() };
        let list = [
            r("2.2.0", "- Pas encore installée"),
            r("2.1.0-dev1", "**Ajustements :**\n- Modes"),
            r("2.0.3", "**Nouveautés :**\n- Groq\n- Spotifast\n\n**Bugs résolus :**\n- Linux."),
            r("2.0.3-dev4", "**Nouveautés :**\n- Groq\n- Spotifast\n\n**Bugs résolus :**\n- Linux"),
            r("2.0.3-dev3", "**Nouveautés :**\n- Groq\n\n**Bugs résolus :**\n- Linux"),
            r("2.0.2", "- Notes"),
        ];
        let get = |seen: &str, v: &str| whats_new(&list, seen, v);
        let own = |l: &[(&str, &str)]| l.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect::<Vec<_>>();
        let modes = ("2.1.0-dev1", "**Ajustements :**\n- Modes");
        // Préversion → suivante : les points déjà connus et les titres vides disparaissent.
        assert_eq!(get("2.0.3-dev4", "2.1.0-dev1"), own(&[modes]));
        assert_eq!(get("2.0.3-dev3", "2.1.0-dev1"), own(&[modes, ("2.0.3", "**Nouveautés :**\n- Spotifast")]));
        // Stable → stable : tout, une seule fois, sans les préversions en double.
        assert_eq!(get("2.0.2", "2.0.3"), own(&[("2.0.3", list[2].notes.as_str())]));
        // Rien de neuf ; version d'avant inconnue : seulement la version installée.
        assert!(get("2.0.3-dev4", "2.0.3").is_empty());
        assert_eq!(get("", "2.0.2"), own(&[("2.0.2", "- Notes")]));
        // Tableaux et lignes en retrait restent entiers.
        let n = "- Un :\n\n| a | b |\n| --- | --- |\n| 1 | 2 |\n\n*Fin*\n\n- Deux\n  suite";
        assert_eq!(fresh(n, &mut Default::default()), n);
    }

    #[test]
    fn release_list() {
        let j: Value = serde_json::from_str(
            r#"[{"tag_name":"v0.3.1-dev","prerelease":true,"body":"- test"},
                {"tag_name":"v0.2.0","body":"- Un\r\n* Deux\n\nTexte"},
                {"tag_name":"v0.3.0","draft":false,"body":"","html_url":"https://github.com/leocottaz/Aeria/releases/tag/v0.3.0"},
                {"tag_name":"v0.4.0","draft":true}]"#,
        )
        .unwrap();
        let r = releases(&j, false);
        assert_eq!(r.iter().map(|r| r.tag.as_str()).collect::<Vec<_>>(), ["v0.3.0", "v0.2.0"]);
        assert_eq!(r[1].notes, "- Un\n* Deux\n\nTexte");
        assert_eq!(notes("- a\r\n\r\n**Full Changelog**: https://github.com/x/compare/v1...v2\r\n"), "- a");
        assert_eq!(r[0].version, "0.3.0");
        let r = releases(&j, true);
        assert_eq!(r.iter().map(|r| r.tag.as_str()).collect::<Vec<_>>(), ["v0.3.1-dev", "v0.3.0", "v0.2.0"]);
        assert_eq!(r[0].version, "0.3.1-dev");
        // Numéro de préversion sans la marque « pre-release » : ignorée.
        let j: Value = serde_json::from_str(r#"[{"tag_name":"v0.9.0-dev1","prerelease":false}]"#).unwrap();
        assert!(releases(&j, true).is_empty());
    }
}
