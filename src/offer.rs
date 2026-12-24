//! « Tu viens de copier » : reconnaît, sur ce PC et sans rien envoyer, ce qui vient d'être copié quand une action
//! peut servir (rendez-vous, lien, texte long ou étranger). Dans le doute, rien : une proposition de trop agace.
//! La pastille est dans `ui/offer.rs`, la lecture du presse-papiers dans `platform.rs`.

use crate::when::parse_meeting;

/// Windows seulement pour l'instant : sous Linux, rien ne prévient d'une copie. Les tests couvrent les deux.
pub const ON: bool = cfg!(windows) || cfg!(test);
/// Au-delà, le texte n'est même pas lu.
pub const MAX_CHARS: usize = 20_000;
/// Mots à partir desquels un résumé fait gagner du temps, et une traduction vaut le coup.
const LONG: usize = 120;
const PHRASE: usize = 12;

#[derive(Clone, PartialEq, Debug)]
pub enum Found {
    Meeting { due: i64, text: String },
    Link { url: String, host: String },
    /// `lang` : langue étrangère ; `long` : assez long pour être résumé
    Text { text: String, words: usize, lang: Option<&'static str>, long: bool },
}

pub fn read(copied: &str, now: i64) -> Option<Found> {
    let t = copied.trim();
    if t.is_empty() || t.chars().count() > MAX_CHARS {
        return None;
    }
    link(t).or_else(|| meeting(t, now)).or_else(|| prose(t))
}

fn link(t: &str) -> Option<Found> {
    let rest = t.strip_prefix("https://").or_else(|| t.strip_prefix("http://"))?;
    if t.len() > 2000 || t.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return None;
    }
    let site = rest.split(['/', '?', '#']).next()?;
    let host = site.split(':').next()?.to_lowercase();
    // Adresse de ce PC ou du réseau, identifiants dans l'adresse : rien à faire sur le téléphone.
    let end = host.rsplit('.').next()?;
    let public = host.contains('.') && end.chars().any(char::is_alphabetic) && !matches!(end, "local" | "localhost" | "lan" | "internal" | "test");
    (public && !site.contains('@')).then(|| Found::Link { url: t.into(), host: host.strip_prefix("www.").unwrap_or(&host).into() })
}

fn meeting(t: &str, now: i64) -> Option<Found> {
    if t.chars().count() > 160 || t.lines().filter(|l| !l.trim().is_empty()).count() > 3 {
        return None;
    }
    let low = t.to_lowercase();
    if ["tous les", "toutes les", "chaque", "ouvert", "fermé", "horaires"].iter().any(|w| low.contains(w)) {
        return None; // habitude ou horaires, pas un rendez-vous
    }
    let (due, text) = parse_meeting(t, now)?;
    Some(Found::Meeting { due, text })
}

fn prose(t: &str) -> Option<Found> {
    // Code, journal, tableau : trop de signes pour du texte.
    let all = t.chars().count();
    let odd = t.chars().filter(|c| "{}[]<>=;|\\$_#`~^*/".contains(*c)).count();
    let plain = t.chars().filter(|c| c.is_alphabetic() || c.is_whitespace()).count();
    if odd * 50 > all || plain * 100 < all * 85 {
        return None;
    }
    let words = t.split_whitespace().filter(|w| w.chars().any(char::is_alphabetic)).count();
    if words < PHRASE {
        return None;
    }
    let (lang, long) = (foreign(t), words >= LONG);
    (long || lang.is_some()).then(|| Found::Text { text: t.into(), words, lang, long })
}

const FRENCH: &str = " le la les des est et un une dans pour que qui pas sur avec plus ce vous nous je il elle au aux du de cette sont mais ou en par se ne ";
const OTHERS: [(&str, &str); 4] = [
    ("anglais", " the and of to is in that for it with as was are this be on have from by not you we they at which or will a an has its "),
    ("espagnol", " el los las que del por con una para es como más pero sus este son está se lo y en de la un al no "),
    ("allemand", " der die das und ist nicht ein eine mit für auf den von zu im dem auch sich es werden ich sie wir des als "),
    ("italien", " il di che è per una con non sono del della gli le anche come più questo nel la un e i si da "),
];

