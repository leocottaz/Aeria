//! Recherche des paroles : LRCLIB, puis lrcmux. Elles viennent du
//! réseau à chaque morceau et restent en mémoire : rien n'est écrit sur le disque.

use crate::feed::{Feed, News};
use crate::http;
use crate::media::Track;
use serde_json::Value;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
#[cfg(windows)]
use windows::Win32::Globalization::{NormalizationD, NormalizeString};

#[derive(Clone, PartialEq, Debug)]
pub enum Lyrics {
    Loading,
    /// introuvables
    Missing,
    Instrumental,
    /// sources injoignables : à retenter
    Error,
    Ready { synced: bool, lines: Arc<[Line]> },
}

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Line {
    /// instant (ms), 0 si les paroles ne sont pas synchronisées
    pub at: i64,
    pub text: String,
    /// mot par mot, quand la source le donne : instant (ms) et place du premier caractère (UTF-16)
    pub words: Vec<(i64, usize)>,
}

// ------------------------------------------------------------------ titres et artistes

/// Mots qui signalent une version du morceau, pas son titre (comparés au début d'un mot).
const VARIANT: [&str; 31] = [
    "remaster", "version", "edit", "live", "mix", "mono", "stereo", "deluxe", "bonus", "explicit", "clean", "acousti",
    "extended", "instrumental", "from", "sped", "slowed", "reverb", "soundtrack", "bande originale", "extrait", "official",
    "officiel", "clip", "video", "vidéo", "audio", "lyric", "paroles", "visualiser", "visualizer",
];

fn low(t: &[char]) -> Vec<char> {
    t.iter().map(|c| c.to_lowercase().next().unwrap_or(*c)).collect()
}

