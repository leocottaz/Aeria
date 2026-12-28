//! Code de connexion ou de confirmation dans un message reçu (SMS, WhatsApp), prêt à coller. Mieux vaut en manquer un
//! que proposer un montant ou un numéro de téléphone : il faut un mot comme « code » tout près.

/// Au-delà, ce n'est plus un message de code (caractères lus).
const MAX_TEXT: usize = 2000;
/// Distance au plus entre « code » et le code (caractères).
const NEAR: usize = 80;

/// Mots qui annoncent un code. S'y ajoutent ceux qui finissent par « code » (« passcode », « Sicherheitscode »).
const NAMES: [&str; 8] = ["codes", "otp", "pin", "password", "código", "codigo", "codice", "kod"];
/// « Code postal », « code du portail » : pas un code de connexion.
const OTHER: [&str; 17] = [
    "postal", "promo", "promotion", "promotionnel", "barre", "barres", "source", "route", "portail", "porte", "immeuble",
    "entrée", "parrainage", "avantage", "réduction", "remise", "cadeau",
];
const LINKS: [&str; 7] = ["de", "du", "la", "le", "l", "d", "des"];
/// Juste avant un nombre, ils disent que c'est autre chose.
const NOT_CODE: [&str; 26] = [
    "commande", "order", "référence", "reference", "réf", "ref", "facture", "invoice", "compte", "carte", "card", "ending",
    "finissant", "terminant", "client", "colis", "dossier", "tel", "tél", "téléphone", "appelez", "appeler", "call", "stop",
    "numéro", "montant",
];
const MONEY: [&str; 6] = ["eur", "euro", "euros", "usd", "chf", "gbp"];
const MONTHS: [&str; 22] = [
    "janvier", "février", "mars", "avril", "mai", "juin", "juillet", "août", "septembre", "octobre", "novembre", "décembre",
    "january", "february", "march", "april", "june", "july", "august", "september", "october", "november",
];
/// Un code avec des lettres ressemble à un code promo : le message doit aussi parler d'un de ces sujets.
const SAFE: [&str; 13] = [
    "vérif", "verif", "confirm", "connexion", "connect", "login", "sign", "authent", "sécurité", "securit", "unique", "otp", "one",
];

struct Word {
    /// début et fin, en caractères
    at: usize,
    end: usize,
    low: String,
}

impl Word {
    fn digits(&self) -> bool {
        self.low.bytes().all(|b| b.is_ascii_digit())
    }
}

fn words(t: &[char]) -> Vec<Word> {
    let (mut out, mut i) = (Vec::new(), 0);
    while i < t.len() {
        let from = i;
        while i < t.len() && t[i].is_alphanumeric() {
            i += 1;
        }
        if i > from {
            out.push(Word { at: from, end: i, low: t[from..i].iter().collect::<String>().to_lowercase() });
        } else {
            i += 1;
        }
    }
    out
}

/// Code annoncé par ce message, sans espace ni tiret : « G-615208 » donne `615208`.
pub fn find(text: &str) -> Option<String> {
    let t: Vec<char> = text.chars().take(MAX_TEXT).collect();
    let w = words(&t);
    let names: Vec<&Word> = (0..w.len()).filter(|&i| names_code(&w, i)).map(|i| &w[i]).collect();
    let safe = w.iter().any(|w| SAFE.iter().any(|s| w.low.starts_with(s)));
    let mut best: Option<(usize, String)> = None;
    for i in 0..w.len() {
        let Some((last, code)) = pair(&t, &w, i).or_else(|| single(&t, &w, i, safe)) else { continue };
        if !free(&t, &w, i, last) {
            continue;
        }
        // Le code suit le plus souvent son annonce : à distance égale, celui d'après l'emporte.
        let far = names.iter().map(|n| if n.end <= w[i].at { w[i].at - n.end } else { n.at.saturating_sub(w[last].end) * 2 }).min();
        let Some(far) = far.filter(|f| *f <= NEAR) else { continue };
        if best.as_ref().is_none_or(|b| far < b.0) {
            best = Some((far, code));
        }
    }
    best.map(|b| b.1)
}

/// Le mot `i` annonce un code.
fn names_code(w: &[Word], i: usize) -> bool {
    let low = w[i].low.as_str();
    if low == "passe" {
        return i >= 2 && w[i - 1].low == "de" && w[i - 2].low == "mot";
    }
    if low == "digicode" || !(low.ends_with("code") || NAMES.contains(&low)) {
        return false;
    }
    let next = w[i + 1..].iter().find(|w| !LINKS.contains(&w.low.as_str()));
    !next.is_some_and(|n| OTHER.contains(&n.low.as_str()))
}

/// Seul caractère entre deux mots voisins.
fn gap(t: &[char], a: &Word, b: &Word) -> Option<char> {
    (b.at == a.end + 1).then(|| t[a.end])
}

fn blank(c: char) -> bool {
    matches!(c, ' ' | '\u{A0}' | '\u{202F}')
}

/// « 123 456 », « 123-456 », « 1234 5678 », sans autre groupe à côté (ce serait un numéro).
fn pair(t: &[char], w: &[Word], i: usize) -> Option<(usize, String)> {
    let (a, b) = (&w[i], w.get(i + 1)?);
    let joined = |a: &Word, b: &Word| a.digits() && b.digits() && gap(t, a, b).is_some_and(|c| blank(c) || matches!(c, '-' | '.'));
    let size = a.end - a.at;
    let alone = !(i > 0 && joined(&w[i - 1], a)) && !w.get(i + 2).is_some_and(|c| joined(b, c));
    let ok = joined(a, b) && t[a.end] != '.' && matches!(size, 3 | 4) && b.end - b.at == size && alone;
    ok.then(|| (i + 1, format!("{}{}", a.low, b.low)))
}

