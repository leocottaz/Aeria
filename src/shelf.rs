//! Étagère : fichiers gardés dans le dock en attendant d'être ressortis ailleurs. Elle ne retient que leur
//! chemin : rien n'est copié, déplacé ni supprimé.

use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};

/// Ressortir un fichier n'existe que sous Windows pour l'instant : ailleurs, un dépôt rejoint la conversation.
pub const ON: bool = cfg!(any(windows, test));
/// Fichiers gardés au plus.
pub const MAX: usize = 50;

/// Ce que l'étagère retient de fichiers déposés. Lit le disque : pas sur le fil de la fenêtre.
pub fn read(paths: &[PathBuf]) -> Vec<Map<String, Value>> {
    let items = paths.iter().filter_map(|p| {
        let meta = std::fs::metadata(p).ok()?;
        let v = json!({"id": crate::model::uid(), "path": p.to_str()?, "dir": meta.is_dir(), "size": meta.len()});
        v.as_object().cloned()
    });
    items.collect()
}

/// Nom du fichier et nom du dossier qui le contient.
pub fn names(path: &str) -> (String, String) {
    let p = Path::new(path);
    let name = |p: &Path| p.file_name().map_or_else(|| p.display().to_string(), |n| n.to_string_lossy().into_owned());
    (name(p), p.parent().map(name).unwrap_or_default())
}

pub fn icon(path: &str, dir: bool) -> &'static str {
    const IMAGES: [&str; 10] = ["png", "jpg", "jpeg", "gif", "webp", "bmp", "svg", "heic", "avif", "ico"];
    const SOUNDS: [&str; 6] = ["mp3", "wav", "flac", "ogg", "m4a", "aac"];
    let ext = Path::new(path).extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    match ext.as_str() {
        _ if dir => "folder",
        e if IMAGES.contains(&e) => "image",
        e if SOUNDS.contains(&e) => "music",
        _ => "file",
    }
}

pub fn size(n: i64) -> String {
    let units = [("Go", 1e9), ("Mo", 1e6), ("Ko", 1e3)];
    match units.into_iter().find(|u| n as f64 >= u.1) {
        Some((u, k)) => {
            let v = n as f64 / k;
            format!("{v:.*} {u}", if v < 10.0 { 1 } else { 0 }).replace('.', ",")
        }
        None => format!("{n} o"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tailles_et_noms() {
        assert_eq!([size(0), size(1500), size(24_000_000), size(3_200_000_000)], ["0 o", "1,5 Ko", "24 Mo", "3,2 Go"]);
        let p = Path::new("Photos").join("Été.PNG");
        assert_eq!(names(p.to_str().unwrap()), ("Été.PNG".into(), "Photos".into()));
        assert_eq!((icon("a/b.PNG", false), icon("a/b.png", true), icon("sans", false)), ("image", "folder", "file"));
    }
}
