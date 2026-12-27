//! Aeria, dock en verre natif (Direct2D sous Windows, Cairo sous Linux).
//! Point d'entrée : instance unique puis boucle de messages. Vue d'ensemble : README.md.
#![cfg_attr(all(windows, not(feature = "shot")), windows_subsystem = "windows")]
// Sous Linux, quelques morceaux propres à Windows (Spotify, barre des tâches, import des clés…) restent inutilisés.
#![cfg_attr(not(windows), allow(dead_code))]

mod address;
#[cfg_attr(not(windows), path = "linux/appnotifs.rs")]
mod appnotifs;
mod calc;
mod chat;
mod clock;
mod dock;
#[cfg(windows)]
mod drop;
mod shelf;
mod sha256;
mod updater;
mod voice;
mod engine;
mod feed;
mod friends;
mod gfx;
#[cfg_attr(not(windows), path = "linux/http.rs")]
mod http;
mod icons;
mod keys;
mod logo;
mod lyrics;
mod media;
mod model;
mod modes;
mod note;
mod offer;
mod pc;
#[cfg_attr(not(windows), path = "linux/platform.rs")]
mod platform;
mod pass;
mod photo;
mod review;
mod screen;
#[cfg(feature = "shot")]
mod shot;
mod sound;
mod stop;
mod relay;
mod remote;
mod store;
mod sync;
mod ui;
mod when;
mod write;
#[cfg_attr(not(windows), path = "linux/window.rs")]
mod window;
#[cfg(not(windows))]
mod linux {
    pub mod ffi;
}

#[cfg(windows)]
use windows::{
    core::w,
    Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS, LPARAM, WPARAM},
    Win32::System::Threading::CreateMutexW,
    Win32::UI::HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2},
    Win32::UI::WindowsAndMessaging::{AllowSetForegroundWindow, FindWindowW, PostMessageW, ASFW_ANY},
};

fn main() {
    #[cfg(feature = "shot")]
    if let Some(dir) = std::env::args().nth(1) {
        return shot::run(&dir);
    }
    #[cfg(not(windows))]
    if !window::single_instance(store::trial()) {
        return;
    }
    #[cfg(windows)]
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        // Une seule instance : la seconde demande à la première d'ouvrir le panneau.
        let mutex = if store::trial() { w!("Local\\Aeria.Native.Trial") } else { w!("Local\\Aeria.Native.SingleInstance") };
        let _single = CreateMutexW(None, true, mutex);
        if GetLastError() == ERROR_ALREADY_EXISTS {
            if let Ok(other) = FindWindowW(window::class(), None) {
                let _ = AllowSetForegroundWindow(ASFW_ANY);
                let _ = PostMessageW(Some(other), window::WM_SUMMON, WPARAM(0), LPARAM(0));
            }
            return;
        }
    }
    let ui = ui::Ui::new(model::Model::load(store::Store::open()));
    match dock::Dock::new(ui) {
        Ok(d) => {
            d.run();
            // Linux, après une mise à jour : la nouvelle version prend la place de ce processus.
            updater::relaunch();
        }
        Err(e) => eprintln!("Impossible de créer la fenêtre : {e}"),
    }
}
