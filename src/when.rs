//! Dates et durées écrites en français courant : « dans 10 min », « demain à 9h », « ce soir », « 1h20 »…
//! Reconnaît aussi :
//! « demain soir », « dans 1h30 », « mardi à 14h », « le 29 décembre », « 29/12/2026 », « de 14h à 16h » (le début),
//! et « Rappeler Paul » qui n'est plus pris pour « Rappel ».

use crate::clock::{civil, day_number, from_local, local, month_days};

/// Texte en cours de lecture : `low` a les mêmes positions que `src`, en minuscules.
struct Scan {
    src: Vec<char>,
    low: Vec<char>,
}

fn before(c: char) -> bool {
    c.is_whitespace() || ",.;:!?(".contains(c)
}
fn after(low: &[char], i: usize) -> bool {
    low.get(i).is_none_or(|&c| c.is_whitespace() || ",.;:!?)".contains(c))
}
fn spaces(low: &[char], mut i: usize) -> usize {
    while low.get(i).is_some_and(|c| c.is_whitespace()) {
        i += 1;
    }
    i
}
/// Nombre de 1 à `max` chiffres.
fn digits(low: &[char], i: usize, max: usize) -> Option<(u32, usize)> {
    let n = low[i.min(low.len())..].iter().take(max).take_while(|c| c.is_ascii_digit()).count();
    let v: String = low[i.min(low.len())..][..n].iter().collect();
    Some((v.parse().ok()?, i + n))
}
/// Motif fixe : une espace = une ou plusieurs, `-` = trait d'union ou espace.
fn lit(low: &[char], mut i: usize, pat: &str) -> Option<usize> {
    for p in pat.chars() {
        let c = *low.get(i)?;
        let ok = match p {
            ' ' => c.is_whitespace(),
            '-' => c == '-' || c.is_whitespace(),
            p => c == p,
        };
        if !ok {
            return None;
        }
        i = if p == ' ' { spaces(low, i) } else { i + 1 };
    }
    Some(i)
}

impl Scan {
    fn new(s: &str) -> Scan {
        let src: Vec<char> = s.chars().collect();
        let low = src.iter().map(|&c| if c == '’' { '\'' } else { c.to_lowercase().next().unwrap_or(c) }).collect();
        Scan { src, low }
    }
    /// Premier endroit, entre deux séparateurs, où `f` reconnaît quelque chose : il est retiré du texte.
    fn take<T>(&mut self, f: impl Fn(&[char], usize) -> Option<(T, usize)>) -> Option<T> {
        for i in 0..self.low.len() {
            if i > 0 && !before(self.low[i - 1]) {
                continue;
            }
            if let Some((v, end)) = f(&self.low, i).filter(|m| after(&self.low, m.1)) {
                self.src.splice(i..end, [' ']);
                self.low.splice(i..end, [' ']);
                return Some(v);
            }
        }
        None
    }
    fn word(&mut self, pats: &[&str]) -> bool {
        pats.iter().any(|p| self.take(|l, i| Some(((), lit(l, i, p)?))).is_some())
    }
    /// Retire un début de phrase.
    fn strip(&mut self, pats: &[&str]) {
        let i = spaces(&self.low, 0);
        if let Some(end) = pats.iter().find_map(|p| lit(&self.low, i, p)) {
            self.src.drain(..end);
            self.low.drain(..end);
        }
    }
}

/// « dans 10 min », « dans une heure », « dans 1h30 » : durée en ms.
fn relative(low: &[char], i: usize) -> Option<(i64, usize)> {
    let mut i = lit(low, i, "dans ")?;
    let n: f64 = if let Some(end) = lit(low, i, "une").or_else(|| lit(low, i, "un")) {
        i = end;
        1.0
    } else {
        let st = i;
        while low.get(i).is_some_and(|c| c.is_ascii_digit())
            || (i > st && low.get(i).is_some_and(|c| ",.".contains(*c)) && low.get(i + 1).is_some_and(|c| c.is_ascii_digit()))
        {
            i += 1;
        }
        low[st..i].iter().map(|&c| if c == ',' { '.' } else { c }).collect::<String>().parse().ok()?
    };
    i = spaces(low, i);
    let st = i;
    while low.get(i).is_some_and(|c| c.is_alphabetic()) {
        i += 1;
    }
    let unit = match low[st..i].iter().collect::<String>().as_str() {
        "minute" | "minutes" | "min" | "mins" | "mn" | "m" => 60e3,
        "heure" | "heures" | "h" => 3600e3,
        "jour" | "jours" | "j" => 864e5,
        "seconde" | "secondes" | "s" => 1e3,
        _ => return None,
    };
    let mut ms = n * unit;
    if unit == 3600e3 && !after(low, i) {
        let (m, end) = digits(low, i, 2)?; // « 1h30 »
        (ms, i) = (ms + m as f64 * 60e3, end);
    }
    Some((ms as i64, i))
}

