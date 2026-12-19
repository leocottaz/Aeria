//! Lecture en cours, lue dans les contrôles multimédias de Windows. Un fil de fond
//! relève la session suivie (Deezer, Spotify ou n'importe quelle appli) et lui transmet les commandes.

use crate::clock::now_ms;
#[cfg(windows)]
use crate::feed;
use crate::feed::{Feed, News};
use crate::gfx::{blur, Color, Image};
use std::hash::{Hash, Hasher};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::time::Duration;
#[cfg(not(windows))]
#[path = "linux/mpris.rs"]
mod mpris;
#[cfg(not(windows))]
use mpris::follow;
#[cfg(windows)]
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Session, GlobalSystemMediaTransportControlsSessionManager as Manager,
    GlobalSystemMediaTransportControlsSessionMediaProperties as Props,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as Playback,
};
#[cfg(windows)]
use windows::Win32::System::WinRT::{RoInitialize, RO_INIT_MULTITHREADED};

/// Côté de la pochette de l'onglet, et de celle des petits lecteurs (px).
const BIG: usize = 324;
const SMALL: usize = 108;
/// Côté de la pochette floue du fond de l'onglet.
const SOFT: usize = 64;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Source {
    Deezer,
    Spotify,
    All,
}

impl Source {
    /// Nom dans le fichier de réglages.
    pub fn id(self) -> &'static str {
        match self {
            Source::Deezer => "deezer",
            Source::Spotify => "spotify",
            Source::All => "all",
        }
    }
    pub fn read(id: &str) -> Source {
        [Source::Spotify, Source::All].into_iter().find(|s| s.id() == id).unwrap_or(Source::Deezer)
    }
    /// L'appli `app` (identifiant Windows) est-elle celle qu'on suit ? Deezer et Spotify existent en version
    /// classique (`Spotify.exe`) et du Store (`SpotifyAB.SpotifyMusic_…!Spotify`). Spotifast, client Spotify
    /// indépendant (`spotifast.exe`, `spotifast` en MPRIS), compte comme Spotify.
    fn takes(self, app: &str) -> bool {
        let app = app.to_lowercase();
        self == Source::All || app.contains(self.id()) || (self == Source::Spotify && app.contains("spotifast"))
    }
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Track {
    pub app: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub playing: bool,
    /// position et durée (ms), heure à laquelle la position était juste
    pub pos: i64,
    pub dur: i64,
    pub at: i64,
    pub can_next: bool,
    pub can_prev: bool,
    pub can_seek: bool,
}

impl Track {
    pub fn key(&self) -> String {
        format!("{}\u{1f}{}\u{1f}{}", self.title, self.artist, self.album)
    }
    /// Position à l'heure `now` : elle avance toute seule entre deux relevés.
    pub fn position(&self, now: i64) -> i64 {
        let p = if self.playing { self.pos + now - self.at } else { self.pos };
        p.clamp(0, if self.dur > 0 { self.dur } else { i64::MAX })
    }
    /// Nom lisible de l'appli.
    pub fn source(&self) -> String {
        const NAMES: [(&str, &str); 6] = [
            ("deezer", "Deezer"),
            ("spotify", "Spotify"),
            ("spotifast", "Spotifast"),
            ("msedge", "Microsoft Edge"),
            ("chrome", "Google Chrome"),
            ("firefox", "Firefox"),
        ];
        let low = self.app.to_lowercase();
        if let Some(n) = NAMES.iter().find(|n| low.contains(n.0)) {
            return n.1.into();
        }
        let last = self.app.rsplit(['\\', '/', '!']).next().unwrap_or("");
        last.strip_suffix(".exe").or_else(|| last.strip_suffix(".EXE")).unwrap_or(last).into()
    }

    /// L'appli n'a pas dit avoir bougé dans le morceau.
    fn near(&self, raw: &Track) -> bool {
        raw.pos == 0 || (raw.pos - self.pos).abs() < 1000
    }

