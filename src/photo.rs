//! Photo de profil : le carré du milieu de l'image choisie, réduit à un petit JPEG. Elle est rangée dans les données du
//! compte (synchro) et envoyée chiffrée aux amis ; celles des amis sont gardées de la même façon.

use crate::gfx::image::{self, Image};
use crate::sync;
use std::path::Path;

/// Côté d'une photo, en pixels.
const SIDE: usize = 128;
/// Poids d'une photo au plus : chiffrée, elle doit tenir dans un message entre amis (32 Kio).
const MAX: usize = 14_000;
/// Fichier choisi, au plus.
const MAX_FILE: u64 = 60 << 20;

/// Lit l'image choisie et en fait une photo (base64). COM doit être prêt sur ce fil.
pub fn load(path: &Path) -> Result<String, String> {
    if std::fs::metadata(path).map_err(|_| "Image illisible")?.len() > MAX_FILE {
        return Err("Image trop lourde : 60 Mo au plus".into());
    }
    let bytes = std::fs::read(path).map_err(|_| "Image illisible")?;
    if !known(&bytes) {
        return Err("Ce fichier n'est pas une image : choisis un JPEG, un PNG ou un WebP".into());
    }
    make(&bytes).ok_or("Cette image ne peut pas être lue ici : essaie en JPEG ou en PNG".into())
}

/// Vraie image, d'après ses premiers octets : le nom du fichier ne prouve rien.
fn known(b: &[u8]) -> bool {
    let starts: [&[u8]; 6] = [b"\xFF\xD8\xFF", b"\x89PNG\r\n\x1a\n", b"GIF8", b"BM", b"II*\0", b"MM\0*"];
    let at = |i: usize, s: &[&[u8]]| b.get(i..i + 4).is_some_and(|x| s.contains(&x));
    // WebP, et photos d'iPhone (lues si Windows ou le bureau Linux en a le décodeur).
    starts.iter().any(|s| b.starts_with(s))
        || at(0, &[b"RIFF"]) && at(8, &[b"WEBP"])
        || at(4, &[b"ftyp"]) && at(8, &[b"heic", b"heix", b"mif1", b"avif"])
}

fn make(bytes: &[u8]) -> Option<String> {
    let img = Image::decode(bytes, SIDE, |_| None)?;
    // Une image très détaillée est réduite jusqu'à passer.
    [SIDE, 112, 96, 80, 64].into_iter().filter_map(|s| image::jpeg(&img.square(s)).ok()).find(|j| j.len() <= MAX).map(|j| sync::b64(&j))
}

/// Photo reçue : octets du JPEG, s'il est bien petit et carré. Un ami ne doit pas pouvoir faire décoder une image énorme.
fn bytes(photo: &str) -> Option<Vec<u8>> {
    let j = sync::unb64(photo).filter(|j| j.len() <= MAX)?;
    let (w, h) = size(&j)?;
    (w == h && (1..=SIDE).contains(&w)).then_some(j)
}

pub fn valid(photo: &str) -> bool {
    bytes(photo).is_some()
}

/// Le décodeur de Windows demande COM sur ce fil ; sans effet s'il y est déjà.
fn ready() {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
}

/// À dessiner sur `px` pixels au plus.
pub fn image(photo: &str, px: usize) -> Option<Image> {
    ready();
    Image::decode(&bytes(photo)?, px, |_| None)
}

/// Petite image reçue du téléphone (icône d'appli), en Base64.
pub fn png(b64: &str, px: usize) -> Option<Image> {
    if b64.is_empty() || b64.len() > 16 << 10 {
        return None;
    }
    ready();
    Image::decode(&aeria_core::sync::unb64(b64)?, px, |_| None)
}

/// Largeur et hauteur d'un JPEG, lues dans son en-tête, sans le décoder.
fn size(j: &[u8]) -> Option<(usize, usize)> {
    let mut at = 2;
    if j.get(..2)? != [0xFF, 0xD8] {
        return None;
    }
    loop {
        let h = j.get(at..at + 4)?;
        if h[0] != 0xFF {
            return None;
        }
        // Débuts d'image (SOF), sauf les tables DHT, JPG et DAC.
        if matches!(h[1], 0xC0..=0xCF) && !matches!(h[1], 0xC4 | 0xC8 | 0xCC) {
            let d = j.get(at + 5..at + 9)?;
            let n = |a: u8, b: u8| u16::from_be_bytes([a, b]) as usize;
            return Some((n(d[2], d[3]), n(d[0], d[1])));
        }
        at += 2 + u16::from_be_bytes([h[2], h[3]]) as usize;
    }
}

/// Photo inventée, pour les tests et les captures : un dégradé, ou du bruit (le pire cas pour un JPEG).
#[cfg(any(test, feature = "shot"))]
pub fn demo(w: usize, h: usize, noise: bool) -> String {
    ready();
    let mut n = 7u32;
    let px = (0..w * h).flat_map(|i| {
        let (x, y) = ((i % w * 255 / w) as u8, (i / w * 255 / h) as u8);
        n = n.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        if noise { [(n >> 24) as u8, (n >> 16) as u8, (n >> 8) as u8, 255] } else { [y, 150, 255 - x / 2, 255] }
    });
    make(&image::jpeg(&Image::new(w, h, px.collect())).unwrap()).unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn photo_petite_et_carree() {
        for (w, h, noise) in [(400, 260, false), (900, 900, true), (40, 60, false)] {
            let p = demo(w, h, noise);
            assert!(valid(&p) && p.len() < 19_000, "{w}x{h} : {}", p.len());
            let i = image(&p, 56).unwrap();
            assert!(i.w == i.h && i.w <= 56);
        }
        // Ni vide, ni autre chose qu'un petit JPEG carré.
        let big = image::jpeg(&Image::new(300, 300, vec![200; 360_000])).unwrap();
        let wide = image::jpeg(&Image::new(60, 40, vec![200; 9600])).unwrap();
        assert_eq!((size(&big), size(&wide)), (Some((300, 300)), Some((60, 40))));
        for bad in ["", "AAAA", "é", &sync::b64(&big), &sync::b64(&wide), &sync::b64(b"\x89PNG\r\n\x1a\n"), &sync::b64(&[0xFF, 0xD8, 0xFF, 0xE0, 0, 0])] {
            assert!(!valid(bad));
        }
        // Fichier choisi : seulement une vraie image, quel que soit son nom.
        let dir = std::env::temp_dir().join(format!("aeria-photo-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let put = |name: &str, b: &[u8]| {
            std::fs::write(dir.join(name), b).unwrap();
            load(&dir.join(name))
        };
        assert!(valid(&put("vraie.jpg", &big).unwrap()));
        for (name, b) in [("cv.jpg", &b"%PDF-1.7 ..."[..]), ("a.svg", b"<svg xmlns='http://www.w3.org/2000/svg'/>"), ("prog.png", b"MZ\x90\0"), ("vide.png", b""), ("coupe.png", b"\x89PNG\r\n\x1a\n")] {
            assert!(put(name, b).is_err(), "{name}");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
