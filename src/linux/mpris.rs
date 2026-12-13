//! Lecture en cours sous Linux : lecteurs MPRIS (`org.mpris.MediaPlayer2.*`) sur le bus de session, par GDBus.
//! Même rôle que `follow` dans `media.rs` (contrôles multimédias de Windows).

use super::*;
use crate::linux::ffi::*;
use std::ptr::null_mut;

const PREFIX: &str = "org.mpris.MediaPlayer2.";
const PLAYER: &str = "org.mpris.MediaPlayer2.Player";
const PATH: &str = "/org/mpris/MediaPlayer2";

struct Bus(Obj);

/// Valeur GVariant libérée à la fin.
struct V(Obj);

impl Drop for V {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { g_variant_unref(self.0) };
        }
    }
}

impl V {
    fn get(&self, key: &str) -> Option<V> {
        let k = cstr(key);
        let v = unsafe { g_variant_lookup_value(self.0, k.as_ptr(), std::ptr::null()) };
        (!v.is_null()).then_some(V(v))
    }
    fn kind(&self) -> String {
        unsafe { text(g_variant_get_type_string(self.0)) }
    }
    fn str(&self) -> String {
        match self.kind().as_str() {
            "s" | "o" => unsafe { text(g_variant_get_string(self.0, null_mut())) },
            "as" => unsafe {
                let mut n = 0;
                let list = g_variant_get_strv(self.0, &mut n);
                let out = (0..n).map(|i| text(*list.add(i))).collect::<Vec<_>>().join(", ");
                g_free(list as _);
                out
            },
            _ => String::new(),
        }
    }
    fn int(&self) -> i64 {
        unsafe {
            match self.kind().as_str() {
                "x" => g_variant_get_int64(self.0),
                "t" => g_variant_get_uint64(self.0) as i64,
                "i" => g_variant_get_int32(self.0) as i64,
                "d" => g_variant_get_double(self.0) as i64,
                _ => 0,
            }
        }
    }
    fn bool(&self) -> bool {
        self.kind() == "b" && unsafe { g_variant_get_boolean(self.0) } != 0
    }
}

impl Bus {
    fn session() -> Option<Bus> {
        let c = unsafe { g_bus_get_sync(2, null_mut(), null_mut()) }; // G_BUS_TYPE_SESSION
        (!c.is_null()).then_some(Bus(c))
    }

    /// Appel bloquant ; `params` est consommé.
    fn call(&self, dest: &str, path: &str, iface: &str, method: &str, params: Obj) -> Option<V> {
        let (d, p, i, m) = (cstr(dest), cstr(path), cstr(iface), cstr(method));
        let mut err = null_mut();
        let r = unsafe {
            g_dbus_connection_call_sync(self.0, d.as_ptr(), p.as_ptr(), i.as_ptr(), m.as_ptr(), params, std::ptr::null(), 0, 2000, null_mut(), &mut err)
        };
        if !err.is_null() {
            unsafe { g_error_free(err) };
        }
        (!r.is_null()).then_some(V(r))
    }

    fn players(&self) -> Vec<String> {
        let Some(r) = self.call("org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus", "ListNames", null_mut()) else {
            return Vec::new();
        };
        let list = V(unsafe { g_variant_get_child_value(r.0, 0) });
        let mut out: Vec<String> = list.str().split(", ").filter(|n| n.starts_with(PREFIX)).map(str::to_string).collect();
        out.sort();
        out
    }

    fn props(&self, name: &str) -> Option<V> {
        let iface = cstr(PLAYER);
        let args = unsafe { g_variant_new(c"(s)".as_ptr(), iface.as_ptr()) };
        let r = self.call(name, PATH, "org.freedesktop.DBus.Properties", "GetAll", args)?;
        Some(V(unsafe { g_variant_get_child_value(r.0, 0) }))
    }

    fn position(&self, name: &str) -> Option<i64> {
        let (iface, prop) = (cstr(PLAYER), cstr("Position"));
        let args = unsafe { g_variant_new(c"(ss)".as_ptr(), iface.as_ptr(), prop.as_ptr()) };
        let r = self.call(name, PATH, "org.freedesktop.DBus.Properties", "Get", args)?;
        let boxed = V(unsafe { g_variant_get_child_value(r.0, 0) });
        let inner = V(unsafe { g_variant_get_variant(boxed.0) });
        Some(inner.int())
    }
}

fn playing(p: &V) -> bool {
    p.get("PlaybackStatus").is_some_and(|s| s.str() == "Playing")
}

/// Le lecteur suivi, en préférant celui qui joue.
fn pick(bus: &Bus, source: Source) -> Option<(String, V)> {
    let mut found = None;
    for name in bus.players() {
        if !source.takes(&name[PREFIX.len()..]) {
            continue;
        }
        let Some(p) = bus.props(&name) else { continue };
        if playing(&p) {
            return Some((name, p));
        }
        found.get_or_insert((name, p));
    }
    found
}

