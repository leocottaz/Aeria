//! Image où l'on dessine : mémoire partagée entre GDI (qui l'affiche) et Direct2D (qui y écrit directement).
//! Direct2D n'a ainsi ni image intermédiaire ni calque, qui coûtaient chacun la taille du panneau.

use std::ffi::c_void;
use std::sync::atomic::{AtomicUsize, Ordering};
use windows::core::*;
use windows::Win32::Foundation::{E_INVALIDARG, E_NOTIMPL, RECT};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Graphics::Imaging::*;

/// Bitmap BGRA prémultiplié en mémoire, avec son contexte GDI (pour `UpdateLayeredWindow`).
pub struct Surface {
    pub dc: HDC,
    bmp: HBITMAP,
    old: HGDIOBJ,
    bits: *mut u8,
    /// distingue deux surfaces qui se succèdent à la même adresse
    pub(super) id: usize,
    pub w: i32,
    pub h: i32,
}

impl Surface {
    pub fn new(w: i32, h: i32) -> Result<Surface> {
        static NEXT: AtomicUsize = AtomicUsize::new(1);
        // Largeur arrondie au multiple de 4 pixels : avec un pas de ligne qui n'est pas multiple de 16 octets,
        // Direct2D recopie toute l'image à chaque BeginDraw/EndDraw (2,4 ms au lieu de 0,2 pour 1205 px de large).
        let (w, h) = ((w.max(1) + 3) & !3, h.max(1));
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        unsafe {
            let dc = CreateCompatibleDC(None);
            let mut bits: *mut c_void = std::ptr::null_mut();
            let bmp = match CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0) {
                Ok(b) => b,
                Err(e) => {
                    let _ = DeleteDC(dc);
                    return Err(e);
                }
            };
            let old = SelectObject(dc, bmp.into());
            Ok(Surface { dc, bmp, old, bits: bits as *mut u8, id: NEXT.fetch_add(1, Ordering::Relaxed), w, h })
        }
    }

    /// Pixels BGRA prémultipliés, ligne par ligne.
    #[cfg(any(test, feature = "shot"))]
    pub fn pixels(&self) -> &[u8] {
        unsafe { std::slice::from_raw_parts(self.bits, (self.w * self.h * 4) as usize) }
    }

    pub(super) fn raw(&self) -> Raw {
        Raw { bits: self.bits, w: self.w, h: self.h }
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old);
            let _ = DeleteObject(self.bmp.into());
            let _ = DeleteDC(self.dc);
        }
    }
}

/// Accès aux pixels d'une `Surface`, valable tant qu'elle existe.
#[derive(Clone, Copy)]
pub struct Raw {
    bits: *mut u8,
    pub w: i32,
    pub h: i32,
}

// SAFETY: `implement` l'exige de tout objet COM. Tout se passe sur le fil de la fenêtre (fabrique Direct2D mono-fil).
unsafe impl Send for Raw {}
unsafe impl Sync for Raw {}

/// Partie d'image mise de côté avant de dessiner, pour estomper ensuite ce qui a été dessiné par-dessus.
pub struct Saved {
    area: RECT,
    /// (ligne, opacité du dessin) ; les lignes entièrement opaques n'y sont pas
    rows: Vec<(i32, f32)>,
    px: Vec<u8>,
}

impl Raw {
    pub fn bitmap(self) -> IWICBitmap {
        Shared(self).into()
    }

    /// # Safety
    /// La surface existe encore et `y`, `x0..x1` sont dans l'image.
    unsafe fn row(&self, y: i32, x0: i32, x1: i32) -> &mut [u8] {
        let at = (y as usize * self.w as usize + x0 as usize) * 4;
        unsafe { std::slice::from_raw_parts_mut(self.bits.add(at), (x1 - x0) as usize * 4) }
    }