fn at(t: &[char], i: usize, word: &str) -> Option<usize> {
    let w: Vec<char> = word.chars().collect();
    t[i..].starts_with(&w).then(|| i + w.len())
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn has_variant(t: &[char]) -> bool {
    let t = low(t);
    (0..t.len()).any(|i| (i == 0 || !is_word(t[i - 1])) && VARIANT.iter().any(|w| at(&t, i, w).is_some()))
}

/// Retire les groupes entre parenthèses ou crochets que `drop` désigne, avec les espaces qui les précèdent.
fn strip_groups(t: Vec<char>, drop: impl Fn(char, &[char]) -> bool) -> Vec<char> {
    let mut out: Vec<char> = Vec::new();
    let mut i = 0;
    while i < t.len() {
        if matches!(t[i], '(' | '[') {
            if let Some(n) = t[i..].iter().position(|c| matches!(c, ')' | ']')) {
                if drop(t[i], &t[i + 1..i + n]) {
                    while out.last().is_some_and(|c| c.is_whitespace()) {
                        out.pop();
                    }
                    i += n + 1;
                    continue;
                }
            }
        }
        out.push(t[i]);
        i += 1;
    }
    out
}

const FEAT: [&str; 3] = ["featuring", "feat", "ft"];

/// Retire ce qui gêne la recherche : « (feat. …) », « - Remastered 2011 », « (Radio Edit) », « [Live] »…
fn clean_title(title: &str) -> String {
    let guest = |_: char, g: &[char]| {
        let g = low(g);
        FEAT.iter().chain(&["with", "avec"]).any(|w| at(&g, 0, w).is_some_and(|n| g.get(n).is_none_or(|c| !is_word(*c))))
    };
    let mut t = strip_groups(title.chars().collect(), guest);
    // « Titre feat. Quelqu'un »
    let l = low(&t);
    let cut = (1..l.len()).find(|&i| {
        l[i - 1].is_whitespace()
            && FEAT.iter().any(|w| {
                let Some(n) = at(&l, i, w) else { return false };
                let n = if l.get(n) == Some(&'.') { n + 1 } else { n };
                l.get(n).is_some_and(|c| c.is_whitespace())
            })
    });
    t.truncate(cut.map_or(t.len(), |i| i - 1));
    let mut t = strip_groups(t, |_, g| has_variant(g));
    // « Titre - Remastered 2011 »
    let dash = (1..t.len().saturating_sub(1)).find(|&i| {
        matches!(t[i], '-' | '–') && t[i - 1].is_whitespace() && t[i + 1].is_whitespace() && has_variant(&t[i + 1..])
    });
    t.truncate(dash.map_or(t.len(), |i| i - 1));
    let out: String = strip_groups(t, |open, _| open == '[').into_iter().collect();
    if out.trim().is_empty() { title.trim().into() } else { out.trim().into() }
}

/// Premier artiste de « A, B », « A feat. B », « A & B »…
fn main_artist(a: &str) -> String {
    let t: Vec<char> = a.chars().collect();
    let l = low(&t);
    let cut = (0..l.len()).find(|&i| {
        if matches!(l[i], ',' | ';' | '/') {
            return true;
        }
        l[i].is_whitespace()
            && ["&", "x", "et", "with", "feat", "ft", "featuring", "feat.", "ft.", "featuring."]
                .iter()
                .any(|w| at(&l, i + 1, w).is_some_and(|n| l.get(n).is_some_and(|c| c.is_whitespace())))
    });
    let out: String = t[..cut.unwrap_or(t.len())].iter().collect();
    if out.trim().is_empty() { a.into() } else { out.trim().into() }
}

/// Lettres sans leurs accents.
#[cfg(windows)]
fn unaccent(s: &str) -> String {
    let w: Vec<u16> = s.encode_utf16().collect();
    if w.is_empty() {
        return String::new();
    }
    let mut out = vec![0u16; w.len() * 4 + 16];
    let n = unsafe { NormalizeString(NormalizationD, &w, Some(&mut out)) };
    if n <= 0 {
        return s.into();
    }
    // Les accents décomposés sont tous dans ces blocs.
    let mark = |c: &char| matches!(*c as u32, 0x300..=0x36F | 0x1AB0..=0x1AFF | 0x1DC0..=0x1DFF | 0x20D0..=0x20FF);
    String::from_utf16_lossy(&out[..n as usize]).chars().filter(|c| !mark(c)).collect()
}

/// Lettres sans leurs accents (latin : les lettres accentuées courantes, leurs ligatures laissées telles quelles).
#[cfg(not(windows))]
fn unaccent(s: &str) -> String {
    const FROM: &str = "àáâãäåāăąçćĉċčďđèéêëēĕėęěĝğġģĥħìíîïĩīĭįıĵķĺļľŀłñńņňòóôõöøōŏőŕŗřśŝşšţťŧùúûüũūŭůűųŵýÿŷźżžÀÁÂÃÄÅĀĂĄÇĆĈĊČĎĐÈÉÊËĒĔĖĘĚĜĞĠĢĤĦÌÍÎÏĨĪĬĮİĴĶĹĻĽĿŁÑŃŅŇÒÓÔÕÖØŌŎŐŔŖŘŚŜŞŠŢŤŦÙÚÛÜŨŪŬŮŰŲŴÝŸŶŹŻŽ";
    const TO: &str = "aaaaaaaaacccccddeeeeeeeeegggghhiiiiiiiiijklllllnnnnoooooooooorrrsssstttuuuuuuuuuuwyyyzzzAAAAAAAAACCCCCDDEEEEEEEEEGGGGHHIIIIIIIIIJKLLLLLNNNNOOOOOOOOORRRSSSSTTTUUUUUUUUUUWYYYZZZ";
    let mark = |c: &char| matches!(*c as u32, 0x300..=0x36F | 0x1AB0..=0x1AFF | 0x1DC0..=0x1DFF | 0x20D0..=0x20FF);
    s.chars().filter(|c| !mark(c)).map(|c| FROM.chars().position(|f| f == c).and_then(|i| TO.chars().nth(i)).unwrap_or(c)).collect()
}

/// Comparaison tolérante : sans accents, casse ni ponctuation.
fn norm(s: &str) -> String {
    let t = unaccent(s).to_lowercase();
    t.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ")
}

fn cut_suffix<'a>(s: &'a str, words: &[&str]) -> &'a str {
    let l = s.to_lowercase();
    // Les suffixes cherchés sont en ASCII : mêmes octets à la fin des deux chaînes.
    words.iter().find(|w| l.ends_with(*w)).and_then(|w| s.get(..s.len() - w.len())).map_or(s, str::trim_end)
}