/// Morceau, identifiant du morceau (pour se placer dedans) et adresse de la pochette.
fn read(bus: &Bus, name: &str, p: &V) -> (Track, String, String) {
    let mut t = Track { app: name[PREFIX.len()..].to_string(), ..Default::default() };
    let (mut id, mut art) = (String::new(), String::new());
    if let Some(m) = p.get("Metadata") {
        let s = |k: &str| m.get(k).map(|v| v.str()).unwrap_or_default();
        t.title = s("xesam:title");
        t.artist = s("xesam:artist");
        if t.artist.is_empty() {
            t.artist = s("xesam:albumArtist");
        }
        t.album = s("xesam:album");
        id = s("mpris:trackid");
        art = s("mpris:artUrl");
        t.dur = m.get("mpris:length").map_or(0, |v| v.int() / 1000).max(0);
    }
    t.playing = playing(p);
    t.can_next = p.get("CanGoNext").is_some_and(|v| v.bool());
    t.can_prev = p.get("CanGoPrevious").is_some_and(|v| v.bool());
    t.can_seek = p.get("CanSeek").is_some_and(|v| v.bool()) && !id.is_empty();
    // La position n'est pas annoncée par les signaux : elle est demandée à chaque relevé.
    t.pos = bus.position(name).map_or(0, |us| us / 1000);
    t.at = now_ms();
    (t, id, art)
}

/// Octets de la pochette : fichier local ou adresse HTTPS.
fn cover(url: &str) -> Option<Vec<u8>> {
    if let Some(rest) = url.strip_prefix("file://") {
        let c = cstr(url);
        let p = unsafe { g_filename_from_uri(c.as_ptr(), null_mut(), null_mut()) };
        let path = if p.is_null() { rest.to_string() } else { unsafe { let s = text(p); g_free(p as _); s } };
        return std::fs::read(path).ok().filter(|b| b.len() < 8 << 20);
    }
    let rest = url.strip_prefix("https://")?;
    let (host, path) = rest.split_once('/').map_or((rest, "/".to_string()), |(h, p)| (h, format!("/{p}")));
    crate::http::get(host, &path, "", 8000).ok().filter(|r| r.status == 200).map(|r| r.body)
}

fn command(bus: &Bus, name: &str, d: &Do, id: &str) {
    let iface = PLAYER;
    match d {
        Do::Toggle => drop(bus.call(name, PATH, iface, "PlayPause", null_mut())),
        Do::Next => drop(bus.call(name, PATH, iface, "Next", null_mut())),
        Do::Prev => drop(bus.call(name, PATH, iface, "Previous", null_mut())),
        Do::Seek(ms) if !id.is_empty() => {
            let track = cstr(id);
            let args = unsafe { g_variant_new(c"(ox)".as_ptr(), track.as_ptr(), ms.max(&0) * 1000) };
            drop(bus.call(name, PATH, iface, "SetPosition", args));
        }
        _ => {}
    }
}

pub(super) fn follow(feed: Feed, rx: Receiver<Do>, mut source: Source) {
    let Some(bus) = Bus::session() else { return };
    let mut last: Option<Track> = None;
    let (mut art, mut prev, mut retries, mut track_id) = (0, 0, 0, String::new());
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
        let mut found = pick(&bus, source);
        if let Some((name, _)) = &found {
            let sent = orders.iter().filter(|d| !matches!(d, Do::Follow(_))).map(|d| command(&bus, name, d, &track_id)).count();
            if sent > 0 {
                std::thread::sleep(Duration::from_millis(120)); // laisser l'appli appliquer la commande
                let name = name.clone();
                found = bus.props(&name).map(|p| (name, p));
            }
        }
        let now = found.as_ref().map(|(n, p)| read(&bus, n, p)).filter(|(t, _, _)| !t.title.is_empty() || !t.artist.is_empty());
        let Some((mut t, id, url)) = now else {
            if last.take().is_some() {
                feed.send(News::Track(None, Some(None)));
            }
            continue;
        };
        track_id = id;
        // Position conforme à notre horloge : rien de neuf à annoncer.
        if let Some(l) = last.as_ref().filter(|l| l.key() == t.key() && l.playing == t.playing && (l.position(t.at) - t.pos).abs() < 1500) {
            (t.pos, t.at) = (l.pos, l.at);
        }
        let changed = last.as_ref().is_none_or(|l| l.key() != t.key());
        let mut new_cover = None;
        if changed || retries > 0 {
            let file = (!url.is_empty()).then(|| cover(&url)).flatten();
            let sum = file.as_deref().map_or(0, digest);
            let decode = || Image::decode(file.as_deref()?, BIG, |_| None).map(|i| Box::new(Art::new(i)));
            if changed {
                (prev, art) = (art, sum);
                retries = if sum == 0 || sum == prev { 12 } else { 0 };
                new_cover = Some(decode());
            } else {
                retries -= 1;
                if sum != 0 && sum != art && sum != prev {
                    (art, retries) = (sum, 0);
                    new_cover = Some(decode());
                }
            }
        }
        if new_cover.is_some() || last.as_ref() != Some(&t) {
            feed.send(News::Track(Some(t.clone()), new_cover));
        }
        last = Some(t);
    }
}