    /// Complète un relevé : certaines applis ne datent pas leur position, ou n'en donnent pas. Notre propre
    /// horloge continue alors celle du relevé précédent.
    fn settle(&mut self, last: Option<&Track>, now: i64) {
        if self.at > 0 && (now - self.at).abs() < 6 * 3_600_000 {
            return;
        }
        self.at = now;
        let Some(l) = last.filter(|l| l.key() == self.key() && l.near(self)) else { return };
        // Rien de neuf : mêmes valeurs, pour ne pas annoncer un changement à chaque relevé.
        (self.pos, self.at) = if l.playing == self.playing { (l.pos, l.at) } else { (l.position(now), now) };
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Do {
    Toggle,
    Next,
    Prev,
    Seek(i64),
    Follow(Source),
}

/// Pochette, en trois tailles, et couleurs qu'on en tire.
pub struct Art {
    pub big: Image,
    pub small: Image,
    /// très floue, pour le fond de l'onglet
    pub soft: Image,
    /// couleur dominante (`--m-tint`), et teintes du dock qui en viennent
    pub tint: Color,
    pub accent: Color,
    pub accent2: Color,
}

/// Même teinte que la pochette, mais saturation et luminosité bornées : le texte blanc des boutons reste lisible.
fn accent_from(c: Color, shift: f32) -> Color {
    let (max, min) = (c.r.max(c.g).max(c.b), c.r.min(c.g).min(c.b));
    let d = max - min;
    let h = if d <= 0.0 {
        0.0
    } else if max == c.r {
        ((c.g - c.b) / d + 6.0) % 6.0
    } else if max == c.g {
        (c.b - c.r) / d + 2.0
    } else {
        (c.r - c.g) / d + 4.0
    };
    let l = (max + min) / 2.0;
    let s = if d > 0.0 { d / (1.0 - (2.0 * l - 1.0).abs()) } else { 0.0 };
    let (h, s, l) = (h * 60.0 + shift, (s * 1.3).clamp(0.0, 0.75), (l + 0.05).clamp(0.40, 0.47));
    let f = |n: f32| {
        let k = (n + h / 30.0) % 12.0;
        l - s * l.min(1.0 - l) * (k - 3.0).min(9.0 - k).clamp(-1.0, 1.0)
    };
    Color { r: f(0.0), g: f(8.0), b: f(4.0), a: 1.0 }
}

impl Art {
    pub fn new(big: Image) -> Art {
        let mut sum = [0.0f32; 4];
        for p in big.part(0, 0, big.w, 12).px.chunks_exact(4) {
            let (max, min) = (p[0].max(p[1]).max(p[2]) as f32, p[0].min(p[1]).min(p[2]) as f32);
            let w = 1.0 + (max - min) / 32.0; // privilégie les pixels colorés
            for (s, v) in sum.iter_mut().zip([p[0] as f32, p[1] as f32, p[2] as f32, 1.0]) {
                *s += v * w;
            }
        }
        let c = |i: usize| sum[i] / sum[3] / 255.0;
        let tint = Color { r: c(2), g: c(1), b: c(0), a: 1.0 };
        Art {
            small: big.part(0, 0, big.w, SMALL),
            soft: soften(&big.part(0, 0, big.w, SOFT)),
            tint,
            accent: accent_from(tint, 0.0),
            accent2: accent_from(tint, 32.0),
            big,
        }
    }
}

/// `filter: blur(46px) saturate(1.5)`, calculé une fois sur une image minuscule (le panneau fait environ 760 px).
fn soften(i: &Image) -> Image {
    let n = i.w;
    let mut plane: [Vec<f32>; 3] = std::array::from_fn(|c| i.px.chunks_exact(4).map(|p| p[c] as f32).collect());
    plane.iter_mut().for_each(|p| blur(p, n, n, 46.0 / 760.0 * n as f32));
    let px = (0..n * n).flat_map(|k| {
        let (b, g, r) = (plane[0][k], plane[1][k], plane[2][k]);
        let l = 0.213 * r + 0.715 * g + 0.072 * b;
        let s = |v: f32| (l + (v - l) * 1.5).clamp(0.0, 255.0) as u8;
        [s(b), s(g), s(r), 255]
    });
    Image::new(n, n, px.collect())
}

/// Spotify donne une image de 300 × 300 où la pochette (233 px) est entourée de bandes unies, avec son logo dessous.
fn spotify_frame(i: &Image) -> Option<[usize; 3]> {
    if (i.w, i.h) != (300, 300) {
        return None;
    }
    let at = |x: usize, y: usize| &i.px[(y * i.w + x) * 4..][..4];
    let first = at(4, 8);
    let plain = |x: usize, y: usize| at(x, y).iter().zip(first).all(|(a, b)| a.abs_diff(*b) < 6);
    let sides = (8..228).step_by(4).all(|y| [4, 14, 26, 274, 286, 295].into_iter().all(|x| plain(x, y)));
    sides.then_some([34, 1, 233])
}

// ------------------------------------------------------------------ fil de fond

#[derive(Clone)]
pub struct Player {
    tx: Sender<Do>,
}

impl Player {
    pub fn start(feed: Feed, source: Source) -> Player {
        let (tx, rx) = channel();
        std::thread::spawn(move || if crate::store::trial() { demo(feed, rx) } else { follow(feed, rx, source) });
        Player { tx }
    }
    pub fn send(&self, d: Do) {
        let _ = self.tx.send(d);
    }
}

/// La session de l'appli suivie, en préférant celle qui joue. Toutes les sources : la session courante de
/// Windows si elle joue, sinon la première qui joue.
#[cfg(windows)]
fn pick(mgr: &Manager, source: Source) -> Option<Session> {
    let playing =
        |s: &Session| s.GetPlaybackInfo().and_then(|i| i.PlaybackStatus()).is_ok_and(|s| s == Playback::Playing);
    let current = if source == Source::All { mgr.GetCurrentSession().ok() } else { None };
    if current.as_ref().is_some_and(playing) {
        return current;
    }
    let mut found = None;
    for s in mgr.GetSessions().ok()? {
        if !source.takes(&s.SourceAppUserModelId().map(|h| h.to_string_lossy()).unwrap_or_default()) {
            continue;
        }
        if playing(&s) {
            return Some(s);
        }
        found.get_or_insert(s);
    }
    current.or(found)
}

#[cfg(windows)]
fn read(s: &Session) -> (Track, Option<Props>) {
    let text = |h: windows_core::Result<windows_core::HSTRING>| h.map(|h| h.to_string_lossy()).unwrap_or_default();
    let mut t = Track { app: text(s.SourceAppUserModelId()), ..Default::default() };
    let props = feed::wait(s.TryGetMediaPropertiesAsync(), 4000);
    if let Some(p) = &props {
        t.title = text(p.Title());
        t.artist = text(p.Artist());
        if t.artist.is_empty() {
            t.artist = text(p.AlbumArtist());
        }
        t.album = text(p.AlbumTitle());
    }
    if let Ok(i) = s.GetPlaybackInfo() {
        t.playing = i.PlaybackStatus().is_ok_and(|s| s == Playback::Playing);
        if let Ok(c) = i.Controls() {
            t.can_next = c.IsNextEnabled().unwrap_or(false);
            t.can_prev = c.IsPreviousEnabled().unwrap_or(false);
            t.can_seek = c.IsPlaybackPositionEnabled().unwrap_or(false);
        }
    }
    if let Ok(l) = s.GetTimelineProperties() {
        let ms = |v: windows_core::Result<windows_time::TimeSpan>| v.map_or(0, |v| v.duration / 10_000);
        let start = ms(l.StartTime());
        (t.dur, t.pos) = ((ms(l.EndTime()) - start).max(0), ms(l.Position()) - start);
        // Dates de Windows : dixièmes de microseconde depuis 1601.
        t.at = l.LastUpdatedTime().map_or(0, |d| d.universal_time / 10_000 - 11_644_473_600_000);
    }
    (t, props)
}

fn digest(b: &[u8]) -> u64 {
    let mut h = std::hash::DefaultHasher::new();
    b.hash(&mut h);
    h.finish()
}

#[cfg(windows)]
fn follow(feed: Feed, rx: Receiver<Do>, mut source: Source) {
    let _ = unsafe { RoInitialize(RO_INIT_MULTITHREADED) };
    let Some(mgr) = feed::wait(Manager::RequestAsync(), 10_000) else { return };
    let mut last: Option<Track> = None;
    // Empreintes de la pochette courante et de la précédente (0 = aucune), et relectures restantes.
    let (mut art, mut prev, mut retries) = (0, 0, 0);
    loop {
        let mut orders = Vec::new();
        match rx.recv_timeout(Duration::from_millis(400)) {
            Ok(d) => orders.push(d),
            Err(RecvTimeoutError::Disconnected) => return,
            Err(RecvTimeoutError::Timeout) => {}
        }
        orders.extend(rx.try_iter());
        for d in &orders {
            if let Do::Follow(s) = d {
                source = *s;
            }
        }
        let session = pick(&mgr, source);
        if let Some(s) = &session {
            let mut sent = false;
            for d in &orders {
                let op = match d {
                    Do::Toggle => s.TryTogglePlayPauseAsync(),
                    Do::Next => s.TrySkipNextAsync(),
                    Do::Prev => s.TrySkipPreviousAsync(),
                    Do::Seek(ms) => s.TryChangePlaybackPositionAsync(ms.max(&0) * 10_000),
                    Do::Follow(_) => continue,
                };
                feed::wait(op, 2000);
                sent = true;
            }
            if sent {
                std::thread::sleep(Duration::from_millis(120)); // laisser l'appli appliquer la commande
            }
        }
        // Une session sans titre ni artiste est vide.
        let now = session.as_ref().map(read).filter(|(t, _)| !t.title.is_empty() || !t.artist.is_empty());
        let Some((mut t, props)) = now else {
            if last.take().is_some() {
                feed.send(News::Track(None, Some(None)));
            }
            continue;
        };
        t.settle(last.as_ref(), now_ms());
        let changed = last.as_ref().is_none_or(|l| l.key() != t.key());
        let mut cover = None;
        if changed || retries > 0 {
            let file = props.and_then(|p| p.Thumbnail().ok()).and_then(|r| feed::bytes(&r, 4 << 20));
            let sum = file.as_deref().map_or(0, digest);
            let spotify = t.app.to_lowercase().contains("spotify");
            let decode = || {
                let frame = |i: &Image| if spotify { spotify_frame(i) } else { None };
                Image::decode(file.as_deref()?, BIG, frame).map(|i| Box::new(Art::new(i)))
            };
            if changed {
                (prev, art) = (art, sum);
                // Les applis changent souvent la pochette après le titre : on relit un moment.
                retries = if sum == 0 || sum == prev { 12 } else { 0 };
                cover = Some(decode());
            } else {
                retries -= 1;
                if sum != 0 && sum != art && sum != prev {
                    (art, retries) = (sum, 0);
                    cover = Some(decode());
                }
            }
        }
        if cover.is_some() || last.as_ref() != Some(&t) {
            feed.send(News::Track(Some(t.clone()), cover));
        }
        last = Some(t);
    }
}

// ------------------------------------------------------------------ lecture fictive

/// Pochette dessinée : jamais celle d'un vrai disque dans un essai.
pub fn demo_art(n: usize) -> Art {
    let (a, b, c) = [(0xff5f6d, 0x3a1c71, 0xffc371), (0x11998e, 0x0b1e3a, 0x8ef7c3), (0xf7971e, 0x2b1055, 0xffe29f)][n % 3];
    let (a, b, c) = (Color::hex(a), Color::hex(b), Color::hex(c));
    let px = (0..BIG * BIG).flat_map(|i| {
        let (x, y) = ((i % BIG) as f32 / BIG as f32, (i / BIG) as f32 / BIG as f32);
        let mut v = b.mix(y * 0.8 + x * 0.2, a);
        let d = (x - 0.62).hypot(y - 0.4);
        v = c.mix(((0.2 - d) * 60.0).clamp(0.0, 1.0), v);
        v = b.mix(((y - 0.72 - (x * 9.0).sin() * 0.03) * 60.0).clamp(0.0, 1.0) * 0.8, v);
        [v.b, v.g, v.r, 1.0].map(|k| (k * 255.0) as u8)
    });
    Art::new(Image::new(BIG, BIG, px.collect()))
}

pub fn demo_track(n: usize) -> Track {
    let (title, artist, album) = [
        ("Lumière d'hiver", "Les Aurores Boréales", "Nuits claires"),
        ("Un titre bien trop long pour tenir dans le petit lecteur", "Orchestre Imaginaire", "Faux départ"),
        ("Marée haute", "Cap Fictif", "Embruns"),
    ][n % 3];
    Track {
        app: "Spotify.exe".into(),
        title: title.into(),
        artist: artist.into(),
        album: album.into(),
        playing: true,
        pos: 21_000,
        dur: 214_000,
        at: now_ms(),
        can_next: true,
        can_prev: n > 0,
        can_seek: true,
    }
}

/// Instance d'essai : morceaux inventés, rien n'est lu ni demandé à la vraie musique.
/// `AERIA_MUSIC=1` lance la lecture dès le départ ; sinon rien ne joue.
fn demo(feed: Feed, rx: Receiver<Do>) {
    if std::env::var_os("AERIA_MUSIC").is_none() {
        return;
    }
    let mut n = 0;
    let mut t = demo_track(n);
    std::thread::sleep(Duration::from_millis(4500)); // le dock vient de se montrer : la carte arrive ensuite
    feed.send(News::Track(Some(Track { at: now_ms(), ..t.clone() }), Some(Some(Box::new(demo_art(n))))));
    while let Ok(d) = rx.recv() {
        let now = now_ms();
        let mut cover = None;
        match d {
            Do::Toggle => (t.pos, t.at, t.playing) = (t.position(now), now, !t.playing),
            Do::Seek(ms) => (t.pos, t.at) = (ms, now),
            Do::Next | Do::Prev => {
                n = if matches!(d, Do::Next) { n + 1 } else { n.saturating_sub(1) };
                t = demo_track(n);
                cover = Some(Some(Box::new(demo_art(n))));
            }
            Do::Follow(_) => continue,
        }
        feed.send(News::Track(Some(t.clone()), cover));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sources() {
        for app in ["Spotify.exe", "SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify"] {
            assert!(Source::Spotify.takes(app) && Source::All.takes(app) && !Source::Deezer.takes(app));
            assert_eq!(Track { app: app.into(), ..Default::default() }.source(), "Spotify");
        }
        for app in ["rocks.spotifast.Spotifast", "C:\\Programs\\Spotifast\\spotifast.exe", "spotifast"] {
            assert!(Source::Spotify.takes(app) && Source::All.takes(app) && !Source::Deezer.takes(app));
            assert_eq!(Track { app: app.into(), ..Default::default() }.source(), "Spotifast");
        }
        assert!(Source::Deezer.takes("Deezer.62021768415AF_q7m17pa7q8kj0!Deezer.Music"));
        assert!(!Source::Spotify.takes("MSEdge"));
        let app = |a: &str| Track { app: a.into(), ..Default::default() }.source();
        assert_eq!((app("C:\\Jeux\\Lecteur.exe").as_str(), app("Vlc!Fenetre").as_str()), ("Lecteur", "Fenetre"));
        assert_eq!(Source::read("spotify"), Source::Spotify);
        assert_eq!((Source::read(""), Source::read("all")), (Source::Deezer, Source::All));
    }

    #[test]
    fn position_estimee() {
        let mut t = Track { playing: true, pos: 10_000, dur: 12_000, at: 1_000, ..Default::default() };
        assert_eq!(t.position(2_500), 11_500);
        assert_eq!(t.position(9_000), 12_000);
        t.playing = false;
        assert_eq!(t.position(9_000), 10_000);
    }

    /// Sans date ni position : notre horloge avance en lecture, s'arrête en pause, puis repart d'où elle était.
    #[test]
    fn appli_sans_position() {
        let raw = |title: &str, playing| Track { title: title.into(), playing, ..Default::default() };
        let mut a = raw("A", true);
        a.settle(None, 1_000_000);
        assert_eq!(a.position(1_005_000), 5_000);
        let mut same = raw("A", true);
        same.settle(Some(&a), 1_000_400);
        assert_eq!(same, a, "rien de neuf, rien à annoncer");
        let mut b = raw("A", false);
        b.settle(Some(&a), 1_010_000);
        assert_eq!(b.position(1_090_000), 10_000);
        let mut c = raw("A", true);
        c.settle(Some(&b), 1_090_000);
        assert_eq!(c.position(1_091_000), 11_000);
        let mut d = raw("B", true);
        d.settle(Some(&c), 1_100_000);
        assert_eq!(d.position(1_100_000), 0);
        // Une position datée fait toujours foi.
        let mut e = Track { pos: 3_000, at: 1_099_000, ..raw("B", true) };
        e.settle(Some(&d), 1_100_000);
        assert_eq!(e.position(1_100_000), 4_000);
    }

    #[test]
    fn cadre_de_spotify() {
        let img = |inside: u8, frame: u8| {
            let px = (0..300 * 300).flat_map(|i| {
                let (x, y) = (i % 300, i / 300);
                let v = if (34..267).contains(&x) && (1..234).contains(&y) { inside } else { frame };
                [v, v, v, 255]
            });
            Image::new(300, 300, px.collect())
        };
        let framed = img(200, 0);
        assert_eq!(spotify_frame(&framed), Some([34, 1, 233]));
        assert!(framed.part(34, 1, 233, 50).px.chunks(4).all(|p| p[0] == 200));
        let mut busy = framed.px.to_vec();
        busy[(100 * 300 + 14) * 4] = 90; // un détail sur le bord : c'est la pochette entière
        assert_eq!(spotify_frame(&Image::new(300, 300, busy)), None);
    }

    #[test]
    fn teintes_de_la_pochette() {
        let a = Art::new(Image::new(40, 40, [40, 60, 220, 255].repeat(1600)));
        assert!(a.tint.r > 0.8 && a.accent.r > a.accent.b && a.accent.r > 0.6);
        let l = |c: Color| (c.r.max(c.g).max(c.b) + c.r.min(c.g).min(c.b)) / 2.0;
        assert!((0.39..0.48).contains(&l(a.accent)) && (0.39..0.48).contains(&l(a.accent2)));
        let grey = Art::new(Image::new(20, 20, [128, 128, 128, 255].repeat(400)));
        assert!((grey.accent.r - grey.accent.b).abs() < 0.01);
    }
}
