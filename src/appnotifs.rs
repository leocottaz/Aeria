//! Notifications des autres applis (Discord, mails…), relues dans Windows et montrées dans la pastille du dock
//! rangé. Éteint par défaut : rien n'est lu tant que le réglage est coupé.

use crate::feed::{self, Feed, News};
use crate::gfx::Image;
use crate::platform::wide;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;
use windows::core::{w, Interface, Result, HSTRING, PCWSTR};
use windows::Foundation::Size;
use windows::Win32::Foundation::SIZE;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::WinRT::{RoInitialize, RO_INIT_MULTITHREADED};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::UI::Notifications::Management::{UserNotificationListener, UserNotificationListenerAccessStatus};
use windows::UI::Notifications::{NotificationKinds, UserNotification};

const LOGO: usize = 64;

#[derive(Clone, Default)]
pub struct Note {
    pub app: String,
    pub title: String,
    pub text: String,
    pub icon: Option<Image>,
    /// identifiant de l'appli, pour la rouvrir au clic ; vide si inconnu
    pub aumid: String,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Status {
    Allowed,
    Denied,
    Unsupported,
}

/// Texte sans retours à la ligne, `max` caractères au plus.
fn tidy(s: Result<HSTRING>, max: usize) -> String {
    let s = s.map(|s| s.to_string_lossy()).unwrap_or_default().replace(['\r', '\n', '\t'], " ");
    match s.char_indices().nth(max) {
        Some((i, _)) => format!("{}…", &s[..i]),
        None => s,
    }
}

#[derive(Default)]
pub struct Watch {
    /// change à chaque démarrage ou arrêt : l'ancien fil s'arrête
    turn: Arc<AtomicU64>,
    on: bool,
}

impl Watch {
    pub fn set(&mut self, on: bool, feed: &Feed) {
        if on == self.on {
            return;
        }
        self.on = on;
        let mine = self.turn.fetch_add(1, Ordering::Relaxed) + 1;
        if on {
            let (turn, feed) = (self.turn.clone(), feed.clone());
            std::thread::spawn(move || {
                let live = || turn.load(Ordering::Relaxed) == mine;
                if crate::store::trial() { demo(&feed) } else { run(&feed, &live) }
            });
        }
    }
}

fn run(feed: &Feed, live: &dyn Fn() -> bool) {
    let _ = unsafe { RoInitialize(RO_INIT_MULTITHREADED) };
    let Ok(listener) = UserNotificationListener::Current() else {
        return feed.send(News::AppStatus(Status::Unsupported));
    };
    let allowed = UserNotificationListenerAccessStatus::Allowed;
    // Pas encore autorisé : Windows pose la question à l'utilisateur.
    let ok = listener.GetAccessStatus().is_ok_and(|s| s == allowed)
        || feed::wait(listener.RequestAccessAsync(), 30_000).is_some_and(|s| s == allowed);
    if !live() {
        return;
    }
    feed.send(News::AppStatus(if ok { Status::Allowed } else { Status::Denied }));
    if !ok {
        return;
    }
    let list = || {
        let all = feed::wait(listener.GetNotificationsAsync(NotificationKinds::Toast), 4000)?;
        Some(all.into_iter().filter_map(|n| Some((n.Id().ok()?, n))).collect::<Vec<_>>())
    };
    let mut icons = HashMap::new();
    // Ce qui est déjà là n'est pas rejoué.
    let mut seen: HashSet<u32> = list().unwrap_or_default().iter().map(|n| n.0).collect();
    loop {
        for _ in 0..15 {
            std::thread::sleep(Duration::from_millis(100));
            if !live() {
                return;
            }
        }
        let Some(all) = list() else { continue };
        let mut fresh: Vec<_> = all.iter().filter(|n| !seen.contains(&n.0)).collect();
        fresh.sort_by_key(|n| n.0);
        for (_, n) in &fresh[fresh.len().saturating_sub(3)..] {
            // Une rafale : les trois dernières suffisent.
            let note = read(n, &mut icons);
            if !note.title.is_empty() || !note.text.is_empty() {
                feed.send(News::App(note));
            }
        }
        seen = all.iter().map(|n| n.0).collect();
    }
}

fn read(n: &UserNotification, icons: &mut HashMap<String, Option<Image>>) -> Note {
    let mut out = Note::default();
    if let Ok(info) = n.AppInfo() {
        out.aumid = info.AppUserModelId().map(|s| s.to_string_lossy()).unwrap_or_default();
        if let Ok(d) = info.DisplayInfo() {
            out.app = tidy(d.DisplayName(), 60);
            let logo = || {
                let file = d.GetLogo(Size { Width: 64.0, Height: 64.0 }).ok().and_then(|r| feed::bytes(&r.cast().ok()?, 200 << 10));
                file.and_then(|f| Image::decode(&f, LOGO, |_| None)).or_else(|| shell_icon(&out.aumid))
            };
            out.icon = icons.entry(out.app.clone()).or_insert_with(logo).clone();
        }
    }
    // Modèle « ToastGeneric » : le premier texte est le titre, les suivants le corps.
    let texts = n.Notification().and_then(|n| n.Visual()).and_then(|v| v.GetBinding(&HSTRING::from("ToastGeneric")));
    if let Ok(texts) = texts.and_then(|b| b.GetTextElements()) {
        let mut all = texts.into_iter().take(4).map(|t| tidy(t.Text(), 160)).filter(|t| !t.is_empty());
        out.title = all.next().unwrap_or_default();
        out.text = all.collect::<Vec<_>>().join(" ");
    }
    out
}

/// Les applis classiques (navigateurs…) n'ont pas de logo côté WinRT : on prend celui du menu Démarrer.
fn shell_icon(aumid: &str) -> Option<Image> {
    if aumid.is_empty() {
        return None;
    }
    let path = wide(&format!("shell:AppsFolder\\{aumid}"));
    unsafe {
        let item: IShellItemImageFactory = SHCreateItemFromParsingName(PCWSTR(path.as_ptr()), None).ok()?;
        let side = LOGO as i32;
        let bmp = item.GetImage(SIZE { cx: side, cy: side }, SIIGBF_ICONONLY | SIIGBF_BIGGERSIZEOK).ok()?;
        let out = bitmap(bmp);
        let _ = DeleteObject(bmp.into());
        let i = out?;
        let side = i.w.min(i.h);
        Some(i.part((i.w - side) / 2, (i.h - side) / 2, side, LOGO))
    }
}

unsafe fn bitmap(bmp: HBITMAP) -> Option<Image> {
    let mut b = BITMAP::default();
    GetObjectW(bmp.into(), size_of::<BITMAP>() as i32, Some(&mut b as *mut _ as _));
    let (w, h) = (b.bmWidth, b.bmHeight);
    if !(1..=512).contains(&w) || !(1..=512).contains(&h) {
        return None;
    }
    let mut info = BITMAPINFO::default();
    info.bmiHeader = BITMAPINFOHEADER {
        biSize: size_of::<BITMAPINFOHEADER>() as u32,
        biWidth: w,
        biHeight: -h, // de haut en bas
        biPlanes: 1,
        biBitCount: 32,
        ..Default::default()
    };
    let mut px = vec![0u8; (w * h * 4) as usize];
    let dc = GetDC(None);
    let rows = GetDIBits(dc, bmp, 0, h as u32, Some(px.as_mut_ptr() as _), &mut info, DIB_RGB_COLORS);
    ReleaseDC(None, dc);
    if rows != h {
        return None;
    }
    if px.iter().skip(3).step_by(4).all(|a| *a == 0) {
        px.iter_mut().skip(3).step_by(4).for_each(|a| *a = 255); // icône sans transparence
    }
    Some(Image::new(w as usize, h as usize, px))
}

/// Ouvre (ou ramène au premier plan) l'appli, comme depuis le menu Démarrer. `aumid` vient toujours de Windows.
pub fn open_app(aumid: &str) {
    open(&format!("shell:AppsFolder\\{aumid}"));
}

/// Ouvre une adresse avec l'appli prévue par Windows. Jamais dans une instance d'essai.
pub fn open(target: &str) {
    if crate::store::trial() {
        return;
    }
    let t = wide(target);
    unsafe {
        ShellExecuteW(None, w!("open"), PCWSTR(t.as_ptr()), None, None, SW_SHOWNORMAL);
    }
}

/// Instance d'essai : une notification inventée, aucune vraie n'est lue.
fn demo(feed: &Feed) {
    feed.send(News::AppStatus(Status::Allowed));
    std::thread::sleep(Duration::from_millis(6000));
    feed.send(News::App(demo_note()));
}

pub fn demo_note() -> Note {
    Note {
        app: "Messagerie".into(),
        title: "Camille (exemple)".into(),
        text: "On se retrouve à 18 h devant la gare, pense à prendre les billets".into(),
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn textes_raccourcis() {
        assert_eq!(tidy(Ok("a\r\nb".into()), 10), "a  b");
        assert_eq!(tidy(Ok("éèà😀x".into()), 4), "éèà😀…");
    }
}
