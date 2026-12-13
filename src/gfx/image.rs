//! Images reçues d'autres applis (pochettes, logos), décodées par Windows puis réduites à la taille utile.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
#[cfg(windows)]
use windows::{
    core::{w, Interface, Result},
    Win32::Graphics::Imaging::*,
    Win32::System::Com::StructuredStorage::PROPVARIANT,
    Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER, STREAM_SEEK_END, STREAM_SEEK_SET},
    Win32::UI::Shell::SHCreateMemStream,
};
#[cfg(not(windows))]
pub use linux::{jpeg, read};

/// Pixels BGRA prémultipliés. Une copie ne coûte rien ; `id` sert de clé aux caches.
#[derive(Clone)]
pub struct Image {
    pub id: usize,
    pub w: usize,
    pub h: usize,
    pub px: Arc<[u8]>,
}

impl Image {
    pub fn new(w: usize, h: usize, px: Vec<u8>) -> Image {
        static NEXT: AtomicUsize = AtomicUsize::new(1);
        debug_assert_eq!(px.len(), w * h * 4);
        Image { id: NEXT.fetch_add(1, Ordering::Relaxed), w, h, px: px.into() }
    }

    /// Décode un PNG, un JPEG… et n'en garde que le carré du milieu, réduit à `size` px au plus.
    /// COM doit être prêt sur ce fil. `crop` peut choisir une autre partie de l'image (x, y, côté).
    pub fn decode(bytes: &[u8], size: usize, crop: impl Fn(&Image) -> Option<[usize; 3]>) -> Option<Image> {
        let full = read(bytes, 4096).ok()?.0;
        let side = full.w.min(full.h);
        let [x, y, side] = crop(&full).unwrap_or([(full.w - side) / 2, (full.h - side) / 2, side]);
        Some(full.part(x, y, side, size))
    }

    /// Carré de `side` px en (`x`, `y`), ramené à `size` px au plus par moyenne des pixels couverts.
    pub fn part(&self, x: usize, y: usize, side: usize, size: usize) -> Image {
        let size = size.min(side).max(1);
        let mut out = Vec::with_capacity(size * size * 4);
        let k = side as f32 / size as f32;
        // Pixels couverts par le pixel d'arrivée `i`, et part de chacun.
        let span = |i: usize, at: usize| -> Vec<(usize, f32)> {
            let (a, b) = (i as f32 * k, (i as f32 + 1.0) * k);
            (a as usize..(b.ceil() as usize).min(side))
                .map(|p| (at + p, (b.min(p as f32 + 1.0) - a.max(p as f32)).max(0.0) / k))
                .collect()
        };
        let cols: Vec<_> = (0..size).map(|i| span(i, x)).collect();
        for j in 0..size {
            let rows = span(j, y);
            for col in &cols {
                let mut sum = [0.5f32; 4];
                for &(py, ky) in &rows {
                    for &(px, kx) in col {
                        let at = (py * self.w + px) * 4;
                        for (s, v) in sum.iter_mut().zip(&self.px[at..at + 4]) {
                            *s += *v as f32 * kx * ky;
                        }
                    }
                }
                out.extend(sum.map(|v| v.min(255.0) as u8));
            }
        }
        Image::new(size, size, out)
    }

    /// Carré du milieu, réduit à `size` px au plus.
    pub fn square(&self, size: usize) -> Image {
        let side = self.w.min(self.h);
        self.part((self.w - side) / 2, (self.h - side) / 2, side, size)
    }

    /// Tourne de `n` quarts de tour à droite.
    pub(crate) fn turn(self, n: usize) -> Image {
        let (w, h) = (self.w, self.h);
        if n == 0 {
            return self;
        }
        let (nw, nh) = if n == 2 { (w, h) } else { (h, w) };
        let mut out = Vec::with_capacity(self.px.len());
        for y in 0..nh {
            for x in 0..nw {
                let (sx, sy) = match n {
                    1 => (y, h - 1 - x),
                    2 => (w - 1 - x, h - 1 - y),
                    _ => (w - 1 - y, x),
                };
                let at = (sy * w + sx) * 4;
                out.extend_from_slice(&self.px[at..at + 4]);
            }
        }
        Image::new(nw, nh, out)
    }
}

