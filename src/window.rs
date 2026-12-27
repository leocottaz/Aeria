//! Fenêtre Windows du dock. Elle est « en couches » : chaque image est dessinée dans un bitmap puis donnée à
//! Windows, et ses pixels transparents laissent passer les clics. La logique du dock est dans `dock.rs`.
//!
//! La procédure de fenêtre ne fait que ranger les messages dans une file : Windows peut la rappeler pendant
//! qu'on déplace ou active la fenêtre, et l'état du dock ne doit jamais être modifié deux fois en même temps.

use crate::dock::{push, Event};
use crate::feed::{Feed, Waker};
use crate::gfx::{Px, Surface};
use crate::platform::{self, Tray, WM_TRAY};
use crate::ui::{Cursor, Key};
use std::cell::Cell;
use std::sync::Arc;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Media::{timeBeginPeriod, timeEndPeriod};
use windows::Win32::System::DataExchange::{AddClipboardFormatListener, RemoveClipboardFormatListener};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const WM_SUMMON: u32 = WM_APP + 3;
const WM_NEWS: u32 = WM_APP + 4;
/// Une instance d'essai a sa propre fenêtre : les clics simulés n'atteignent jamais le dock de l'utilisateur.
pub fn class() -> PCWSTR {
    if crate::store::trial() { w!("AeriaNativeDock.Trial") } else { w!("AeriaNativeDock") }
}
const WM_MOUSELEAVE: u32 = 0x02A3; // rangé ailleurs dans la crate windows (Win32_UI_Controls)

thread_local! {
    static CURSOR: Cell<Cursor> = const { Cell::new(Cursor::Arrow) };
    static TRACKING: Cell<bool> = const { Cell::new(false) };
    /// un clic n'active pas la fenêtre : l'appli où l'on écrit garde le clavier
    static ASIDE: Cell<bool> = const { Cell::new(false) };
    static TASKBAR: Cell<u32> = const { Cell::new(0) };
}

fn down(k: VIRTUAL_KEY) -> bool {
    unsafe { GetAsyncKeyState(k.0 as i32) < 0 }
}

fn apply_cursor() {
    let id = match CURSOR.get() {
        Cursor::Arrow => IDC_ARROW,
        Cursor::Hand => IDC_HAND,
        Cursor::Text => IDC_IBEAM,
    };
    unsafe {
        if let Ok(c) = LoadCursorW(None, id) {
            SetCursor(Some(c));
        }
    }
}

extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let (x, y) = (lp.0 as i16 as f32, (lp.0 >> 16) as i16 as f32);
    match msg {
        WM_MOUSEMOVE => {
            if !TRACKING.replace(true) {
                let mut t = TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                unsafe {
                    let _ = TrackMouseEvent(&mut t);
                }
            }
            push(Event::Move(x, y));
        }
        WM_MOUSELEAVE => {
            TRACKING.set(false);
            push(Event::Leave);
        }
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
            unsafe { SetCapture(hwnd) };
            push(Event::Move(x, y));
            push(Event::Down(msg == WM_LBUTTONDBLCLK));
        }
        WM_LBUTTONUP => {
            unsafe {
                let _ = ReleaseCapture();
            }
            push(Event::Move(x, y));
            push(Event::Up);
        }
        WM_MOUSEACTIVATE if ASIDE.get() => return LRESULT(MA_NOACTIVATE as isize),
        WM_RBUTTONDOWN => push(Event::RightDown),
        WM_MOUSEWHEEL => push(Event::Wheel((wp.0 >> 16) as i16 as f32 / WHEEL_DELTA as f32)),
        WM_KEYDOWN => {
            let k = VIRTUAL_KEY(wp.0 as u16);
            let held = |k: VIRTUAL_KEY| unsafe { GetKeyState(k.0 as i32) < 0 };
            // AltGr = Ctrl + Alt : « # », « [ »… se tapent avec, ce ne sont pas des raccourcis.
            let (ctrl, shift) = (held(VK_CONTROL) && !held(VK_MENU), held(VK_SHIFT));
            let key = match (k, ctrl) {
                (VK_LEFT, true) => Key::WordLeft,
                (VK_RIGHT, true) => Key::WordRight,
                (VK_HOME, true) => Key::Top,
                (VK_END, true) => Key::Bottom,
                (VK_BACK, true) => Key::WordBack,
                (VK_DELETE, true) => Key::WordDelete,
                (VK_B, true) => Key::Style(crate::gfx::BOLD),
                (VK_I, true) => Key::Style(crate::gfx::ITALIC),
                (VK_U, true) => Key::Style(crate::gfx::UNDER),
                (VK_Y, true) => Key::Redo,
                (VK_Z, true) => if shift { Key::Redo } else { Key::Undo },
                (VK_LEFT, _) => Key::Left,
                (VK_RIGHT, _) => Key::Right,
                (VK_UP, _) => Key::Up,
                (VK_DOWN, _) => Key::Down,
                (VK_TAB, _) => Key::Tab,
                (VK_HOME, _) => Key::Home,
                (VK_END, _) => Key::End,
                (VK_BACK, _) => Key::Back,
                (VK_DELETE, _) => Key::Delete,
                (VK_RETURN, _) => Key::Enter,
                (VK_ESCAPE, _) => Key::Escape,
                (VK_A, true) => Key::All,
                (VK_C, true) => Key::Copy,
                (VK_X, true) => Key::Cut,
                (VK_V, true) => Key::Paste,
                (VIRTUAL_KEY(n @ 0x31..=0x37), true) => Key::Digit(n as usize - 0x30),
                (VIRTUAL_KEY(n @ 0x61..=0x67), true) => Key::Digit(n as usize - 0x60),
                _ => return LRESULT(0),
            };
            push(Event::Key(key, shift));
        }
        WM_CHAR => push(Event::Char(wp.0 as u16)),
        WM_SETCURSOR => {
            apply_cursor();
            return LRESULT(1);
        }
        WM_HOTKEY | WM_SUMMON => push(Event::Toggle),
        WM_NEWS => push(Event::News),
        WM_CLIPBOARDUPDATE => push(Event::Copied),
        WM_TRAY if lp.0 as u32 & 0xffff == WM_LBUTTONUP => push(Event::TrayOpen),
        WM_TRAY if lp.0 as u32 & 0xffff == WM_RBUTTONUP => push(Event::TrayMenu),
        WM_TRAY => {}
        WM_DPICHANGED | WM_DISPLAYCHANGE => push(Event::Screen),
        // Alt+F4 replie le dock ; on quitte par l'icône.
        WM_CLOSE => push(Event::Close),
        WM_DESTROY => unsafe { PostQuitMessage(0) },
        m if m != 0 && m == TASKBAR.get() => push(Event::Taskbar),
        _ => return unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
    LRESULT(0)
}


extern "system" fn band_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
}

/// Emporte `paths` avec la souris ; `tick` fait vivre le dock pendant ce temps. Vrai : déposés quelque part.
pub fn drag_out(owner: isize, paths: &[std::path::PathBuf], tick: &mut dyn FnMut()) -> bool {
    unsafe {
        let _ = ReleaseCapture();
    }
    crate::drop::drag_out(HWND(owner as _), paths, tick)
}

fn point() -> POINT {
    let mut p = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut p);
    }
    p
}

fn px(r: RECT) -> Px {
    Px { left: r.left, top: r.top, right: r.right, bottom: r.bottom }
}

/// La fenêtre, vue du dock.
pub struct Host {
    hwnd: HWND,
    /// bande invisible au bord haut : elle reçoit un fichier glissé quand le dock est caché
    band: HWND,
    tray: Option<Tray>,
    /// Windows prévient de chaque copie
    copies: Cell<bool>,
    closed: bool,
}

