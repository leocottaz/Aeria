//! Capture de l'écran où se trouve le dock, sans le dock.

use crate::chat::attach::base64;
use crate::chat::Shot;
use crate::engine::work_dir;
use crate::feed::{Feed, News};
use crate::gfx::image::{jpeg, Image};
#[cfg(windows)]
use std::time::Duration;
#[cfg(windows)]
use windows::Win32::{
    Foundation::HWND,
    Graphics::Gdi::*,
    System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED},
    UI::WindowsAndMessaging::*,
};

/// L'API réduit de toute façon au-delà.
const MAX_SIDE: i32 = 1568;

/// `file` : la capture est aussi écrite dans le dossier que Claude Code peut lire.
#[cfg(windows)]
pub fn capture(feed: &Feed, id: u64, file: bool, dock: isize) {
    let feed = feed.clone();
    std::thread::spawn(move || {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        let img = if crate::store::trial() { Some(demo()) } else { unsafe { grab(HWND(dock as _)) } };
        finish(&feed, id, file, img.ok_or("La capture d'écran a échoué.".into()));
        unsafe { CoUninitialize() };
    });
}

/// Linux : la capture se fait sur le fil de GTK, un peu plus tard (le temps d'effacer le dock) ; le reste sur un
/// fil de fond.
#[cfg(not(windows))]
pub fn capture(feed: &Feed, id: u64, file: bool, dock: isize) {
    let feed = feed.clone();
    let done = move |img| drop(std::thread::spawn(move || finish(&feed, id, file, img)));
    if crate::store::trial() {
        return done(Ok(demo()));
    }
    linux::grab_later(dock, Box::new(done));
}

/// Image compressée, miniature et fichier éventuel, puis réponse au dock.
fn finish(feed: &Feed, id: u64, file: bool, img: Result<Image, String>) {
    let shot = img.and_then(|img| {
        let fail = || "La capture d'écran a échoué.".to_string();
        let bytes = jpeg(&img).map_err(|_| fail())?;
        let name = if file { save(&bytes).ok_or_else(fail)? } else { String::new() };
        Ok(Shot { thumb: preview(&img), data: if file { String::new() } else { base64(&bytes) }, file: name })
    });
    feed.send(News::Shot(id, shot));
}

/// Image montrée dans la conversation, en petit.
fn preview(img: &Image) -> Image {
    shrink(img, 480)
}

/// Image ramenée à `W` px de large au plus (moyenne des pixels couverts).
#[allow(non_snake_case)]
fn shrink(img: &Image, W: usize) -> Image {
    if img.w <= W {
        return img.clone();
    }
    let h = (img.h * W / img.w).max(1);
    let k = img.w as f32 / W as f32;
    let mut px = Vec::with_capacity(W * h * 4);
    for y in 0..h {
        for x in 0..W {
            let (x0, y0) = ((x as f32 * k) as usize, (y as f32 * k) as usize);
            let (x1, y1) = ((((x + 1) as f32 * k) as usize).clamp(x0 + 1, img.w), (((y + 1) as f32 * k) as usize).clamp(y0 + 1, img.h));
            let mut sum = [0u32; 4];
            for sy in y0.min(img.h - 1)..y1 {
                for p in img.px[(sy * img.w + x0) * 4..(sy * img.w + x1) * 4].chunks_exact(4) {
                    sum.iter_mut().zip(p).for_each(|(s, v)| *s += *v as u32);
                }
            }
            let n = ((x1 - x0) * (y1 - y0.min(img.h - 1))).max(1) as u32;
            px.extend(sum.map(|v| (v / n) as u8));
        }
    }
    Image::new(W, h, px)
}

#[cfg(windows)]
unsafe fn grab(dock: HWND) -> Option<Image> {
    let mut mi = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    if !GetMonitorInfoW(MonitorFromWindow(dock, MONITOR_DEFAULTTONEAREST), &mut mi).as_bool() {
        return None;
    }
    let r = mi.rcMonitor;
    let (w, h) = (r.right - r.left, r.bottom - r.top);
    let k = (MAX_SIDE as f64 / w.max(h).max(1) as f64).min(1.0);
    let (tw, th) = (((w as f64 * k) as i32).max(1), ((h as f64 * k) as i32).max(1));

    // Le dock reste affiché pour l'utilisateur mais n'entre pas dans la capture.
    let hidden = SetWindowDisplayAffinity(dock, WDA_EXCLUDEFROMCAPTURE).is_ok();
    if hidden {
        std::thread::sleep(Duration::from_millis(90)); // le temps que Windows l'applique
    }
    let screen = GetDC(None);
    let mem = CreateCompatibleDC(Some(screen));
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: tw,
            biHeight: -th,
            biPlanes: 1,
            biBitCount: 32,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits = std::ptr::null_mut();
    let bmp = CreateDIBSection(Some(mem), &info, DIB_RGB_COLORS, &mut bits, None, 0);
    let out = bmp.ok().and_then(|bmp| {
        let old = SelectObject(mem, bmp.into());
        SetStretchBltMode(mem, HALFTONE);
        let _ = SetBrushOrgEx(mem, 0, 0, None);
        let rop = ROP_CODE(SRCCOPY.0 | CAPTUREBLT.0);
        let done = StretchBlt(mem, 0, 0, tw, th, Some(screen), r.left, r.top, w, h, rop).as_bool();
        let _ = GdiFlush();
        let img = (done && !bits.is_null()).then(|| {
            let mut px = std::slice::from_raw_parts(bits as *const u8, (tw * th * 4) as usize).to_vec();
            px.chunks_exact_mut(4).for_each(|p| p[3] = 255);
            Image::new(tw as usize, th as usize, px)
        });
        SelectObject(mem, old);
        let _ = DeleteObject(bmp.into());
        img
    });
    let _ = DeleteDC(mem);
    ReleaseDC(None, screen);
    if hidden {
        let _ = SetWindowDisplayAffinity(dock, WDA_NONE);
    }
    out
}

