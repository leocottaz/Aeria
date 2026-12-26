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
    c.is_whitespace() || ",.;:!?(«\"[·•|".contains(c)
}
fn after(low: &[char], i: usize) -> bool {
    low.get(i).is_none_or(|&c| c.is_whitespace() || ",.;:!?)»\"]·•|".contains(c))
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

/// « à 14h30 », « 9h », « vers 18:00 », « 14 heures 30 »
fn clock_time(low: &[char], i: usize) -> Option<((u32, u32), usize)> {
    let i = ["à", "a", "vers", "pour", "dès"].iter().find_map(|p| lit(low, i, p)).unwrap_or(i);
    let (h, i) = digits(low, spaces(low, i), 2)?;
    let i = spaces(low, i);
    let i = ["heures", "heure", "h", ":"].iter().find_map(|p| lit(low, i, p))?;
    let j = spaces(low, i);
    let m = digits(low, j, 2).filter(|&(_, e)| e - j == 2 && (after(low, e) || matches!(low[e], '-' | '–' | '—')));
    Some(m.map_or(((h, 0), i), |(m, e)| ((h, m), e)))
}

/// « de 14h à 16h », « 14h-16h », « entre 14h et 16h » : le début ; sinon une heure seule.
fn clock_span(low: &[char], i: usize) -> Option<((u32, u32), usize)> {
    if let Some(j) = lit(low, i, "entre ") {
        let (hm, end) = clock_time(low, j)?;
        return Some((hm, clock_time(low, lit(low, end, " et ")?)?.1));
    }
    let from = lit(low, i, "de ").and_then(|j| clock_time(low, j).filter(|_| low[j].is_ascii_digit()));
    let (hm, end) = from.or_else(|| clock_time(low, i))?;
    let j = spaces(low, end);
    let to = match low.get(j) {
        Some('-' | '–' | '—') => clock_time(low, spaces(low, j + 1)),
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
    /// « mardi 29 », « le 29 à 14h » : jour du mois, et jour de la semaine s'il est dit
    Day(u32, Option<i64>),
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

/// « 29 décembre 2026 », « 1er mars », « 29/12 », « 3/1/2027 », « 29/12/26 », « 29.12.2026 », « 2026-12-29 ».
fn date(low: &[char], i: usize) -> Option<(Named, usize)> {
    if let Some((y, j)) = digits(low, i, 4).filter(|&(y, j)| j == i + 4 && (2000..2100).contains(&y) && low.get(j) == Some(&'-')) {
        let (m, k) = digits(low, j + 1, 2).filter(|&(_, k)| k == j + 3 && low.get(k) == Some(&'-'))?;
        let (d, end) = digits(low, k + 1, 2)?;
        return Some((Named::Date(Some(y as i32), m, d), end));
    }
    let (d, mut j) = digits(low, i, 2)?;
    if let Some(&sep @ ('.' | '-')) = low.get(j) {
        // « 1.2 », « 3-2 » : seulement avec l'année.
        if let Some((m, k)) = digits(low, j + 1, 2).filter(|&(_, k)| low.get(k) == Some(&sep)) {
            let (y, end) = digits(low, k + 1, 4).filter(|&(y, e)| e == k + 5 && y >= 2000)?;
            return Some((Named::Date(Some(y as i32), m, d), end));
        }
    }
    if low.get(j) == Some(&'/') {
        // « 1/2 » est plus souvent une moitié qu'une date : deux chiffres partout, ou l'année.
        let (m, end) = digits(low, j + 1, 2)?;
        let year = (low.get(end) == Some(&'/')).then(|| digits(low, end + 1, 4)).flatten();
        let year = year.filter(|y| y.1 - end == 5 || (y.1 - end == 3 && j - i == 2 && end - j == 3)).map(|(y, e)| (if y < 100 { y + 2000 } else { y }, e));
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

/// « mardi », « mardi prochain », « le mardi 29 décembre », « mar. 29 déc. », « mardi 29 », « du 4 au 8 janvier » (le début).
fn named_day(low: &[char], i: usize) -> Option<(Named, usize)> {
    if let Some((d, j)) = lit(low, i, "du ").and_then(|j| digits(low, j, 2)) {
        if let Some((Named::Date(y, m, _), end)) = lit(low, j, " au ").and_then(|k| date(low, k)) {
            return Some((Named::Date(y, m, d), end));
        }
    }
    let st = i;
    let i = ["le ", "ce ", "du ", "au "].iter().find_map(|p| lit(low, i, p)).unwrap_or(i);
    // Jour du mois seul, suivi d'une heure ou de rien : « mardi 29 à 14h », pas « mardi 2 personnes ».
    let day = |j: usize| {
        let (d, end) = digits(low, j, 2).filter(|&(d, e)| (1..=31).contains(&d) && after(low, e) && low.get(e) != Some(&':'))?;
        let k = spaces(low, end);
        let free = k == low.len() || low[k] == ',' || clock_span(low, k).is_some();
        (free && lit(low, k, "h").is_none()).then_some((d, end))
    };
    // Abrégé, seulement devant une date : « mar. 29 déc. ».
    let brief = ["lun", "mar", "mer", "jeu", "ven", "sam", "dim"].iter().find_map(|w| lit(low, i, w));
    if let Some(d) = brief.map(|j| lit(low, j, ".").unwrap_or(j)).filter(|&j| spaces(low, j) > j).and_then(|j| date(low, spaces(low, j))) {
        return Some(d);
    }
    let week = WEEK.iter().enumerate().find_map(|(n, w)| lit(low, i, w).filter(|&e| after(low, e)).map(|e| (n as i64, e)));
    let Some((n, end)) = week else {
        let alone = || day(i).filter(|&(_, e)| lit(low, st, "le ").is_some() && clock_span(low, spaces(low, e)).is_some());
        return date(low, i).or_else(|| alone().map(|(d, e)| (Named::Day(d, None), e)));
    };
    let next = spaces(low, lit(low, end, ",").unwrap_or(end));
    if let Some(d) = date(low, next) {
        return Some(d);
    }
    if let Some((d, e)) = day(next) {
        return Some((Named::Day(d, Some(n)), e));
    }
    Some((Named::Week(n), lit(low, end, " prochain").filter(|&e| after(low, e)).unwrap_or(end)))
}

/// Échéance (ms) et texte du rappel sans la date ; `None` si aucune date n'est reconnue.
pub fn parse_when(input: &str, now: i64) -> Option<(i64, String)> {
    parse(input, now).map(|p| (p.due, p.text))
}

/// Titre d'un rendez-vous qui ne donne que sa date.
pub const NO_TITLE: &str = "Rendez-vous";

/// Rendez-vous à venir écrit dans un texte qui n'était pas destiné à Aeria (presse-papiers) : un jour et une heure,
/// ou un seul des deux si le texte parle d'un rendez-vous (`plan`).
pub fn parse_meeting(input: &str, now: i64, plan: bool) -> Option<(i64, String)> {
    let p = parse(input, now)?;
    let ahead = p.due - now;
    let both = p.day && p.at;
    if !(both || (plan && (p.day || p.at || p.soon))) || ahead <= 0 || ahead > 300 * 86_400_000 {
        return None;
    }
    if p.today && day_number(&local(p.due)) != day_number(&local(now)) {
        return None; // « ce matin », déjà passé
    }
    // D'autres dates : le titre garde le texte entier ; à partir de trois, c'est un planning.
    let mut rest = Scan::new(&p.text);
    let more = std::iter::from_fn(|| rest.take(clock_span).map(|_| ()).or_else(|| rest.take(named_day).map(|_| ()))).take(9).count();
    if more > 2 {
        return None;
    }
    let text = short(if more > 0 { input } else { &p.text });
    if text.chars().filter(|c| c.is_alphabetic()).count() < 3 {
        return both.then(|| (p.due, NO_TITLE.into()));
    }
    Some((p.due, text))
}

/// Titre court et propre : sans ponctuation isolée ni mot resté en l'air à la fin.
pub fn short(t: &str) -> String {
    let mut w: Vec<&str> = t.split_whitespace().filter(|w| w.chars().any(char::is_alphanumeric)).collect();
    let loose = ["à", "au", "le", "la", "de", "du", "pour", "avant", "et", "ou", "dès", "vers", "fixé", "prévu", "prévue", "est"];
    while w.last().is_some_and(|l| loose.contains(&l.to_lowercase().trim_matches([',', '.', ':'])) ) {
        w.pop();
    }
    let mut out = String::new();
    for s in w {
        if out.chars().count() + s.chars().count() > 80 {
            out.push('…');
            break;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out += s;
    }
    let out = out.trim_matches([',', '.', ';', ':', '?', '!', ' ', '-', '(', '«', '"', '|']);
    let mut c = out.chars();
    c.next().map_or(String::new(), |f| f.to_uppercase().chain(c).collect())
}

struct Parsed {
    due: i64,
    text: String,
    /// le jour et l'heure étaient écrits
    day: bool,
    at: bool,
    /// « dans 2 jours »
    soon: bool,
    /// « ce soir », « ce matin »
    today: bool,
}

fn parse(input: &str, now: i64) -> Option<Parsed> {
    let mut t = Scan::new(input);
    let (mut said_day, mut said_at, mut said_now) = (false, false, false);
    let today_word = |t: &mut Scan, now: &mut bool, w: &str| {
        *now |= t.word(&[w]);
        *now
    };
    let mut soon = false;
    let due = if let Some(ms) = t.take(relative) {
        soon = true;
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
        let at = if let Some((h, m)) = t.take(clock_span) {
            // « ce soir à 8h », « demain matin à 10h ».
            let part = |t: &mut Scan, p: &str| t.word(&[&format!("ce {p}"), &format!("cet {p}")]).then_some(true).or((dated && t.word(&[p])).then_some(false));
            let late = part(&mut t, "soir").or_else(|| part(&mut t, "après-midi"));
            said_now = late.or_else(|| part(&mut t, "matin")).or_else(|| part(&mut t, "midi")) == Some(true);
            Some((if late.is_some() && (1..12).contains(&h) { h + 12 } else { h }, m))
        } else if today_word(&mut t, &mut said_now, "ce soir") || dated && t.word(&["soir"]) {
            Some((19, 0))
        } else if today_word(&mut t, &mut said_now, "cet après-midi") || dated && t.word(&["après-midi"]) {
            Some((14, 0))
        } else if today_word(&mut t, &mut said_now, "ce midi") || t.word(&["à midi", "a midi", "midi"]) {
            Some((12, 0))
        } else if today_word(&mut t, &mut said_now, "ce matin") || t.word(&["le matin"]) || dated && t.word(&["matin"]) {
            Some((9, 0))
        } else {
            None
        };
        if !dated && at.is_none() {
            return None;
        }
        (said_day, said_at) = (dated || said_now, at.is_some());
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
            // Prochain jour qui porte ce numéro ; s'il ne tombe pas ce jour de la semaine, c'est autre chose.
            Some(Named::Day(d, week)) => {
                let fits = |day: &i64| civil(*day).2 == d && week.is_none_or(|n| week_day(*day) == n) && on(*day, hm).is_some_and(|due| due > now);
                on((today..today + 62).find(fits)?, hm)?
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
    Some(Parsed { due, text, day: said_day, at: said_at, soon, today: said_now })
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
