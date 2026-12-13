//! Fichiers glissés sur le dock : un `IDropTarget` OLE sur la fenêtre. Pendant le
//! survol le dock montre l'indice « Dépose le fichier… » ; au dépôt les fichiers rejoignent la conversation.

use crate::feed::{Feed, News};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use windows::core::*;
use windows::Win32::Foundation::{HWND, POINTL};
use windows::Win32::System::Com::{IDataObject, DVASPECT_CONTENT, FORMATETC, TYMED_HGLOBAL};
use windows::Win32::System::Ole::*;
use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
use windows::Win32::UI::Shell::{DragQueryFileW, HDROP};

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

impl IDropTarget_Impl for Target_Impl {
    fn DragEnter(&self, d: Ref<IDataObject>, _: MODIFIERKEYS_FLAGS, _: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        let files = has_files(d.as_ref());
        self.files.store(files, Relaxed);
        if files {
            self.feed.send(News::Dropping(true));
        }
        self.DragOver(MODIFIERKEYS_FLAGS(0), &POINTL::default(), effect)
    }
    fn DragOver(&self, _: MODIFIERKEYS_FLAGS, _: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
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
    fn Drop(&self, d: Ref<IDataObject>, _: MODIFIERKEYS_FLAGS, _: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        let _ = self.DragLeave();
        let list = d.as_ref().map(paths).unwrap_or_default();
        if !effect.is_null() {
            unsafe { *effect = if list.is_empty() { DROPEFFECT_NONE } else { DROPEFFECT_COPY } };
        }
        if !list.is_empty() {
            self.feed.send(News::Dropped);
            // Lire les fichiers peut prendre un moment : pas sur le fil de la fenêtre.
            let feed = self.feed.clone();
            std::thread::spawn(move || feed.send(News::Files(crate::pc::read_files(&list))));
        }
        Ok(())
    }
}

/// À appeler une fois, sur le fil de la fenêtre (OLE y est initialisé en mono-fil).
pub fn accept(hwnd: HWND, feed: &Feed) {
    unsafe {
        let _ = OleInitialize(None);
        let t: IDropTarget = Target { feed: feed.clone(), files: Default::default() }.into();
        let _ = RegisterDragDrop(hwnd, &t);
    }
}

pub fn stop(hwnd: HWND) {
    unsafe {
        let _ = RevokeDragDrop(hwnd);
        OleUninitialize();
    }
}
