//! « Tu viens de copier » : reconnaît, sur ce PC et sans rien envoyer, ce qui vient d'être copié quand une action
//! peut servir (rendez-vous, lien, numéro, adresse, calcul, texte long ou étranger). Dans le doute, rien : une
//! proposition de trop agace.
//! La pastille est dans `ui/offer.rs`, la lecture du presse-papiers dans `platform.rs`.

use crate::when::{NO_TITLE, parse_meeting, short};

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
    /// `dial` : à composer, `what` : « Numéro mobile · France »
    Phone { shown: String, dial: String, what: String },
    /// « 12 rue des Lilas », « 69003 Lyon »
    Address { street: String, city: String },
    Sum(crate::calc::Sum),
    /// `lang` : langue étrangère ; `long` : assez long pour être résumé
    Text { text: String, words: usize, lang: Option<&'static str>, long: bool },
}

pub fn read(copied: &str, now: i64) -> Option<Found> {
    let t = copied.trim();
    if t.is_empty() || t.chars().count() > MAX_CHARS {
        return None;
    }
    link(t)
        .or_else(|| phone(t))
        .or_else(|| crate::calc::read(t).map(Found::Sum))
        .or_else(|| meeting(t, now))
        .or_else(|| address(t))
        .or_else(|| prose(t))
}