fn single(t: &[char], w: &[Word], i: usize, safe: bool) -> Option<(usize, String)> {
    let (a, size) = (&w[i], w[i].end - w[i].at);
    let raw: String = t[a.at..a.end].iter().collect();
    if a.digits() {
        // Morceau de date, d'heure, de prix ou de numéro. L'espace ne compte que pour un groupe court : « 482913 10 min ».
        let part = |x: &Word, y: &Word| {
            x.digits() && y.digits() && gap(t, x, y).is_some_and(|c| ".,:/-'’".contains(c) || (blank(c) && size <= 4))
        };
        let split = (i > 0 && part(&w[i - 1], a)) || w.get(i + 1).is_some_and(|b| part(a, b));
        return ((4..=8).contains(&size) && !split).then_some((i, raw));
    }
    let count = raw.bytes().filter(u8::is_ascii_digit).count();
    let upper = raw.bytes().all(|b| b.is_ascii_digit() || b.is_ascii_uppercase());
    let hour = raw.split_once('H').is_some_and(|(h, m)| h.len() <= 2 && m.len() <= 2 && (h.to_string() + m).bytes().all(|b| b.is_ascii_digit()));
    let price = MONEY.iter().any(|m| a.low.ends_with(m) && a.low[..a.low.len() - m.len()].bytes().all(|b| b.is_ascii_digit()));
    (safe && upper && count >= 2 && (5..=8).contains(&size) && !hour && !price).then_some((i, raw))
}

/// Rien autour ne dit que c'est un prix, un numéro, une adresse web ou une date.
fn free(t: &[char], w: &[Word], first: usize, last: usize) -> bool {
    let (at, end) = (w[first].at, w[last].end);
    let before = at.checked_sub(1).map(|i| t[i]);
    let after = t.get(end).copied();
    let sign = |c: Option<char>| c.is_some_and(|c| "+€$£%/@*=_&".contains(c));
    let next = t[end..].iter().copied().find(|c| !blank(*c));
    if sign(before) || sign(after) || next.is_some_and(|c| "€$£%".contains(c)) {
        return false;
    }
    if w.get(last + 1).is_some_and(|n| MONEY.contains(&n.low.as_str())) {
        return false;
    }
    if t[..at].iter().rev().find(|c| !blank(**c)) == Some(&'°') {
        return false;
    }
    let near = &w[first.saturating_sub(2)..first];
    let month = near.last().is_some_and(|m| MONTHS.contains(&m.low.as_str()));
    // « compte : code 4821 » : « code » juste avant l'emporte.
    let told = first > 0 && names_code(w, first - 1);
    !month && (told || !near.iter().any(|n| NOT_CODE.contains(&n.low.as_str())))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[track_caller]
    fn is(text: &str, code: &str) {
        assert_eq!(find(text).as_deref(), Some(code), "{text}");
    }
    #[track_caller]
    fn none(text: &str) {
        assert_eq!(find(text), None, "{text}");
    }

    #[test]
    fn codes_courants() {
        is("Votre code de vérification est 482913. Ne le partagez pas.", "482913");
        is("G-615208 is your verification code.", "615208");
        is("Votre code WhatsApp : 123-456", "123456");
        is("Code 4821 pour confirmer", "4821");
        is("<#> Your Uber code is 7391. Never share it.\nFA+9qCX9VSu", "7391");
        is("12345678 est le code de confirmation de votre achat", "12345678");
        is("Ton code : 123 456", "123456");
        is("Code\u{A0}:\u{A0}123\u{202F}456", "123456");
        is("Your one-time password is 902184", "902184");
        is("Votre mot de passe à usage unique : 5521", "5521");
        is("Dein Sicherheitscode lautet 448201", "448201");
        is("Tu código es 771204", "771204");
        is("Your code is 771204\n\n@exemple.fr #771204", "771204");
        is("Code de connexion : 7F3K9Q", "7F3K9Q");
        is("Code 482913 10 min", "482913");
    }

    #[test]
    fn le_bon_nombre_parmi_d_autres() {
        is("Banque : code 482913 pour valider le paiement de 1250 EUR chez FNAC, carte finissant par 7788", "482913");
        is("Achat de 1 250,00 € le 28/12/2026 à 14:30 : votre code est 902184", "902184");
        is("Commande 55512345 : votre code de retrait est 4821", "4821");
        is("Votre compte : code 3310. Un doute ? Appelez le 3639", "3310");
        is("Le 28 décembre 2026, votre code : 6620", "6620");
    }

    #[test]
    fn pas_un_code() {
        none("On se voit demain à 14:30 ?");
        none("Appelle le 0612345678");
        none("Mon code a changé, appelle le 06 12 34 56 78");
        none("Mon code a changé, appelle le +33612345678");
        none("Le code du portail est 4821");
        none("Code postal 75011");
        none("Code promo 20252026 sur tout le site");
        none("Utilisez le code NOEL25 pour en profiter");
        none("Votre colis 482913 est arrivé");
        none("Code reçu, je te dois 1250 €");
        none("Code envoyé le 28/12/2026 à 10H30");
        none("Le code est là : https://exemple.fr/482913");
        none("Votre code arrive. Commande n° 482913");
        none("Le code du portail est à côté de la porte");
        none("");
    }

    #[test]
    fn textes_hostiles() {
        for t in ["code", "code 1", "°", "code é🌞 9999999999", "mot de passe", "-", "1 1 1 1", "code +", "passe 1234"] {
            none(t);
        }
        is("🌞 code 🌞 4821 🌞", "4821");
        none(&format!("code {}", "1".repeat(100_000)));
        none(&format!("code {} 4821", "a ".repeat(100)));
    }
}