    /// # Safety
    /// La surface existe encore, et Direct2D a fini d'y écrire (`Canvas::settle`).
    pub unsafe fn save(&self, area: RECT, opacity: impl Fn(i32) -> f32) -> Saved {
        let area = RECT {
            left: area.left.max(0),
            top: area.top.max(0),
            right: area.right.min(self.w),
            bottom: area.bottom.min(self.h),
        };
        let mut s = Saved { area, rows: Vec::new(), px: Vec::new() };
        if area.right > area.left {
            s.rows = (area.top..area.bottom).map(|y| (y, opacity(y))).filter(|r| r.1 < 0.998).collect();
            s.px.reserve_exact(s.rows.len() * (area.right - area.left) as usize * 4);
            for &(y, _) in &s.rows {
                s.px.extend_from_slice(unsafe { self.row(y, area.left, area.right) });
            }
        }
        s
    }

    /// Remet en partie l'ancienne image : `ancien + (nouveau - ancien) × opacité`, soit l'opacité de groupe du CSS.
    /// # Safety
    /// Comme `save`, sur la même surface.
    pub unsafe fn blend(&self, s: &Saved) {
        let len = (s.area.right - s.area.left).max(0) as usize * 4;
        for (i, &(y, o)) in s.rows.iter().enumerate() {
            let k = (o.clamp(0.0, 1.0) * 256.0 + 0.5) as i32;
            let old = &s.px[i * len..(i + 1) * len];
            for (n, &a) in unsafe { self.row(y, s.area.left, s.area.right) }.iter_mut().zip(old) {
                *n = (a as i32 + (((*n as i32 - a as i32) * k + 128) >> 8)) as u8;
            }
        }
    }
}

/// La surface vue par Direct2D. Il ne s'en sert que pendant un dessin, quand la surface existe forcément.
#[implement(IWICBitmap)]
struct Shared(Raw);

#[implement(IWICBitmapLock)]
struct Locked(Raw);

impl IWICBitmapSource_Impl for Shared_Impl {
    fn GetSize(&self, w: *mut u32, h: *mut u32) -> Result<()> {
        unsafe { (*w, *h) = (self.0.w as u32, self.0.h as u32) };
        Ok(())
    }
    fn GetPixelFormat(&self) -> Result<GUID> {
        Ok(GUID_WICPixelFormat32bppPBGRA)
    }
    fn GetResolution(&self, x: *mut f64, y: *mut f64) -> Result<()> {
        unsafe { (*x, *y) = (96.0, 96.0) };
        Ok(())
    }
    fn CopyPalette(&self, _: Ref<IWICPalette>) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn CopyPixels(&self, _: *const WICRect, _: u32, _: u32, _: *mut u8) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
}

impl IWICBitmap_Impl for Shared_Impl {
    fn Lock(&self, r: *const WICRect, _: u32) -> Result<IWICBitmapLock> {
        let all = self.0;
        let Some(r) = (unsafe { r.as_ref() }) else { return Ok(Locked(all).into()) };
        if r.X != 0 || r.Y != 0 || r.Width != all.w || r.Height != all.h {
            return Err(E_INVALIDARG.into()); // Direct2D prend toujours l'image entière
        }
        Ok(Locked(all).into())
    }
    fn SetPalette(&self, _: Ref<IWICPalette>) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn SetResolution(&self, _: f64, _: f64) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
}

impl IWICBitmapLock_Impl for Locked_Impl {
    fn GetSize(&self, w: *mut u32, h: *mut u32) -> Result<()> {
        unsafe { (*w, *h) = (self.0.w as u32, self.0.h as u32) };
        Ok(())
    }
    fn GetStride(&self) -> Result<u32> {
        Ok(self.0.w as u32 * 4)
    }
    fn GetDataPointer(&self, size: *mut u32, data: *mut *mut u8) -> Result<()> {
        unsafe { (*size, *data) = ((self.0.w * self.0.h * 4) as u32, self.0.bits) };
        Ok(())
    }
    fn GetPixelFormat(&self) -> Result<GUID> {
        Ok(GUID_WICPixelFormat32bppPBGRA)
    }
}
