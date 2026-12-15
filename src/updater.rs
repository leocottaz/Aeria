//! Mises à jour depuis les Releases GitHub.
//! On cherche la plus haute version stable `vX.Y.Z` (ou, si l'utilisateur l'a coché, préversions `vX.Y.Z-dev1`
//! comprises) ; au clic, l'installateur de CETTE version est téléchargé
//! dans le dépôt officiel, vérifié d'après le `SHA256SUMS` de la même release, puis lancé en silencieux
//! (`/VERYSILENT /RELAUNCH=1` : il arrête ce dock, remplace les fichiers et le relance).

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
    // Linux : le paquet s'installe par le gestionnaire de la distribution (comme la version C++).
    if cfg!(not(windows)) {
        return false;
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
    if cfg!(not(windows)) {
        return post(Step::Error(
            "La mise à jour automatique n'est pas disponible sous Linux : installe la nouvelle version avec ton gestionnaire de paquets ou depuis la page de la release.".into(),
        ));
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
    let asset = asset_name(tag);
    let base = format!("{DOWNLOAD}{tag}/");
    // 1. L'empreinte attendue, dans le SHA256SUMS de la même release.
    post(Step::Downloading(0));
    let sums = crate::http::get(HOST, &format!("{base}SHA256SUMS"), "", 30000)
        .ok()
        .filter(|r| r.status == 200)
        .ok_or("SHA256SUMS introuvable dans la release.")?;
    let sums = String::from_utf8_lossy(&sums.body[..sums.body.len().min(64 << 10)]).into_owned();
    let hash = expected_hash(&sums, &asset).ok_or(format!("L'empreinte de {asset} est absente de SHA256SUMS : mise à jour annulée."))?;

    // 2. L'installateur, dans un dossier temporaire dédié, vérifié en le recevant.
    let dir = std::env::temp_dir().join("Aeria-update");
    std::fs::create_dir_all(&dir).map_err(|e| format!("Impossible d'écrire dans {} : {e}", dir.display()))?;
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

    // 3. Installation silencieuse par-dessus ; l'installateur arrête ce dock puis le relance.
    post(Step::Installing);
    launch(&file)?;
    post(Step::Restarting);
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
