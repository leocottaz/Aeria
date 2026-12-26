//! « Dis-le, c'est écrit » sous X11 : touche maintenue, sélection et collage dans l'autre appli. Connexions X à part de
//! celle de GTK, une par fil. Sous Wayland, seules les applis X11 (XWayland) sont visibles.
//!
//! Le presse-papiers de X11 n'existe que chez l'appli qui a copié : pour remettre l'ancien contenu, on le copie en
//! entier, puis un fil le sert aux autres applis jusqu'à la copie suivante.

use super::{Keys, MAX_CHARS};
use crate::linux::ffi::*;
use std::cell::RefCell;
use std::ffi::{c_char, c_int, c_long, c_uint, c_ulong, c_void};
use std::ptr::{null, null_mut};
use std::sync::{Mutex, Once, OnceLock};
use std::time::{Duration, Instant};

/// Presse-papiers plus lourd que cela : on n'y touche pas.
const MAX_SAVED: usize = 64 << 20;
/// Plus gros morceau envoyé d'un coup ; au-delà, par étapes (INCR).
const CHUNK: usize = 200 << 10;

pub enum Fail {
    Moved,
    Unsafe,
    Refused,
    Lost,
    Busy,
    NotText,
    TooLong,
    Hidden,
    Missing,
}

impl Fail {
    pub fn text(&self) -> &'static str {
        match self {
            Fail::Moved => "Tu as changé de fenêtre",
            Fail::Unsafe => "Je ne colle pas dans cette fenêtre",
            Fail::Refused => "Aucun champ où écrire",
            Fail::Lost => "La sélection a disparu",
            Fail::Busy => "Presse-papiers occupé",
            Fail::NotText => "La sélection n'est pas du texte",
            Fail::TooLong => "Sélection trop longue (8 000 caractères au plus)",
            Fail::Hidden => "Texte protégé par son appli",
            Fail::Missing => "Il manque libXtst ou libXfixes",
        }
    }
}

// ------------------------------------------------------------------ X11

type Atom = c_ulong;
type Window = c_ulong;

const PROPERTY_NOTIFY: c_int = 28;
const SELECTION_CLEAR: c_int = 29;
const SELECTION_REQUEST: c_int = 30;
const SELECTION_NOTIFY: c_int = 31;
const PROPERTY_CHANGE_MASK: c_long = 1 << 22;
const XA_ATOM: Atom = 4;
const XA_STRING: Atom = 31;
const BUTTONS: c_uint = 0x1f00;

/// Évènement X, assez grand pour tous.
#[repr(C)]
#[derive(Clone, Copy)]
struct Event([c_long; 24]);

