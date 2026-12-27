//! Petits services Windows : presse-papiers, son, démarrage automatique, icône de la zone de notification.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{ERROR_SUCCESS, HANDLE, HGLOBAL, HWND};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Media::Audio::{PlaySoundW, SND_ALIAS, SND_ASYNC, SND_MEMORY, SND_NODEFAULT};
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::Memory::*;
use windows::Win32::System::Ole::CF_UNICODETEXT;
use windows::Win32::System::Registry::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::{CreateIconIndirect, HICON, ICONINFO, WM_APP};

pub const WM_TRAY: u32 = WM_APP + 1;

/// Chaîne UTF-16 terminée par un zéro.
pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

pub fn clipboard() -> Option<Vec<u16>> {
    unsafe {
        OpenClipboard(None).ok()?;
        let t = read_text(usize::MAX);
        let _ = CloseClipboard();
        t
    }
}

/// Texte du presse-papiers, déjà ouvert ; `None` s'il occupe plus de `max` octets.
pub unsafe fn read_text(max: usize) -> Option<Vec<u16>> {
    unsafe {
        let h = HGLOBAL(GetClipboardData(CF_UNICODETEXT.0 as u32).ok()?.0);
        if GlobalSize(h) > max {
            return None;
        }
        let p = GlobalLock(h) as *const u16;
        if p.is_null() {
            return None;
        }
        let len = (0..GlobalSize(h) / 2).take_while(|&i| *p.add(i) != 0).count();
        let t = std::slice::from_raw_parts(p, len).to_vec();
        let _ = GlobalUnlock(h);
        Some(t)
    }
}

/// Ce que donne une copie faite dans une autre appli.
pub enum Copy {
    Text(String),
    /// presse-papiers tenu par une autre appli : réessayer
    Busy,
    /// rien à lire, ou rien qu'on ait le droit de lire
    Nothing,
}

/// Numéro du presse-papiers après une copie faite par Aeria : elle ne se propose rien à elle-même.
static OWN: AtomicU32 = AtomicU32::new(0);

/// Le contenu actuel vient d'Aeria.
pub fn own_copy() {
    OWN.store(unsafe { GetClipboardSequenceNumber() }, Ordering::Relaxed);
}

/// Texte qui vient d'être copié. Une copie marquée confidentielle (gestionnaire de mots de passe) n'est pas lue, un
/// texte trop long non plus.
pub fn copied() -> Copy {
    unsafe {
        let has = |f: u32| IsClipboardFormatAvailable(f).is_ok();
        let named = |n: PCWSTR| RegisterClipboardFormatW(n);
        if GetClipboardSequenceNumber() == OWN.load(Ordering::Relaxed)
            || has(named(w!("ExcludeClipboardContentFromMonitorProcessing")))
            || has(named(w!("Clipboard Viewer Ignore")))
            || !has(CF_UNICODETEXT.0 as u32)
        {
            return Copy::Nothing;
        }
        if OpenClipboard(None).is_err() {
            return Copy::Busy;
        }
        // 0 = « à garder hors de l'historique » : même intention, un mot de passe le plus souvent.
        let secret = [w!("CanIncludeInClipboardHistory"), w!("CanUploadToCloudClipboard")].into_iter().any(|n| {
            let Ok(h) = GetClipboardData(named(n)) else { return false };
            let h = HGLOBAL(h.0);
            let p = GlobalLock(h) as *const u32;
            let no = !p.is_null() && GlobalSize(h) >= 4 && p.read_unaligned() == 0;
            let _ = GlobalUnlock(h);
            no
        });
        // Lu sans refermer : le contenu ne peut pas changer après la vérification.
        let t = if secret { None } else { read_text((crate::offer::MAX_CHARS + 1) * 4) };
        let _ = CloseClipboard();
        t.map_or(Copy::Nothing, |t| Copy::Text(String::from_utf16_lossy(&t)))
    }
}

pub fn set_clipboard(t: &[u16]) {
    unsafe {
        if OpenClipboard(None).is_err() {
            return;
        }
        let _ = EmptyClipboard();
        if let Ok(h) = GlobalAlloc(GMEM_MOVEABLE, (t.len() + 1) * 2) {
            let p = GlobalLock(h) as *mut u16;
            if !p.is_null() {
                std::ptr::copy_nonoverlapping(t.as_ptr(), p, t.len());
                *p.add(t.len()) = 0;
                let _ = GlobalUnlock(h);
                // Le presse-papiers devient propriétaire du bloc.
                let _ = SetClipboardData(CF_UNICODETEXT.0 as u32, Some(HANDLE(h.0)));
            }
        }
        let _ = CloseClipboard();
        own_copy();
    }
}

/// Rend à Windows les pages libres du tas (Direct2D et DirectWrite y laissent plusieurs Mo en partant).
pub fn trim() {
    unsafe {
        let mut heaps = [HANDLE::default(); 32];
        let n = GetProcessHeaps(&mut heaps) as usize;
        for h in &heaps[..n.min(heaps.len())] {
            HeapCompact(*h, HEAP_FLAGS(0));
        }
    }
}

/// Fichiers propres à ce PC : dossier commun avec la version C++, à part pour une instance d'essai.
pub fn local_dir() -> PathBuf {
    let dir = match std::env::var_os("AERIA_DATA") {
        Some(d) => PathBuf::from(d).join("local"),
        None => PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default()).join("Aeria"),
    };
    let _ = std::fs::create_dir_all(&dir);
    dir
}