/// « à 14h30 », « 9h », « vers 18:00 »
fn clock_time(low: &[char], i: usize) -> Option<((u32, u32), usize)> {
    let i = ["à", "a", "vers", "pour"].iter().find_map(|p| lit(low, i, p)).unwrap_or(i);
    let (h, i) = digits(low, spaces(low, i), 2)?;
    let i = spaces(low, i);
    if !matches!(low.get(i), Some('h' | ':')) {
        return None;
    }
    let m = digits(low, spaces(low, i + 1), 2).filter(|&(_, e)| e - spaces(low, i + 1) == 2 && after(low, e));
    Some(m.map_or(((h, 0), i + 1), |(m, e)| ((h, m), e)))
}

/// « de 14h à 16h », « 14h-16h » : le début ; sinon une heure seule.
fn clock_span(low: &[char], i: usize) -> Option<((u32, u32), usize)> {
    let from = lit(low, i, "de ").and_then(|j| clock_time(low, j).filter(|_| low[j].is_ascii_digit()));
    let (hm, end) = from.or_else(|| clock_time(low, i))?;
    let j = spaces(low, end);
    let to = match low.get(j) {
        Some('-' | '–') => clock_time(low, spaces(low, j + 1)),
        Some('à') => clock_time(low, j),
        _ => None,
    };
    Some((hm, to.map_or(end, |t| t.1)))
}

/// Jour nommé dans le texte.
#[derive(Clone, Copy)]
enum Named {
    /// 0 = lundi
    Week(i64),
    /// année (si elle est dite), mois, jour
    Date(Option<i32>, u32, u32),
}

const WEEK: [&str; 7] = ["lundi", "mardi", "mercredi", "jeudi", "vendredi", "samedi", "dimanche"];
const MONTHS: [&[&str]; 12] = [
    &["janvier", "janv.", "janv"],
    &["février", "fevrier", "févr.", "févr"],
    &["mars"],
    &["avril", "avr.", "avr"],
    &["mai"],
    &["juin"],
    &["juillet", "juil.", "juil"],
    &["août", "aout"],
    &["septembre", "sept.", "sept"],
    &["octobre", "oct.", "oct"],
    &["novembre", "nov.", "nov"],
    &["décembre", "decembre", "déc.", "déc"],
];

/// « 29 décembre 2026 », « 1er mars », « 29/12 », « 3/1/2027 ».
fn date(low: &[char], i: usize) -> Option<(Named, usize)> {
    let (d, mut j) = digits(low, i, 2)?;
    if low.get(j) == Some(&'/') {
        // « 1/2 » est plus souvent une moitié qu'une date : deux chiffres partout, ou l'année.
        let (m, end) = digits(low, j + 1, 2)?;
        let year = (low.get(end) == Some(&'/')).then(|| digits(low, end + 1, 4)).flatten().filter(|y| y.1 - end == 5);
        let sure = year.is_some() || (j - i == 2 && end - j == 3);
        return sure.then(|| (Named::Date(year.map(|y| y.0 as i32), m, d), year.map_or(end, |y| y.1)));
    }
    if d == 1 {
        j = lit(low, j, "er").unwrap_or(j);
    }
    let k = spaces(low, j);
    if k == j {
        return None;
    }
    let (m, end) = MONTHS.iter().enumerate().find_map(|(m, names)| {
        names.iter().find_map(|n| lit(low, k, n).filter(|&e| after(low, e))).map(|e| (m as u32 + 1, e))
    })?;
    let year = digits(low, spaces(low, end), 4).filter(|&(y, e)| y >= 2000 && after(low, e));
    Some((Named::Date(year.map(|y| y.0 as i32), m, d), year.map_or(end, |y| y.1)))
}