#[repr(C)]
#[derive(Clone, Copy)]
struct Head {
    kind: c_int,
    serial: c_ulong,
    send_event: c_int,
    display: *mut XDisplay,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct Request {
    head: Head,
    owner: Window,
    requestor: Window,
    selection: Atom,
    target: Atom,
    property: Atom,
    time: c_ulong,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct Notify {
    head: Head,
    requestor: Window,
    selection: Atom,
    target: Atom,
    property: Atom,
    time: c_ulong,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct Property {
    head: Head,
    window: Window,
    atom: Atom,
    time: c_ulong,
    state: c_int,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct Clear {
    head: Head,
    window: Window,
    selection: Atom,
    time: c_ulong,
}
#[repr(C)]
struct XError {
    kind: c_int,
    display: *mut XDisplay,
}
type Handler = Option<extern "C" fn(*mut XDisplay, *mut XError) -> c_int>;

extern "C" {
    fn XCreateSimpleWindow(d: *mut XDisplay, parent: Window, x: c_int, y: c_int, w: c_uint, h: c_uint, border: c_uint, bc: c_ulong, bg: c_ulong) -> Window;
    fn XInternAtom(d: *mut XDisplay, name: *const c_char, only: c_int) -> Atom;
    fn XGetAtomName(d: *mut XDisplay, a: Atom) -> *mut c_char;
    fn XFree(p: *mut c_void) -> c_int;
    fn XFlush(d: *mut XDisplay) -> c_int;
    fn XPending(d: *mut XDisplay) -> c_int;
    fn XNextEvent(d: *mut XDisplay, e: *mut Event) -> c_int;
    fn XSendEvent(d: *mut XDisplay, w: Window, propagate: c_int, mask: c_long, e: *mut Event) -> c_int;
    fn XSelectInput(d: *mut XDisplay, w: Window, mask: c_long) -> c_int;
    fn XSetSelectionOwner(d: *mut XDisplay, s: Atom, w: Window, t: c_ulong) -> c_int;
    fn XGetSelectionOwner(d: *mut XDisplay, s: Atom) -> Window;
    fn XConvertSelection(d: *mut XDisplay, s: Atom, target: Atom, prop: Atom, w: Window, t: c_ulong) -> c_int;
    fn XChangeProperty(d: *mut XDisplay, w: Window, p: Atom, kind: Atom, format: c_int, mode: c_int, data: *const u8, n: c_int) -> c_int;
    fn XDeleteProperty(d: *mut XDisplay, w: Window, p: Atom) -> c_int;
    fn XGetWindowProperty(
        d: *mut XDisplay, w: Window, p: Atom, offset: c_long, length: c_long, delete: c_int, want: Atom,
        kind: *mut Atom, format: *mut c_int, n: *mut c_ulong, after: *mut c_ulong, data: *mut *mut u8,
    ) -> c_int;
    fn XGetInputFocus(d: *mut XDisplay, w: *mut Window, revert: *mut c_int) -> c_int;
    fn XQueryTree(d: *mut XDisplay, w: Window, root: *mut Window, parent: *mut Window, children: *mut *mut Window, n: *mut c_uint) -> c_int;
    fn XQueryKeymap(d: *mut XDisplay, keys: *mut u8) -> c_int;
    fn XQueryPointer(
        d: *mut XDisplay, w: Window, root: *mut Window, child: *mut Window, rx: *mut c_int, ry: *mut c_int, x: *mut c_int, y: *mut c_int, mask: *mut c_uint,
    ) -> c_int;
    fn XDisplayKeycodes(d: *mut XDisplay, min: *mut c_int, max: *mut c_int) -> c_int;
    fn XGetKeyboardMapping(d: *mut XDisplay, first: u8, n: c_int, per: *mut c_int) -> *mut c_ulong;
    fn XSetErrorHandler(h: Handler) -> Handler;
    fn dlopen(name: *const c_char, flags: c_int) -> *mut c_void;
    fn dlsym(lib: *mut c_void, name: *const c_char) -> *mut c_void;
}

type FakeKey = extern "C" fn(*mut XDisplay, c_uint, c_int, c_ulong) -> c_int;
type FixesQuery = extern "C" fn(*mut XDisplay, *mut c_int, *mut c_int) -> c_int;
type FixesSelect = extern "C" fn(*mut XDisplay, Window, Atom, c_ulong);

/// Deux petites bibliothèques que GTK 3 installe déjà : chargées au besoin, pas de dépendance de plus à compiler.
struct Extra {
    fake_key: FakeKey,
    fixes_query: FixesQuery,
    fixes_select: FixesSelect,
}

fn extra() -> Option<&'static Extra> {
    static E: OnceLock<Option<Extra>> = OnceLock::new();
    E.get_or_init(|| unsafe {
        let find = |lib: &str, name: &str| {
            let h = dlopen(cstr(lib).as_ptr(), 2); // RTLD_NOW
            let p = if h.is_null() { h } else { dlsym(h, cstr(name).as_ptr()) };
            (!p.is_null()).then_some(p)
        };
        Some(Extra {
            fake_key: std::mem::transmute::<*mut c_void, FakeKey>(find("libXtst.so.6", "XTestFakeKeyEvent")?),
            fixes_query: std::mem::transmute::<*mut c_void, FixesQuery>(find("libXfixes.so.3", "XFixesQueryExtension")?),
            fixes_select: std::mem::transmute::<*mut c_void, FixesSelect>(find("libXfixes.so.3", "XFixesSelectSelectionInput")?),
        })
    })
    .as_ref()
}

/// Nos connexions : une erreur y est sans gravité (l'autre fenêtre s'est fermée), alors que Xlib quitterait le dock.
static OURS: Mutex<Vec<usize>> = Mutex::new(Vec::new());
static BEFORE: OnceLock<Handler> = OnceLock::new();

extern "C" fn on_error(d: *mut XDisplay, e: *mut XError) -> c_int {
    if OURS.lock().is_ok_and(|o| o.contains(&(d as usize))) {
        return 0;
    }
    BEFORE.get().copied().flatten().map_or(0, |f| f(d, e))
}

fn open() -> Option<*mut XDisplay> {
    static ONCE: Once = Once::new();
    unsafe {
        ONCE.call_once(|| {
            let old = XSetErrorHandler(Some(on_error));
            let _ = BEFORE.set(old);
        });
        let d = XOpenDisplay(null());
        if d.is_null() {
            return None;
        }
        OURS.lock().ok()?.push(d as usize);
        Some(d)
    }
}

unsafe fn shut(d: *mut XDisplay) {
    XCloseDisplay(d);
    if let Ok(mut o) = OURS.lock() {
        o.retain(|x| *x != d as usize);
    }
}

unsafe fn atom(d: *mut XDisplay, name: &str) -> Atom {
    XInternAtom(d, cstr(name).as_ptr(), 0)
}

/// Une valeur : son type, sa taille d'élément (8, 16, 32) et ses octets, tels que Xlib les range (32 bits → `long`).
#[derive(Clone)]
struct Data {
    kind: Atom,
    format: c_int,
    bytes: Vec<u8>,
}

fn unit(format: c_int) -> usize {
    match format {
        32 => size_of::<c_long>(),
        16 => 2,
        _ => 1,
    }
}

impl Data {
    fn text(kind: Atom, s: &str) -> Data {
        Data { kind, format: 8, bytes: s.as_bytes().to_vec() }
    }
    fn longs(kind: Atom, v: &[c_ulong]) -> Data {
        Data { kind, format: 32, bytes: v.iter().flat_map(|x| x.to_ne_bytes()).collect() }
    }
    fn as_longs(&self) -> Vec<c_ulong> {
        let n = size_of::<c_ulong>();
        if self.format != 32 { Vec::new() } else { self.bytes.chunks_exact(n).map(|c| c_ulong::from_ne_bytes(c.try_into().unwrap())).collect() }
    }
}

unsafe fn put(d: *mut XDisplay, w: Window, p: Atom, v: &Data) {
    XChangeProperty(d, w, p, v.kind, v.format, 0, v.bytes.as_ptr(), (v.bytes.len() / unit(v.format)) as c_int);
}

unsafe fn get(d: *mut XDisplay, w: Window, p: Atom, delete: bool) -> Option<Data> {
    let (mut kind, mut format, mut n, mut after, mut data) = (0, 0, 0, 0, null_mut());
    let ok = XGetWindowProperty(d, w, p, 0, (MAX_SAVED / 4) as c_long, delete as c_int, 0, &mut kind, &mut format, &mut n, &mut after, &mut data);
    if ok != 0 || data.is_null() {
        return None;
    }
    let v = (kind != 0 && after == 0).then(|| Data { kind, format, bytes: std::slice::from_raw_parts(data, n as usize * unit(format)).to_vec() });
    XFree(data as _);
    v
}

// ------------------------------------------------------------------ clavier

const SHIFT_CTRL_ALT_SUPER: [c_ulong; 11] =
    [0xffe1, 0xffe2, 0xffe3, 0xffe4, 0xffe7, 0xffe8, 0xffe9, 0xffea, 0xffeb, 0xffec, 0xfe03];

/// Touches physiques qui portent un symbole. Plusieurs peuvent le porter : Alt Gr a aussi un code qui n'existe sur
/// aucun clavier, que Xlib donnerait en premier.
struct Board {
    d: *mut XDisplay,
    syms: Vec<(u8, c_ulong)>,
    read: Instant,
}

impl Board {
    fn open() -> Option<Board> {
        let d = open()?;
        Some(Board { d, syms: unsafe { symbols(d) }, read: Instant::now() })
    }

    fn codes(&self, syms: &[c_ulong]) -> Vec<u8> {
        self.syms.iter().filter(|s| syms.contains(&s.1)).map(|s| s.0).collect()
    }

    fn held(&self) -> [u8; 32] {
        let mut map = [0; 32];
        unsafe { XQueryKeymap(self.d, map.as_mut_ptr()) };
        map
    }

    fn buttons(&self) -> bool {
        let (mut a, mut b, mut x, mut y, mut p, mut q, mut mask) = (0, 0, 0, 0, 0, 0, 0);
        unsafe { XQueryPointer(self.d, XDefaultRootWindow(self.d), &mut a, &mut b, &mut x, &mut y, &mut p, &mut q, &mut mask) };
        mask & BUTTONS != 0
    }
}

unsafe fn symbols(d: *mut XDisplay) -> Vec<(u8, c_ulong)> {
    let (mut min, mut max, mut per) = (0, 0, 0);
    XDisplayKeycodes(d, &mut min, &mut max);
    let n = max - min + 1;
    let p = XGetKeyboardMapping(d, min as u8, n, &mut per);
    if p.is_null() || per <= 0 {
        return Vec::new();
    }
    let all = std::slice::from_raw_parts(p, (n * per) as usize);
    // Seulement le premier symbole de la touche : « Maj + Alt » donne aussi Meta, par exemple.
    let v = all.chunks(per as usize).enumerate().filter(|(_, s)| s[0] != 0).map(|(i, s)| ((min as usize + i) as u8, s[0])).collect();
    XFree(p as _);
    v
}

fn pressed(map: &[u8; 32]) -> impl Iterator<Item = u8> + '_ {
    (8..=255u8).filter(|c| map[(c / 8) as usize] & (1 << (c % 8)) != 0)
}

fn read_keys(map: &[u8; 32], own: &[u8], buttons: impl FnOnce() -> bool) -> Keys {
    let talk = pressed(map).any(|c| own.contains(&c));
    Keys { talk, other: talk && (pressed(map).any(|c| !own.contains(&c)) || buttons()) }
}

thread_local! {
    static BOARD: RefCell<Option<Board>> = const { RefCell::new(None) };
}

fn with_board<T>(f: impl FnOnce(&Board) -> T) -> Option<T> {
    BOARD.with_borrow_mut(|b| {
        if b.is_none() {
            *b = Board::open();
        }
        let b = b.as_mut()?;
        // La disposition du clavier peut changer en cours de route.
        if b.read.elapsed() > Duration::from_secs(10) {
            (b.syms, b.read) = (unsafe { symbols(b.d) }, Instant::now());
        }
        Some(f(b))
    })
}

pub fn keys(key: &str) -> Keys {
    let syms: &[c_ulong] = match key {
        "altgr" => &[0xfe03, 0xffea], // ISO_Level3_Shift, ou Alt droit sur un clavier sans Alt Gr
        "lctrl" => &[0xffe3],
        _ => &[0xffe4],
    };
    with_board(|b| read_keys(&b.held(), &b.codes(syms), || b.buttons())).unwrap_or(Keys { talk: false, other: false })
}

/// Une touche du clavier sert en ce moment (relevé toutes les 30 ms).
pub fn typed() -> bool {
    with_board(|b| {
        let skip = b.codes(&SHIFT_CTRL_ALT_SUPER);
        let map = b.held();
        let any = pressed(&map).any(|c| !skip.contains(&c));
        any
    })
    .unwrap_or(false)
}

// ------------------------------------------------------------------ où écrire

/// La fenêtre et le champ actifs au moment où la touche a été tenue.
#[derive(Clone, Copy)]
pub struct Target {
    win: Window,
    focus: Window,
    /// pas un terminal : un retour à la ligne y lance une commande
    safe: bool,
}

unsafe fn front(d: *mut XDisplay) -> (Window, Window) {
    let (mut focus, mut revert) = (0, 0);
    XGetInputFocus(d, &mut focus, &mut revert);
    let active = get(d, XDefaultRootWindow(d), atom(d, "_NET_ACTIVE_WINDOW"), false).and_then(|v| v.as_longs().first().copied());
    // Gestionnaire de fenêtres minimal : la fenêtre qui a le clavier.
    (active.filter(|w| *w != 0).unwrap_or(focus), focus)
}

/// `WM_CLASS` (en minuscules) de la fenêtre, ou de celle qui la contient.
unsafe fn class_of(d: *mut XDisplay, mut w: Window) -> String {
    for _ in 0..8 {
        if let Some(c) = get(d, w, atom(d, "WM_CLASS"), false).filter(|c| c.format == 8) {
            return String::from_utf8_lossy(&c.bytes).to_lowercase();
        }
        let (mut root, mut parent, mut kids, mut n) = (0, 0, null_mut(), 0);
        if XQueryTree(d, w, &mut root, &mut parent, &mut kids, &mut n) == 0 {
            break;
        }
        if !kids.is_null() {
            XFree(kids as _);
        }
        if parent == 0 || parent == root {
            break;
        }
        w = parent;
    }
    String::new()
}

fn terminal(class: &str) -> bool {
    let names = ["term", "konsole", "kitty", "alacritty", "rxvt", "ptyxis", "ghostty", "tilix", "guake", "yakuake", "tilda", "org.gnome.console", "kgx"];
    let whole = ["st", "foot", "st-256color", "sakura", "contour", "hyper", "tabby", "warp", "wave"];
    names.iter().any(|n| class.contains(n)) || class.split('\0').any(|c| whole.contains(&c))
}

pub fn target() -> Option<Target> {
    with_board(|b| unsafe {
        let d = b.d;
        let (win, focus) = front(d);
        // 0 et 1 : personne, ou la racine (bureau ; sous Wayland, une appli que X11 ne voit pas).
        if win <= 1 || focus <= 1 || win == XDefaultRootWindow(d) {
            return None;
        }
        let kind = get(d, win, atom(d, "_NET_WM_WINDOW_TYPE"), false).map(|k| k.as_longs()).unwrap_or_default();
        if kind.contains(&atom(d, "_NET_WM_WINDOW_TYPE_DESKTOP")) || kind.contains(&atom(d, "_NET_WM_WINDOW_TYPE_DOCK")) {
            return None;
        }
        let class = class_of(d, win);
        if class.split('\0').any(|c| c == "aeria") {
            return None;
        }
        Some(Target { win, focus, safe: !terminal(&class) })
    })?
}

/// Ces deux fenêtres viennent de la même appli (même connexion au serveur X).
fn same_app(a: Window, b: Window) -> bool {
    a >> 21 == b >> 21
}

// ------------------------------------------------------------------ presse-papiers

/// Ce que l'on donne quand on possède le presse-papiers : (format demandé, valeur).
type Offer = Vec<(Atom, Data)>;

/// Gros contenu envoyé par étapes à une autre appli.
struct Transfer {
    to: Window,
    prop: Atom,
    data: Data,
    at: usize,
}

struct Link {
    d: *mut XDisplay,
    win: Window,
    sel: Atom,
    prop: Atom,
    targets: Atom,
    stamp: Atom,
    incr: Atom,
    utf8: Atom,
    secret: Atom,
    fixes: c_int,
    /// donné aux autres applis, depuis cette heure du serveur
    offer: Option<(Offer, c_ulong)>,
    sending: Vec<Transfer>,
    /// fenêtres qui ont demandé le contenu
    asked: Vec<Window>,
    /// copies faites par d'autres
    changes: u32,
    answer: Option<(Atom, Atom)>,
    arrived: bool,
    time: Option<c_ulong>,
}

// Utilisé par un seul fil à la fois : passé au fil gardien, jamais partagé.
unsafe impl Send for Link {}

impl Drop for Link {
    fn drop(&mut self) {
        unsafe { shut(self.d) };
    }
}

impl Link {
    fn new(selection: &str) -> Result<Link, Fail> {
        let x = extra().ok_or(Fail::Missing)?;
        let d = open().ok_or(Fail::Busy)?;
        unsafe {
            let win = XCreateSimpleWindow(d, XDefaultRootWindow(d), -10, -10, 1, 1, 0, 0, 0);
            XSelectInput(d, win, PROPERTY_CHANGE_MASK);
            let (mut fixes, mut err) = (0, 0);
            let sel = atom(d, selection);
            let mut l = Link {
                d,
                win,
                sel,
                prop: atom(d, "AERIA_DATA"),
                targets: atom(d, "TARGETS"),
                stamp: atom(d, "TIMESTAMP"),
                incr: atom(d, "INCR"),
                utf8: atom(d, "UTF8_STRING"),
                secret: atom(d, "x-kde-passwordManagerHint"),
                fixes: 0,
                offer: None,
                sending: Vec::new(),
                asked: Vec::new(),
                changes: 0,
                answer: None,
                arrived: false,
                time: None,
            };
            if (x.fixes_query)(d, &mut fixes, &mut err) == 0 {
                return Err(Fail::Missing);
            }
            l.fixes = fixes;
            (x.fixes_select)(d, win, sel, 1); // changement de propriétaire
            XSync(d, 0);
            Ok(l)
        }
    }

    fn event(&mut self, e: &Event) {
        unsafe {
            let p = e as *const Event;
            match (*(p as *const Head)).kind {
                SELECTION_REQUEST => self.serve(&*(p as *const Request)),
                SELECTION_CLEAR if (*(p as *const Clear)).selection == self.sel => self.offer = None,
                SELECTION_NOTIFY => {
                    let n = &*(p as *const Notify);
                    self.answer = Some((n.target, n.property));
                }
                PROPERTY_NOTIFY => {
                    let n = *(p as *const Property);
                    self.time = Some(n.time);
                    if n.window == self.win {
                        self.arrived |= n.atom == self.prop && n.state == 0;
                    } else if n.state == 1 {
                        self.send_more(n.window, n.atom);
                    }
                }
                k if k == self.fixes => {
                    // Même début que `Clear`, puis le sous-type et le nouveau propriétaire.
                    let owner = *((p as *const u8).add(size_of::<Head>() + 16) as *const Window);
                    self.changes += (owner != self.win) as u32;
                }
                _ => {}
            }
        }
    }

    fn step(&mut self) {
        unsafe {
            while XPending(self.d) > 0 {
                let mut e = Event([0; 24]);
                XNextEvent(self.d, &mut e);
                self.event(&e);
            }
        }
    }

    /// Laisse passer `ms`, ou moins si `done`, en répondant à qui demande le contenu.
    fn pump(&mut self, ms: u64, done: impl Fn(&Link) -> bool) -> bool {
        let end = Instant::now() + Duration::from_millis(ms);
        loop {
            self.step();
            if done(self) {
                return true;
            }
            if Instant::now() >= end {
                return false;
            }
            std::thread::sleep(Duration::from_millis(4));
        }
    }

    // -------------------------------------------------- donner

    fn serve(&mut self, r: &Request) {
        let prop = if r.property == 0 { r.target } else { r.property };
        let reply = match &self.offer {
            Some((_, since)) if r.target == self.stamp => Some(Data::longs(19, &[*since])), // XA_INTEGER
            Some((o, _)) if r.target == self.targets => {
                let all: Vec<Atom> = [self.targets, self.stamp].into_iter().chain(o.iter().map(|f| f.0)).collect();
                Some(Data::longs(XA_ATOM, &all))
            }
            Some((o, _)) => o.iter().find(|f| f.0 == r.target).map(|f| f.1.clone()),
            None => None,
        }
        .filter(|_| r.selection == self.sel);
        let given = reply.is_some();
        unsafe {
            if let Some(v) = reply {
                if r.target != self.targets && r.target != self.stamp && r.target != self.secret {
                    self.asked.push(r.requestor);
                }
                if v.bytes.len() > CHUNK {
                    XSelectInput(self.d, r.requestor, PROPERTY_CHANGE_MASK);
                    put(self.d, r.requestor, prop, &Data::longs(self.incr, &[v.bytes.len() as c_ulong]));
                    self.sending.retain(|t| t.to != r.requestor || t.prop != prop);
                    self.sending.push(Transfer { to: r.requestor, prop, data: v, at: 0 });
                } else {
                    put(self.d, r.requestor, prop, &v);
                }
            }
            let mut e = Event([0; 24]);
            *(&mut e as *mut Event as *mut Notify) = Notify {
                head: Head { kind: SELECTION_NOTIFY, serial: 0, send_event: 1, display: self.d },
                requestor: r.requestor,
                selection: r.selection,
                target: r.target,
                property: if given { prop } else { 0 },
                time: r.time,
            };
            XSendEvent(self.d, r.requestor, 0, 0, &mut e);
            XFlush(self.d);
        }
    }

    /// L'autre appli a lu un morceau : le suivant, puis un vide pour finir.
    fn send_more(&mut self, to: Window, prop: Atom) {
        let Some(i) = self.sending.iter().position(|t| t.to == to && t.prop == prop) else { return };
        let t = &mut self.sending[i];
        let end = (t.at + CHUNK).min(t.data.bytes.len());
        let part = Data { bytes: t.data.bytes[t.at..end].to_vec(), ..t.data };
        t.at = end;
        unsafe {
            put(self.d, to, prop, &part);
            XFlush(self.d);
        }
        if part.bytes.is_empty() {
            self.sending.remove(i);
        }
    }

    /// Heure du serveur X, que demande la prise du presse-papiers.
    fn now(&mut self) -> c_ulong {
        self.time = None;
        unsafe {
            let p = atom(self.d, "AERIA_TIME");
            put(self.d, self.win, p, &Data::text(XA_STRING, "x"));
        }
        self.pump(500, |l| l.time.is_some());
        self.time.unwrap_or(0)
    }

    fn give(&mut self, o: Offer) -> Result<(), Fail> {
        let t = self.now();
        self.asked.clear();
        self.offer = Some((o, t));
        unsafe {
            XSetSelectionOwner(self.d, self.sel, self.win, t);
            XSync(self.d, 0);
            if XGetSelectionOwner(self.d, self.sel) != self.win {
                self.offer = None;
                return Err(Fail::Busy);
            }
        }
        Ok(())
    }

    /// Remet l'ancien contenu.
    fn restore(&mut self, old: Offer) {
        if old.is_empty() {
            let t = self.now();
            self.offer = None;
            unsafe {
                XSetSelectionOwner(self.d, self.sel, 0, t);
                XSync(self.d, 0);
            }
        } else if self.give(old).is_err() {
            eprintln!("Presse-papiers : ancien contenu pas remis");
        }
    }

    /// Sert le contenu jusqu'à la prochaine copie ailleurs.
    fn keep(mut self) {
        while self.offer.is_some() {
            let mut e = Event([0; 24]);
            unsafe { XNextEvent(self.d, &mut e) };
            self.event(&e);
        }
        self.pump(5000, |l| l.sending.is_empty()); // un gros contenu en route
    }

    // -------------------------------------------------- lire

    fn read(&mut self, target: Atom, ms: u64) -> Option<Data> {
        (self.answer, self.arrived) = (None, false);
        unsafe {
            XDeleteProperty(self.d, self.win, self.prop);
            XConvertSelection(self.d, self.sel, target, self.prop, self.win, 0);
            XFlush(self.d);
        }
        if !self.pump(ms, |l| l.answer.is_some_and(|a| a.0 == target)) || self.answer?.1 == 0 {
            return None;
        }
        self.arrived = false;
        let first = unsafe { get(self.d, self.win, self.prop, true) }?;
        if first.kind != self.incr {
            return Some(first);
        }
        let mut all: Option<Data> = None;
        loop {
            unsafe { XFlush(self.d) };
            if !self.pump(ms, |l| l.arrived) {
                return None;
            }
            self.arrived = false;
            // Un avis en retard : la valeur a déjà été lue, attendre la suivante.
            let Some(part) = (unsafe { get(self.d, self.win, self.prop, true) }) else { continue };
            if part.bytes.is_empty() {
                return all.or(Some(part));
            }
            match &mut all {
                Some(a) => a.bytes.extend(part.bytes),
                None => all = Some(part),
            }
            if all.as_ref().is_some_and(|a| a.bytes.len() > MAX_SAVED) {
                return None;
            }
        }
    }

    fn formats(&mut self) -> Option<Vec<Atom>> {
        self.read(self.targets, 600).map(|t| t.as_longs())
    }

    fn name(&self, a: Atom) -> String {
        unsafe {
            let p = XGetAtomName(self.d, a);
            let s = text(p);
            if !p.is_null() {
                XFree(p as _);
            }
            s
        }
    }

    /// Copie de tout ce que contient le presse-papiers.
    fn save(&mut self) -> Result<Offer, Fail> {
        if unsafe { XGetSelectionOwner(self.d, self.sel) } == 0 {
            return Ok(Vec::new());
        }
        let end = Instant::now() + Duration::from_secs(3);
        let all: Vec<(Atom, String)> = self.formats().ok_or(Fail::Busy)?.into_iter().map(|a| (a, self.name(a))).collect();
        let png = all.iter().any(|f| f.1 == "image/png");
        let (mut out, mut total) = (Vec::new(), 0);
        let mut wanted = 0;
        for (a, name) in all {
            // Demandes de service et images du serveur X : pas des données. Une image offerte dans dix formats est
            // convertie à chaque demande : le PNG suffit.
            let skip = ["TARGETS", "MULTIPLE", "TIMESTAMP", "SAVE_TARGETS", "DELETE", "INSERT_PROPERTY", "INSERT_SELECTION", "PIXMAP", "BITMAP", "DRAWABLE"];
            if skip.contains(&name.as_str()) || (png && name != "image/png" && (name.starts_with("image/") || name == "application/x-qt-image")) {
                continue;
            }
            wanted += 1;
            if Instant::now() > end {
                return Err(Fail::Busy);
            }
            if let Some(v) = self.read(a, 1500) {
                total += v.bytes.len();
                if total > MAX_SAVED {
                    return Err(Fail::Busy);
                }
                out.push((a, v));
            }
        }
        // Quelque chose qu'on ne saurait pas remettre : ne pas le perdre.
        if wanted > 0 && out.is_empty() { Err(Fail::Busy) } else { Ok(out) }
    }

    /// Texte copié par l'autre appli.
    fn copied(&mut self) -> Result<Option<String>, Fail> {
        let all = self.formats().ok_or(Fail::Busy)?;
        if all.contains(&self.secret) {
            return Err(Fail::Hidden);
        }
        // Sans sélection, VS Code copie la ligne entière, et le dit dans ses données à lui.
        let custom = unsafe { atom(self.d, "chromium/x-web-custom-data") };
        if all.contains(&custom) {
            let mark: Vec<u8> = "\"isFromEmptySelection\":true".encode_utf16().flat_map(|c| c.to_le_bytes()).collect();
            if self.read(custom, 600).is_some_and(|v| v.bytes.windows(mark.len()).any(|w| w == mark)) {
                return Ok(None);
            }
        }
        let mime = unsafe { atom(self.d, "text/plain;charset=utf-8") };
        let Some(&kind) = [self.utf8, mime, XA_STRING].iter().find(|a| all.contains(a)) else { return Err(Fail::NotText) };
        let v = self.read(kind, 1500).ok_or(Fail::Busy)?;
        if v.bytes.len() > (MAX_CHARS + 1) * 4 {
            return Err(Fail::TooLong);
        }
        // STRING est en Latin-1.
        let t = if kind == XA_STRING { v.bytes.iter().map(|b| *b as char).collect() } else { String::from_utf8_lossy(&v.bytes).into_owned() };
        let t = t.trim_end_matches('\0').replace("\r\n", "\n");
        match t.chars().count() {
            0 => Ok(None),
            n if n > MAX_CHARS => Err(Fail::TooLong),
            _ => Ok(Some(t)),
        }
    }

    fn text_offer(&self, s: &str) -> Offer {
        let kinds = ["UTF8_STRING", "text/plain;charset=utf-8", "text/plain", "TEXT"];
        let mut o: Offer = kinds.iter().map(|k| unsafe { atom(self.d, k) }).map(|a| (a, Data::text(if a == self.utf8 { a } else { self.utf8 }, s))).collect();
        // Klipper et les autres historiques ne gardent pas ce texte de passage.
        o.push((self.secret, Data::text(XA_STRING, "secret")));
        o
    }

    // -------------------------------------------------- touches

    fn check(&self, t: &Target) -> Result<(), Fail> {
        if unsafe { front(self.d) } == (t.win, t.focus) { Ok(()) } else { Err(Fail::Moved) }
    }

    /// Attend que Ctrl, Maj, Alt et Super soient relâchées : elles changeraient le raccourci envoyé.
    fn settle(&mut self) -> Result<(), Fail> {
        let mods: Vec<u8> = unsafe { symbols(self.d) }.into_iter().filter(|s| SHIFT_CTRL_ALT_SUPER.contains(&s.1)).map(|s| s.0).collect();
        let end = Instant::now() + Duration::from_millis(1500);
        loop {
            let mut map = [0; 32];
            unsafe { XQueryKeymap(self.d, map.as_mut_ptr()) };
            if !pressed(&map).any(|c| mods.contains(&c)) {
                return Ok(());
            }
            if Instant::now() > end {
                return Err(Fail::Busy);
            }
            self.pump(10, |_| false);
        }
    }

    fn ctrl(&self, sym: c_ulong) -> Result<(), Fail> {
        let x = extra().ok_or(Fail::Missing)?;
        unsafe {
            let (c, k) = (XKeysymToKeycode(self.d, 0xffe3) as c_uint, XKeysymToKeycode(self.d, sym) as c_uint);
            if c == 0 || k == 0 {
                return Err(Fail::Busy);
            }
            for (code, down) in [(c, 1), (k, 1), (k, 0), (c, 0)] {
                (x.fake_key)(self.d, code, down, 0);
            }
            XFlush(self.d);
        }
        Ok(())
    }
}

/// Une main posée sur l'autre appli. En partant, elle laisse un fil servir l'ancien presse-papiers.
pub struct Hands(RefCell<Option<Link>>);

impl Drop for Hands {
    fn drop(&mut self) {
        if let Some(l) = self.0.take().filter(|l| l.offer.is_some()) {
            std::thread::spawn(move || l.keep());
        }
    }
}

impl Hands {
    pub fn new() -> Result<Hands, Fail> {
        Ok(Hands(RefCell::new(Some(Link::new("CLIPBOARD")?))))
    }

    fn with<T>(&self, f: impl FnOnce(&mut Link) -> Result<T, Fail>) -> Result<T, Fail> {
        self.0.borrow_mut().as_mut().map_or(Err(Fail::Busy), f)
    }

    /// Texte sélectionné dans l'autre appli, s'il y en a. Ctrl+Inser plutôt que Ctrl+C, qui arrêterait un programme
    /// dans un terminal intégré.
    pub fn selection(&self, t: &Target) -> Result<Option<String>, Fail> {
        self.with(|l| {
            if !t.safe || l.check(t).is_err() {
                return Ok(None); // on ne collera pas non plus : le texte sera seulement proposé
            }
            l.settle()?;
            let old = l.save()?;
            l.check(t)?;
            l.step();
            l.changes = 0;
            l.ctrl(0xff63)?; // Insert
            if !l.pump(500, |l| l.changes > 0) {
                return Ok(None);
            }
            l.pump(40, |_| false);
            let got = l.copied();
            l.restore(old);
            got
        })
    }

    pub fn paste(&self, t: &Target, text: &str) -> Result<(), Fail> {
        if !t.safe {
            return Err(Fail::Unsafe);
        }
        self.with(|l| {
            l.check(t)?;
            l.settle()?;
            let old = l.save()?;
            let offer = l.text_offer(&text.replace("\r\n", "\n"));
            l.give(offer)?;
            // L'appli visée demande le texte quand elle colle : on sait ainsi si elle l'a fait. Une autre qui le
            // demandait déjà surveille le presse-papiers, et ne prouve rien.
            let app = t.win;
            let ours = move |l: &Link| l.asked.iter().any(|w| same_app(*w, app));
            let early = l.pump(60, |l| !l.asked.is_empty());
            let r = l.check(t).and_then(|()| {
                l.asked.clear();
                l.ctrl(0x76)?; // v
                l.pump(1500, move |l| ours(l) || (!early && !l.asked.is_empty()));
                l.pump(250, |_| false); // certaines applis le lisent deux fois
                if ours(l) || (!early && !l.asked.is_empty()) { Ok(()) } else { Err(Fail::Refused) }
            });
            // Sauf si l'utilisateur a copié autre chose entre-temps.
            if l.offer.is_some() {
                l.restore(old);
            }
            r
        })
    }

    pub fn undo(&self, t: &Target) -> Result<(), Fail> {
        self.with(|l| {
            l.check(t)?;
            l.settle()?;
            l.ctrl(0x7a) // z
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn touche_au_choix() {
        let map = |codes: &[u8]| {
            let mut m = [0u8; 32];
            codes.iter().for_each(|c| m[(c / 8) as usize] |= 1 << (c % 8));
            m
        };
        let read = |held: &[u8], own: &[u8], b: bool| {
            let k = read_keys(&map(held), own, || b);
            (k.talk, k.other)
        };
        assert_eq!(read(&[108], &[92, 108], false), (true, false)); // Alt Gr : deux codes, un seul existe
        assert_eq!(read(&[108, 19], &[92, 108], false), (true, true)); // « @ » se tape comme d'habitude
        assert_eq!(read(&[108], &[92, 108], true), (true, true)); // bouton de la souris
        assert_eq!(read(&[37], &[108], true), (false, false));
    }

    #[test]
    fn terminaux() {
        for c in ["gnome-terminal-server\0gnome-terminal\0", "konsole\0konsole\0", "xterm\0xterm\0", "st\0st\0", "kitty\0kitty\0"] {
            assert!(terminal(c), "{c}");
        }
        for c in ["gedit\0gedit\0", "code\0code\0", "firefox\0navigator\0", "steam\0steam\0"] {
            assert!(!terminal(c), "{c}");
        }
    }

    /// Un presse-papiers à part, sous un nom privé : celui de l'utilisateur n'est pas touché. Sans écran X, rien.
    #[test]
    fn presse_papiers_garde_et_remis() {
        let name = format!("AERIA_TEST_{}", std::process::id());
        let link = || Link::new(&name).ok();
        let (Some(mut app), Some(mut us)) = (link(), link()) else { return eprintln!("pas d'écran X : test sauté") };
        assert!(us.save().ok().unwrap().is_empty());

        // Une appli copie du texte, et une image trop grosse pour un seul envoi.
        let png = unsafe { atom(app.d, "image/png") };
        let big: Vec<u8> = (0..700_000u32).map(|i| (i * 7 + i / 251) as u8).collect();
        let offer = vec![(app.utf8, Data::text(app.utf8, "été ✓")), (png, Data { kind: png, format: 8, bytes: big.clone() })];
        assert!(app.give(offer).is_ok());
        let keeper = std::thread::spawn(move || app.keep());

        assert!(us.pump(1000, |l| l.changes == 1));
        let old = us.save().ok().unwrap();
        assert_eq!(old.len(), 2);
        assert!(old.iter().any(|f| f.0 == png && f.1.bytes == big));
        assert_eq!(us.copied().ok().unwrap().as_deref(), Some("été ✓"));

        // On prend sa place le temps d'un collage : l'autre fil s'arrête, puis l'ancien contenu revient.
        let text = us.text_offer("Bonjour");
        assert!(us.give(text).is_ok());
        keeper.join().unwrap();
        us.restore(old);
        let ours = std::thread::spawn(move || us.keep());
        let mut later = link().unwrap();
        let again = later.save().ok().unwrap();
        assert!(again.len() == 2 && again.iter().any(|f| f.1.bytes == big));
        assert_eq!(later.copied().ok().unwrap().as_deref(), Some("été ✓"));

        // Texte de passage : marqué pour les historiques.
        let text = later.text_offer("x");
        assert!(later.give(text).is_ok());
        ours.join().unwrap();
        let last = std::thread::spawn(move || later.keep());
        let mut end = link().unwrap();
        assert!(matches!(end.copied(), Err(Fail::Hidden)));
        assert!(end.give(Vec::new()).is_ok());
        last.join().unwrap();
        end.restore(Vec::new());
        assert!(end.save().ok().unwrap().is_empty());
    }
}
