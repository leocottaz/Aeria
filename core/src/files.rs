//! Fichiers échangés entre appareils et entre amis : noms sûrs, découpage, et la donnée associée au chiffrement de
//! chaque morceau.

/// Taille d'un morceau avant chiffrement (le relais en refuse de plus gros).
pub const PART: u64 = 2 << 20;

/// Donnée associée d'un morceau : il ne se déchiffre qu'à sa place, dans son fichier.
pub fn part_aad(space: &str, id: &str, n: usize) -> String {
    format!("{space}:{id}:{n}")
}

/// La même, pour un envoi en direct (`from` et `to` tenus par le relais).
pub fn direct_aad(id: &str, n: usize) -> String {
    format!("aeria-fichier:{id}:{n}")
}

/// Morceaux d'un envoi, dans l'ordre : fichier, début, longueur. Un fichier vide a quand même le sien.
pub fn parts(sizes: &[u64]) -> Vec<(usize, u64, u64)> {
    let of = |(i, &size): (usize, &u64)| (0..size.div_ceil(PART).max(1)).map(move |n| (i, n * PART, PART.min(size - n * PART)));
    sizes.iter().enumerate().flat_map(of).collect()
}

/// Identifiant de fichier, tel qu'il entre dans une adresse du relais.
pub fn valid_file_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Caractères invisibles qui changent le sens de lecture : « facture\u{202E}fdp.exe » se lirait « factureexe.pdf ».
fn hidden(c: char) -> bool {
    matches!(c, '\u{61C}' | '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2069}' | '\u{FEFF}')
}

/// Nom utilisable sous Windows comme sous Linux, sans chemin.
pub fn safe_name(name: &str) -> String {
    let last = name.rsplit(['/', '\\']).next().unwrap_or("");
    let n: String = last.chars().map(|c| if c.is_control() || hidden(c) || "<>:\"|?*".contains(c) { '_' } else { c }).collect();
    let n = n.trim().trim_end_matches(['.', ' ']);
    // 255 octets au plus sous Linux : on garde la fin, donc l'extension.
    let mut from = n.len().saturating_sub(180);
    while !n.is_char_boundary(from) {
        from += 1;
    }
    let n = &n[from..];
    let stem = n.split('.').next().unwrap_or("").trim().to_uppercase();
    let port = |p: &str| stem.strip_prefix(p).is_some_and(|d| d.chars().count() == 1 && d.chars().all(|c| "123456789¹²³".contains(c)));
    match n {
        "" => "fichier".into(),
        _ if ["CON", "PRN", "AUX", "NUL"].contains(&stem.as_str()) || port("COM") || port("LPT") => format!("_{n}"),
        _ => n.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn noms_surs() {
        assert_eq!(safe_name("facture\u{202E}fdp.exe"), "facture_fdp.exe");
        let names = ["C:\\a\\b?.txt", "..", "con.txt", "COM1", "Command.txt", "a. "].map(safe_name);
        assert_eq!(names, ["b_.txt", "fichier", "_con.txt", "_COM1", "Command.txt", "a"]);
        assert!(safe_name(&("é".repeat(300) + ".pdf")).ends_with(".pdf"));
    }

    #[test]
    fn morceaux() {
        assert_eq!(parts(&[0, PART + 5, 3]), [(0, 0, 0), (1, 0, PART), (1, PART, 5), (2, 0, 3)]);
        assert_eq!(parts(&[PART]), [(0, 0, PART)]);
    }
}