/// Langue du texte si ce n'est clairement pas du français : on compte les petits mots les plus courants.
fn foreign(t: &str) -> Option<&'static str> {
    let low = t.to_lowercase();
    let words: Vec<&str> = low.split(|c: char| !c.is_alphabetic()).filter(|w| !w.is_empty()).collect();
    let score = |list: &str| words.iter().filter(|w| list.contains(&format!(" {w} "))).count();
    let (lang, n) = OTHERS.iter().map(|(l, list)| (*l, score(list))).max_by_key(|x| x.1)?;
    (n >= 3 && n * 6 >= words.len() && n * 2 > score(FRENCH) * 3).then_some(lang)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at() -> i64 {
        crate::clock::from_local(2026, 12, 24, 10, 0).unwrap()
    }

    #[test]
    fn liens() {
        let host = |s: &str| match read(s, at()) {
            Some(Found::Link { host, .. }) => Some(host),
            _ => None,
        };
        assert_eq!(host(" https://www.exemple.fr/recettes?p=1\r\n").as_deref(), Some("exemple.fr"));
        assert_eq!(host("http://exemple.fr:8080#a").as_deref(), Some("exemple.fr"));
        for no in ["http://localhost:3000", "http://192.168.1.1/", "https://a:b@exemple.fr", "https://nas.local", "exemple.fr", "voir https://exemple.fr"] {
            assert_eq!(host(no), None, "{no}");
        }
    }

    #[test]
    fn rendez_vous() {
        assert!(matches!(read("Réunion mardi à 14h salle B", at()), Some(Found::Meeting { text, .. }) if text == "Réunion salle B"));
        assert_eq!(read("Piscine tous les mardis, mardi à 14h", at()), None);
        assert_eq!(read("Ouvert mardi à 14h", at()), None);
    }

    #[test]
    fn textes() {
        let lang = |s: &str| match read(s, at()) {
            Some(Found::Text { lang, long, .. }) => Some((lang, long)),
            _ => None,
        };
        let en = "The new release improves startup time and fixes several issues reported by users over the past few weeks.";
        let fr = "La nouvelle version démarre plus vite et corrige plusieurs problèmes signalés par les utilisateurs ces dernières semaines. ";
        assert_eq!(lang(en), Some((Some("anglais"), false)));
        assert_eq!(lang(&format!("{en} ").repeat(8)), Some((Some("anglais"), true)));
        assert_eq!(lang("La nueva versión mejora el tiempo de arranque y corrige los problemas que los usuarios han señalado en las últimas semanas."), Some((Some("espagnol"), false)));
        assert_eq!(lang("Die neue Version startet schneller und behebt mehrere Probleme, die von den Nutzern in den letzten Wochen gemeldet wurden."), Some((Some("allemand"), false)));
        assert_eq!(lang("La nuova versione si avvia più velocemente e corregge i problemi che gli utenti hanno segnalato nelle ultime settimane."), Some((Some("italien"), false)));
        assert_eq!(lang(fr), None, "français court");
        assert_eq!(lang(&fr.repeat(8)), Some((None, true)));
        for no in ["mot de passe", "Xk9#vR2$pL", "correct horse battery staple", "the end"] {
            assert_eq!(read(no, at()), None, "{no}");
        }
        let code = "pub fn read(copied: &str, now: i64) -> Option<Found> { let t = copied.trim(); if t.is_empty() { return None; } } ";
        assert_eq!(read(&code.repeat(12), at()), None, "code");
        assert_eq!(read(&"a ".repeat(MAX_CHARS), at()), None, "trop long");
    }
}
