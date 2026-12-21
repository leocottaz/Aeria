//! Fichiers glissés vers le dock (un `IDropTarget` OLE sur la fenêtre et sur la bande du bord haut) et hors du
//! dock (`drag_out`). Le dock décide de ce que devient un dépôt : étagère ou conversation.

use crate::feed::{Feed, News};
use std::cell::Cell;
use std::os::windows::ffi::OsStrExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::Mutex;
use windows::core::*;
use windows::Win32::Foundation::{DRAGDROP_S_CANCEL, DRAGDROP_S_DROP, DRAGDROP_S_USEDEFAULTCURSORS, HWND, POINT, POINTL, S_OK};
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::System::Com::{CoTaskMemFree, IDataObject, DVASPECT_CONTENT, FORMATETC, TYMED_HGLOBAL};
use windows::Win32::System::Ole::*;
use windows::Win32::System::SystemServices::{MK_LBUTTON, MK_RBUTTON, MODIFIERKEYS_FLAGS};
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{
    BHID_DataObject, DragQueryFileW, SHCreateShellItemArrayFromIDLists, SHDoDragDrop, SHParseDisplayName, HDROP,
};
use windows::Win32::UI::WindowsAndMessaging::{KillTimer, SetTimer};

thread_local! {
    /// ce qui fait vivre le dock pendant qu'OLE tient la souris
    static TICK: Cell<Option<*mut dyn FnMut()>> = const { Cell::new(None) };
    /// le glisser en cours part du dock : il ne s'y dépose pas
    static OWN: Cell<bool> = const { Cell::new(false) };
}

const HDROP_FORMAT: FORMATETC = FORMATETC {
    cfFormat: CF_HDROP.0,
    ptd: std::ptr::null_mut(),
    dwAspect: DVASPECT_CONTENT.0,
    lindex: -1,
    tymed: TYMED_HGLOBAL.0 as u32,
};

#[implement(IDropTarget)]
struct Target {
    feed: Feed,
    /// fenêtre du dock : les positions envoyées sont les siennes
    dock: isize,
    at: Mutex<(i32, i32)>,
    /// ce qui survole porte des fichiers
    files: AtomicBool,
}

fn has_files(d: Option<&IDataObject>) -> bool {
    d.is_some_and(|d| unsafe { d.QueryGetData(&HDROP_FORMAT) }.is_ok())
}

/// Chemins d'un dépôt de l'Explorateur.
fn paths(d: &IDataObject) -> Vec<std::path::PathBuf> {
    let mut out = Vec::new();
    unsafe {
        let Ok(mut m) = d.GetData(&HDROP_FORMAT) else { return out };
        let drop = HDROP(m.u.hGlobal.0);
        let n = DragQueryFileW(drop, u32::MAX, None);
        for i in 0..n.min(64) {
            let len = DragQueryFileW(drop, i, None) as usize;
            let mut buf = vec![0u16; len + 1];
            let got = DragQueryFileW(drop, i, Some(&mut buf)) as usize;
            out.push(String::from_utf16_lossy(&buf[..got]).into());
        }
        ReleaseStgMedium(&mut m);
    }
    out
}

impl Target {
    /// Position dans la fenêtre du dock.
    fn place(&self, p: &POINTL) -> (i32, i32) {
        let mut p = POINT { x: p.x, y: p.y };
        unsafe {
            let _ = ScreenToClient(HWND(self.dock as _), &mut p);
        }
        (p.x, p.y)
    }
}

impl IDropTarget_Impl for Target_Impl {
    fn DragEnter(&self, d: Ref<IDataObject>, _: MODIFIERKEYS_FLAGS, p: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        let files = !OWN.get() && has_files(d.as_ref());
        self.files.store(files, Relaxed);
        if files {
            self.feed.send(News::Dropping(true));
        }
        self.DragOver(MODIFIERKEYS_FLAGS(0), p, effect)
    }
    fn DragOver(&self, _: MODIFIERKEYS_FLAGS, p: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        let at = self.place(p);
        let moved = self.at.lock().is_ok_and(|mut old| std::mem::replace(&mut *old, at) != at);
        if self.files.load(Relaxed) && moved {
            self.feed.send(News::DragAt(at.0, at.1));
        }
        if !effect.is_null() {
            unsafe { *effect = if self.files.load(Relaxed) { DROPEFFECT_COPY } else { DROPEFFECT_NONE } };
        }
        Ok(())
    }
    fn DragLeave(&self) -> Result<()> {
        if self.files.swap(false, Relaxed) {
            self.feed.send(News::Dropping(false));
        }
        Ok(())
    }
    fn Drop(&self, d: Ref<IDataObject>, _: MODIFIERKEYS_FLAGS, p: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        let _ = self.DragLeave();
        let list = if OWN.get() { Vec::new() } else { d.as_ref().map(paths).unwrap_or_default() };
        if !effect.is_null() {
            unsafe { *effect = if list.is_empty() { DROPEFFECT_NONE } else { DROPEFFECT_COPY } };
        }
        if !list.is_empty() {
            self.feed.send(News::Dropped(list, self.place(p)));
        }
        Ok(())
    }
}

