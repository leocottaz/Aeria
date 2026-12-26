//! Adresse dans un texte copié, même au milieu d'un message : « 12 rue des Lilas », « Place Bellecour, 69002 Lyon »,
//! « Rue de la Loi 16, 1000 Bruxelles », « 10 Downing Street, London ». Une carte complète ce qui manque.

/// Types de voie sans autre sens courant après un numéro.
const ROADS: &str = " rue avenue av ave boulevard bd boul bld impasse imp allée allées allee chemin quai route rte ruelle esplanade ";
/// Ceux-là veulent un code postal ou un nom propre : « 2 places », « 3 cours », « 1 mail ».
const MAYBE: &str = " place pl cours square sq passage sentier faubourg fbg promenade rond-point résidence lotissement hameau \
    montée traverse parvis venelle voie villa cité mail zone za zi zac ch che ";
const ENGLISH: &str = " street st road rd avenue ave lane drive boulevard blvd square court way ";
const LINKS: &str = " de du des la le les l d en sur sous lès aux et ";
const MONTHS: &str = " janvier février mars avril mai juin juillet août septembre octobre novembre décembre ";
/// Ce qui suit un nombre sans être une ville, ou une adresse sans en faire partie.
const NOT_TOWN: &str = " euros euro eur km habitants personnes vues abonnés points tonnes ans jours heures fois mots \
    cordialement merci bisous bonne bonjour salut demain ce stp svp ok à tél tel téléphone code digicode interphone ";

/// Un nombre à cinq chiffres après ceux-là n'est pas un code postal.
const NUMBERED: &str = " commande facture référence réf ref dossier ticket numéro n n° no code client contrat devis environ total prix ";

fn among(list: &str, w: &str) -> bool {
    !w.is_empty() && list.split_whitespace().any(|x| x == w)
}

fn digits(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

struct Word<'a> {
    raw: &'a str,
    /// sans ponctuation autour, en minuscules
    low: String,
    /// une virgule, une fin de ligne ou de phrase suit
    stop: bool,
    /// « Code : »
    colon: bool,
}

impl Word<'_> {
    /// Nom propre : « Lilas », « l'Église ».
    fn name(&self) -> bool {
        self.raw.split(['\'', '’', '(']).any(|p| p.starts_with(char::is_uppercase))
    }
    fn letters(&self) -> bool {
        !self.low.is_empty() && self.low.chars().all(|c| c.is_alphabetic() || "-'’.".contains(c))
    }
    fn link(&self) -> bool {
        among(LINKS, &self.low)
    }
    fn road(&self) -> bool {
        among(ROADS, &self.low) || among(MAYBE, &self.low)
    }
}

/// Rue (ou lieu) et ville ; la ville est vide si elle n'est pas dite.
pub fn read(t: &str) -> Option<(String, String)> {
    let flat = t.lines().map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join(" , ");
    let mut w: Vec<Word> = vec![];
    for raw in flat.split_whitespace() {
        let low = raw.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase();
        if low.is_empty() {
            if let Some(last) = w.last_mut() {
                last.stop = true;
                last.colon |= raw == ":";
            }
            continue;
        }
        let short = raw.ends_with('.') && (among(ROADS, &low) || among(MAYBE, &low));
        w.push(Word { raw, colon: raw.ends_with(':'), stop: !short && raw.ends_with([',', '.', ';', ':', '!', '?', ')']), low });
    }
    (0..w.len()).find_map(|z| with_code(&w, z)).or_else(|| (0..w.len()).find_map(|n| street(&w, n).or_else(|| english(&w, n))))
}

fn text(w: &[Word]) -> String {
    let s = w.iter().map(|w| w.raw).collect::<Vec<_>>().join(" ");
    s.trim_matches(|c: char| !c.is_alphanumeric()).to_string()
}

/// « 12 », « 12bis », « 3 bis », « 12-14 » : où commence la suite.
fn number(w: &[Word], i: usize) -> Option<usize> {
    let s = &w.get(i)?.low;
    let d = s.trim_end_matches(char::is_alphabetic);
    let end = &s[d.len()..];
    // « 14h » est une heure, « 2e » un rang.
    let ok = d.split(['-', '/']).all(|p| digits(p) && p.len() <= 4)
        && (["", "bis", "ter", "quater"].contains(&end) || (end.chars().count() == 1 && !["h", "e", "k"].contains(&end)));
    let more = w.get(i + 1).is_some_and(|n| ["bis", "ter", "quater", "a", "b", "c", "d"].contains(&&n.low[..]));
    ok.then_some(i + 1 + more as usize)
}

