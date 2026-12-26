//! Fenêtre Linux du dock : GTK 3 sur X11 (XWayland sous Wayland), visuel RVBA. Chaque image est dessinée dans une
//! surface Cairo en mémoire puis recopiée telle quelle ; ses pixels transparents laissent passer les clics (forme
//! d'entrée recalculée à chaque image complète). Même interface que `window.rs` (Windows) ; la logique est dans
//! `dock.rs`.
//!
//! Comme sous Windows, les fonctions appelées par GTK ne font que ranger des évènements dans la file du dock.

use crate::dock::Event;
use crate::feed::{Feed, News, Waker};
use crate::gfx::{Px, Surface};
use crate::linux::ffi::*;
use crate::ui::{Cursor, Key};
use std::cell::{Cell, RefCell};
use std::ffi::{c_char, c_int, c_uint};
use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// Une nouvelle est arrivée d'un autre fil.
static NEWS: AtomicBool = AtomicBool::new(false);
/// Une seconde instance demande d'ouvrir le panneau.
static SUMMON: AtomicBool = AtomicBool::new(false);

/// Range un évènement pour le dock (et note qu'il y en a un : `wait` peut rendre la main).
fn push(e: Event) {
    PUSHED.set(true);
    crate::dock::push(e);
}

/// Instance unique : un socket Unix dans `XDG_RUNTIME_DIR`. Faux si une autre instance tourne déjà (elle est alors
/// prévenue). Le fil d'écoute réveille la boucle comme une nouvelle.
pub fn single_instance(trial: bool) -> bool {
    use std::os::unix::net::{UnixListener, UnixStream};
    let dir = std::env::var_os("XDG_RUNTIME_DIR").map(std::path::PathBuf::from).unwrap_or_else(std::env::temp_dir);
    let path = dir.join(if trial { "aeria-native-trial.sock" } else { "aeria-native.sock" });
    if UnixStream::connect(&path).is_ok() {
        return false;
    }
    let _ = std::fs::remove_file(&path); // reste d'une instance arrêtée
    let Ok(l) = UnixListener::bind(&path) else { return true };
    std::thread::spawn(move || {
        for _ in l.incoming().flatten() {
            SUMMON.store(true, Ordering::Release);
            NEWS.store(true, Ordering::Release);
            unsafe { g_main_context_wakeup(g_main_context_default()) };
        }
    });
    true
}

thread_local! {
    /// image à afficher : surface Cairo (référencée), taille utile
    static SHOWN: Cell<(Obj, i32, i32)> = const { Cell::new((std::ptr::null_mut(), 0, 0)) };
    static LAST_PRESS: Cell<(u32, f64, f64)> = const { Cell::new((0, -99.0, -99.0)) };
    static SMOOTH: Cell<bool> = const { Cell::new(false) };
    static IM: Cell<Obj> = const { Cell::new(std::ptr::null_mut()) };
    static MENU: Cell<(u32, bool)> = const { Cell::new((0, false)) };
    static DROP_FEED: RefCell<Option<Feed>> = const { RefCell::new(None) };
    static DRAGGING: Cell<bool> = const { Cell::new(false) };
    static HOTKEY: Cell<u32> = const { Cell::new(0) };
    static TIMER_FIRED: Cell<bool> = const { Cell::new(false) };
    static PUSHED: Cell<bool> = const { Cell::new(false) };
    static PROBE: RefCell<Option<Probe>> = const { RefCell::new(None) };
    /// Clic ailleurs depuis que la fenêtre est active ; bouton enfoncé au dernier relevé.
    static AWAY: Cell<bool> = const { Cell::new(false) };
    static BUTTONS: Cell<bool> = const { Cell::new(true) };
    /// un clic n'active pas la fenêtre : l'appli où l'on écrit garde le clavier
    static ASIDE: Cell<bool> = const { Cell::new(false) };
}

/// Mesures d'images (`AERIA_FRAMES=1`) : une ligne par seconde d'activité sur la sortie d'erreur. Le calcul d'une
/// image est compté en temps CPU du fil, que les pauses de la machine (WSL…) ne faussent pas.
#[derive(Default)]
struct Probe {
    since: Option<std::time::Instant>,
    /// fin de la dernière attente (temps CPU du fil, ms)
    woke: f64,
    last: Option<std::time::Instant>,
    images: u32,
    cpu: f64,
    cpu_max: f64,
    region: f64,
    gaps: f64,
    gap_max: f64,
    draws: u32,
    wakes: u32,
    /// sorties de GLib sans rien pour le dock
    idle: u32,
}

fn probe(f: impl FnOnce(&mut Probe)) {
    PROBE.with_borrow_mut(|p| {
        if let Some(p) = p {
            f(p)
        }
    });
}