/// Titre et artiste à chercher, et « vient d'un site vidéo ». Sans album, l'artiste reçu est en général le nom de
/// la chaîne (« Nom - Topic », « NomVEVO ») et le titre celui de la vidéo (« Nom - Titre (Clip officiel) »).
fn guess(t: &Track) -> (String, String, bool) {
    let a = cut_suffix(cut_suffix(&t.artist, &[" - topic"]), &["vevo"]);
    let a = cut_suffix(a, &[" official", " officielle", " officiel"]).trim();
    let artist = if a.is_empty() { t.artist.clone() } else { a.to_string() };
    if !t.album.is_empty() {
        return (clean_title(&t.title), artist, false);
    }
    let title = clean_title(t.title.split(['|', '｜']).next().unwrap_or("").trim());
    let dash = ["-", "–", "—"].iter().filter_map(|d| title.find(&format!(" {d} ")).map(|i| (i, d.len()))).min();
    match dash {
        Some((i, n)) if i > 0 => (clean_title(&title[i + n + 2..]), title[..i].trim().into(), true),
        _ => (title, artist, true),
    }
}

/// Format LRC : « [mm:ss.xx]texte », parfois plusieurs horodatages par ligne, ou un par mot (voir `words`).
fn parse_lrc(text: &str) -> Vec<Line> {
    let mut out = Vec::new();
    for raw in text.lines() {
        let (mut stamps, mut line, mut rest) = (Vec::new(), String::new(), raw);
        while let Some(i) = rest.find('[') {
            line.push_str(&rest[..i]);
            let Some(n) = rest[i..].find(']') else { break };
            stamps.extend(stamp(&rest[i + 1..i + n]));
            rest = &rest[i + n + 1..];
        }
        line.push_str(rest);
        let (text, mut words) = words(&line);
        if stamps.len() > 1 {
            words.clear(); // ligne répétée : ces instants ne valent que pour l'une des fois
        }
        out.extend(stamps.into_iter().map(|at| Line { at, text: text.clone(), words: words.clone() }));
    }
    out.sort_by_key(|l| l.at);
    out
}

/// Texte d'une ligne sans ses balises, et ses mots horodatés : « <mm:ss.xx> mot <mm:ss.xx> mot <fin> » (LRC
/// enrichi). Les balises de chanteur (« {agent:v1} », « {bg} ») sont retirées.
fn words(line: &str) -> (String, Vec<(i64, usize)>) {
    let (mut out, mut words) = (String::new(), Vec::new());
    let (mut pos, mut next, mut rest) = (0, None, line);
    while let Some(c) = rest.chars().next() {
        if let Some(n) = rest.find('>').filter(|_| c == '<') {
            if let Some(t) = stamp(&rest[1..n]) {
                next = Some(t);
                rest = &rest[n + 1..];
                continue;
            }
        }
        if let Some(n) = rest.find('}').filter(|&n| c == '{' && is_tag(&rest[1..n])) {
            rest = &rest[n + 1..];
            continue;
        }
        rest = &rest[c.len_utf8()..];
        if c.is_whitespace() {
            // Les balises laissent des espaces en double.
            if !out.is_empty() && !out.ends_with(' ') {
                out.push(' ');
                pos += 1;
            }
            continue;
        }
        words.extend(next.take().map(|t| (t, pos)));
        out.push(c);
        pos += c.len_utf16();
    }
    out.truncate(out.trim_end().len());
    (out, words)
}

fn is_tag(s: &str) -> bool {
    let (name, value) = s.split_once(':').unwrap_or((s, ""));
    matches!(name, "agent" | "bg") && !value.contains(char::is_whitespace)
}