/// « mardi », « mardi prochain », « le mardi 29 décembre », « du 29/12 ».
fn named_day(low: &[char], i: usize) -> Option<(Named, usize)> {
    let i = ["le ", "ce ", "du "].iter().find_map(|p| lit(low, i, p)).unwrap_or(i);
    let week = WEEK.iter().enumerate().find_map(|(n, w)| lit(low, i, w).filter(|&e| after(low, e)).map(|e| (n as i64, e)));
    let Some((n, end)) = week else { return date(low, i) };
    if let Some(d) = date(low, spaces(low, end)) {
        return Some(d);
    }
    Some((Named::Week(n), lit(low, end, " prochain").filter(|&e| after(low, e)).unwrap_or(end)))
}

/// Échéance (ms) et texte du rappel sans la date ; `None` si aucune date n'est reconnue.
pub fn parse_when(input: &str, now: i64) -> Option<(i64, String)> {
    parse(input, now).map(|p| (p.due, p.text))
}

/// Rendez-vous écrit dans un texte qui n'était pas destiné à Aeria (presse-papiers) : il faut un jour **et** une
/// heure, à venir, un seul de chaque, et quelque chose à rappeler.
pub fn parse_meeting(input: &str, now: i64) -> Option<(i64, String)> {
    let p = parse(input, now)?;
    let ahead = p.due - now;
    let mut rest = Scan::new(&p.text);
    let alone = rest.take(clock_span).is_none() && rest.take(named_day).is_none();
    let words = p.text.chars().filter(|c| c.is_alphabetic()).count() >= 3;
    (p.day && p.at && alone && words && ahead > 0 && ahead < 300 * 86_400_000).then_some((p.due, p.text))
}

struct Parsed {
    due: i64,
    text: String,
    /// le jour et l'heure étaient écrits
    day: bool,
    at: bool,
}

fn parse(input: &str, now: i64) -> Option<Parsed> {
    let mut t = Scan::new(input);
    let (mut said_day, mut said_at) = (false, false);
    let due = if let Some(ms) = t.take(relative) {
        now + ms
    } else {
        let day = if t.word(&["après-demain"]) {
            Some(2)
        } else if t.word(&["demain"]) {
            Some(1)
        } else if t.word(&["aujourd'hui"]) {
            Some(0)
        } else {
            None
        };
        let named = if day.is_none() { t.take(named_day) } else { None };
        let today = day_number(&local(now));
        let on = |d: i64, (h, m): (u32, u32)| {
            let (y, mo, d) = civil(d);
            from_local(y, mo, d, h, m)
        };
        let dated = day.is_some() || named.is_some();
        let at = if let Some(hm) = t.take(clock_span) {
            Some(hm)
        } else if t.word(&["ce soir"]) || dated && t.word(&["soir"]) {
            Some((19, 0))
        } else if t.word(&["cet après-midi"]) || dated && t.word(&["après-midi"]) {
            Some((14, 0))
        } else if t.word(&["ce midi", "à midi", "a midi", "midi"]) {
            Some((12, 0))
        } else if t.word(&["ce matin", "le matin"]) || dated && t.word(&["matin"]) {
            Some((9, 0))
        } else {
            None
        };
        if !dated && at.is_none() {
            return None;
        }
        (said_day, said_at) = (dated, at.is_some());
        let hm = at.unwrap_or((9, 0));
        match named {
            // Ce jour-là de la semaine, aujourd'hui compris si l'heure n'est pas passée.
            Some(Named::Week(n)) => {
                let ahead = (n - week_day(today)).rem_euclid(7);
                match on(today + ahead, hm)? {
                    due if due <= now => on(today + ahead + 7, hm)?,
                    due => due,
                }
            }
            Some(Named::Date(year, m, d)) => {
                let this = local(now).year;
                let of = |y: i32| (1..=12).contains(&m).then(|| (1..=month_days(y, m)).contains(&d)).filter(|ok| *ok).and_then(|_| from_local(y, m, d, hm.0, hm.1));
                match (year, of(year.unwrap_or(this))) {
                    (None, Some(due)) if due <= now => of(this + 1)?,
                    (_, due) => due?,
                }
            }
            None => match on(today + day.unwrap_or(0), hm)? {
                due if day.is_none() && due <= now => on(today + 1, hm)?,
                due => due,
            },
        }
    };
    t.strip(&["rappelle-moi", "me rappeler", "n'oublie pas", "rappel :", "rappel:", "rappel "]);
    t.strip(&["de ", "d'"]);
    let words: String = t.src.iter().collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ");
    let mut c = words.trim_end_matches([',', '.', ';', ':', ' ']).chars();
    let text = c.next().map_or(String::new(), |f| f.to_uppercase().chain(c).collect());
    Some(Parsed { due, text, day: said_day, at: said_at })
}