/// Garde la dernière capture seulement : elle montre l'écran de l'utilisateur.
fn save(bytes: &[u8]) -> Option<String> {
    let dir = work_dir().join("screens");
    std::fs::create_dir_all(&dir).ok()?;
    for old in std::fs::read_dir(&dir).ok()?.flatten().filter(|e| e.path().extension().is_some_and(|x| x == "jpg")) {
        let _ = std::fs::remove_file(old.path());
    }
    let name = format!("screen-{}.jpg", crate::clock::now_ms());
    std::fs::write(dir.join(&name), bytes).ok()?;
    Some(format!("screens/{name}"))
}

/// Faux écran des instances d'essai.
fn demo() -> Image {
    let (w, h) = (1280, 720);
    let dot = |i: usize| {
        let (x, y) = (i % w, i / w);
        if (340..940).contains(&x) && (160..560).contains(&y) {
            if y < 196 { [90, 70, 60, 255] } else { [245, 242, 240, 255] }
        } else {
            [(120 + x * 90 / w) as u8, (60 + y * 70 / h) as u8, 40, 255]
        }
    };
    Image::new(w, h, (0..w * h).flat_map(dot).collect())
}

/// Linux : l'écran du dock par la fenêtre racine X11 (`gdk_pixbuf_get_from_window`, comme la version C++). Sous
/// Wayland, même via XWayland, la racine est vide : on le dit au lieu d'envoyer une image noire.
#[cfg(not(windows))]
mod linux {
    use super::*;
    use crate::linux::ffi::*;

    type Done = Box<dyn FnOnce(Result<Image, String>)>;

    struct Job {
        win: Obj,
        opacity: f64,
        area: GdkRectangle,
        done: Done,
    }

    /// Rend le dock transparent, puis capture son écran un peu plus tard.
    pub fn grab_later(dock: isize, done: Done) {
        unsafe {
            let win = dock as Obj;
            let gw = gtk_widget_get_window(win);
            let (mut x, mut y) = (0, 0);
            if !gw.is_null() {
                gdk_window_get_origin(gw, &mut x, &mut y);
            }
            let m = gdk_display_get_monitor_at_point(gdk_display_get_default(), x, y);
            let mut area = GdkRectangle { x: 0, y: 0, width: 0, height: 0 };
            if m.is_null() {
                return done(Err("La capture d'écran a échoué.".into()));
            }
            gdk_monitor_get_geometry(m, &mut area);
            let opacity = gtk_widget_get_opacity(win);
            gtk_widget_set_opacity(win, 0.0);
            let job = Box::new(Job { win, opacity, area, done });
            g_timeout_add(120, run, Box::into_raw(job) as gpointer);
        }
    }

    extern "C" fn run(data: gpointer) -> gboolean {
        let job = unsafe { Box::from_raw(data as *mut Job) };
        let img = unsafe {
            let a = job.area;
            let shot = gdk_pixbuf_get_from_window(gdk_get_default_root_window(), a.x, a.y, a.width, a.height);
            gtk_widget_set_opacity(job.win, job.opacity); // le dock revient
            read(shot)
        };
        (job.done)(img);
        0
    }

    /// Pixbuf RVB(A) → image BGRA réduite à `MAX_SIDE` ; l'erreur dit pourquoi.
    unsafe fn read(p: Obj) -> Result<Image, String> {
        if p.is_null() {
            return Err("La capture d'écran a échoué.".into());
        }
        let (w, h) = (gdk_pixbuf_get_width(p), gdk_pixbuf_get_height(p));
        let k = (MAX_SIDE as f64 / w.max(h).max(1) as f64).min(1.0);
        let (tw, th) = (((w as f64 * k) as i32).max(1), ((h as f64 * k) as i32).max(1));
        let small = if k < 1.0 { gdk_pixbuf_scale_simple(p, tw, th, 2) } else { g_object_ref(p) }; // BILINEAR
        g_object_unref(p);
        if small.is_null() {
            return Err("La capture d'écran a échoué.".into());
        }
        let (stride, n) = (gdk_pixbuf_get_rowstride(small) as usize, gdk_pixbuf_get_n_channels(small) as usize);
        let data = std::slice::from_raw_parts(gdk_pixbuf_get_pixels(small), stride * (th as usize - 1) + tw as usize * n);
        let mut px = Vec::with_capacity((tw * th * 4) as usize);
        let mut lit = false;
        for y in 0..th as usize {
            for p in data[y * stride..y * stride + tw as usize * n].chunks_exact(n) {
                lit |= p[0] > 8 || p[1] > 8 || p[2] > 8;
                px.extend([p[2], p[1], p[0], 255]);
            }
        }
        g_object_unref(small);
        if !lit {
            return Err("Capture d'écran impossible sous Wayland : l'écran n'est lisible que sous X11.".into());
        }
        Ok(Image::new(tw as usize, th as usize, px))
    }
}