impl Host {
    pub fn new() -> Result<Host, String> {
        unsafe {
            let instance: HINSTANCE = GetModuleHandleW(None).map_err(|e| e.to_string())?.into();
            let icon = platform::logo_icon(64);
            let window_class = WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                style: CS_DBLCLKS,
                lpfnWndProc: Some(wnd_proc),
                hInstance: instance,
                hIcon: icon,
                hIconSm: icon,
                lpszClassName: class(),
                ..Default::default()
            };
            RegisterClassExW(&window_class);
            let ex = WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_LAYERED;
            let hwnd = CreateWindowExW(ex, class(), w!("Aeria"), WS_POPUP, 0, 0, 1, 1, None, None, Some(instance), None)
                .map_err(|e| e.to_string())?;
            // Opacité 1 sur 255 : à 0, Windows ne lui donnerait pas le glisser.
            let band_class = WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(band_proc),
                hInstance: instance,
                lpszClassName: w!("AeriaNativeBand"),
                ..Default::default()
            };
            RegisterClassExW(&band_class);
            let ex = ex | WS_EX_NOACTIVATE;
            let band = CreateWindowExW(ex, band_class.lpszClassName, w!(""), WS_POPUP, 0, 0, 1, 1, None, None, Some(instance), None)
                .map_err(|e| e.to_string())?;
            let _ = SetLayeredWindowAttributes(band, COLORREF(0), 1, LWA_ALPHA);
            TASKBAR.set(RegisterWindowMessageW(w!("TaskbarCreated")));
            // Échoue sans gravité si une autre copie d'Aeria (ancienne version) tient déjà le raccourci.
            let _ = RegisterHotKey(Some(hwnd), 1, MOD_CONTROL | MOD_ALT | MOD_NOREPEAT, VK_SPACE.0 as u32);
            Ok(Host { hwnd, band, tray: Some(Tray::new(hwnd, icon)), copies: Cell::new(false), closed: false })
        }
    }

    /// Réveille la boucle depuis un autre fil (une poignée n'est qu'un numéro, sans danger d'un fil à l'autre).
    pub fn waker(&self) -> Waker {
        let h = self.hwnd.0 as isize;
        Arc::new(move || unsafe {
            let _ = PostMessageW(Some(HWND(h as _)), WM_NEWS, WPARAM(0), LPARAM(0));
        })
    }

    /// Fenêtre propriétaire des boîtes de dialogue.
    pub fn owner(&self) -> isize {
        self.hwnd.0 as isize
    }

    pub fn accept_drops(&self, feed: &Feed) {
        crate::drop::accept(self.hwnd, self.band, feed);
    }

    /// Être prévenu (`Event::Copied`) quand quelque chose est copié ; désactivé, Windows ne dit rien.
    pub fn watch_copies(&self, on: bool) {
        if self.copies.replace(on) != on {
            unsafe {
                let _ = if on { AddClipboardFormatListener(self.hwnd) } else { RemoveClipboardFormatListener(self.hwnd) };
            }
        }
    }

    /// Laisse le clavier à l'appli active, même si on clique sur le dock.
    pub fn stay_aside(&self, on: bool) {
        if ASIDE.replace(on) != on {
            unsafe {
                let ex = GetWindowLongPtrW(self.hwnd, GWL_EXSTYLE);
                let bit = WS_EX_NOACTIVATE.0 as isize;
                SetWindowLongPtrW(self.hwnd, GWL_EXSTYLE, if on { ex | bit } else { ex & !bit });
            }
        }
    }

    /// Pose la bande de réception à cet endroit, ou la retire.
    pub fn band(&self, at: Option<Px>) {
        unsafe {
            if let Some(r) = at {
                let (w, h) = (r.right - r.left, r.bottom - r.top);
                let _ = SetWindowPos(self.band, Some(HWND_TOPMOST), r.left, r.top, w, h, SWP_NOACTIVATE | SWP_SHOWWINDOW);
            } else {
                let _ = ShowWindow(self.band, SW_HIDE);
            }
        }
    }

    pub fn mouse(&self) -> (i32, i32) {
        let p = point();
        (p.x, p.y)
    }

    pub fn monitor_at(&self, x: i32, y: i32) -> isize {
        unsafe { MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST).0 as isize }
    }

    pub fn primary(&self) -> isize {
        unsafe { MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY).0 as isize }
    }

    /// Rectangle (px) et échelle d'un écran, s'il est toujours branché.
    pub fn monitor(&self, id: isize) -> Option<(Px, f32)> {
        let m = HMONITOR(id as _);
        let mut mi = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        unsafe {
            if !GetMonitorInfoW(m, &mut mi).as_bool() {
                return None;
            }
            let (mut dx, mut dy) = (96, 96);
            let _ = GetDpiForMonitor(m, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
            Some((px(mi.rcMonitor), dx as f32 / 96.0))
        }
    }

    pub fn any_monitor_at(&self, x: i32, y: i32) -> bool {
        !unsafe { MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONULL) }.is_invalid()
    }

    /// Bouton gauche (ou droit) enfoncé en ce moment.
    pub fn pressed(&self, right: bool) -> bool {
        down(if right { VK_RBUTTON } else { VK_LBUTTON })
    }

    pub fn active(&self) -> bool {
        unsafe { GetForegroundWindow() == self.hwnd }
    }

    pub fn activate(&self) {
        unsafe {
            let _ = SetForegroundWindow(self.hwnd);
        }
    }

    /// Une autre appli occupe tout l'écran `m`.
    pub fn fullscreen_app(&self, m: &Px) -> bool {
        unsafe {
            let fg = GetForegroundWindow();
            if fg.is_invalid() || fg == self.hwnd {
                return false;
            }
            let mut name = [0u16; 64];
            let n = GetClassNameW(fg, &mut name) as usize;
            let name = String::from_utf16_lossy(&name[..n]);
            if matches!(name.as_str(), "Progman" | "WorkerW" | "Shell_TrayWnd") {
                return false;
            }
            let mut r = RECT::default();
            GetWindowRect(fg, &mut r).is_ok() && r.left <= m.left && r.top <= m.top && r.right >= m.right && r.bottom >= m.bottom
        }
    }

    pub fn show(&self) {
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
        }
    }

    pub fn hide(&self) {
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_HIDE);
        }
        TRACKING.set(false);
    }

    pub fn set_cursor(&self, c: Cursor) {
        CURSOR.set(c);
        apply_cursor();
    }

    /// Donne l'image à Windows, fenêtre en (`x`, `y`) de taille `w`×`h` ; `dirty` = seule partie qui a changé.
    pub fn present(&self, s: &Surface, x: i32, y: i32, w: i32, h: i32, dirty: Option<Px>) {
        let pos = POINT { x, y };
        let (size, src) = (SIZE { cx: w, cy: h }, POINT::default());
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        let dirty = dirty.map(|r| RECT { left: r.left, top: r.top, right: r.right, bottom: r.bottom });
        unsafe {
            let info = UPDATELAYEREDWINDOWINFO {
                cbSize: size_of::<UPDATELAYEREDWINDOWINFO>() as u32,
                pptDst: &pos,
                psize: &size,
                hdcSrc: s.dc,
                pptSrc: &src,
                pblend: &blend,
                dwFlags: ULW_ALPHA,
                prcDirty: dirty.as_ref().map_or(std::ptr::null(), |r| r),
                ..Default::default()
            };
            let _ = UpdateLayeredWindowIndirect(self.hwnd, &info);
        }
    }

    /// Menu de l'icône ; renvoie le choix (1 ouvrir, 2 garder affiché, 3 réglages, 4 quitter, 0 rien).
    pub fn menu(&self, pinned: bool) -> u32 {
        unsafe {
            let Ok(menu) = CreatePopupMenu() else { return 0 };
            let check = if pinned { MF_CHECKED } else { MF_UNCHECKED };
            let _ = AppendMenuW(menu, MF_STRING, 1, w!("Ouvrir le dock\tCtrl+Alt+Espace"));
            let _ = AppendMenuW(menu, MF_STRING | check, 2, w!("Garder affiché"));
            let _ = AppendMenuW(menu, MF_STRING, 3, w!("Réglages"));
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
            let _ = AppendMenuW(menu, MF_STRING, 4, w!("Quitter"));
            let p = point();
            let _ = SetForegroundWindow(self.hwnd);
            let flags = TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_BOTTOMALIGN;
            let cmd = TrackPopupMenu(menu, flags, p.x, p.y, None, self.hwnd, None).0;
            let _ = DestroyMenu(menu);
            cmd as u32
        }
    }

    pub fn tray_add(&self) {
        if let Some(t) = &self.tray {
            t.add();
        }
    }

    /// Minuterie précise (1 ms) seulement tant que quelque chose bouge vite.
    pub fn fine_timer(&self, on: bool) {
        unsafe {
            if on {
                timeBeginPeriod(1);
            } else {
                timeEndPeriod(1);
            }
        }
    }

    /// Attend un message ou `ms` millisecondes, puis traite les messages. Faux : il faut quitter.
    pub fn wait(&mut self, ms: u32) -> bool {
        unsafe {
            MsgWaitForMultipleObjectsEx(None, ms, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                if msg.message == WM_QUIT {
                    return false;
                }
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        true
    }

    pub fn close(&mut self) {
        if std::mem::replace(&mut self.closed, true) {
            return;
        }
        self.watch_copies(false);
        crate::drop::stop(self.hwnd, self.band);
        self.tray = None;
        unsafe {
            let _ = DestroyWindow(self.band);
            let _ = DestroyWindow(self.hwnd);
        }
    }
}