fn stamp(s: &str) -> Option<i64> {
    let (m, s) = s.split_once(':')?;
    let (m, s): (f64, f64) = (m.parse().ok()?, s.replace(':', ".").parse().ok()?);
    Some(((m * 60.0 + s) * 1000.0).round() as i64)
}

// ------------------------------------------------------------------ choix d'une version

/// Version proposée par une source.
#[derive(Clone, Default, Debug, PartialEq)]
struct Found {
    title: String,
    artist: String,
    secs: f64,
    instrumental: bool,
    synced: String,
    plain: String,
}

impl Found {
    fn read(v: &Value) -> Option<Found> {
        // Des paroles tiennent en quelques dizaines de Ko : plus gros, ce n'en sont pas.
        let s = |k: &str| v.get(k).and_then(Value::as_str).filter(|s| s.len() <= 256 << 10).unwrap_or("").to_string();
        let f = Found {
            title: s("trackName"),
            artist: s("artistName"),
            secs: v.get("duration").and_then(Value::as_f64).unwrap_or(0.0),
            instrumental: v.get("instrumental").and_then(Value::as_bool).unwrap_or(false),
            synced: s("syncedLyrics"),
            plain: s("plainLyrics"),
        };
        (f.instrumental || !f.synced.is_empty() || !f.plain.is_empty()).then_some(f)
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Site {
    Lrclib,
    /// agrège d'autres catalogues, même API
    Lrcmux,
}

#[derive(Clone)]
struct Attempt {
    site: Site,
    /// recherche, ou morceau exact
    search: bool,
    params: Vec<(&'static str, String)>,
}

/// Plusieurs essais, du plus précis au plus large.
fn plan(t: &Track) -> Vec<Attempt> {
    let secs = (t.dur + 500) / 1000;
    let (title, shown, web) = guess(t);
    let artist = main_artist(&shown);
    let mut out = Vec::new();
    let mut push = |site, search, params| out.push(Attempt { site, search, params });
    let named = |t: &str, a: &str| vec![("track_name", t.to_string()), ("artist_name", a.to_string())];
    let timed = |mut p: Vec<(&'static str, String)>| {
        if secs > 0 {
            p.push(("duration", secs.to_string()));
        }
        p
    };
    if (1..=3600).contains(&secs) && !artist.is_empty() {
        if !web {
            let mut p = named(&t.title, &t.artist);
            p.push(("album_name", t.album.clone()));
            push(Site::Lrclib, false, timed(p));
        }
        if web || title != t.title || artist != t.artist {
            push(Site::Lrclib, false, timed(named(&title, &artist)));
        }
    }
    if !shown.is_empty() {
        push(Site::Lrclib, true, named(&title, &shown));
    }
    if artist != shown {
        push(Site::Lrclib, true, named(&title, &artist));
    }
    let plain = |s: &str| unaccent(s).replace(['\'', '’'], "");
    if plain(&title) != title || plain(&artist) != artist {
        push(Site::Lrclib, true, named(&plain(&title), &plain(&artist)));
    }
    push(Site::Lrclib, true, vec![("q", format!("{title} {artist}").trim().to_string())]);
    push(Site::Lrclib, true, vec![("track_name", title.clone())]);
    if !artist.is_empty() {
        push(Site::Lrcmux, false, timed(named(&title, &artist)));
    }
    out
}

/// Attente avant chaque passe (s) : un serveur surchargé l'est jusqu'à une minute ou deux.
const PATIENCE: [u64; 5] = [0, 5, 15, 40, 90];

/// S'arrête dès qu'une version synchronisée a la bonne durée. Sinon garde la meilleure trouvée, sans
/// synchronisation, plutôt que d'annoncer « introuvables ». Ce qui échoue est rejoué aux passes suivantes ; lrcmux
/// passe en premier dès que LRCLIB échoue. `None` = morceau changé entre-temps.
fn search(
    t: &Track,
    ask: &mut dyn FnMut(&Attempt) -> Result<Vec<Found>, ()>,
    pause: &mut dyn FnMut(u64) -> bool,
) -> Option<Lyrics> {
    let secs = ((t.dur + 500) / 1000) as f64;
    let (title, shown, _) = guess(t);
    let (nt, na) = (norm(&title), norm(&main_artist(&shown)));
    let gap = |f: &Found| if secs > 0.0 { (f.secs - secs).abs() } else { 0.0 };
    let same = |f: &Found| {
        let (c, a) = (norm(&clean_title(&f.title)), norm(&f.artist));
        let title = c == nt || c.starts_with(&format!("{nt} ")) || nt.starts_with(&format!("{c} "));
        // Même morceau, autre artiste affiché (nom transcrit) : la durée exacte suffit.
        title && (a.contains(&na) || (!a.is_empty() && na.contains(&a)) || (secs > 0.0 && gap(f) <= 2.0))
    };
    let mut pending = plan(t);
    let mut fallback: Option<Found> = None;
    for (pass, wait) in PATIENCE.into_iter().enumerate() {
        if pending.is_empty() {
            break;
        }
        if !pause(wait) {
            return None;
        }
        let (mut failed, mut queue) = (Vec::new(), std::mem::take(&mut pending));
        while !queue.is_empty() {
            let a = queue.remove(0);
            if !pause(0) {
                return None;
            }
            let Ok(mut list) = ask(&a) else {
                failed.push(a);
                if let Some(i) = queue.iter().position(|a| a.site == Site::Lrcmux) {
                    let mux = queue.remove(i);
                    queue.insert(0, mux);
                }
                continue;
            };
            // Les recherches larges et l'agrégateur ramènent d'autres morceaux : on vérifie titre et artiste.
            if a.site == Site::Lrcmux || (a.search && a.params.iter().all(|p| p.0 != "artist_name")) {
                list.retain(same);
            }
            list.sort_by(|x, y| gap(x).total_cmp(&gap(y)));
            if let Some(b) = list.iter().find(|f| !f.synced.is_empty() || f.instrumental).filter(|f| gap(f) <= 8.0) {
                return Some(finish(b, true));
            }
            if let Some(f) = list.into_iter().next().filter(|f| fallback.as_ref().is_none_or(|b| gap(f) < gap(b))) {
                fallback = Some(f);
            }
        }
        pending = failed;
        if fallback.is_some() && pass >= 1 {
            break; // on a de quoi afficher : inutile de faire attendre plus
        }
    }
    Some(match fallback {
        Some(f) => finish(&f, false),
        None if pending.is_empty() => Lyrics::Missing,
        None => Lyrics::Error,
    })
}

fn finish(f: &Found, synced: bool) -> Lyrics {
    if f.instrumental {
        return Lyrics::Instrumental;
    }
    if synced && !f.synced.is_empty() {
        return Lyrics::Ready { synced: true, lines: parse_lrc(&f.synced).into() };
    }
    let text: Vec<String> = if f.plain.is_empty() {
        let strip = |l: &str| strip_groups(l.chars().collect(), |open, _| open == '[').into_iter().collect::<String>();
        f.synced.lines().map(|l| words(&strip(l)).0).collect()
    } else {
        f.plain.lines().map(|l| words(l).0).collect()
    };
    Lyrics::Ready { synced: false, lines: text.into_iter().map(|text| Line { text, ..Default::default() }).collect() }
}

// ------------------------------------------------------------------ réseau

/// Une source : prochaine requête permise.
struct Source {
    host: &'static str,
    base: &'static str,
    headers: &'static str,
    timeout: i32,
    next: Instant,
}

/// Une requête à la fois par source, 350 ms au moins entre deux, en respectant `Retry-After`.
fn request(l: &mut Source, a: &Attempt) -> Result<Vec<Found>, ()> {
    let now = Instant::now();
    std::thread::sleep(l.next.saturating_duration_since(now));
    l.next = l.next.max(now) + Duration::from_millis(350);
    let path = format!("{}{}?{}", l.base, if a.search { "search" } else { "get" }, http::query(&a.params));
    let r = http::get(l.host, &path, l.headers, l.timeout).map_err(|_| ())?;
    if matches!(r.status, 429 | 503) {
        let wait = r.retry_after.unwrap_or(1.0).clamp(1.0, 120.0);
        l.next = l.next.max(Instant::now() + Duration::from_secs_f32(wait * 1.15));
    }
    match r.status {
        404 => Ok(Vec::new()),
        200..=299 => match serde_json::from_slice(&r.body).map_err(|_| ())? {
            Value::Array(l) => Ok(l.iter().filter_map(Found::read).collect()),
            v => Ok(Found::read(&v).into_iter().collect()),
        },
        _ => Err(()),
    }
}

fn fetch(t: &Track, stale: &dyn Fn() -> bool) -> Option<Lyrics> {
    let now = Instant::now();
    let headers = "Lrclib-Client: Aeria (https://github.com/leocottaz/Aeria)";
    let mut lrclib = Source { host: "lrclib.net", base: "/api/", headers, timeout: 10_000, next: now };
    let mut lrcmux =
        Source { host: "api.lrcmux.dev", base: "/compat/lrclib/api/", headers: "", timeout: 15_000, next: now };
    let mut ask = |a: &Attempt| request(if a.site == Site::Lrclib { &mut lrclib } else { &mut lrcmux }, a);
    let mut pause = |s: u64| {
        // Par petits bouts, pour s'arrêter vite si le morceau change.
        for _ in 0..s * 5 {
            if stale() {
                return false;
            }
            std::thread::sleep(Duration::from_millis(200));
        }
        !stale()
    };
    search(t, &mut ask, &mut pause)
}

/// Chaque recherche a son fil, qui s'arrête de lui-même quand un autre morceau est demandé.
pub struct Finder {
    feed: Feed,
    turn: Arc<AtomicU64>,
}

impl Finder {
    pub fn new(feed: Feed) -> Finder {
        Finder { feed, turn: Arc::default() }
    }
    pub fn find(&self, t: Track) {
        let (feed, turn) = (self.feed.clone(), self.turn.clone());
        let mine = turn.fetch_add(1, Ordering::Relaxed) + 1;
        std::thread::spawn(move || {
            let found = if crate::store::trial() {
                std::thread::sleep(Duration::from_millis(900));
                Some(demo())
            } else {
                fetch(&t, &|| turn.load(Ordering::Relaxed) != mine)
            };
            if let Some(l) = found {
                feed.send(News::Lyrics(t.key(), l));
            }
        });
    }
    /// Plus aucun morceau : la recherche en cours ne sert plus.
    pub fn stop(&self) {
        self.turn.fetch_add(1, Ordering::Relaxed);
    }
}

/// Paroles inventées pour les essais et les captures.
pub fn demo() -> Lyrics {
    const LINES: [&str; 16] = [
        "Le givre dessine des cartes",
        "sur la vitre du salon",
        "On compte les réverbères",
        "qui s'allument un par un",
        "",
        "Lumière d'hiver, reste encore un peu",
        "La ville a le temps, et nous aussi",
        "Le thé refroidit doucement",
        "et le soir n'en finit plus de tomber sur les toits endormis",
        "",
        "Une voiture passe au loin",
        "son bruit s'efface dans la neige",
        "On dira demain qu'on a rêvé",
        "Lumière d'hiver, reste encore un peu",
        "",
        "Reste encore un peu",
    ];
    let line = |(i, l): (usize, &&str)| {
        let at = 12_000 + 4_500 * i as i64;
        let tagged = l.split_whitespace().enumerate().map(|(j, w)| format!("<00:{:.2}>{w} ", (at + 400 * j as i64) as f64 / 1000.0));
        let (text, words) = words(&tagged.collect::<String>());
        Line { at, text, words }
    };
    let lines = LINES.iter().enumerate().map(line).collect();
    Lyrics::Ready { synced: true, lines }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titres() {
        for (from, to) in [
            ("Marée haute (feat. Quelqu'un)", "Marée haute"),
            ("Marée haute [avec Quelqu'un]", "Marée haute"),
            ("Marée haute feat. Quelqu'un", "Marée haute"),
            ("Marée haute - Remastered 2011", "Marée haute"),
            ("Marée haute – Radio Edit", "Marée haute"),
            ("Marée haute (Radio Edit) (Live)", "Marée haute"),
            ("Marée haute [4K]", "Marée haute"),
            ("Marée haute (Clip officiel)", "Marée haute"),
            ("Marée haute (première partie)", "Marée haute (première partie)"),
            ("Marée - haute", "Marée - haute"),
            ("(Live)", "(Live)"),
            ("Olive verte", "Olive verte"),
            ("Alive (Olive)", "Alive (Olive)"),
            ("Lift", "Lift"),
        ] {
            assert_eq!(clean_title(from), to, "{from}");
        }
    }

    #[test]
    fn artistes() {
        for (from, to) in [
            ("Un, Deux", "Un"),
            ("Un & Deux", "Un"),
            ("Un x Deux", "Un"),
            ("Un feat. Deux", "Un"),
            ("Un et Deux", "Un"),
            ("Max Etienne", "Max Etienne"),
            ("Deluxe", "Deluxe"),
        ] {
            assert_eq!(main_artist(from), to);
        }
        assert_eq!(norm("  Éléphant, d'Été ! "), "elephant d ete");
    }

    fn track(title: &str, artist: &str, album: &str, secs: i64) -> Track {
        Track { title: title.into(), artist: artist.into(), album: album.into(), dur: secs * 1000, ..Default::default() }
    }

    #[test]
    fn videos() {
        let g = |t: &str, a: &str| guess(&track(t, a, "", 200));
        let want = ("Marée haute".to_string(), "Cap Fictif".to_string(), true);
        assert_eq!(g("Cap Fictif - Marée haute (Clip officiel) | Chaîne", "CapFictifVEVO"), want);
        assert_eq!(g("Marée haute", "Cap Fictif - Topic"), want);
        assert_eq!(g("Marée haute [Official Video]", "Cap Fictif Officiel"), want);
        let (t, a, web) = guess(&track("Marée haute - Live", "Cap Fictif", "Embruns", 200));
        assert_eq!((t.as_str(), a.as_str(), web), ("Marée haute", "Cap Fictif", false));
    }

    #[test]
    fn lrc() {
        let l = parse_lrc("[ar:Cap Fictif]\n[00:12.50]Un\r\n[01:02.00][00:20:00] Deux\n[00:30.1]\nsans heure");
        let want = [(12_500, "Un"), (20_000, "Deux"), (30_100, ""), (62_000, "Deux")];
        assert_eq!(l, want.map(|(at, s)| Line { at, text: s.into(), words: vec![] }));
    }

    #[test]
    fn mot_par_mot() {
        // Espaces en double, fin de ligne horodatée, chanteur, lettres hors ASCII et émoji (deux unités UTF-16).
        let l = parse_lrc("[00:16.74]{agent:v1}<00:16.74> Été  <00:17.03> 🌊  <00:17.24> (bleu) <00:17.58>");
        let at = vec![(16_740, 0), (17_030, 4), (17_240, 7)];
        assert_eq!(l, [Line { at: 16_740, text: "Été 🌊 (bleu)".into(), words: at }]);
        // Syllabes : pas d'espace ajouté.
        assert_eq!(words("<00:01.00>Ma<00:01.20>rée"), ("Marée".into(), vec![(1000, 0), (1200, 2)]));
        // Ce qui n'est pas une balise reste.
        assert_eq!(words("a <3 {b} > c"), ("a <3 {b} > c".into(), vec![]));
        assert_eq!(words("{agent:v2}{bg}La la"), ("La la".into(), vec![]));
        // Ligne répétée : synchronisée à la ligne seulement.
        assert!(parse_lrc("[00:01.00][00:09.00]<00:01.00>La").iter().all(|l| l.text == "La" && l.words.is_empty()));
        // Paroles sans synchronisation : aucune balise non plus.
        let f = Found { plain: "{agent:v1}La".into(), ..Default::default() };
        let g = Found { synced: "[00:01.00]{agent:v1}<00:01.00> La <00:02.00>".into(), ..Default::default() };
        for f in [f, g] {
            assert_eq!(finish(&f, false), Lyrics::Ready { synced: false, lines: [text_line("La")].into() });
        }
    }

    fn text_line(s: &str) -> Line {
        Line { text: s.into(), ..Default::default() }
    }

    fn found(title: &str, artist: &str, secs: f64, synced: bool) -> Found {
        let text = "[00:01.00]La la".to_string();
        let (synced, plain) = if synced { (text, String::new()) } else { (String::new(), "La la".into()) };
        Found { title: title.into(), artist: artist.into(), secs, synced, plain, instrumental: false }
    }

    /// Rejoue une recherche sans réseau ; renvoie aussi le nombre de requêtes.
    fn run(t: &Track, mut answer: impl FnMut(&Attempt, usize) -> Result<Vec<Found>, ()>) -> (Lyrics, usize) {
        let mut n = 0;
        let mut ask = |a: &Attempt| {
            n += 1;
            answer(a, n)
        };
        let l = search(t, &mut ask, &mut |_| true).unwrap();
        (l, n)
    }

    #[test]
    fn choix_de_la_version() {
        let t = track("Marée haute", "Cap Fictif", "Embruns", 200);
        let synced = |l: &Lyrics| matches!(l, Lyrics::Ready { synced: true, .. });
        // La version exacte suffit : une seule requête.
        let (l, n) = run(&t, |_, _| Ok(vec![found("Marée haute", "Cap Fictif", 201.0, true)]));
        assert!(synced(&l) && n == 1);
        // Mauvaise durée : texte gardé, sans synchronisation.
        let (l, _) = run(&t, |_, _| Ok(vec![found("Marée haute", "Cap Fictif", 260.0, true)]));
        assert_eq!(l, Lyrics::Ready { synced: false, lines: [text_line("La la")].into() });
        // Une recherche large qui ne ramène qu'un autre morceau ne compte pas.
        let (l, _) = run(&t, |a, _| {
            let wide = a.search && a.params.len() == 1;
            Ok(if wide { vec![found("Autre chose", "Cap Fictif", 200.0, true)] } else { vec![] })
        });
        assert_eq!(l, Lyrics::Missing);
        // Tout échoue : erreur, pas « introuvable ».
        let (l, n) = run(&t, |_, _| Err(()));
        assert!(l == Lyrics::Error && n == plan(&t).len() * 5);
        // LRCLIB en panne : lrcmux est interrogé tout de suite après le premier échec.
        let (l, n) = run(&t, |a, _| {
            if a.site == Site::Lrcmux { Ok(vec![found("Marée Haute", "CAP FICTIF", 200.0, true)]) } else { Err(()) }
        });
        assert!(synced(&l) && n == 2);
        // Morceau changé : on n'écrit rien.
        assert!(search(&t, &mut |_| Err(()), &mut |_| false).is_none());
    }

    /// Essai réel, à la demande (`cargo test -- --ignored`) : on ne regarde que le nombre de lignes.
    #[test]
    #[ignore = "réseau"]
    fn reseau() {
        let t = track("Bohemian Rhapsody", "Queen", "A Night at the Opera", 354);
        match fetch(&t, &|| false) {
            Some(Lyrics::Ready { synced, lines }) => {
                assert!(synced && lines.len() > 20 && lines.windows(2).all(|w| w[0].at <= w[1].at));
            }
            l => panic!("état inattendu : {:?}", l.map(|l| std::mem::discriminant(&l))),
        }
    }
}