/// Jour de la semaine d'un jour civil, 0 = lundi.
fn week_day(day: i64) -> i64 {
    let (y, m, d) = civil(day);
    from_local(y, m, d, 12, 0).map_or(0, |ms| (local(ms).weekday as i64 + 6).rem_euclid(7))
}

/// « 7 » (minutes), « 1:30 », « 1:00:00 », « 1h20 », « 90 s », « 2 h 15 min » en ms ; 0 = pas compris.
pub fn parse_duration(input: &str) -> i64 {
    let s = input.trim().to_lowercase().replace(',', ".");
    let parts: Vec<&str> = s.split(':').collect();
    if parts.len() > 1 {
        let n: Option<Vec<i64>> = parts
            .iter()
            .enumerate()
            .map(|(i, p)| p.parse().ok().filter(|_| p.bytes().all(|b| b.is_ascii_digit()) && p.len() <= if i == 0 { 6 } else { 2 }))
            .collect();
        return match n.as_deref() {
            Some([m, s]) => (m * 60 + s) * 1000,
            Some([h, m, s]) => ((h * 60 + m) * 60 + s) * 1000,
            _ => 0,
        };
    }
    let c: Vec<char> = s.chars().collect();
    let (mut i, mut total, mut prev) = (0, 0.0f64, ' ');
    while i < c.len() {
        if c[i].is_whitespace() {
            i += 1;
            continue;
        }
        let st = i;
        if !c[i].is_ascii_digit() {
            while i < c.len() && c[i].is_alphabetic() {
                i += 1;
            }
            if c[st..i] != ['e', 't'] {
                return 0;
            }
            continue;
        }
        while i < c.len() && (c[i].is_ascii_digit() || c[i] == '.') {
            i += 1;
        }
        let Ok(n) = c[st..i].iter().collect::<String>().parse::<f64>() else { return 0 };
        i = spaces(&c, i);
        // Sans unité : la suivante de la précédente (« 1h20 » = 1 h 20 min), sinon des minutes.
        let mut unit = if prev == 'm' { 's' } else { 'm' };
        if i < c.len() && c[i].is_alphabetic() {
            unit = c[i];
            while i < c.len() && c[i].is_alphabetic() {
                i += 1;
            }
        }
        total += n * match unit {
            'h' => 3600.0,
            'm' => 60.0,
            's' => 1.0,
            _ => return 0,
        };
        prev = unit;
    }
    (total * 1000.0).round() as i64
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::now_ms;

    fn at(s: &str) -> (i64, u32, u32, String) {
        let now = now_ms();
        let (due, text) = parse_when(s, now).unwrap_or_else(|| panic!("pas compris : {s}"));
        let l = local(due);
        (day_number(&l) - day_number(&local(now)), l.hour, l.min, text)
    }

    #[test]
    fn dates_en_francais() {
        assert_eq!(at("appeler Paul demain à 14h"), (1, 14, 0, "Appeler Paul".into()));
        assert_eq!(at("Réunion après-demain 9h30"), (2, 9, 30, "Réunion".into()));
        assert_eq!(at("demain"), (1, 9, 0, "".into()));
        assert_eq!(at("rappelle-moi de sortir le chien demain vers 18:05."), (1, 18, 5, "Sortir le chien".into()));
        assert_eq!(at("Sport demain soir"), (1, 19, 0, "Sport".into()));
        assert_eq!(at("Rappeler Paul demain"), (1, 9, 0, "Rappeler Paul".into()));
        assert_eq!(at("Rappel : d’arroser, demain à midi"), (1, 12, 0, "Arroser".into()));
        assert_eq!(at("dentiste cet après-midi").1, 14);
    }

    /// Jeudi 24 décembre 2026, 10:00.
    fn noel() -> i64 {
        from_local(2026, 12, 24, 10, 0).unwrap()
    }

    #[test]
    fn jours_nommes() {
        let at = |s: &str| parse_when(s, noel()).unwrap_or_else(|| panic!("pas compris : {s}"));
        let on = |y, m, d, h, min| from_local(y, m, d, h, min).unwrap();
        assert_eq!(at("Réunion mardi à 14h salle B"), (on(2026, 12, 29, 14, 0), "Réunion salle B".into()));
        assert_eq!(at("Dentiste jeudi à 18h30"), (on(2026, 12, 24, 18, 30), "Dentiste".into()));
        assert_eq!(at("Dentiste jeudi à 9h"), (on(2026, 12, 31, 9, 0), "Dentiste".into()));
        assert_eq!(at("Réunion du mardi 29 décembre de 14h à 16h"), (on(2026, 12, 29, 14, 0), "Réunion".into()));
        assert_eq!(at("Payer le loyer le 1er janvier"), (on(2027, 1, 1, 9, 0), "Payer le loyer".into()));
        assert_eq!(at("Contrôle technique 15/03/2027 10h"), (on(2027, 3, 15, 10, 0), "Contrôle technique".into()));
        assert_eq!(at("Appeler Zoé vendredi prochain matin").0, on(2026, 12, 25, 9, 0));
        assert_eq!(parse_when("1/2 baguette", noel()), None);
        assert_eq!(parse_when("le 31/02", noel()), None);
        assert_eq!(parse_when("un mardis", noel()), None);
    }

    #[test]
    fn rendez_vous_copies() {
        let ok = |s: &str| parse_meeting(s, noel()).map(|p| p.1);
        assert_eq!(ok("Réunion mardi à 14h salle B").as_deref(), Some("Réunion salle B"));
        assert_eq!(ok("Dîner demain soir chez Zoé").as_deref(), Some("Dîner chez Zoé"));
        for no in [
            "à 14h", "mardi à 14h", "Réunion mardi", "Réunion à 14h", "Match lundi 20h ou mardi 21h",
            "Réunion du 12/03/2024 à 10h", "Ouvert lundi 9h-12h et 14h-18h", "Livraison dans 2 jours",
        ] {
            assert_eq!(ok(no), None, "{no}");
        }
    }

    #[test]
    fn heure_passee_reportee_au_lendemain() {
        let now = now_ms();
        for h in 0..24 {
            let due = parse_when(&format!("café à {h}h"), now).unwrap().0;
            assert!(due > now && due - now <= 25 * 3_600_000);
        }
    }

    #[test]
    fn delais() {
        let d = |s: &str| parse_when(s, 1_000_000_000_000).map(|w| (w.0 - 1_000_000_000_000) / 1000);
        assert_eq!(d("pain dans 10 min"), Some(600));
        assert_eq!(d("pain dans une heure"), Some(3600));
        assert_eq!(d("pain dans 1,5 h"), Some(5400));
        assert_eq!(d("pain dans 1h30"), Some(5400));
        assert_eq!(d("dans 30 secondes, tourner"), Some(30));
        assert_eq!(d("dans 2 jours"), Some(172_800));
        assert_eq!(d("acheter 3 pommes"), None);
        assert_eq!(d("ranger dans le placard"), None);
        assert_eq!(d("à 25h"), None);
        assert_eq!(d(""), None);
    }

    #[test]
    fn durees() {
        let cases = [("7", 420), ("1:30", 90), ("1:00:00", 3600), ("1h20", 4800), ("90 s", 90), ("2 h 15 min", 8100),
            ("1 h et 5 minutes", 3900), ("1,5h", 5400), ("2m30", 150), ("abc", 0), ("", 0), ("5 bananes", 0), ("1:2:3:4", 0)];
        for (t, s) in cases {
            assert_eq!(parse_duration(t), s * 1000, "{t}");
        }
    }
}
