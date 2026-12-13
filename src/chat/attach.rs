//! Pièces jointes du chat : images, PDF et textes. `read` travaille sur un fil de fond.

use super::prompts::Route;
use crate::gfx::image::{self, Image};
use serde_json::{json, Value};
use std::io::Read;
use std::path::Path;

pub const MAX_FILES: usize = 5;
/// octets de texte gardés par fichier (le reste est coupé)
const MAX_TEXT: usize = 100 * 1024;
const MAX_PDF: usize = 8 << 20;
/// au-delà, l'image est réduite (l'API le ferait de toute façon)
const MAX_SIDE: usize = 1568;
/// image plus lourde : refaite en JPEG
const MAX_IMAGE: usize = 3 << 20;
const TEXT: &str = " txt md markdown csv tsv json jsonl xml htm html css scss js mjs cjs ts tsx jsx py rb go rs c h cpp hpp cc cs java kt \
swift php sh bat ps1 sql yml yaml toml ini cfg conf log tex srt vtt lrc ics svg ";
const OTHER_MEDIA: &str = " bmp tif tiff heic heif avif ico mp3 wav flac ogg m4a aac wma mp4 mkv avi mov webm wmv ";

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Image,
    Pdf,
    Text,
}

impl Kind {
    pub fn id(self) -> &'static str {
        match self {
            Kind::Image => "image",
            Kind::Pdf => "pdf",
            Kind::Text => "text",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Kind::Image => "Image",
            Kind::Pdf => "PDF",
            Kind::Text => "Texte",
        }
    }
}

pub struct Attachment {
    pub name: String,
    pub size: u64,
    pub kind: Kind,
    media: &'static str,
    /// texte, ou contenu en base64
    data: String,
    cut: bool,
    pub thumb: Option<Image>,
}

pub fn base64(b: &[u8]) -> String {
    const ABC: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(b.len().div_ceil(3) * 4);
    for c in b.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            out.push(if i <= c.len() { ABC[(n >> (18 - 6 * i)) as usize & 63] as char } else { '=' });
        }
    }
    out
}

/// Lit un fichier ; l'erreur dit pourquoi il ne peut pas être joint. COM doit être prêt sur ce fil.
pub fn read(path: &Path) -> Result<Attachment, String> {
    let name = path.file_name().map_or("Fichier".into(), |n| n.to_string_lossy().into_owned());
    let fail = |why: &str| format!("{name} : {why}");
    let unreadable = |_| fail("lecture impossible");
    let meta = std::fs::metadata(path).map_err(unreadable)?;
    if !meta.is_file() {
        return Err(fail("type de fichier non pris en charge"));
    }
    let ext = path.extension().map_or(String::new(), |e| e.to_string_lossy().to_lowercase());
    let word = format!(" {ext} ");
    let whole = |max: u64| if meta.len() > max { None } else { std::fs::read(path).ok() };
    match ext.as_str() {
        "png" | "jpg" | "jpeg" | "gif" | "webp" => {
            let bytes = whole(100 << 20).ok_or(fail("image trop lourde"))?;
            return picture(&bytes, &name).ok_or(fail("image illisible"));
        }
        "pdf" => {
            let bytes = whole(MAX_PDF as u64).ok_or(fail("PDF trop lourd (8 Mo au plus)"))?;
            let (media, data) = ("application/pdf", base64(&bytes));
            return Ok(Attachment { name, size: meta.len(), kind: Kind::Pdf, media, data, cut: false, thumb: None });
        }
        _ if OTHER_MEDIA.contains(&word) && !ext.is_empty() => return Err(fail("type de fichier non pris en charge")),
        _ => {}
    }
    let mut head = Vec::new();
    let file = std::fs::File::open(path).map_err(unreadable)?;
    file.take(MAX_TEXT as u64).read_to_end(&mut head).map_err(unreadable)?;
    let text = String::from_utf8_lossy(head.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&head)).into_owned();
    let broken = text.chars().filter(|c| *c == '\u{fffd}').count();
    // Extension inconnue : on regarde si c'est bien du texte.
    if (ext.is_empty() || !TEXT.contains(&word)) && (text.contains('\0') || broken > text.len() / 100) {
        return Err(fail("type de fichier non pris en charge"));
    }
    if text.trim().is_empty() {
        return Err(fail("fichier vide"));
    }
    let cut = meta.len() > MAX_TEXT as u64;
    Ok(Attachment { name, size: meta.len(), kind: Kind::Text, media: "", data: text, cut, thumb: None })
}