/// Mots d'une ville à partir de `i` : le premier, puis noms propres et liaisons (« Saint-Rémy en Bois », « Paris Cedex 08 »).
fn town(w: &[Word], i: usize) -> usize {
    let mut j = i;
    while j < w.len() && j < i + 6 {
        let cedex = j > i && w[j - 1].low == "cedex" && digits(&w[j].low) && w[j].low.len() <= 2;
        let ok = cedex || (w[j].letters() && !among(NOT_TOWN, &w[j].low) && (j == i || w[j].name() || w[j].low == "cedex" || (w[j].link() && w[j].low != "et")));
        if !ok || w[j].low == "france" {
            break;
        }
        j += 1;
        if w[j - 1].stop {
            break;
        }
    }
    while j > i + 1 && w[j - 1].link() {
        j -= 1;
    }
    j
}

/// Code postal en `z` : la ville le suit, la rue ou le nom du lieu le précède.
fn with_code(w: &[Word], z: usize) -> Option<(String, String)> {
    let code = w[z].low.trim_start_matches("f-");
    let french = digits(code) && code.len() == 5 && (1..=98).contains(&code[..2].parse().unwrap_or(0));
    // Belgique, Suisse, Luxembourg : quatre chiffres, sauf ce qui ressemble à une année.
    let near = digits(code) && code.len() == 4 && !["0", "19", "20"].iter().any(|y| code.starts_with(y));
    if !(french || near) || w[z].raw.ends_with(['.', '€', '%']) {
        return None;
    }
    let end = town(w, z + 1);
    if end == z + 1 {
        return None;
    }
    let from = z.saturating_sub(14);
    let road = |i: usize| w[i].road() && i + 1 < z;
    let start = (from..z).find(|&i| number(w, i).is_some_and(|k| k < z && w[k].road())).or_else(|| (from..z).find(|&i| road(i)));
    let start = match start {
        Some(i) => i,
        // Nom de lieu : « Gare de la Part-Dieu, 69003 Lyon ».
        None if french && w[z + 1].name() && z > 0 && !w[z - 1].colon => {
            let i = (0..z - 1).rev().find(|&i| w[i].stop).map_or(0, |i| i + 1);
            if z - i > 8 || w[i..z].iter().any(|w| among(NUMBERED, &w.low)) || !w[i..z].iter().any(|w| w.letters() && w.name()) {
                return None;
            }
            i
        }
        None => return None,
    };
    Some((text(&w[start..z]), format!("{code} {}", text(&w[z + 1..end]))))
}

/// « 12 rue des Lilas », sans code postal.
fn street(w: &[Word], n: usize) -> Option<(String, String)> {
    let k = number(w, n)?;
    let sure = among(ROADS, &w.get(k)?.low);
    if !w[k].road() || w[k].stop {
        return None;
    }
    let (mut j, mut named) = (k + 1, false);
    while j < w.len() && j < k + 9 && !(j > k + 1 && w[j - 1].stop) {
        let s = &w[j];
        let day = digits(&s.low) && w[j - 1].link() || (digits(&w[j - 1].low) && among(MONTHS, &s.low)) || (digits(&s.low) && among(MONTHS, &w[j - 1].low));
        if s.link() && s.low != "et" && !s.stop {
            j += 1;
        } else if day || s.name() || (!named && sure && s.letters()) {
            named = true;
            j += 1;
        } else {
            break;
        }
    }
    while j > k + 1 && w[j - 1].link() {
        j -= 1;
    }
    if !named {
        return None;
    }
    // Ville : « à Lyon », « , Lyon » ou un dernier mot (« 12 rue des lilas lyon »).
    let rest = &w[j..];
    let to = (rest.len() > 1 && rest[0].low == "à" && rest[1].name()).then(|| town(w, j + 1)).map(|e| (j + 1, e));
    let last = town(w, j);
    let alone = last == w.len() || w[last].low == "france";
    let city = to.or((last > j && alone && (!w[j - 1].raw.ends_with(['.', '?', '!'])) && (w[j].name() || rest.len() <= 2)).then_some((j, last)));
    Some((text(&w[n..j]), city.map_or(String::new(), |(a, b)| text(&w[a..b]))))
}