const RUN_KEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
/// Une version publiée remplace la version C++ (même installation) : elle reprend son réglage, « Aeria », que
/// l'installateur écrit et retire aussi. Un build de développement garde le sien pour tourner à côté.
fn run_value() -> PCWSTR {
    if crate::updater::is_dev() { w!("Aeria Native") } else { w!("Aeria") }
}

pub fn autostart() -> bool {
    unsafe { RegGetValueW(HKEY_CURRENT_USER, RUN_KEY, run_value(), RRF_RT_REG_SZ, None, None, None) == ERROR_SUCCESS }
}

/// Sans effet pour une instance d'essai : elle ne touche pas à la session de l'utilisateur.
pub fn set_autostart(on: bool) {
    let Ok(exe) = std::env::current_exe() else { return };
    if crate::store::trial() {
        return;
    }
    unsafe {
        if on {
            let cmd = wide(&format!("\"{}\"", exe.display()));
            let (data, size) = (cmd.as_ptr() as *const _, (cmd.len() * 2) as u32);
            let _ = RegSetKeyValueW(HKEY_CURRENT_USER, RUN_KEY, run_value(), REG_SZ.0, Some(data), size);
        } else {
            let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN_KEY, run_value());
        }
    }
}

/// Temps depuis la dernière touche ou le dernier mouvement de souris (ms).
pub fn idle_ms() -> Option<f64> {
    use windows::Win32::System::SystemInformation::GetTickCount;
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
    let mut i = LASTINPUTINFO { cbSize: size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
    unsafe { GetLastInputInfo(&mut i).as_bool().then(|| GetTickCount().wrapping_sub(i.dwTime) as f64) }
}

/// Son de notification du thème Windows.
pub fn chime() {
    unsafe {
        let _ = PlaySoundW(w!("Notification.Default"), None, SND_ALIAS | SND_ASYNC | SND_NODEFAULT);
    }
}

/// Joue un son WAV ; il doit rester en mémoire, Windows le lit pendant qu'il joue.
pub fn play(wav: &'static [u8]) {
    unsafe {
        let _ = PlaySoundW(PCWSTR(wav.as_ptr() as _), None, SND_MEMORY | SND_ASYNC | SND_NODEFAULT);
    }
}

/// Orbe de l'icône, dessiné au lancement.
pub fn orb_icon(size: i32) -> HICON {
    let n = size as f64;
    let mut px = Vec::with_capacity((size * size) as usize);
    for i in 0..size * size {
        let (x, y) = ((i % size) as f64, (i / size) as f64);
        let (dx, dy) = (x + 0.5 - n / 2.0, y + 0.5 - n / 2.0);
        let cov = (n / 2.0 - dx.hypot(dy)).clamp(0.0, 1.0);
        let t = (x + y) / (2.0 * n);
        let shine = (1.0 - (x - n * 0.34).hypot(y - n * 0.3) / (n * 0.38)).max(0.0) * 0.65;
        let c = |a: f64, b: f64| {
            let v = a + (b - a) * t;
            ((v + (255.0 - v) * shine) * cov) as u32
        };
        px.push(((cov * 255.0) as u32) << 24 | c(150.0, 80.0) << 16 | c(110.0, 210.0) << 8 | c(255.0, 250.0));
    }
    unsafe {
        let color = CreateBitmap(size, size, 1, 32, Some(px.as_ptr() as _));
        let mask = CreateBitmap(size, size, 1, 1, None);
        let info = ICONINFO { fIcon: true.into(), xHotspot: 0, yHotspot: 0, hbmMask: mask, hbmColor: color };
        let icon = CreateIconIndirect(&info).unwrap_or_default();
        let _ = DeleteObject(color.into());
        let _ = DeleteObject(mask.into());
        icon
    }
}

pub struct Tray {
    data: NOTIFYICONDATAW,
}

impl Tray {
    pub fn new(hwnd: HWND, icon: HICON) -> Tray {
        let mut data = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: 1,
            uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
            uCallbackMessage: WM_TRAY,
            hIcon: icon,
            ..Default::default()
        };
        let tip = wide("Aeria (native) — Ctrl+Alt+Espace");
        data.szTip[..tip.len()].copy_from_slice(&tip);
        let t = Tray { data };
        t.add();
        t
    }
    /// À refaire quand l'explorateur redémarre (message « TaskbarCreated »).
    pub fn add(&self) {
        unsafe {
            let _ = Shell_NotifyIconW(NIM_ADD, &self.data);
        }
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        unsafe {
            let _ = Shell_NotifyIconW(NIM_DELETE, &self.data);
        }
    }
}

/// Dossier Téléchargements de l'utilisateur (il a pu le déplacer).
pub fn downloads() -> Option<std::path::PathBuf> {
    use windows::Win32::UI::Shell::{FOLDERID_Downloads, SHGetKnownFolderPath, KF_FLAG_DEFAULT};
    unsafe {
        let p = SHGetKnownFolderPath(&FOLDERID_Downloads, KF_FLAG_DEFAULT, None).ok()?;
        let s = p.to_string().ok();
        windows::Win32::System::Com::CoTaskMemFree(Some(p.0 as *const _));
        s.map(Into::into)
    }
}