/// Décode une image entière, réduite pour que son grand côté tienne dans `max` px, et tournée comme l'appareil photo
/// le demande. Renvoie aussi sa taille d'origine.
#[cfg(windows)]
pub fn read(bytes: &[u8], max: usize) -> Result<(Image, (usize, usize))> {
    unsafe {
        let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let stream = wic.CreateStream()?;
        stream.InitializeFromMemory(bytes)?;
        let frame = wic.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?.GetFrame(0)?;
        let (mut w, mut h) = (0, 0);
        frame.GetSize(&mut w, &mut h)?;
        if w == 0 || h == 0 || w > 30_000 || h > 30_000 {
            return Err(windows::Win32::Foundation::E_INVALIDARG.into());
        }
        let full = (w as usize, h as usize);
        let mut src: IWICBitmapSource = frame.cast()?;
        let k = max as f64 / w.max(h) as f64;
        if k < 1.0 {
            (w, h) = (((w as f64 * k).round() as u32).max(1), ((h as f64 * k).round() as u32).max(1));
            let small = wic.CreateBitmapScaler()?;
            small.Initialize(&src, w, h, WICBitmapInterpolationModeFant)?;
            src = small.cast()?;
        }
        let conv = wic.CreateFormatConverter()?;
        let (kind, none) = (WICBitmapPaletteTypeCustom, WICBitmapDitherTypeNone);
        conv.Initialize(&src, &GUID_WICPixelFormat32bppPBGRA, none, None::<&IWICPalette>, 0.0, kind)?;
        let mut px = vec![0; (w * h * 4) as usize];
        conv.CopyPixels(std::ptr::null(), w * 4, &mut px)?;
        let img = Image::new(w as usize, h as usize, px);
        Ok((img.turn(turns(&frame)), full))
    }
}

/// Quarts de tour à droite demandés par une photo (étiquette EXIF « orientation »).
#[cfg(windows)]
fn turns(frame: &IWICBitmapFrameDecode) -> usize {
    let mut v = PROPVARIANT::default();
    let found = unsafe { frame.GetMetadataQueryReader().and_then(|m| m.GetMetadataByName(w!("/app1/ifd/{ushort=274}"), &mut v)) };
    let n = found.ok().and_then(|()| u16::try_from(&v).ok());
    [(6, 1), (3, 2), (8, 3)].into_iter().find(|t| Some(t.0) == n).map_or(0, |t| t.1)
}

/// JPEG d'une image, posée sur du blanc si elle est transparente.
#[cfg(windows)]
pub fn jpeg(img: &Image) -> Result<Vec<u8>> {
    let row = (img.w * 3).div_ceil(4) * 4;
    let mut px = vec![0u8; row * img.h];
    for (i, p) in img.px.chunks_exact(4).enumerate() {
        let at = i / img.w * row + i % img.w * 3;
        for k in 0..3 {
            px[at + k] = p[k].saturating_add(255 - p[3]);
        }
    }
    unsafe {
        let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let mem = SHCreateMemStream(None).ok_or(windows::Win32::Foundation::E_OUTOFMEMORY)?;
        let enc = wic.CreateEncoder(&GUID_ContainerFormatJpeg, std::ptr::null())?;
        enc.Initialize(&mem, WICBitmapEncoderNoCache)?;
        let mut frame = None;
        enc.CreateNewFrame(&mut frame, std::ptr::null_mut())?;
        let frame = frame.ok_or(windows::Win32::Foundation::E_FAIL)?;
        frame.Initialize(None)?;
        frame.SetSize(img.w as u32, img.h as u32)?;
        let mut format = GUID_WICPixelFormat24bppBGR;
        frame.SetPixelFormat(&mut format)?;
        frame.WritePixels(img.h as u32, row as u32, &px)?;
        frame.Commit()?;
        enc.Commit()?;
        let mut size = 0;
        mem.Seek(0, STREAM_SEEK_END, Some(&mut size))?;
        mem.Seek(0, STREAM_SEEK_SET, None)?;
        let mut out = vec![0; size as usize];
        mem.Read(out.as_mut_ptr() as _, size as u32, None).ok()?;
        Ok(out)
    }
}

/// Linux : décodage et JPEG par gdk-pixbuf.
#[cfg(not(windows))]
mod linux {
    use super::Image;
    use crate::linux::ffi::*;