/// Image jointe, réduite si elle est grande.
pub fn picture(bytes: &[u8], name: &str) -> Option<Attachment> {
    let (img, (w, h)) = image::read(bytes, MAX_SIDE).ok()?;
    let media = match bytes {
        [0x89, b'P', b'N', b'G', ..] => "image/png",
        [0xFF, 0xD8, ..] => "image/jpeg",
        [b'G', b'I', b'F', b'8', ..] => "image/gif",
        [b'R', b'I', b'F', b'F', ..] => "image/webp",
        _ => "",
    };
    let (media, data) = if w.max(h) <= MAX_SIDE && bytes.len() <= MAX_IMAGE && !media.is_empty() {
        (media, base64(bytes))
    } else {
        ("image/jpeg", base64(&image::jpeg(&img).ok()?))
    };
    let (name, size) = (name.to_string(), bytes.len() as u64);
    Some(Attachment { name, size, kind: Kind::Image, media, data, cut: false, thumb: Some(img.square(64)) })
}

/// Pourquoi ce chemin ne peut pas lire ces fichiers.
pub fn unsupported(files: &[Attachment], r: Route) -> Option<&'static str> {
    let has = |k: Kind| files.iter().any(|f| f.kind == k);
    match r {
        Route::Pro if has(Kind::Image) || has(Kind::Pdf) => Some(
            "Claude Code (abonnement Pro) ne lit que les fichiers texte : pour une image ou un PDF, passe en mode Clé API.",
        ),
        Route::Groq if has(Kind::Image) => Some("Groq ne lit pas les images : choisis Gemini, ChatGPT ou le mode Clé API."),
        Route::Gemini | Route::Groq | Route::OpenAi if has(Kind::Pdf) => Some("Ce modèle ne lit pas les PDF : passe en mode Clé API."),
        _ => None,
    }
}

/// Blocs du message, au format de l'API Claude.
pub fn blocks(files: &[Attachment]) -> Vec<Value> {
    let mut out = Vec::new();
    for f in files {
        if f.kind == Kind::Text {
            let cut = if f.cut { " tronque=\"oui\"" } else { "" };
            out.push(json!({"type": "text", "text": format!("<fichier nom=\"{}\"{cut}>\n{}\n</fichier>", f.name.replace('"', "'"), f.data)}));
            continue;
        }
        out.push(json!({"type": "text", "text": format!("[Fichier joint : {}]", f.name)}));
        let source = json!({"type": "base64", "media_type": f.media, "data": f.data});
        out.push(match f.kind {
            Kind::Image => json!({"type": "image", "source": source}),
            _ => json!({"type": "document", "source": source, "title": f.name}),
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_complete() {
        assert_eq!([&b""[..], b"a", b"ab", b"abc", b"abcd"].map(base64), ["", "YQ==", "YWI=", "YWJj", "YWJjZA=="]);
    }

    #[test]
    fn textes_joints() {
        let dir = std::env::temp_dir().join(format!("aeria-joint-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let put = |name: &str, b: &[u8]| {
            std::fs::write(dir.join(name), b).unwrap();
            read(&dir.join(name))
        };
        let a = put("a \"b.rs".replace('"', "").as_str(), "fn é() {}".as_bytes()).unwrap();
        assert_eq!((a.kind, a.cut), (Kind::Text, false));
        assert!(blocks(&[a])[0]["text"].as_str().unwrap().contains("fn é() {}"));
        assert!(put("long.txt", &vec![b'x'; MAX_TEXT + 1]).unwrap().cut);
        assert!(put("x.bin", &[0, 1, 2, 0, 255]).err().unwrap().contains("non pris en charge"));
        assert!(put("vide.txt", b"  ").err().unwrap().contains("fichier vide"));
        let pdf = put("d.pdf", b"%PDF-1.4").unwrap();
        assert!(unsupported(&[pdf], Route::Pro).is_some());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