/// Pour une adresse web ou `geo:` : tout est codé sauf lettres, chiffres et « -_.~ » (`http::query` écrit les espaces en « + », que `geo:` ne comprend pas).
pub fn encode(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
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

/// Indicatifs les plus courants ; les autres restent acceptés après un « + », sans nom de pays.
const COUNTRIES: [(&str, &str); 72] = [
    ("1", "Amérique du Nord"), ("7", "Russie, Kazakhstan"), ("20", "Égypte"), ("27", "Afrique du Sud"), ("30", "Grèce"),
    ("31", "Pays-Bas"), ("32", "Belgique"), ("33", "France"), ("34", "Espagne"), ("36", "Hongrie"), ("39", "Italie"),
    ("40", "Roumanie"), ("41", "Suisse"), ("43", "Autriche"), ("44", "Royaume-Uni"), ("45", "Danemark"), ("46", "Suède"),
    ("47", "Norvège"), ("48", "Pologne"), ("49", "Allemagne"), ("51", "Pérou"), ("52", "Mexique"), ("54", "Argentine"),
    ("55", "Brésil"), ("56", "Chili"), ("57", "Colombie"), ("60", "Malaisie"), ("61", "Australie"), ("62", "Indonésie"),
    ("63", "Philippines"), ("64", "Nouvelle-Zélande"), ("65", "Singapour"), ("66", "Thaïlande"), ("81", "Japon"),
    ("82", "Corée du Sud"), ("84", "Viêt Nam"), ("86", "Chine"), ("90", "Turquie"), ("91", "Inde"), ("92", "Pakistan"),
    ("212", "Maroc"), ("213", "Algérie"), ("216", "Tunisie"), ("221", "Sénégal"), ("223", "Mali"), ("225", "Côte d'Ivoire"),
    ("229", "Bénin"), ("230", "Maurice"), ("237", "Cameroun"), ("243", "RD Congo"), ("261", "Madagascar"),
    ("262", "La Réunion, Mayotte"), ("351", "Portugal"), ("352", "Luxembourg"), ("353", "Irlande"), ("354", "Islande"),
    ("358", "Finlande"), ("359", "Bulgarie"), ("377", "Monaco"), ("380", "Ukraine"), ("385", "Croatie"), ("420", "Tchéquie"),
    ("421", "Slovaquie"), ("590", "Guadeloupe"), ("594", "Guyane"), ("596", "Martinique"), ("687", "Nouvelle-Calédonie"),
    ("689", "Polynésie française"), ("852", "Hong Kong"), ("961", "Liban"), ("971", "Émirats arabes unis"), ("972", "Israël"),
];

/// Numéro français (« 06 39 98 12 34 ») ou international (« +33 (0)6… », « 0032… »), seul dans la copie.
fn phone(t: &str) -> Option<Found> {
    let low = t.to_lowercase();
    let label = ["téléphone", "telephone", "portable", "mobile", "tél", "tel"].iter().find_map(|l| low.strip_prefix(l));
    let t = label.map_or(low.as_str(), |r| r.trim_start_matches([' ', '\u{a0}', ':', '.']));
    let (plus, body) = t.strip_prefix('+').map_or((false, t), |r| (true, r));
    if t.chars().count() > 30 || !body.chars().all(|c| c.is_ascii_digit() || " .-()\u{a0}\u{202f}\u{2011}".contains(c)) {
        return None;
    }
    let only = |s: &str| s.chars().filter(char::is_ascii_digit).collect::<String>();
    let kind = |first: u8| match first {
        b'6' | b'7' => "Numéro mobile",
        b'8' => "Numéro spécial, parfois surtaxé",
        _ => "Numéro fixe",
    };
    let pairs = |n: &str| n.as_bytes().chunks(2).map(|p| String::from_utf8_lossy(p)).collect::<Vec<_>>().join(" ");
    let all = only(body);
    if !plus && !all.starts_with("00") {
        let ok = all.len() == 10 && all.starts_with('0');
        return ok.then(|| Found::Phone { shown: pairs(&all), what: kind(all.as_bytes()[1]).into(), dial: all });
    }
    let n = only(&body.replacen("(0)", "", 1));
    let n = if plus { &n[..] } else { &n[2..] };
    let country = COUNTRIES.iter().filter(|c| n.starts_with(c.0)).max_by_key(|c| c.0.len());
    if n.starts_with('0') || !(9..=15).contains(&n.len()) || n.ends_with("000000") || (country.is_none() && !plus) {
        return None;
    }
    let Some(&(code, name)) = country else {
        return Some(Found::Phone { shown: format!("+{}", triples(n)), dial: format!("+{n}"), what: "Numéro étranger".into() });
    };
    let mut rest = &n[code.len()..];
    let (shown, what) = match code {
        "33" => {
            rest = rest.strip_prefix('0').unwrap_or(rest); // « +33 06… », erreur courante
            if rest.len() != 9 || rest.starts_with('0') {
                return None;
            }
            (format!("{} {}", &rest[..1], pairs(&rest[1..])), kind(rest.as_bytes()[0]))
        }
        "1" if rest.len() != 10 || rest.starts_with(['0', '1']) => return None,
        _ => (triples(rest), "Numéro"),
    };
    Some(Found::Phone { shown: format!("+{code} {shown}"), dial: format!("+{code}{rest}"), what: format!("{what} · {name}") })
}

/// « 470 123 456 », « 415 555 0172 » : jamais un chiffre seul à la fin.
fn triples(n: &str) -> String {
    let mut out = String::new();
    for (i, d) in n.chars().enumerate() {
        if i > 0 && i % 3 == 0 && n.len() - i > 1 {
            out.push(' ');
        }
        out.push(d);
    }
    out
}

/// Mots qui annoncent un rendez-vous : avec eux, un jour **ou** une heure suffit.
const PLANS: &str = " réunion reunion réu rdv rendez-vous rendez rencontre entretien visio visioconférence conférence call meeting point \
    appel appeler rappeler déjeuner dej déj dîner diner brunch apéro resto café repas soirée fête anniversaire anniv mariage \
    dentiste médecin docteur kiné ophtalmo consultation examen exam partiel oral contrôle soutenance formation atelier séminaire cours \
    répétition entraînement match concert spectacle séance cinéma film vol train avion bus départ embarquement livraison \
    installation intervention visite signature échéance deadline rendu audience convocation dispo disponible viens venir passe passer \
    retrouve rejoins rejoint voit voir ";

fn plan(t: &str) -> bool {
    let low = t.to_lowercase();
    if ["dure ", "durée", "pendant "].iter().any(|w| low.contains(w)) {
        return false; // « le film dure 2h »
    }
    // « en cours », « au cours de », « en train de » n'annoncent rien.
    let low = ["en cours", "au cours", "en train"].iter().fold(low, |l, w| l.replace(w, " "));
    low.split(|c: char| !c.is_alphanumeric() && c != '-').any(|w| !w.is_empty() && PLANS.split_whitespace().any(|p| p == w))
}

/// Adresse, même au milieu d'un message.
fn address(t: &str) -> Option<Found> {
    if t.chars().count() > 400 || t.lines().filter(|l| !l.trim().is_empty()).count() > 10 {
        return None;
    }
    crate::address::read(t).map(|(street, city)| Found::Address { street, city })
}

fn meeting(t: &str, now: i64) -> Option<Found> {
    if t.chars().count() > 400 || t.lines().filter(|l| !l.trim().is_empty()).count() > 10 {
        return None;
    }
    let low = t.to_lowercase();
    let habit = ["tous les", "toutes les", "chaque ", "horaires", "lundi au "].iter().any(|w| low.contains(w));
    if habit || ["ouvert", "fermé"].iter().any(|w| low.starts_with(w)) {
        return None; // habitude ou horaires, pas un rendez-vous
    }
    let whole = || parse_meeting(t, now, plan(t));
    if t.chars().count() <= 100 {
        return whole().map(|(due, text)| Found::Meeting { due, text });
    }
    // Long message : la phrase qui porte le jour et l'heure suffit. Sinon ils sont dispersés : tout le texte est lu,
    // et le titre vient de la phrase qui parle du rendez-vous.
    let parts = sentences(t);
    let (due, text) = parts.iter().find_map(|s| parse_meeting(s, now, false)).filter(|m| m.1 != NO_TITLE).or_else(|| {
        let title = parts.iter().find(|s| plan(s)).or(parts.first())?;
        Some((whole()?.0, short(title)))
    })?;
    Some(Found::Meeting { due, text })
}

/// Lignes et phrases ; « 29 déc. à 14h » n'est pas coupé.
fn sentences(t: &str) -> Vec<&str> {
    let (mut out, mut from) = (vec![], 0);
    let c: Vec<(usize, char)> = t.char_indices().collect();
    for i in 0..c.len() {
        let next = c[i + 1..].iter().find(|x| !x.1.is_whitespace()).map(|x| x.1);
        let ends = ".!?".contains(c[i].1) && c.get(i + 1).is_some_and(|x| x.1.is_whitespace()) && next.is_some_and(char::is_uppercase);
        if ends || c[i].1 == '\n' {
            out.push(&t[from..c[i].0]);
            from = c[i].0 + 1;
        }
    }
    out.push(&t[from..]);
    out.into_iter().map(str::trim).filter(|s| s.chars().any(char::is_alphanumeric)).collect()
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
    fn numeros() {
        let tel = |s: &str| match read(s, at()) {
            Some(Found::Phone { shown, dial, what }) => Some(format!("{shown} | {dial} | {what}")),
            _ => None,
        };
        for (s, r) in [
            ("06 39 98 12 34", "06 39 98 12 34 | 0639981234 | Numéro mobile"),
            ("0639981234", "06 39 98 12 34 | 0639981234 | Numéro mobile"),
            ("Tél. : 01.99.00.12.34", "01 99 00 12 34 | 0199001234 | Numéro fixe"),
            ("08-36-00-00-00", "08 36 00 00 00 | 0836000000 | Numéro spécial, parfois surtaxé"),
            ("+33639981234", "+33 6 39 98 12 34 | +33639981234 | Numéro mobile · France"),
            ("+33 (0)6 39 98 12 34", "+33 6 39 98 12 34 | +33639981234 | Numéro mobile · France"),
            ("+33 06 39 98 12 34", "+33 6 39 98 12 34 | +33639981234 | Numéro mobile · France"),
            ("0033 1 99 00 12 34", "+33 1 99 00 12 34 | +33199001234 | Numéro fixe · France"),
            ("+32 470 12 34 56", "+32 470 123 456 | +32470123456 | Numéro · Belgique"),
            ("+1 (415) 555-0172", "+1 415 555 0172 | +14155550172 | Numéro · Amérique du Nord"),
            ("+44 (0)20 7946 0123", "+44 207 946 0123 | +442079460123 | Numéro · Royaume-Uni"),
            ("+212 612-345678", "+212 612 345 678 | +212612345678 | Numéro · Maroc"),
            ("+299 12 34 56", "+299 123 456 | +299123456 | Numéro étranger"),
        ] {
            assert_eq!(tel(s).as_deref(), Some(r), "{s}");
        }
        for no in [
            "0639", "06 39 98 12 34 56", "1234567890", "00 12 34 56 78", "+33 6 39 98 12", "+1 234 567", "+100 000 000", "+12 345 678",
            "3017620422003", "2026-12-24 10", "01.02.2026", "06 39 98 12 34 ou 06 39 98 12 35", "0033", "+", "tel", "()",
        ] {
            assert_eq!(tel(no), None, "{no}");
        }
    }

    #[test]
    fn adresses() {
        assert!(matches!(read("Tu viens au 12 rue des Lilas à Lyon ?", at()), Some(Found::Address { street, .. }) if street == "12 rue des Lilas"));
        assert!(matches!(read("7 rue du 8 mai 1945, 69003 Lyon", at()), Some(Found::Address { .. })));
        // Une date avec l'adresse : c'est le rendez-vous qui compte.
        assert!(matches!(read("Visite mardi à 14h, 12 rue des Lilas, 69003 Lyon", at()), Some(Found::Meeting { .. })));
        assert_eq!(encode("12 rue de l'Été, Lyon"), "12%20rue%20de%20l%27%C3%89t%C3%A9%2C%20Lyon");
    }

    #[test]
    fn calcul_reconnu() {
        assert!(matches!(read("1249 x 0,85", at()), Some(Found::Sum(s)) if s.plain == "1061,65"));
        assert_eq!(read("1920x1080", at()), None);
    }

    #[test]
    fn rendez_vous() {
        let rdv = |s: &str| match read(s, at()) {
            Some(Found::Meeting { due, text }) => {
                let l = crate::clock::local(due);
                Some(format!("{}/{} {}:{:02} {text}", l.day, l.month, l.hour, l.min))
            }
            _ => None,
        };
        // Jeudi 24 décembre 2026, 10:00.
        for (s, r) in [
            ("Réunion mardi à 14h salle B", "29/12 14:00 Réunion salle B"),
            ("On se voit mardi à 14h ?", "29/12 14:00 On se voit"),
            ("mardi à 14h", "29/12 14:00 Rendez-vous"),
            // un jour ou une heure seulement
            ("Réunion à 14h", "24/12 14:00 Réunion"),
            ("Dentiste mardi", "29/12 9:00 Dentiste"),
            ("RDV à 9h", "25/12 9:00 RDV"),
            ("Livraison dans 2 jours", "26/12 10:00 Livraison"),
            // aujourd'hui
            ("Dîner ce soir à 20h chez Zoé", "24/12 20:00 Dîner chez Zoé"),
            ("Apéro ce soir", "24/12 19:00 Apéro"),
            ("On mange ce soir 8h ?", "24/12 20:00 On mange"),
            ("Point demain matin à 10h30", "25/12 10:30 Point"),
            // écritures
            ("Match samedi 20h30-22h", "26/12 20:30 Match"),
            ("Réunion d'équipe\nmardi 29 décembre · 14:00 – 15:00\nSalle B", "29/12 14:00 Réunion d'équipe Salle B"),
            ("Visio le mar. 29 déc. à 14 heures 30", "29/12 14:30 Visio"),
            ("Atelier mardi 29 à 14h", "29/12 14:00 Atelier"),
            ("Atelier le 5 à 14h", "5/1 14:00 Atelier"),
            ("Contrôle 2027-01-12 08:15", "12/1 8:15 Contrôle"),
            ("Audience 12.01.2027 à 8h15", "12/1 8:15 Audience"),
            ("Oral 12/01/27 entre 9h et 11h", "12/1 9:00 Oral"),
            ("Stage du 4 au 8 janvier, 9h", "4/1 9:00 Stage"),
            // deux dates : le texte garde les deux
            ("Match lundi 20h ou mardi 21h", "28/12 20:00 Match lundi 20h ou mardi 21h"),
            // long message
            (
                "Bonjour Camille, merci pour ton retour de la semaine dernière et pour les documents. Est-ce qu'on peut se voir mardi à 14h au bureau ? Sinon dis-moi. Bonne journée !",
                "29/12 14:00 Est-ce qu'on peut se voir au bureau",
            ),
            (
                "Bonjour à tous, comme convenu la réunion de rentrée aura lieu à 14h en salle B. On se retrouve donc le mardi 5 janvier, bonnes fêtes !",
                "5/1 14:00 Bonjour à tous, comme convenu la réunion de rentrée aura lieu à 14h en salle B",
            ),
            (
                "Entretien avec Mme Martin pour le poste de technicien\nMardi 12 janvier 2027\n14h00\nPensez à apporter une pièce d'identité et votre dossier.",
                "12/1 14:00 Entretien avec Mme Martin pour le poste de technicien",
            ),
        ] {
            assert_eq!(rdv(s).as_deref(), Some(r), "{s}");
        }
        for no in [
            "Piscine tous les mardis, mardi à 14h", "Ouvert mardi à 14h", "Cours du lundi au vendredi à 9h", "J'arrive dans 10 min", "à 14h",
            "mardi", "Bon courage pour mardi", "Travaux en cours à 14h", "Réunion du 12/03/2024 à 10h", "Lundi 9h, mardi 10h, jeudi 11h",
            "Réunion ce matin à 9h", "Le film dure 2h", "Ratio 16:9",
        ] {
            assert_eq!(rdv(no), None, "{no}");
        }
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