    pub type Result<T> = std::result::Result<T, String>;

    unsafe fn error(e: *mut GError) -> String {
        if e.is_null() {
            return "image illisible".into();
        }
        let m = text((*e).message);
        g_error_free(e);
        m
    }

    /// Décode une image entière, réduite pour que son grand côté tienne dans `max` px, et tournée comme l'appareil
    /// photo le demande. Renvoie aussi sa taille d'origine.
    pub fn read(bytes: &[u8], max: usize) -> Result<(Image, (usize, usize))> {
        unsafe {
            let loader = gdk_pixbuf_loader_new();
            let mut err = std::ptr::null_mut();
            let ok = gdk_pixbuf_loader_write(loader, bytes.as_ptr(), bytes.len(), &mut err) != 0;
            let closed = gdk_pixbuf_loader_close(loader, if ok { &mut err } else { std::ptr::null_mut() }) != 0;
            if !ok || !closed {
                g_object_unref(loader);
                return Err(error(err));
            }
            let raw = gdk_pixbuf_loader_get_pixbuf(loader);
            if raw.is_null() {
                g_object_unref(loader);
                return Err("image vide".into());
            }
            let full = gdk_pixbuf_apply_embedded_orientation(raw);
            g_object_unref(loader);
            let (w, h) = (gdk_pixbuf_get_width(full), gdk_pixbuf_get_height(full));
            if w <= 0 || h <= 0 || w > 30_000 || h > 30_000 {
                g_object_unref(full);
                return Err("taille invalide".into());
            }
            let size = (w as usize, h as usize);
            let k = max as f64 / w.max(h) as f64;
            let pb = if k < 1.0 {
                let (nw, nh) = (((w as f64 * k).round() as i32).max(1), ((h as f64 * k).round() as i32).max(1));
                let small = gdk_pixbuf_scale_simple(full, nw, nh, 3); // GDK_INTERP_HYPER
                g_object_unref(full);
                small
            } else {
                full
            };
            let (w, h) = (gdk_pixbuf_get_width(pb) as usize, gdk_pixbuf_get_height(pb) as usize);
            let (stride, n, alpha) = (gdk_pixbuf_get_rowstride(pb) as usize, gdk_pixbuf_get_n_channels(pb) as usize, gdk_pixbuf_get_has_alpha(pb) != 0);
            let src = gdk_pixbuf_get_pixels(pb);
            let mut px = Vec::with_capacity(w * h * 4);
            for y in 0..h {
                let row = std::slice::from_raw_parts(src.add(y * stride), w * n);
                for p in row.chunks_exact(n) {
                    let a = if alpha { p[3] as u32 } else { 255 };
                    let m = |v: u8| ((v as u32 * a + 127) / 255) as u8;
                    px.extend([m(p[2]), m(p[1]), m(p[0]), a as u8]);
                }
            }
            g_object_unref(pb);
            Ok((Image::new(w, h, px), size))
        }
    }

    /// JPEG d'une image, posée sur du blanc si elle est transparente.
    pub fn jpeg(img: &Image) -> Result<Vec<u8>> {
        let mut rgb = Vec::with_capacity(img.w * img.h * 3);
        for p in img.px.chunks_exact(4) {
            rgb.extend([2, 1, 0].map(|k| p[k].saturating_add(255 - p[3])));
        }
        unsafe {
            let pb = gdk_pixbuf_new_from_data(
                rgb.as_ptr(), 0, 0, 8, img.w as i32, img.h as i32, (img.w * 3) as i32, std::ptr::null_mut(), std::ptr::null_mut(),
            );
            let (mut buf, mut size, mut err) = (std::ptr::null_mut(), 0usize, std::ptr::null_mut());
            let kind = cstr("jpeg");
            let (q, v) = (cstr("quality"), cstr("88"));
            let ok = gdk_pixbuf_save_to_buffer(pb, &mut buf, &mut size, kind.as_ptr(), &mut err, q.as_ptr(), v.as_ptr(), std::ptr::null::<i8>()) != 0;
            g_object_unref(pb);
            if !ok {
                return Err(error(err));
            }
            let out = std::slice::from_raw_parts(buf as *const u8, size).to_vec();
            g_free(buf as _);
            Ok(out)
        }
    }
}