/// « 221B Baker Street, London ».
fn english(w: &[Word], n: usize) -> Option<(String, String)> {
    let k = number(w, n)?;
    let e = (k + 1..w.len().min(k + 4)).find(|&e| among(ENGLISH, &w[e].low))?;
    if !w[k..=e].iter().all(Word::name) || w[k..e].iter().any(|w| w.stop) {
        return None;
    }
    let rest = &w[e + 1..];
    let city = if w[e].raw.ends_with(',') && rest.len() <= 6 && rest.first().is_some_and(Word::name) { text(rest) } else { String::new() };
    Some((text(&w[n..=e]), city))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adresses() {
        for (s, street, city) in [
            ("12 rue des Lilas, 69003 Lyon", "12 rue des Lilas", "69003 Lyon"),
            ("Boulangerie Martin\n3 bis, avenue du Parc\n75008 Paris Cedex 08\nFrance", "3 bis, avenue du Parc", "75008 Paris Cedex 08"),
            ("12-14 Bd. Voltaire 13100 Aix en Provence.", "12-14 Bd. Voltaire", "13100 Aix en Provence"),
            ("8b place de l'Église - 01000 bourg-en-bresse", "8b place de l'Église", "01000 bourg-en-bresse"),
            ("12 rue des Lilas, Bât. B, 69003 Lyon", "12 rue des Lilas, Bât. B", "69003 Lyon"),
            // au milieu d'un message
            ("12 rue des Lilas, 69003 Lyon et toi ?", "12 rue des Lilas", "69003 Lyon"),
            ("Salut ! C'est au 12 rue des Lilas à Lyon, sonne chez Zoé.", "12 rue des Lilas", "Lyon"),
            ("Je t'attends au 5 avenue Jean Jaurès. Tu viens ?", "5 avenue Jean Jaurès", ""),
            ("Cabinet Dupont\n4 place Bellecour\n69002 Lyon\nTél. 04 99 00 12 34\ncontact@exemple.fr", "4 place Bellecour", "69002 Lyon"),
            // sans code postal
            ("12 rue des Lilas", "12 rue des Lilas", ""),
            ("12 rue des lilas lyon", "12 rue des lilas", "lyon"),
            ("12 rue des Lilas, Lyon", "12 rue des Lilas", "Lyon"),
            ("12 rue des Lilas\nCordialement", "12 rue des Lilas", ""),
            ("4 place Bellecour, Lyon, France", "4 place Bellecour", "Lyon"),
            ("7 rue du 8 mai 1945", "7 rue du 8 mai 1945", ""),
            // sans numéro
            ("Place Bellecour, 69002 Lyon", "Place Bellecour", "69002 Lyon"),
            ("Gare de la Part-Dieu, 69003 Lyon", "Gare de la Part-Dieu", "69003 Lyon"),
            ("ZA des Prés 38000 Grenoble", "ZA des Prés", "38000 Grenoble"),
            // ailleurs
            ("Rue de la Loi 16, 1000 Bruxelles", "Rue de la Loi 16", "1000 Bruxelles"),
            ("221B Baker Street, London", "221B Baker Street", "London"),
        ] {
            assert_eq!(read(s), Some((street.into(), city.into())), "{s}");
        }
    }

    #[test]
    fn pas_des_adresses() {
        for no in [
            "", "69003 Lyon", "rue des Lilas", "12 pommes, 69003", "2 places disponibles", "2 place", "3 cours de maths", "1 mail de paul",
            "Environ 15000 personnes à Lyon", "Prix : 25000 Euros", "Code : 69003 Lyon", "Rendez-vous 14h place Bellecour", "La 2e rue à droite",
            "En 2026 Paris change", "5 minutes de route", "10 Downing", "Commande 12345 Validée", "Facture Martin n° 12345 Payée",
        ] {
            assert_eq!(read(no), None, "{no}");
        }
    }
}