fn cpu_ms() -> f64 {
    #[repr(C)]
    struct Ts {
        s: i64,
        ns: i64,
    }
    extern "C" {
        fn clock_gettime(clock: c_int, ts: *mut Ts) -> c_int;
    }
    const CLOCK_THREAD_CPUTIME_ID: c_int = 3;
    let mut t = Ts { s: 0, ns: 0 };
    unsafe { clock_gettime(CLOCK_THREAD_CPUTIME_ID, &mut t) };
    t.s as f64 * 1000.0 + t.ns as f64 / 1e6
}

fn ms(d: std::time::Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

impl Probe {
    fn woke(&mut self) {
        self.woke = cpu_ms();
        self.wakes += 1;
        let now = std::time::Instant::now();
        let since = *self.since.get_or_insert(now);
        if ms(now - since) < 1000.0 {
            return;
        }
        if self.images > 0 {
            let n = self.images as f64;
            eprintln!(
                "[images] {} images : calcul {:.2} ms (max {:.1}), dont forme d'entrée {:.2} ms ; écart {:.1} ms (max {:.1}) ; \
                 {} affichages ; {} réveils, {} sorties de GLib pour rien",
                self.images,
                self.cpu / n,
                self.cpu_max,
                self.region / n,
                self.gaps / n,
                self.gap_max,
                self.draws,
                self.wakes,
                self.idle
            );
        }
        *self = Probe { since: Some(now), woke: self.woke, ..Probe::default() };
    }

    fn present(&mut self) {
        let (now, cpu) = (std::time::Instant::now(), cpu_ms() - self.woke);
        self.images += 1;
        self.cpu += cpu;
        self.cpu_max = self.cpu_max.max(cpu);
        if let Some(l) = self.last {
            self.gaps += ms(now - l);
            self.gap_max = self.gap_max.max(ms(now - l));
        }
        self.last = Some(now);
    }
}

const GDK_FILTER_CONTINUE: c_int = 0;
const GDK_FILTER_REMOVE: c_int = 2;

fn gb(b: bool) -> gboolean {
    b as gboolean
}

unsafe fn coords(e: Obj) -> (f64, f64) {
    let (mut x, mut y) = (0.0, 0.0);
    gdk_event_get_coords(e, &mut x, &mut y);
    (x, y)
}

unsafe fn state(e: Obj) -> c_uint {
    let mut s = 0;
    gdk_event_get_state(e, &mut s);
    s
}

extern "C" fn on_draw(_: Obj, cr: Obj, _: gpointer) -> gboolean {
    probe(|p| p.draws += 1);
    let (s, w, h) = SHOWN.get();
    unsafe {
        cairo_set_operator(cr, CAIRO_OPERATOR_SOURCE);
        if s.is_null() {
            cairo_set_source_rgba(cr, 0.0, 0.0, 0.0, 0.0);
            cairo_paint(cr);
        } else {
            cairo_rectangle(cr, 0.0, 0.0, w as f64, h as f64);
            cairo_clip(cr);
            cairo_set_source_surface(cr, s, 0.0, 0.0);
            cairo_paint(cr);
        }
    }
    1
}

extern "C" fn on_motion(_: Obj, e: Obj, _: gpointer) -> gboolean {
    let (x, y) = unsafe { coords(e) };
    push(Event::Move(x as f32, y as f32));
    1
}

extern "C" fn on_leave(_: Obj, _: Obj, _: gpointer) -> gboolean {
    push(Event::Leave);
    0
}

extern "C" fn on_press(_: Obj, e: Obj, _: gpointer) -> gboolean {
    AWAY.set(false);
    unsafe {
        // GTK envoie aussi des « double clic » à part : le double clic est reconnu ici, comme Windows le fait.
        if gdk_event_get_event_type(e) != GDK_BUTTON_PRESS {
            return 1;
        }
        let mut b = 0;
        gdk_event_get_button(e, &mut b);
        let (x, y) = coords(e);
        match b {
            1 => {
                let now = gtk_get_current_event_time();
                let (t, px, py) = LAST_PRESS.get();
                let double = now.wrapping_sub(t) < 500 && (x - px).abs() < 5.0 && (y - py).abs() < 5.0;
                LAST_PRESS.set(if double { (0, -99.0, -99.0) } else { (now, x, y) });
                push(Event::Move(x as f32, y as f32));
                push(Event::Down(double));
            }
            3 => push(Event::RightDown),
            _ => {}
        }
    }
    1
}

extern "C" fn on_release(_: Obj, e: Obj, _: gpointer) -> gboolean {
    unsafe {
        let mut b = 0;
        gdk_event_get_button(e, &mut b);
        if b == 1 {
            let (x, y) = coords(e);
            push(Event::Move(x as f32, y as f32));
            push(Event::Up);
        }
    }
    1
}

extern "C" fn on_scroll(_: Obj, e: Obj, _: gpointer) -> gboolean {
    unsafe {
        let mut dir = 0;
        gdk_event_get_scroll_direction(e, &mut dir);
        let (mut dx, mut dy) = (0.0, 0.0);
        if gdk_event_get_scroll_deltas(e, &mut dx, &mut dy) != 0 {
            SMOOTH.set(true);
            if dy != 0.0 {
                push(Event::Wheel(-dy as f32));
            }
        } else if !(SMOOTH.get() && gdk_event_get_pointer_emulated(e) != 0) {
            match dir {
                GDK_SCROLL_UP => push(Event::Wheel(1.0)),
                GDK_SCROLL_DOWN => push(Event::Wheel(-1.0)),
                _ => {}
            }
        }
    }
    1
}

/// Touche d'édition ou raccourci ; `None` : un caractère, laissé à la méthode de saisie.
fn key_of(keyval: c_uint, ctrl: bool, shift: bool) -> Option<Key> {
    let k = unsafe { gdk_keyval_to_lower(keyval) };
    Some(match (k, ctrl) {
        (0xff51, true) => Key::WordLeft,
        (0xff53, true) => Key::WordRight,
        (0xff50, true) => Key::Top,
        (0xff57, true) => Key::Bottom,
        (0xff08, true) => Key::WordBack,
        (0xffff, true) => Key::WordDelete,
        (0x62, true) => Key::Style(crate::gfx::BOLD),
        (0x69, true) => Key::Style(crate::gfx::ITALIC),
        (0x75, true) => Key::Style(crate::gfx::UNDER),
        (0x79, true) => Key::Redo,
        (0x7a, true) => {
            if shift {
                Key::Redo
            } else {
                Key::Undo
            }
        }
        (0xff51, _) => Key::Left,
        (0xff53, _) => Key::Right,
        (0xff52, _) => Key::Up,
        (0xff54, _) => Key::Down,
        (0xff09 | 0xfe20, _) => Key::Tab,
        (0xff50, _) => Key::Home,
        (0xff57, _) => Key::End,
        (0xff08, _) => Key::Back,
        (0xffff, _) => Key::Delete,
        (0xff0d | 0xff8d, _) => Key::Enter,
        (0xff1b, _) => Key::Escape,
        (0x61, true) => Key::All,
        (0x63, true) => Key::Copy,
        (0x78, true) => Key::Cut,
        (0x76, true) => Key::Paste,
        (n @ 0x31..=0x37, true) => Key::Digit(n as usize - 0x30),
        (n @ 0xffb1..=0xffb7, true) => Key::Digit(n as usize - 0xffb0),
        _ => return None,
    })
}

extern "C" fn on_key(_: Obj, e: Obj, _: gpointer) -> gboolean {
    unsafe {
        let mut keyval = 0;
        gdk_event_get_keyval(e, &mut keyval);
        let s = state(e);
        // AltGr (Mod5) ou Ctrl + Alt : « # », « [ »… ne sont pas des raccourcis.
        let (ctrl, shift) = (s & GDK_CONTROL_MASK != 0 && s & (GDK_MOD1_MASK | GDK_MOD5_MASK) == 0, s & GDK_SHIFT_MASK != 0);
        if let Some(k) = key_of(keyval, ctrl, shift) {
            push(Event::Key(k, shift));
            return 1;
        }
        if ctrl {
            return 1;
        }
        let im = IM.get();
        if !im.is_null() && gtk_im_context_filter_keypress(im, e) != 0 {
            return 1;
        }
    }
    0
}

extern "C" fn on_commit(_: Obj, t: *const c_char, _: gpointer) {
    for u in unsafe { text(t) }.encode_utf16() {
        push(Event::Char(u));
    }
}

extern "C" fn on_focus_in(_: Obj, _: Obj, _: gpointer) -> gboolean {
    AWAY.set(false);
    let im = IM.get();
    if !im.is_null() {
        unsafe { gtk_im_context_focus_in(im) };
    }
    0
}

extern "C" fn on_focus_out(_: Obj, _: Obj, _: gpointer) -> gboolean {
    let im = IM.get();
    if !im.is_null() {
        unsafe { gtk_im_context_focus_out(im) };
    }
    0
}

/// Alt+F4 replie le dock ; on quitte par l'icône.
extern "C" fn on_delete(_: Obj, _: Obj, _: gpointer) -> gboolean {
    push(Event::Close);
    1
}

extern "C" fn on_screen(_: Obj, _: gpointer) {
    push(Event::Screen);
}

extern "C" fn on_tray_open(_: Obj, _: gpointer) {
    push(Event::TrayOpen);
}

extern "C" fn on_tray_menu(_: Obj, _: c_uint, _: u32, _: gpointer) {
    push(Event::TrayMenu);
}

extern "C" fn on_menu_item(_: Obj, data: gpointer) {
    MENU.set((data as usize as u32, MENU.get().1));
}

extern "C" fn on_menu_done(_: Obj, _: gpointer) {
    MENU.set((MENU.get().0, true));
}

extern "C" fn on_timer(_: gpointer) -> gboolean {
    TIMER_FIRED.set(true);
    0
}

/// Ctrl+Alt+Espace, pris sur la fenêtre racine de X (comme la version C++).
extern "C" fn hotkey_filter(xev: gpointer, _: gpointer, _: gpointer) -> c_int {
    let e = unsafe { &*(xev as *const XKeyEvent) };
    if e.kind == X_KEY_PRESS && e.keycode == HOTKEY.get() && HOTKEY.get() != 0 {
        push(Event::Toggle);
        return GDK_FILTER_REMOVE;
    }
    GDK_FILTER_CONTINUE
}

fn drop_feed(n: News) {
    DROP_FEED.with_borrow(|f| {
        if let Some(f) = f {
            f.send(n);
        }
    });
}

extern "C" fn on_drag_motion(w: Obj, ctx: Obj, x: c_int, y: c_int, time: u32, _: gpointer) -> gboolean {
    unsafe {
        let files = !gtk_drag_dest_find_target(w, ctx, null_mut()).is_null();
        gdk_drag_status(ctx, if files { GDK_ACTION_COPY } else { 0 }, time);
        if files && !DRAGGING.replace(true) {
            drop_feed(News::Dropping(true));
        }
        if files {
            drop_feed(News::DragAt(x, y));
        }
    }
    1
}

extern "C" fn on_drag_leave(_: Obj, _: Obj, _: u32, _: gpointer) {
    if DRAGGING.replace(false) {
        drop_feed(News::Dropping(false));
    }
}

extern "C" fn on_drag_drop(w: Obj, ctx: Obj, _: c_int, _: c_int, time: u32, _: gpointer) -> gboolean {
    unsafe {
        let target = gtk_drag_dest_find_target(w, ctx, null_mut());
        if target.is_null() {
            return 0;
        }
        gtk_drag_get_data(w, ctx, target, time);
    }
    1
}

extern "C" fn on_drag_data(_: Obj, ctx: Obj, x: c_int, y: c_int, data: Obj, _: c_uint, time: u32, _: gpointer) {
    on_drag_leave(null_mut(), null_mut(), 0, null_mut());
    let mut list = Vec::new();
    unsafe {
        let uris = gtk_selection_data_get_uris(data);
        if !uris.is_null() {
            let mut i = 0;
            while !(*uris.add(i)).is_null() {
                let p = g_filename_from_uri(*uris.add(i), null_mut(), null_mut());
                if !p.is_null() {
                    list.push(std::path::PathBuf::from(text(p)));
                    g_free(p as _);
                }
                i += 1;
            }
            g_strfreev(uris);
        }
        gtk_drag_finish(ctx, gb(!list.is_empty()), 0, time);
    }
    if !list.is_empty() {
        drop_feed(News::Dropped(list, (x, y)));
    }
}

/// Emporter des fichiers hors du dock : Windows seulement pour l'instant (voir `shelf::ON`).
pub fn drag_out(_: isize, _: &[std::path::PathBuf], _: &mut dyn FnMut()) -> bool {
    false
}

/// La fenêtre, vue du dock.
pub struct Host {
    win: Obj,
    tray: Obj,
    cursors: [Obj; 3],
    cursor: Cell<Cursor>,
    closed: bool,
}

impl Host {
    pub fn new() -> Result<Host, String> {
        unsafe {
            // X11 obligatoire (XWayland sous Wayland) : placement libre, raccourci global, forme d'entrée.
            // Pixels de l'écran = pixels de l'image : l'échelle est appliquée par le dessin, pas par GTK.
            let (k, v) = (cstr("GDK_SCALE"), cstr("1"));
            g_setenv(k.as_ptr(), v.as_ptr(), 1);
            XInitThreads(); // `write` a ses propres connexions, sur d'autres fils
            let x11 = cstr("x11");
            gdk_set_allowed_backends(x11.as_ptr());
            if gtk_init_check(null_mut(), null_mut()) == 0 {
                return Err("GTK : pas d'écran X11 (DISPLAY)".into());
            }
            let win = gtk_window_new(GTK_WINDOW_TOPLEVEL);
            let title = cstr("Aeria");
            gtk_window_set_title(win, title.as_ptr());
            gtk_window_set_decorated(win, 0);
            gtk_window_set_keep_above(win, 1);
            gtk_window_set_skip_taskbar_hint(win, 1);
            gtk_window_set_skip_pager_hint(win, 1);
            gtk_window_set_focus_on_map(win, 0);
            gtk_window_stick(win);
            // Ni fenêtre fixe (GTK la garderait à sa taille demandée, 200×200) ni indice « utilitaire » (placement
            // imposé par certains gestionnaires) : comme la version C++.
            gtk_window_set_default_size(win, 1, 1);
            gtk_widget_set_app_paintable(win, 1);
            let visual = gdk_screen_get_rgba_visual(gtk_widget_get_screen(win));
            if !visual.is_null() {
                gtk_widget_set_visual(win, visual);
            }
            gtk_widget_set_can_focus(win, 1);
            gtk_widget_add_events(
                win,
                GDK_POINTER_MOTION_MASK
                    | GDK_BUTTON_PRESS_MASK
                    | GDK_BUTTON_RELEASE_MASK
                    | GDK_KEY_PRESS_MASK
                    | GDK_LEAVE_NOTIFY_MASK
                    | GDK_ENTER_NOTIFY_MASK
                    | GDK_SCROLL_MASK
                    | GDK_SMOOTH_SCROLL_MASK,
            );
            let on = |sig: &str, f: GCallback| {
                connect(win, sig, f, null_mut());
            };
            on("draw", on_draw as GCallback);
            on("motion-notify-event", on_motion as GCallback);
            on("leave-notify-event", on_leave as GCallback);
            on("button-press-event", on_press as GCallback);
            on("button-release-event", on_release as GCallback);
            on("scroll-event", on_scroll as GCallback);
            on("key-press-event", on_key as GCallback);
            on("focus-in-event", on_focus_in as GCallback);
            on("focus-out-event", on_focus_out as GCallback);
            on("delete-event", on_delete as GCallback);
            gtk_window_move(win, 0, 0);
            gtk_window_resize(win, 1, 1);
            gtk_widget_realize(win);

            let im = gtk_im_multicontext_new();
            gtk_im_context_set_client_window(im, gtk_widget_get_window(win));
            connect(im, "commit", on_commit as GCallback, null_mut());
            IM.set(im);

            let screen = gdk_display_get_default_screen(gdk_display_get_default());
            connect(screen, "monitors-changed", on_screen as GCallback, null_mut());
            connect(screen, "size-changed", on_screen as GCallback, null_mut());

            let icon = crate::platform::orb_icon(64);
            let pix = gdk_pixbuf_new_from_data(Box::leak(icon.into_boxed_slice()).as_ptr(), 0, 1, 8, 64, 64, 256, null_mut(), null_mut());
            gtk_window_set_default_icon(pix);
            let tray = gtk_status_icon_new_from_pixbuf(pix);
            let tip = cstr("Aeria — Ctrl+Alt+Espace");
            gtk_status_icon_set_tooltip_text(tray, tip.as_ptr());
            connect(tray, "activate", on_tray_open as GCallback, null_mut());
            connect(tray, "popup-menu", on_tray_menu as GCallback, null_mut());

            grab_hotkey();
            if std::env::var_os("AERIA_FRAMES").is_some() {
                PROBE.set(Some(Probe::default()));
            }
            let d = gdk_display_get_default();
            let cursors = [GDK_LEFT_PTR, GDK_HAND2, GDK_XTERM].map(|c| gdk_cursor_new_for_display(d, c));
            Ok(Host { win, tray, cursors, cursor: Cell::new(Cursor::Arrow), closed: false })
        }
    }

    /// Réveille la boucle depuis un autre fil.
    pub fn waker(&self) -> Waker {
        Arc::new(|| {
            NEWS.store(true, Ordering::Release);
            unsafe { g_main_context_wakeup(g_main_context_default()) };
        })
    }

    /// Fenêtre propriétaire des boîtes de dialogue.
    pub fn owner(&self) -> isize {
        self.win as isize
    }

    /// Bande qui reçoit un glisser quand le dock est caché : Windows seulement pour l'instant.
    pub fn band(&self, _: Option<Px>) {}

    /// Copies à surveiller : Windows seulement pour l'instant (`offer::ON`).
    pub fn watch_copies(&self, _: bool) {}

    /// Laisse le clavier à l'appli active, même si on clique sur le dock.
    pub fn stay_aside(&self, on: bool) {
        if ASIDE.replace(on) != on {
            unsafe { gtk_window_set_accept_focus(self.win, gb(!on)) };
        }
    }

    pub fn accept_drops(&self, feed: &Feed) {
        DROP_FEED.set(Some(feed.clone()));
        unsafe {
            let uri = cstr("text/uri-list");
            let t = GtkTargetEntry { target: uri.as_ptr(), flags: 0, info: 0 };
            gtk_drag_dest_set(self.win, 0, &t, 1, GDK_ACTION_COPY);
            connect(self.win, "drag-motion", on_drag_motion as GCallback, null_mut());
            connect(self.win, "drag-leave", on_drag_leave as GCallback, null_mut());
            connect(self.win, "drag-drop", on_drag_drop as GCallback, null_mut());
            connect(self.win, "drag-data-received", on_drag_data as GCallback, null_mut());
        }
    }

    fn pointer(&self) -> (i32, i32, c_uint) {
        unsafe {
            let seat = gdk_display_get_default_seat(gdk_display_get_default());
            let (mut x, mut y, mut mask) = (0, 0, 0);
            gdk_window_get_device_position(gdk_get_default_root_window(), gdk_seat_get_pointer(seat), &mut x, &mut y, &mut mask);
            (x, y, mask)
        }
    }

    pub fn mouse(&self) -> (i32, i32) {
        let (x, y, _) = self.pointer();
        (x, y)
    }

    fn monitors(&self) -> Vec<Obj> {
        unsafe {
            let d = gdk_display_get_default();
            (0..gdk_display_get_n_monitors(d)).map(|i| gdk_display_get_monitor(d, i)).filter(|m| !m.is_null()).collect()
        }
    }

    pub fn monitor_at(&self, x: i32, y: i32) -> isize {
        unsafe { gdk_display_get_monitor_at_point(gdk_display_get_default(), x, y) as isize }
    }

    pub fn primary(&self) -> isize {
        let p = unsafe { gdk_display_get_primary_monitor(gdk_display_get_default()) };
        if p.is_null() { self.monitors().first().map_or(0, |m| *m as isize) } else { p as isize }
    }

    /// Rectangle (px) et échelle d'un écran, s'il est toujours branché.
    pub fn monitor(&self, id: isize) -> Option<(Px, f32)> {
        let m = *self.monitors().iter().find(|m| **m as isize == id)?;
        unsafe {
            let mut g = GdkRectangle { x: 0, y: 0, width: 0, height: 0 };
            gdk_monitor_get_geometry(m, &mut g);
            // Échelle : variable AERIA_SCALE, sinon la résolution des polices (Xft.dpi) du bureau.
            let dpi = gdk_screen_get_resolution(gdk_display_get_default_screen(gdk_display_get_default()));
            let scale = std::env::var("AERIA_SCALE").ok().and_then(|s| s.parse::<f32>().ok()).unwrap_or(if dpi > 0.0 {
                (dpi / 96.0) as f32
            } else {
                1.0
            });
            let px = Px { left: g.x, top: g.y, right: g.x + g.width, bottom: g.y + g.height };
            Some((px, (scale * 4.0).round().clamp(4.0, 16.0) / 4.0))
        }
    }

    pub fn any_monitor_at(&self, x: i32, y: i32) -> bool {
        self.monitors().iter().any(|m| self.monitor(*m as isize).is_some_and(|(r, _)| r.contains(x, y, 0)))
    }

    /// Bouton gauche (ou droit) enfoncé en ce moment.
    pub fn pressed(&self, right: bool) -> bool {
        self.pointer().2 & if right { GDK_BUTTON3_MASK } else { GDK_BUTTON1_MASK } != 0
    }

    /// Fenêtre active, sauf si l'on a cliqué ailleurs depuis. Sous X11, un clic sur le bureau, sur une fenêtre qui
    /// ne prend pas le focus ou (WSLg) sur une appli Windows ne retire pas le focus au dock ; sous Windows, il le
    /// fait toujours, et le dock se replie. Le clic est vu au relevé de la souris (toutes les 30 ms) : bouton
    /// enfoncé hors de l'image (ou sur un pixel transparent, qui laisse passer le clic).
    pub fn active(&self) -> bool {
        if unsafe { gtk_window_is_active(self.win) } == 0 {
            AWAY.set(false);
            BUTTONS.set(true); // un bouton déjà enfoncé à l'activation ne compte pas
            return false;
        }
        let (x, y, mask) = self.pointer();
        let down = mask & (GDK_BUTTON1_MASK | GDK_BUTTON3_MASK) != 0;
        if down && !BUTTONS.get() && !DRAGGING.get() && !self.over_image(x, y) {
            AWAY.set(true);
        }
        BUTTONS.set(down);
        !AWAY.get()
    }

    /// Le point (écran) tombe sur un pixel visible du dock.
    fn over_image(&self, x: i32, y: i32) -> bool {
        let (s, w, h) = SHOWN.get();
        unsafe {
            let gw = gtk_widget_get_window(self.win);
            if s.is_null() || gw.is_null() {
                return false;
            }
            // Position réelle de la fenêtre : le gestionnaire (WSLg…) peut ignorer celle demandée.
            let (mut ox, mut oy) = (0, 0);
            gdk_window_get_origin(gw, &mut ox, &mut oy);
            let (lx, ly) = (x - ox, y - oy);
            let data = cairo_image_surface_get_data(s);
            if data.is_null() || lx < 0 || ly < 0 || lx >= w.min(cairo_image_surface_get_width(s)) || ly >= h.min(cairo_image_surface_get_height(s)) {
                return false;
            }
            *data.add((ly * cairo_image_surface_get_stride(s) + lx * 4 + 3) as usize) > 3
        }
    }

    pub fn activate(&self) {
        AWAY.set(false);
        BUTTONS.set(true);
        unsafe {
            gtk_window_present_with_time(self.win, gtk_get_current_event_time());
            gtk_widget_grab_focus(self.win);
        }
    }

    /// Une autre appli occupe tout l'écran `m`.
    pub fn fullscreen_app(&self, m: &Px) -> bool {
        unsafe {
            let screen = gdk_display_get_default_screen(gdk_display_get_default());
            let w = gdk_screen_get_active_window(screen);
            if w.is_null() {
                return false;
            }
            let mine = gtk_widget_get_window(self.win);
            let mut r = GdkRectangle { x: 0, y: 0, width: 0, height: 0 };
            gdk_window_get_frame_extents(w, &mut r);
            let full = w != mine && r.x <= m.left && r.y <= m.top && r.x + r.width >= m.right && r.y + r.height >= m.bottom;
            g_object_unref(w);
            full
        }
    }

    pub fn show(&self) {
        unsafe { gtk_widget_show(self.win) };
    }

    pub fn hide(&self) {
        unsafe { gtk_widget_hide(self.win) };
    }

    pub fn set_cursor(&self, c: Cursor) {
        if self.cursor.replace(c) == c {
            return;
        }
        let i = match c {
            Cursor::Arrow => 0,
            Cursor::Hand => 1,
            Cursor::Text => 2,
        };
        unsafe { gdk_window_set_cursor(gtk_widget_get_window(self.win), self.cursors[i]) };
    }

    /// Affiche l'image, fenêtre en (`x`, `y`) de taille `w`×`h` ; `dirty` = seule partie qui a changé.
    pub fn present(&self, s: &Surface, x: i32, y: i32, w: i32, h: i32, dirty: Option<Px>) {
        let t0 = std::time::Instant::now();
        probe(Probe::present);
        unsafe {
            let raw = s.raw();
            let (old, ow, oh) = SHOWN.get();
            if old != raw {
                cairo_surface_reference(raw);
                if !old.is_null() {
                    cairo_surface_destroy(old);
                }
            }
            SHOWN.set((raw, w, h));
            gtk_window_move(self.win, x, y);
            if (ow, oh) != (w, h) || old != raw {
                gtk_window_resize(self.win, w.max(1), h.max(1));
            }
            let gw = gtk_widget_get_window(self.win);
            match dirty {
                Some(d) if (ow, oh) == (w, h) && old == raw => {
                    gtk_widget_queue_draw_area(self.win, d.left, d.top, d.right - d.left, d.bottom - d.top);
                }
                _ => {
                    // Image complète : les pixels transparents laissent passer les clics.
                    let region = input_region(s, w, h);
                    if !gw.is_null() {
                        gdk_window_input_shape_combine_region(gw, region, 0, 0);
                    }
                    cairo_region_destroy(region);
                    probe(|p| p.region += ms(t0.elapsed()));
                    gtk_widget_queue_draw(self.win);
                }
            }
        }
    }

    /// Menu de l'icône ; renvoie le choix (1 ouvrir, 2 garder affiché, 3 réglages, 4 quitter, 0 rien).
    pub fn menu(&self, pinned: bool) -> u32 {
        unsafe {
            let menu = gtk_menu_new();
            let add = |label: &str, id: usize, check: Option<bool>| {
                let l = cstr(label);
                let item = match check {
                    Some(on) => {
                        let i = gtk_check_menu_item_new_with_label(l.as_ptr());
                        gtk_check_menu_item_set_active(i, gb(on));
                        i
                    }
                    None => gtk_menu_item_new_with_label(l.as_ptr()),
                };
                connect(item, "activate", on_menu_item as GCallback, id as gpointer);
                gtk_menu_shell_append(menu, item);
            };
            add("Ouvrir le dock (Ctrl+Alt+Espace)", 1, None);
            add("Garder affiché", 2, Some(pinned));
            add("Réglages", 3, None);
            gtk_menu_shell_append(menu, gtk_separator_menu_item_new());
            add("Quitter", 4, None);
            connect(menu, "deactivate", on_menu_done as GCallback, null_mut());
            gtk_widget_show_all(menu);
            MENU.set((0, false));
            gtk_menu_popup_at_pointer(menu, null_mut());
            while !MENU.get().1 {
                g_main_context_iteration(null_mut(), 1);
            }
            // L'élément choisi est activé juste après la fermeture du menu.
            while g_main_context_iteration(null_mut(), 0) != 0 {}
            gtk_widget_destroy(menu);
            MENU.get().0
        }
    }

    pub fn tray_add(&self) {}

    pub fn fine_timer(&self, _: bool) {}

    /// Attend un évènement ou `ms` millisecondes, puis traite ceux en attente. Faux : il faut quitter.
    pub fn wait(&mut self, ms: u32) -> bool {
        if self.closed {
            return false;
        }
        unsafe {
            let ready = NEWS.load(Ordering::Acquire) || g_main_context_pending(null_mut()) != 0;
            if ms > 0 && !ready {
                // GLib rend parfois la main sans rien avoir traité (des milliers de fois par seconde sous WSLg,
                // panneau ouvert) : on n'en sort que pour la minuterie, un évènement du dock ou une nouvelle.
                TIMER_FIRED.set(false);
                PUSHED.set(false);
                let id = g_timeout_add(ms, on_timer, null_mut());
                loop {
                    g_main_context_iteration(null_mut(), 1);
                    if TIMER_FIRED.get() || PUSHED.get() || NEWS.load(Ordering::Acquire) {
                        break;
                    }
                    probe(|p| p.idle += 1);
                }
                if !TIMER_FIRED.get() {
                    g_source_remove(id);
                }
            }
            let mut n = 0;
            while n < 64 && g_main_context_iteration(null_mut(), 0) != 0 {
                n += 1;
            }
        }
        probe(Probe::woke);
        if NEWS.swap(false, Ordering::AcqRel) {
            push(Event::News);
        }
        if SUMMON.swap(false, Ordering::AcqRel) {
            push(Event::Toggle);
        }
        !self.closed
    }

    pub fn close(&mut self) {
        if std::mem::replace(&mut self.closed, true) {
            return;
        }
        unsafe {
            gtk_status_icon_set_visible(self.tray, 0);
            let (s, _, _) = SHOWN.replace((null_mut(), 0, 0));
            if !s.is_null() {
                cairo_surface_destroy(s);
            }
            gtk_widget_destroy(self.win);
        }
    }
}

/// Parties de l'image qui ne sont pas transparentes, ligne par ligne (morceaux de 2 px de haut).
fn input_region(s: &Surface, w: i32, h: i32) -> Obj {
    let (px, stride) = (s.pixels(), s.w as usize * 4);
    let region = unsafe { cairo_region_create() };
    let (w, h) = (w.min(s.w) as usize, h.min(s.h) as usize);
    let mut y = 0;
    while y < h {
        let band = 2.min(h - y);
        let mut x = 0;
        while x < w {
            let solid = |x: usize| (0..band).any(|k| px[(y + k) * stride + x * 4 + 3] > 3);
            if !solid(x) {
                x += 1;
                continue;
            }
            let start = x;
            while x < w && solid(x) {
                x += 1;
            }
            let r = cairo_rectangle_int_t { x: start as c_int, y: y as c_int, width: (x - start) as c_int, height: band as c_int };
            unsafe { cairo_region_union_rectangle(region, &r) };
        }
        y += band;
    }
    region
}

fn grab_hotkey() {
    unsafe {
        let d = gdk_display_get_default();
        let xd = gdk_x11_get_default_xdisplay();
        if xd.is_null() {
            return;
        }
        let code = XKeysymToKeycode(xd, XK_SPACE) as c_uint;
        if code == 0 {
            return;
        }
        let root = gdk_x11_get_default_root_xwindow();
        gdk_x11_display_error_trap_push(d);
        // Avec ou sans Verr. Maj et Verr. Num.
        for lock in [0, LOCK_MASK, MOD2_MASK, LOCK_MASK | MOD2_MASK] {
            XGrabKey(xd, code as c_int, CONTROL_MASK | MOD1_MASK | lock, root, 0, GRAB_MODE_ASYNC, GRAB_MODE_ASYNC);
        }
        XSync(xd, 0);
        if gdk_x11_display_error_trap_pop(d) != 0 {
            return; // déjà pris par une autre appli
        }
        HOTKEY.set(code);
        gdk_window_add_filter(gdk_get_default_root_window(), hotkey_filter, null_mut());
    }
}