/// À appeler une fois, sur le fil de la fenêtre (OLE y est initialisé en mono-fil).
pub fn accept(dock: HWND, band: HWND, feed: &Feed) {
    unsafe {
        let _ = OleInitialize(None);
        for h in [dock, band] {
            let (dock, at) = (dock.0 as isize, Mutex::new((i32::MIN, 0)));
            let t: IDropTarget = Target { feed: feed.clone(), dock, at, files: Default::default() }.into();
            let _ = RegisterDragDrop(h, &t);
        }
    }
}

pub fn stop(dock: HWND, band: HWND) {
    unsafe {
        let _ = RevokeDragDrop(dock);
        let _ = RevokeDragDrop(band);
        OleUninitialize();
    }
}

// ------------------------------------------------------------------ hors du dock

fn tick() {
    // Retiré le temps de l'appel : un message traité pendant ce temps ne peut pas le rappeler.
    if let Some(t) = TICK.take() {
        // Sûr : le pointeur n'est posé que pendant `drag_out`, sur ce fil, et vise une fonction qui y vit encore.
        unsafe { (*t)() };
        TICK.set(Some(t));
    }
}

extern "system" fn on_timer(_: HWND, _: u32, _: usize, _: u32) {
    tick();
}

#[implement(IDropSource)]
struct Source;

impl IDropSource_Impl for Source_Impl {
    fn QueryContinueDrag(&self, escape: BOOL, keys: MODIFIERKEYS_FLAGS) -> HRESULT {
        tick();
        if escape.as_bool() || keys.contains(MK_RBUTTON) {
            DRAGDROP_S_CANCEL
        } else if !keys.contains(MK_LBUTTON) {
            DRAGDROP_S_DROP
        } else {
            S_OK
        }
    }
    fn GiveFeedback(&self, _: DROPEFFECT) -> HRESULT {
        DRAGDROP_S_USEDEFAULTCURSORS
    }
}

/// Ces fichiers tels que l'Explorateur les donnerait, de dossiers différents si besoin.
fn data(paths: &[PathBuf]) -> Result<IDataObject> {
    unsafe {
        let mut ids: Vec<*const ITEMIDLIST> = Vec::new();
        for p in paths {
            let name: Vec<u16> = p.as_os_str().encode_wide().chain([0]).collect();
            let mut id = std::ptr::null_mut();
            if SHParseDisplayName(PCWSTR(name.as_ptr()), None, &mut id, 0, None).is_ok() {
                ids.push(id);
            }
        }
        let d = SHCreateShellItemArrayFromIDLists(&ids).and_then(|a| a.BindToHandler(None, &BHID_DataObject));
        ids.iter().for_each(|i| CoTaskMemFree(Some(*i as _)));
        d
    }
}

/// Emporte ces fichiers avec la souris, jusqu'au relâchement. Seulement copier ou faire un raccourci : l'original
/// reste à sa place. Vrai s'ils ont été déposés quelque part.
pub fn drag_out(hwnd: HWND, paths: &[PathBuf], each: &mut dyn FnMut()) -> bool {
    let Ok(d) = data(paths) else { return false };
    let each: *mut (dyn FnMut() + '_) = each;
    // Seule la durée de vie change ; TICK est vidé avant de rendre la main.
    TICK.set(Some(unsafe { std::mem::transmute::<*mut (dyn FnMut() + '_), *mut (dyn FnMut() + 'static)>(each) }));
    OWN.set(true);
    let source: IDropSource = Source.into();
    let done = unsafe {
        // Souris immobile, OLE n'appelle plus la source : la minuterie garde l'animation du dock en route.
        let timer = SetTimer(None, 0, 15, Some(on_timer));
        let done = SHDoDragDrop(Some(hwnd), &d, &source, DROPEFFECT_COPY | DROPEFFECT_LINK);
        let _ = KillTimer(None, timer);
        done
    };
    OWN.set(false);
    TICK.set(None);
    done.is_ok_and(|e| e != DROPEFFECT_NONE)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ce que le dock donne à une autre appli se relit comme un dépôt de l'Explorateur.
    #[test]
    fn fichiers_de_dossiers_differents() {
        let dir = std::env::temp_dir().join(format!("aeria-glisser-{}", std::process::id()));
        let files = [dir.join("Été à la mer.txt"), dir.join("sous").join("b.png"), dir.join("sous")];
        std::fs::create_dir_all(&files[2]).unwrap();
        files[..2].iter().for_each(|f| std::fs::write(f, "x").unwrap());
        let full = |p: &PathBuf| std::fs::canonicalize(p).unwrap();
        unsafe { OleInitialize(None).unwrap() };
        let d = data(&files).unwrap();
        assert!(has_files(Some(&d)));
        assert_eq!(paths(&d).iter().map(full).collect::<Vec<_>>(), files.iter().map(full).collect::<Vec<_>>());
        drop(d);
        unsafe { OleUninitialize() };
        let _ = std::fs::remove_dir_all(&dir);
    }
}
