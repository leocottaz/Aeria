//! Rendu Linux : Cairo (logiciel, dans une image en mémoire) et texte Pango. Même interface que `d2d.rs`.
//! Les groupes d'opacité et les masques en dégradé sont ceux de Cairo : leur image intermédiaire ne couvre que
//! la découpe en cours.

use super::*;
use crate::linux::ffi::*;
use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::c_int;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};

pub type Result<T> = std::result::Result<T, String>;

/// Mémoire gardée pour les ombres déjà calculées (octets).
const TILES_MAX: usize = 2 << 20;
const TEXT: &str = "Segoe UI Variable Text, Segoe UI, Inter, Cantarell, Noto Sans, Adwaita Sans, DejaVu Sans, sans-serif";
const DISPLAY: &str = "Segoe UI Variable Display, Segoe UI, Inter Display, Inter, Cantarell, Noto Sans, Adwaita Sans, DejaVu Sans, sans-serif";
const MONO: &str = "Cascadia Code, Cascadia Mono, JetBrains Mono, DejaVu Sans Mono, Adwaita Mono, monospace";
const SYMBOL: &str = "Segoe UI Symbol, DejaVu Sans, Noto Sans Symbols 2, Noto Sans Symbols, sans-serif";

// ------------------------------------------------------------------ surface

/// Image BGRA prémultipliée en mémoire (format ARGB32 de Cairo, le même octet par octet).
pub struct Surface {
    s: Obj,
    pub(super) id: usize,
    pub w: i32,
    pub h: i32,
}

impl Surface {
    pub fn new(w: i32, h: i32) -> Result<Surface> {
        static NEXT: AtomicUsize = AtomicUsize::new(1);
        let (w, h) = ((w.max(1) + 3) & !3, h.max(1));
        let s = unsafe { cairo_image_surface_create(CAIRO_FORMAT_ARGB32, w, h) };
        if unsafe { cairo_surface_status(s) } != 0 {
            unsafe { cairo_surface_destroy(s) };
            return Err("mémoire insuffisante pour l'image".into());
        }
        Ok(Surface { s, id: NEXT.fetch_add(1, Ordering::Relaxed), w, h })
    }

    /// Surface Cairo, pour l'afficher.
    pub fn raw(&self) -> Obj {
        self.s
    }

    /// Pixels BGRA prémultipliés, ligne par ligne.
    pub fn pixels(&self) -> &[u8] {
        unsafe {
            cairo_surface_flush(self.s);
            std::slice::from_raw_parts(cairo_image_surface_get_data(self.s), (self.w * self.h * 4) as usize)
        }
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        unsafe { cairo_surface_destroy(self.s) };
    }
}

// ------------------------------------------------------------------ repère

/// Même convention que `Matrix3x2` de Direct2D : (x, y) → (x·m11 + y·m21 + m31, x·m12 + y·m22 + m32).
#[derive(Clone, Copy, PartialEq, Debug)]
struct Mat {
    m11: f32,
    m12: f32,
    m21: f32,
    m22: f32,
    m31: f32,
    m32: f32,
}

impl Mat {
    const ID: Mat = Mat { m11: 1.0, m12: 0.0, m21: 0.0, m22: 1.0, m31: 0.0, m32: 0.0 };
    fn translation(x: f32, y: f32) -> Mat {
        Mat { m31: x, m32: y, ..Mat::ID }
    }
    fn scale_around(sx: f32, sy: f32, cx: f32, cy: f32) -> Mat {
        Mat { m11: sx, m22: sy, m31: cx - sx * cx, m32: cy - sy * cy, ..Mat::ID }
    }
    /// `self` d'abord, puis `b`.
    fn then(self, b: Mat) -> Mat {
        let a = self;
        Mat {
            m11: a.m11 * b.m11 + a.m12 * b.m21,
            m12: a.m11 * b.m12 + a.m12 * b.m22,
            m21: a.m21 * b.m11 + a.m22 * b.m21,
            m22: a.m21 * b.m12 + a.m22 * b.m22,
            m31: a.m31 * b.m11 + a.m32 * b.m21 + b.m31,
            m32: a.m31 * b.m12 + a.m32 * b.m22 + b.m32,
        }
    }
    fn cairo(&self, k: f32) -> cairo_matrix_t {
        let k = k as f64;
        cairo_matrix_t {
            xx: self.m11 as f64 * k,
            yx: self.m12 as f64 * k,
            xy: self.m21 as f64 * k,
            yy: self.m22 as f64 * k,
            x0: self.m31 as f64 * k,
            y0: self.m32 as f64 * k,
        }
    }
}

// ------------------------------------------------------------------ texte

pub struct Layout {
    obj: Obj,
    /// position en octets de chaque unité UTF-16, et l'inverse
    to_byte: Vec<usize>,
    to_u16: Vec<usize>,
    /// ligne de base de la première ligne (arrondie comme Chromium), et celle que Pango dessine
    pub base: f32,
    drawn_base: f32,
    pub w: f32,
    pub h: f32,
    /// hauteur des lettres (montante + descendante), centrée dans la ligne
    pub glyph: f32,
    line: f32,
}

impl Drop for Layout {
    fn drop(&mut self) {
        unsafe { g_object_unref(self.obj) };
    }
}

const S: f32 = PANGO_SCALE as f32;

impl Layout {
    pub fn line(&self) -> f32 {
        self.line
    }
    fn byte(&self, pos: usize) -> c_int {
        self.to_byte[pos.min(self.to_byte.len() - 1)] as c_int
    }
    fn u16(&self, byte: c_int) -> usize {
        self.to_u16[(byte.max(0) as usize).min(self.to_u16.len() - 1)]
    }
    fn pos_rect(&self, pos: usize) -> PangoRectangle {
        let mut r = PangoRectangle::default();
        unsafe { pango_layout_index_to_pos(self.obj, self.byte(pos), &mut r) };
        r
    }
    /// Unités UTF-16 du caractère qui commence à l'octet `byte`, `n` caractères plus loin.
    fn after(&self, byte: c_int, n: c_int) -> usize {
        let mut at = self.u16(byte);
        for _ in 0..n {
            let b = self.to_byte[at.min(self.to_byte.len() - 1)];
            let next = (at + 1..self.to_byte.len()).find(|&i| self.to_byte[i] > b).unwrap_or(self.to_byte.len() - 1);
            at = next;
        }
        at
    }
    /// Abscisse du curseur avant le caractère UTF-16 `pos`.
    pub fn caret(&self, pos: u32) -> f32 {
        self.pos_rect(pos as usize).x as f32 / S
    }
    /// Position UTF-16 la plus proche de l'abscisse `x`.
    pub fn hit(&self, x: f32) -> u32 {
        let (mut i, mut t) = (0, 0);
        unsafe { pango_layout_xy_to_index(self.obj, (x * S) as c_int, (self.line / 2.0 * S) as c_int, &mut i, &mut t) };
        self.after(i, t) as u32
    }
    fn row(&self, r: &PangoRectangle) -> f32 {
        ((r.y as f32 / S + r.height as f32 / S / 2.0) / self.line).floor() * self.line
    }
    /// Plusieurs lignes : abscisse du curseur avant `pos`, et haut de sa ligne.
    pub fn spot(&self, pos: usize) -> (f32, f32) {
        let r = self.pos_rect(pos);
        (r.x as f32 / S, self.row(&r))
    }
    /// Plusieurs lignes : position la plus proche d'un point.
    pub fn pick(&self, x: f32, y: f32) -> usize {
        let y = y.clamp(1.0, self.h - 1.0);
        let (mut i, mut t) = (0, 0);
        unsafe { pango_layout_xy_to_index(self.obj, (x * S) as c_int, (y * S) as c_int, &mut i, &mut t) };
        let at = self.u16(i);
        if t == 0 {
            return at;
        }
        // Au bout d'une ligne coupée, la position suivante serait au début de la ligne d'après.
        let next = self.after(i, t);
        let here = self.row(&self.pos_rect(at));
        if self.spot(next).1 <= here + 1.0 { next } else { at }
    }
    /// Rectangles couverts par les caractères `a..b`, un par ligne.
    pub fn boxes(&self, a: usize, b: usize) -> Vec<Rect> {
        let (ba, bb) = (self.byte(a), self.byte(b));
        let mut out = Vec::new();
        unsafe {
            for i in 0..pango_layout_get_line_count(self.obj) {
                let line = pango_layout_get_line_readonly(self.obj, i);
                let (start, len) = (pango_layout_line_get_start_index(line), pango_layout_line_get_length(line));
                let (from, to) = (ba.max(start), bb.min(start + len));
                if from >= to && !(len == 0 && ba <= start && bb > start) {
                    continue;
                }
                let (mut ranges, mut n) = (std::ptr::null_mut(), 0);
                pango_layout_line_get_x_ranges(line, from, to.max(from), &mut ranges, &mut n);
                for k in 0..n as usize {
                    let (x0, x1) = (*ranges.add(2 * k) as f32 / S, *ranges.add(2 * k + 1) as f32 / S);
                    out.push(Rect::new(x0, i as f32 * self.line, (x1 - x0).max(0.0), self.line));
                }
                g_free(ranges as _);
            }
        }
        out
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct FontKey(u8, u32, u16);

struct Font {
    desc: Obj,
    /// hauteur et ligne de base d'une ligne seule, sans interligne
    height: f32,
    baseline: f32,
}

/// Symbole que le web affiche en noir et blanc (« ⏱ ») et non en émoji de couleur (« ⏰ »).
fn text_symbol(c: u16) -> bool {
    const COLOR: [(u16, u16); 33] = [
        (0x231A, 0x231B), (0x23E9, 0x23EC), (0x23F0, 0x23F0), (0x23F3, 0x23F3), (0x25FD, 0x25FE), (0x2614, 0x2615),
        (0x2648, 0x2653), (0x267F, 0x267F), (0x2693, 0x2693), (0x26A1, 0x26A1), (0x26AA, 0x26AB), (0x26BD, 0x26BE),
        (0x26C4, 0x26C5), (0x26CE, 0x26CE), (0x26D4, 0x26D4), (0x26EA, 0x26EA), (0x26F2, 0x26F3), (0x26F5, 0x26F5),
        (0x26FA, 0x26FA), (0x26FD, 0x26FD), (0x2705, 0x2705), (0x270A, 0x270B), (0x2728, 0x2728), (0x274C, 0x274C),
        (0x274E, 0x274E), (0x2753, 0x2755), (0x2757, 0x2757), (0x2795, 0x2797), (0x27B0, 0x27B0), (0x27BF, 0x27BF),
        (0x2B1B, 0x2B1C), (0x2B50, 0x2B50), (0x2B55, 0x2B55),
    ];
    matches!(c, 0x2300..=0x27BF | 0x2B00..=0x2BFF) && !COLOR.iter().any(|r| (r.0..=r.1).contains(&c))
}

/// Texte UTF-8 pour Pango, et correspondances des positions UTF-16 ↔ octets.
fn utf8(t: &[u16]) -> (String, Vec<usize>, Vec<usize>) {
    let (mut s, mut to_byte, mut to_u16) = (String::with_capacity(t.len()), Vec::with_capacity(t.len() + 1), Vec::new());
    let mut unit = 0;
    for c in char::decode_utf16(t.iter().copied()) {
        let (c, units) = match c {
            Ok(c) => (c, c.len_utf16()),
            Err(_) => ('\u{FFFD}', 1),
        };
        let at = s.len();
        for _ in 0..units {
            to_byte.push(at);
        }
        s.push(c);
        for _ in at..s.len() {
            to_u16.push(unit);
        }
        unit += units;
    }
    to_byte.push(s.len());
    to_u16.push(unit);
    (s, to_byte, to_u16)
}

unsafe fn attr(list: Obj, a: *mut PangoAttribute, from: usize, to: usize) {
    if a.is_null() {
        return;
    }
    (*a).start_index = from as u32;
    (*a).end_index = to as u32;
    pango_attr_list_insert(list, a);
}

struct Tile {
    surf: Obj,
    /// largeur et hauteur des coins (px), 0 = pas de découpe ; ce qui est entre eux peut être étiré
    corner: (f32, f32),
    margin: f32,
    size: (f32, f32),
    hollow: bool,
    used: u64,
}

impl Drop for Tile {
    fn drop(&mut self) {
        unsafe { cairo_surface_destroy(self.surf) };
    }
}

/// Image Cairo qui garde ses pixels en vie.
struct Picture {
    id: usize,
    surf: Obj,
    _px: std::sync::Arc<[u8]>,
}

impl Drop for Picture {
    fn drop(&mut self) {
        unsafe { cairo_surface_destroy(self.surf) };
    }
}

/// Ce que `pop` doit défaire.
enum Pushed {
    Clip,
    Group(f32),
    Fade(Mat, Vec<(f32, f32)>),
}

pub struct Canvas {
    ctx: Obj,
    cr: Obj,
    target: usize,
    scale: f32,
    matrix: Mat,
    saved: Vec<Mat>,
    pushed: Vec<Pushed>,
    fonts: HashMap<FontKey, Font>,
    layouts: HashMap<(String, u64), Rc<Layout>>,
    icons: HashMap<&'static str, Vec<Seg>>,
    tiles: HashMap<[u32; 7], Tile>,
    turn: u64,
    orb: Option<([Color; 3], Picture)>,
    images: RefCell<Vec<Picture>>,
}

impl Drop for Canvas {
    fn drop(&mut self) {
        unsafe {
            if !self.cr.is_null() {
                cairo_destroy(self.cr);
            }
            for f in self.fonts.values() {
                pango_font_description_free(f.desc);
            }
            g_object_unref(self.ctx);
        }
    }
}

fn path_arc(cr: Obj, from: (f32, f32), rx: f32, ry: f32, rot: f32, large: bool, cw: bool, to: (f32, f32)) {
    // Arc SVG (extrémités) → centre et angles, puis courbes de Bézier (au plus un quart de tour chacune).
    let (x1, y1, x2, y2) = (from.0 as f64, from.1 as f64, to.0 as f64, to.1 as f64);
    let (mut rx, mut ry) = (rx.abs() as f64, ry.abs() as f64);
    unsafe {
        if rx < 1e-6 || ry < 1e-6 || (x1 == x2 && y1 == y2) {
            cairo_line_to(cr, x2, y2);
            return;
        }
        let (s, c) = (rot as f64).to_radians().sin_cos();
        let (dx, dy) = ((x1 - x2) / 2.0, (y1 - y2) / 2.0);
        let (x1p, y1p) = (c * dx + s * dy, -s * dx + c * dy);
        let l = x1p * x1p / (rx * rx) + y1p * y1p / (ry * ry);
        if l > 1.0 {
            rx *= l.sqrt();
            ry *= l.sqrt();
        }
        let num = (rx * rx * ry * ry - rx * rx * y1p * y1p - ry * ry * x1p * x1p).max(0.0);
        let den = rx * rx * y1p * y1p + ry * ry * x1p * x1p;
        let mut k = if den > 0.0 { (num / den).sqrt() } else { 0.0 };
        if large == cw {
            k = -k;
        }
        let (cxp, cyp) = (k * rx * y1p / ry, -k * ry * x1p / rx);
        let (cx, cy) = (c * cxp - s * cyp + (x1 + x2) / 2.0, s * cxp + c * cyp + (y1 + y2) / 2.0);
        let ang = |ux: f64, uy: f64| uy.atan2(ux);
        let t1 = ang((x1p - cxp) / rx, (y1p - cyp) / ry);
        let mut dt = ang((-x1p - cxp) / rx, (-y1p - cyp) / ry) - t1;
        let tau = std::f64::consts::TAU;
        if cw && dt < 0.0 {
            dt += tau;
        } else if !cw && dt > 0.0 {
            dt -= tau;
        }
        let n = (dt.abs() / (std::f64::consts::FRAC_PI_2)).ceil().max(1.0) as usize;
        let step = dt / n as f64;
        let a = 4.0 / 3.0 * (step / 4.0).tan();
        let point = |t: f64| {
            let (st, ct) = t.sin_cos();
            (cx + rx * ct * c - ry * st * s, cy + rx * ct * s + ry * st * c)
        };
        let deriv = |t: f64| {
            let (st, ct) = t.sin_cos();
            (-rx * st * c - ry * ct * s, -rx * st * s + ry * ct * c)
        };
        let mut t = t1;
        for i in 0..n {
            let t2 = t + step;
            let (p1, d1, p2, d2) = (point(t), deriv(t), point(t2), deriv(t2));
            let end = if i == n - 1 { (x2, y2) } else { p2 };
            cairo_curve_to(cr, p1.0 + a * d1.0, p1.1 + a * d1.1, p2.0 - a * d2.0, p2.1 - a * d2.1, end.0, end.1);
            t = t2;
        }
    }
}

impl Canvas {
    pub fn new(scale: f32) -> Result<Canvas> {
        unsafe {
            let ctx = pango_font_map_create_context(pango_cairo_font_map_get_default());
            if ctx.is_null() {
                return Err("Pango indisponible".into());
            }
            let o = cairo_font_options_create();
            cairo_font_options_set_antialias(o, CAIRO_ANTIALIAS_GRAY);
            cairo_font_options_set_hint_style(o, CAIRO_HINT_STYLE_NONE);
            cairo_font_options_set_hint_metrics(o, CAIRO_HINT_METRICS_OFF);
            pango_cairo_context_set_font_options(ctx, o);
            cairo_font_options_destroy(o);
            pango_cairo_context_set_resolution(ctx, 96.0);
            pango_context_set_round_glyph_positions(ctx, 0);
            let fr = cstr("fr-fr");
            pango_context_set_language(ctx, pango_language_from_string(fr.as_ptr()));
            Ok(Canvas {
                ctx,
                cr: std::ptr::null_mut(),
                target: 0,
                scale,
                matrix: Mat::ID,
                saved: Vec::new(),
                pushed: Vec::new(),
                fonts: HashMap::new(),
                layouts: HashMap::new(),
                icons: HashMap::new(),
                tiles: HashMap::new(),
                turn: 0,
                orb: None,
                images: RefCell::default(),
            })
        }
    }

    /// Commence une image dans la zone `r` (px) de la surface : elle est effacée, le reste est gardé.
    pub fn begin(&mut self, s: &Surface, r: &Px) -> Result<()> {
        unsafe {
            if self.target != s.id {
                if !self.cr.is_null() {
                    cairo_destroy(self.cr);
                }
                self.cr = cairo_create(s.s);
                self.target = s.id;
            }
            let cr = self.cr;
            cairo_identity_matrix(cr);
            cairo_reset_clip(cr);
            cairo_save(cr);
            cairo_rectangle(cr, r.left as f64, r.top as f64, (r.right - r.left) as f64, (r.bottom - r.top) as f64);
            cairo_clip(cr);
            cairo_set_operator(cr, CAIRO_OPERATOR_CLEAR);
            cairo_paint(cr);
            cairo_set_operator(cr, CAIRO_OPERATOR_OVER);
            cairo_set_fill_rule(cr, CAIRO_FILL_RULE_WINDING);
        }
        self.matrix = Mat::ID;
        self.sync();
        if self.layouts.len() > 160 {
            self.layouts.clear();
        }
        let weight = |t: &Tile| (t.size.0 * t.size.1) as usize;
        let mut total: usize = self.tiles.values().map(weight).sum();
        while total > TILES_MAX {
            let Some((&key, _)) = self.tiles.iter().min_by_key(|(_, t)| t.used) else { break };
            total -= self.tiles.remove(&key).map_or(0, |t| weight(&t));
        }
        Ok(())
    }

    pub fn end(&mut self) -> Result<()> {
        debug_assert!(self.pushed.is_empty() && self.saved.is_empty());
        while !self.pushed.is_empty() {
            self.pop();
        }
        unsafe {
            cairo_restore(self.cr);
            let st = cairo_status(self.cr);
            if st != 0 {
                return Err(format!("Cairo : erreur {st}"));
            }
        }
        Ok(())
    }

    pub fn scale(&self) -> f32 {
        self.scale
    }

    fn sync(&self) {
        let m = self.matrix.cairo(self.scale);
        unsafe { cairo_set_matrix(self.cr, &m) };
    }

    // -------------------------------------------------------------- repère

    pub fn save(&mut self) {
        self.saved.push(self.matrix);
    }
    pub fn restore(&mut self) {
        if let Some(m) = self.saved.pop() {
            self.matrix = m;
            self.sync();
        }
    }
    fn apply(&mut self, m: Mat) {
        self.matrix = m.then(self.matrix);
        self.sync();
    }
    pub fn translate(&mut self, x: f32, y: f32) {
        self.apply(Mat::translation(x, y));
    }
    pub fn scale_at(&mut self, sx: f32, sy: f32, cx: f32, cy: f32) {
        self.apply(Mat::scale_around(sx, sy, cx, cy));
    }
    pub fn rotate_at(&mut self, deg: f32, cx: f32, cy: f32) {
        let (s, c) = deg.to_radians().sin_cos();
        self.apply(Mat { m11: c, m12: s, m21: -s, m22: c, m31: cx - c * cx + s * cy, m32: cy - s * cx - c * cy });
    }
    pub fn to_view(&self, r: &Rect) -> Rect {
        let m = &self.matrix;
        Rect::new(r.x * m.m11 + m.m31, r.y * m.m22 + m.m32, r.w * m.m11, r.h * m.m22)
    }

    // -------------------------------------------------------------- découpes et calques

    fn rect_path(&self, r: &Rect) {
        unsafe {
            cairo_new_path(self.cr);
            cairo_rectangle(self.cr, r.x as f64, r.y as f64, r.w as f64, r.h as f64);
        }
    }

    pub fn clip(&mut self, r: &Rect) {
        unsafe {
            cairo_save(self.cr);
            self.rect_path(r);
            cairo_clip(self.cr);
        }
        self.pushed.push(Pushed::Clip);
    }

    /// Opacité de groupe : tout ce qui suit, jusqu'à `pop`, est dessiné puis estompé d'un bloc.
    pub fn group(&mut self, bounds: &Rect, opacity: f32) {
        unsafe {
            cairo_save(self.cr);
            self.rect_path(bounds);
            cairo_clip(self.cr);
            cairo_push_group(self.cr);
        }
        self.pushed.push(Pushed::Group(opacity));
    }

    /// Masque en dégradé vertical (`mask-image: linear-gradient(...)`) ; arrêts = (y local, opacité), de haut en bas.
    pub fn fade_mask(&mut self, bounds: &Rect, stops: &[(f32, f32)]) {
        unsafe {
            cairo_save(self.cr);
            self.rect_path(bounds);
            cairo_clip(self.cr);
            cairo_push_group(self.cr);
        }
        self.pushed.push(Pushed::Fade(self.matrix, stops.to_vec()));
    }

    /// Découpe selon un tracé.
    pub fn clip_path(&mut self, _bounds: &Rect, segs: &[Seg]) {
        unsafe {
            cairo_save(self.cr);
            self.path(segs);
            cairo_clip(self.cr);
        }
        self.pushed.push(Pushed::Clip);
    }

    pub fn pop(&mut self) {
        let cr = self.cr;
        unsafe {
            match self.pushed.pop() {
                Some(Pushed::Clip) => cairo_restore(cr),
                Some(Pushed::Group(opacity)) => {
                    cairo_pop_group_to_source(cr);
                    cairo_paint_with_alpha(cr, opacity.clamp(0.0, 1.0) as f64);
                    cairo_restore(cr);
                }
                Some(Pushed::Fade(m, stops)) => {
                    cairo_pop_group_to_source(cr);
                    // Le dégradé est donné dans le repère du masque, pas dans celui d'aujourd'hui.
                    let now = self.matrix;
                    self.matrix = m;
                    self.sync();
                    let (top, bottom) = (stops.first().map_or(0.0, |s| s.0), stops.last().map_or(1.0, |s| s.0));
                    let span = (bottom - top).max(1e-3);
                    let g = cairo_pattern_create_linear(0.0, top as f64, 0.0, (top + span) as f64);
                    for (y, a) in &stops {
                        cairo_pattern_add_color_stop_rgba(g, ((y - top) / span) as f64, 0.0, 0.0, 0.0, *a as f64);
                    }
                    cairo_pattern_set_extend(g, CAIRO_EXTEND_PAD);
                    cairo_mask(cr, g);
                    cairo_pattern_destroy(g);
                    cairo_restore(cr);
                    self.matrix = now;
                }
                None => {}
            }
        }
        self.sync();
    }

    // -------------------------------------------------------------- formes

    /// Motif Cairo d'une peinture (ou couleur unie), à détruire par l'appelant ; l'opacité d'une image à part.
    fn source(&self, p: &Paint) -> f32 {
        let cr = self.cr;
        let stops = |g: Obj, list: &[(f32, Color)]| unsafe {
            for (at, c) in list {
                cairo_pattern_add_color_stop_rgba(g, *at as f64, c.r as f64, c.g as f64, c.b as f64, c.a as f64);
            }
            cairo_pattern_set_extend(g, CAIRO_EXTEND_PAD);
        };
        unsafe {
            match p {
                Paint::Solid(c) => {
                    cairo_set_source_rgba(cr, c.r as f64, c.g as f64, c.b as f64, c.a as f64);
                    1.0
                }
                Paint::Linear(r, deg, list) => {
                    let (a, b) = gradient_line(r, *deg);
                    let g = cairo_pattern_create_linear(a.0 as f64, a.1 as f64, b.0 as f64, b.1 as f64);
                    stops(g, list);
                    cairo_set_source(cr, g);
                    cairo_pattern_destroy(g);
                    1.0
                }
                Paint::Radial(cx, cy, r, list) => self.source(&Paint::Ellipse(*cx, *cy, *r, *r, list.clone())),
                Paint::Ellipse(cx, cy, rx, ry, list) => {
                    let g = cairo_pattern_create_radial(0.0, 0.0, 0.0, 0.0, 0.0, 1.0);
                    stops(g, list);
                    let (rx, ry) = (rx.max(1e-3) as f64, ry.max(1e-3) as f64);
                    let m = cairo_matrix_t { xx: 1.0 / rx, yy: 1.0 / ry, x0: -*cx as f64 / rx, y0: -*cy as f64 / ry, ..Default::default() };
                    cairo_pattern_set_matrix(g, &m);
                    cairo_set_source(cr, g);
                    cairo_pattern_destroy(g);
                    1.0
                }
                Paint::Image(i, r, opacity) => {
                    let surf = self.picture(i);
                    let g = cairo_pattern_create_for_surface(surf);
                    let (kx, ky) = (i.w as f64 / r.w.max(1e-3) as f64, i.h as f64 / r.h.max(1e-3) as f64);
                    let m = cairo_matrix_t { xx: kx, yy: ky, x0: -r.x as f64 * kx, y0: -r.y as f64 * ky, ..Default::default() };
                    cairo_pattern_set_matrix(g, &m);
                    cairo_pattern_set_extend(g, CAIRO_EXTEND_PAD);
                    cairo_pattern_set_filter(g, CAIRO_FILTER_GOOD);
                    cairo_set_source(cr, g);
                    cairo_pattern_destroy(g);
                    *opacity
                }
            }
        }
    }

    /// Image en mémoire Cairo. Cinq au plus : pochettes du lecteur, logo d'une appli.
    fn picture(&self, i: &Image) -> Obj {
        let mut all = self.images.borrow_mut();
        let p = match all.iter().position(|p| p.id == i.id) {
            Some(at) => all.remove(at),
            None => {
                let surf = unsafe {
                    cairo_image_surface_create_for_data(i.px.as_ptr() as *mut u8, CAIRO_FORMAT_ARGB32, i.w as c_int, i.h as c_int, (i.w * 4) as c_int)
                };
                Picture { id: i.id, surf, _px: i.px.clone() }
            }
        };
        if all.len() >= 5 {
            all.remove(0);
        }
        let s = p.surf;
        all.push(p);
        s
    }

    /// Remplit le tracé en cours avec une peinture.
    fn fill_with(&self, p: &Paint) {
        // Un dégradé radial qui finit transparent ne peint rien hors de son ellipse : on limite le remplissage à
        // son cadre. Les halos du verre couvrent ainsi bien moins que tout le panneau, et pixman calcule ces
        // dégradés lentement (près de la moitié d'une image du panneau sans cette limite).
        let reach = match p {
            Paint::Radial(cx, cy, r, l) => Some((*cx, *cy, *r, *r, l)),
            Paint::Ellipse(cx, cy, rx, ry, l) => Some((*cx, *cy, *rx, *ry, l)),
            _ => None,
        }
        .filter(|(.., l)| l.last().is_some_and(|s| s.1.a <= 0.0));
        if let Some((cx, cy, rx, ry, _)) = reach {
            unsafe {
                let path = cairo_copy_path(self.cr);
                cairo_save(self.cr);
                cairo_new_path(self.cr);
                let (rx, ry) = (rx.abs() as f64 + 1.0, ry.abs() as f64 + 1.0);
                cairo_rectangle(self.cr, cx as f64 - rx, cy as f64 - ry, 2.0 * rx, 2.0 * ry);
                cairo_clip(self.cr);
                cairo_append_path(self.cr, path);
                cairo_path_destroy(path);
                self.paint_path(p);
                cairo_restore(self.cr);
            }
        } else {
            self.paint_path(p);
        }
    }

    fn paint_path(&self, p: &Paint) {
        let opacity = self.source(p);
        unsafe {
            if opacity < 0.999 {
                cairo_save(self.cr);
                cairo_clip(self.cr);
                cairo_paint_with_alpha(self.cr, opacity.max(0.0) as f64);
                cairo_restore(self.cr);
            } else {
                cairo_fill(self.cr);
            }
        }
    }

    fn still(&self) -> bool {
        self.matrix.m11 == 1.0 && self.matrix.m22 == 1.0 && self.matrix.m12 == 0.0
    }

    /// Cale une boîte sur les pixels de l'écran, comme Chromium : des bords nets à 125 %.
    fn snap(&self, r: &Rect) -> Rect {
        let (m, k) = (self.matrix, self.scale);
        if !self.still() {
            return *r;
        }
        let x = |v: f32| ((v + m.m31) * k).round() / k - m.m31;
        let y = |v: f32| ((v + m.m32) * k).round() / k - m.m32;
        let (x1, y1) = (x(r.x), y(r.y));
        Rect::new(x1, y1, x(r.right()) - x1, y(r.bottom()) - y1)
    }

    fn round_rect(&self, r: &Rect, radius: f32) {
        let cr = self.cr;
        let (x, y, w, h) = (r.x as f64, r.y as f64, r.w as f64, r.h as f64);
        let rr = radius.min(r.w / 2.0).min(r.h / 2.0).max(0.0) as f64;
        unsafe {
            cairo_new_path(cr);
            if rr <= 0.0 {
                cairo_rectangle(cr, x, y, w, h);
                return;
            }
            let pi = std::f64::consts::PI;
            cairo_new_sub_path(cr);
            cairo_arc(cr, x + w - rr, y + rr, rr, -pi / 2.0, 0.0);
            cairo_arc(cr, x + w - rr, y + h - rr, rr, 0.0, pi / 2.0);
            cairo_arc(cr, x + rr, y + h - rr, rr, pi / 2.0, pi);
            cairo_arc(cr, x + rr, y + rr, rr, pi, 1.5 * pi);
            cairo_close_path(cr);
        }
    }

    pub fn fill(&mut self, r: &Rect, radius: f32, p: impl Into<Paint>) {
        let r = self.snap(r);
        self.round_rect(&r, radius);
        self.fill_with(&p.into());
    }

    /// Filet horizontal d'un px CSS, jamais flou.
    pub fn rule(&mut self, x: f32, y: f32, w: f32, p: impl Into<Paint>) {
        let top = self.snap(&Rect::new(x, y, w, 1.0)).y;
        let h = self.scale.floor().max(1.0) / self.scale;
        self.fill(&Rect::new(x, top, w, h), 0.0, p);
    }

    /// Bordure CSS : `width` px à l'intérieur de la boîte.
    pub fn border(&mut self, r: &Rect, radius: f32, width: f32, p: impl Into<Paint>) {
        let r = self.snap(r);
        let width = (width * self.scale).floor().max(1.0) / self.scale;
        let q = r.inset(width / 2.0);
        let radius = (radius.min(r.w / 2.0).min(r.h / 2.0) - width / 2.0).max(0.0);
        self.round_rect(&q, radius);
        self.source(&p.into());
        unsafe {
            cairo_set_line_width(self.cr, width as f64);
            cairo_set_line_join(self.cr, CAIRO_LINE_JOIN_MITER);
            cairo_set_line_cap(self.cr, CAIRO_LINE_CAP_BUTT);
            cairo_stroke(self.cr);
        }
    }

    /// Construit un tracé SVG (tracé en cours de Cairo).
    fn path(&self, segs: &[Seg]) {
        let cr = self.cr;
        unsafe {
            cairo_new_path(cr);
            let (mut start, mut at, mut open) = ((0.0, 0.0), (0.0f32, 0.0f32), false);
            for s in segs {
                if !open && !matches!(s, Seg::Move(..) | Seg::Close) {
                    cairo_move_to(cr, start.0 as f64, start.1 as f64);
                    at = start;
                    open = true;
                }
                match *s {
                    Seg::Move(x, y) => {
                        open = false;
                        start = (x, y);
                    }
                    Seg::Line(x, y) => {
                        cairo_line_to(cr, x as f64, y as f64);
                        at = (x, y);
                    }
                    Seg::Cubic(a, b, c, d, x, y) => {
                        cairo_curve_to(cr, a as f64, b as f64, c as f64, d as f64, x as f64, y as f64);
                        at = (x, y);
                    }
                    Seg::Arc(rx, ry, rot, large, cw, x, y) => {
                        path_arc(cr, at, rx, ry, rot, large, cw, (x, y));
                        at = (x, y);
                    }
                    Seg::Close => {
                        if open {
                            cairo_close_path(cr);
                        }
                        open = false;
                        at = start;
                    }
                }
            }
        }
    }

    pub fn fill_path(&mut self, segs: &[Seg], p: impl Into<Paint>) {
        self.path(segs);
        self.fill_with(&p.into());
    }

    fn stroke(&self, width: f32, round: bool) {
        unsafe {
            cairo_set_line_width(self.cr, width as f64);
            cairo_set_line_cap(self.cr, if round { CAIRO_LINE_CAP_ROUND } else { CAIRO_LINE_CAP_BUTT });
            cairo_set_line_join(self.cr, if round { CAIRO_LINE_JOIN_ROUND } else { CAIRO_LINE_JOIN_MITER });
            cairo_stroke(self.cr);
        }
    }

    /// Trait à bouts ronds.
    pub fn stroke_path(&mut self, segs: &[Seg], width: f32, p: impl Into<Paint>) {
        self.path(segs);
        self.source(&p.into());
        self.stroke(width, true);
    }

    /// Arc d'anneau : part `p` du tour depuis midi, bouts droits.
    pub fn ring(&mut self, cx: f32, cy: f32, radius: f32, width: f32, p: f32, c: Color) {
        let p = p.clamp(0.0, 1.0);
        if p < 0.0005 {
            return;
        }
        let tau = std::f64::consts::TAU;
        unsafe {
            cairo_new_path(self.cr);
            let start = -tau / 4.0;
            let end = if p >= 0.9995 { start + tau } else { start + p as f64 * tau };
            cairo_arc(self.cr, cx as f64, cy as f64, radius as f64, start, end);
        }
        self.source(&c.into());
        self.stroke(width, false);
    }

    /// Arc d'anneau dont la couleur va de `from` (midi) à `to` (bout).
    pub fn sweep(&mut self, cx: f32, cy: f32, radius: f32, width: f32, p: f32, from: Color, to: Color) {
        let p = p.clamp(0.0, 1.0);
        if p < 0.0005 {
            return;
        }
        let n = (p * 60.0).ceil().max(24.0);
        let tau = std::f64::consts::TAU;
        for i in 0..n as i32 {
            let (a, b) = (i as f32 / n * p, ((i as f32 + 1.3) / n * p).min(p));
            let c = to.mix((i as f32 + 0.5) / n, from);
            unsafe {
                cairo_new_path(self.cr);
                cairo_arc(self.cr, cx as f64, cy as f64, radius as f64, -tau / 4.0 + a as f64 * tau, -tau / 4.0 + b as f64 * tau);
            }
            self.source(&c.into());
            self.stroke(width, false);
        }
    }

    /// Icône 24 × 24 à l'échelle, trait de `stroke` unités.
    pub fn icon(&mut self, name: &'static str, r: &Rect, c: Color, stroke: f32, filled: bool) {
        let k = r.w / 24.0;
        self.save();
        self.translate(r.x, r.y + (r.h - r.w) / 2.0);
        self.scale_at(k, k, 0.0, 0.0);
        let shapes = crate::icons::get(name);
        let all = self.icons.entry(name).or_insert_with(|| shapes.iter().flat_map(|(d, _)| parse_path(d)).collect()).clone();
        if filled || shapes.iter().any(|s| s.1) {
            if filled || shapes.iter().all(|s| s.1) {
                self.fill_path(&all, c);
            } else {
                for (d, _) in shapes.iter().filter(|s| s.1) {
                    self.fill_path(&parse_path(d), c);
                }
            }
        }
        self.stroke_path(&all, stroke, c);
        self.restore();
    }

    /// `box-shadow` d'une boîte arrondie : la première ombre de la liste est au-dessus.
    pub fn shadow(&mut self, r: &Rect, radius: f32, list: &[Shadow]) {
        for s in list.iter().rev().filter(|s| s.color.a > 0.003) {
            if r.w >= 1.0 && r.h >= 1.0 {
                self.one_shadow(r, radius, s);
            }
        }
    }

    fn one_shadow(&mut self, r: &Rect, radius: f32, s: &Shadow) {
        let (r, k) = (&self.snap(r), self.scale);
        let radius = radius.min(r.w / 2.0).min(r.h / 2.0);
        let reach = s.blur * 1.5 + s.spread.abs() + s.dy.abs();
        let corner = ((radius + reach) * k).ceil() + 1.0;
        let full = ((r.w * k).round().max(1.0), (r.h * k).round().max(1.0));
        let edge = (radius * k).ceil() + 1.0;
        let pick = |n: f32| {
            if n > 2.0 * corner + 2.0 {
                (2.0 * corner + 1.0, corner)
            } else if n > 2.0 * edge + 2.0 {
                (n, edge)
            } else {
                (n, 0.0)
            }
        };
        let ((bw, cx), (bh, cy)) = (pick(full.0), pick(full.1));
        let key = [bw, bh, radius, s.inset as u8 as f32 + 2.0 * s.full as u8 as f32, s.dy, s.blur, s.spread].map(f32::to_bits);
        self.turn += 1;
        if !self.tiles.contains_key(&key) {
            let px = Shadow { dy: s.dy * k, blur: s.blur * k, spread: s.spread * k, ..*s };
            let t = shadow_tile(bw as usize, bh as usize, radius * k, &px);
            let surf = unsafe {
                let surf = cairo_image_surface_create(CAIRO_FORMAT_A8, t.w as c_int, t.h as c_int);
                let (data, stride) = (cairo_image_surface_get_data(surf), cairo_image_surface_get_stride(surf) as usize);
                for y in 0..t.h {
                    std::ptr::copy_nonoverlapping(t.pixels[y * t.w..].as_ptr(), data.add(y * stride), t.w);
                }
                cairo_surface_mark_dirty(surf);
                surf
            };
            let hollow = cx > 0.0 && cy > 0.0 && (!(s.inset || s.full) || t.pixels[t.h / 2 * t.w + t.w / 2] == 0);
            let size = (t.w as f32, t.h as f32);
            self.tiles.insert(key, Tile { surf, corner: (cx, cy), margin: t.margin as f32, size, hollow, used: 0 });
        }
        self.tiles.get_mut(&key).expect("tuile").used = self.turn;
        let t = &self.tiles[&key];
        let (m, (tw, th)) = (t.margin, t.size);
        let bands = |c: f32, total: f32, at: f32, len: f32| -> Vec<((f32, f32), (f32, f32))> {
            let (a, b) = (at - m / k, at + len + m / k);
            if c == 0.0 {
                return vec![((0.0, total), (a, b))];
            }
            let e = m + c;
            vec![((0.0, e), (a, a + e / k)), ((e, total - e), (a + e / k, b - e / k)), ((total - e, total), (b - e / k, b))]
        };
        let (xs, ys) = (bands(t.corner.0, tw, r.x, r.w), bands(t.corner.1, th, r.y, r.h));
        let cr = self.cr;
        unsafe {
            let g = cairo_pattern_create_for_surface(t.surf);
            cairo_pattern_set_extend(g, CAIRO_EXTEND_PAD);
            cairo_pattern_set_filter(g, CAIRO_FILTER_BILINEAR);
            for (i, (sy, dy)) in ys.iter().enumerate() {
                for (j, (sx, dx)) in xs.iter().enumerate() {
                    if t.hollow && i == 1 && j == 1 {
                        continue;
                    }
                    let (dw, dh) = ((dx.1 - dx.0).max(1e-4), (dy.1 - dy.0).max(1e-4));
                    let (kx, ky) = ((sx.1 - sx.0) as f64 / dw as f64, (sy.1 - sy.0) as f64 / dh as f64);
                    let mtx = cairo_matrix_t {
                        xx: kx,
                        yy: ky,
                        x0: sx.0 as f64 - dx.0 as f64 * kx,
                        y0: sy.0 as f64 - dy.0 as f64 * ky,
                        ..Default::default()
                    };
                    cairo_pattern_set_matrix(g, &mtx);
                    cairo_save(cr);
                    // Sans anticrénelage : pas de couture entre les tranches.
                    cairo_set_antialias(cr, CAIRO_ANTIALIAS_NONE);
                    cairo_new_path(cr);
                    cairo_rectangle(cr, dx.0 as f64, dy.0 as f64, dw as f64, dh as f64);
                    cairo_clip(cr);
                    cairo_set_source_rgba(cr, s.color.r as f64, s.color.g as f64, s.color.b as f64, s.color.a as f64);
                    cairo_mask(cr, g);
                    cairo_restore(cr);
                }
            }
            cairo_pattern_destroy(g);
        }
    }

    /// Disque en dégradé conique (cœur de l'orbe), centré, déjà tourné par le repère.
    pub fn conic(&mut self, r: &Rect, colors: [Color; 3]) {
        if self.orb.as_ref().is_none_or(|o| o.0 != colors) {
            let n = 96usize;
            let mut px = Vec::with_capacity(n * n * 4);
            for i in 0..n * n {
                let (x, y) = ((i % n) as f32 + 0.5 - n as f32 / 2.0, (i / n) as f32 + 0.5 - n as f32 / 2.0);
                let t = (x.atan2(-y) / std::f32::consts::TAU).rem_euclid(1.0) * 3.0;
                let k = (t as usize).min(2);
                let c = colors[(k + 1) % 3].mix(t - k as f32, colors[k]);
                px.extend([c.b, c.g, c.r, 1.0].map(|v| (v * 255.0 + 0.5) as u8));
            }
            let img = Image::new(n, n, px);
            let surf = unsafe {
                cairo_image_surface_create_for_data(img.px.as_ptr() as *mut u8, CAIRO_FORMAT_ARGB32, n as c_int, n as c_int, (n * 4) as c_int)
            };
            self.orb = Some((colors, Picture { id: img.id, surf, _px: img.px.clone() }));
        }
        let Some((_, p)) = &self.orb else { return };
        unsafe {
            let g = cairo_pattern_create_for_surface(p.surf);
            let k = 96.0 / r.w.max(1e-3) as f64;
            let kh = 96.0 / r.h.max(1e-3) as f64;
            let m = cairo_matrix_t { xx: k, yy: kh, x0: -r.x as f64 * k, y0: -r.y as f64 * kh, ..Default::default() };
            cairo_pattern_set_matrix(g, &m);
            cairo_pattern_set_filter(g, CAIRO_FILTER_BILINEAR);
            cairo_set_source(self.cr, g);
            cairo_pattern_destroy(g);
            self.rect_path(r);
            cairo_fill(self.cr);
        }
    }

    // -------------------------------------------------------------- texte

    fn font(&mut self, s: &Style) -> Option<&Font> {
        let key = FontKey(s.family as u8, s.size.to_bits(), s.weight);
        if !self.fonts.contains_key(&key) {
            let f = self.make_font(s);
            self.fonts.insert(key, f);
        }
        self.fonts.get(&key)
    }

    fn make_font(&self, s: &Style) -> Font {
        unsafe {
            let desc = pango_font_description_new();
            let family = cstr(match s.family {
                Family::Text => TEXT,
                Family::Display => DISPLAY,
                Family::Mono => MONO,
            });
            pango_font_description_set_family(desc, family.as_ptr());
            // Comme Chromium : demi-gras de 401 à 600, gras au-delà.
            let weight = if s.weight <= 400 { 400 } else if s.weight <= 600 { 600 } else { 700 };
            pango_font_description_set_weight(desc, weight);
            pango_font_description_set_absolute_size(desc, s.size as f64 * PANGO_SCALE);
            let probe = pango_layout_new(self.ctx);
            pango_layout_set_font_description(probe, desc);
            let x = cstr("x");
            pango_layout_set_text(probe, x.as_ptr(), 1);
            let mut logical = PangoRectangle::default();
            pango_layout_get_extents(probe, std::ptr::null_mut(), &mut logical);
            let baseline = pango_layout_get_baseline(probe) as f32 / S;
            g_object_unref(probe);
            Font { desc, height: logical.height as f32 / S, baseline }
        }
    }

    /// Met en page un texte. `max` = largeur ; `wrap` = plusieurs lignes, sinon une seule avec « … ».
    pub fn layout(&mut self, t: &str, s: &Style, max: f32, wrap: bool) -> Option<Rc<Layout>> {
        use std::hash::{Hash, Hasher};
        let mut h = std::hash::DefaultHasher::new();
        (s.family as u8, s.size.to_bits(), s.weight, s.line.to_bits(), s.spacing.to_bits()).hash(&mut h);
        (s.tabular, s.strike, s.centered, max.to_bits(), wrap).hash(&mut h);
        let key = (t.to_string(), h.finish());
        if let Some(l) = self.layouts.get(&key) {
            return Some(l.clone());
        }
        let out = Rc::new(self.build(&t.encode_utf16().collect::<Vec<_>>(), &[], s, max, wrap)?);
        self.layouts.insert(key, out.clone());
        Some(out)
    }

    /// Paragraphe dont chaque caractère a sa mise en forme (`BOLD`, `ITALIC`…). Non gardé en cache.
    pub fn rich(&mut self, t: &[u16], marks: &[u8], s: &Style, max: f32) -> Option<Layout> {
        self.build(t, marks, s, max, true)
    }

    fn build(&mut self, utf16: &[u16], marks: &[u8], s: &Style, max: f32, wrap: bool) -> Option<Layout> {
        let (k, ctx) = (self.scale, self.ctx);
        let f = self.font(s)?;
        let (desc, height, baseline) = (f.desc, f.height, f.baseline);
        let (txt, to_byte, to_u16) = utf8(utf16);
        unsafe {
            let l = pango_layout_new(ctx);
            pango_layout_set_font_description(l, desc);
            let c = cstr(&txt);
            pango_layout_set_text(l, c.as_ptr(), txt.len() as c_int);
            pango_layout_set_width(l, (max.max(1.0) * S) as c_int);
            if wrap {
                pango_layout_set_wrap(l, PANGO_WRAP_WORD_CHAR);
            } else {
                pango_layout_set_ellipsize(l, PANGO_ELLIPSIZE_END);
            }
            if s.centered {
                pango_layout_set_alignment(l, PANGO_ALIGN_CENTER);
            }
            let list = pango_attr_list_new();
            let all = txt.len();
            attr(list, pango_attr_line_height_new_absolute((s.line * S) as c_int), 0, all);
            if s.tabular {
                let tnum = cstr("tnum");
                attr(list, pango_attr_font_features_new(tnum.as_ptr()), 0, all);
            }
            if s.strike {
                attr(list, pango_attr_strikethrough_new(1), 0, all);
            }
            if s.spacing != 0.0 {
                attr(list, pango_attr_letter_spacing_new((s.spacing * S) as c_int), 0, all);
            }
            for (i, &c) in utf16.iter().enumerate() {
                if text_symbol(c) && utf16.get(i + 1) != Some(&0xFE0F) {
                    let sym = cstr(SYMBOL);
                    attr(list, pango_attr_family_new(sym.as_ptr()), to_byte[i], to_byte[i + 1]);
                }
            }
            let mut i = 0;
            while i < marks.len().min(utf16.len()) {
                let m = marks[i];
                let end = marks[i..].iter().position(|&x| x != m).map_or(marks.len(), |n| i + n).min(utf16.len());
                let (a, b) = (to_byte[i], to_byte[end]);
                if m & BOLD != 0 && s.weight < 600 {
                    attr(list, pango_attr_weight_new(700), a, b);
                }
                if m & ITALIC != 0 {
                    attr(list, pango_attr_style_new(PANGO_STYLE_ITALIC), a, b);
                }
                if m & CODE != 0 {
                    let mono = cstr(MONO);
                    attr(list, pango_attr_family_new(mono.as_ptr()), a, b);
                    attr(list, pango_attr_size_new_absolute((12.0 * S) as c_int), a, b);
                }
                if m & (UNDER | LINK) != 0 {
                    attr(list, pango_attr_underline_new(PANGO_UNDERLINE_SINGLE), a, b);
                }
                if m & STRIKE != 0 {
                    attr(list, pango_attr_strikethrough_new(1), a, b);
                }
                i = end;
            }
            pango_layout_set_attributes(l, list);
            pango_attr_list_unref(list);
            let mut logical = PangoRectangle::default();
            pango_layout_get_extents(l, std::ptr::null_mut(), &mut logical);
            let lines = pango_layout_get_line_count(l).max(1);
            // Hauteurs de la police arrondies au pixel, comme Chromium.
            let px = |v: f32| (v * k).round() / k;
            let up = px(baseline);
            let glyph = up + px(height - baseline);
            let base = (s.line - glyph) / 2.0 + up;
            let drawn_base = pango_layout_get_baseline(l) as f32 / S;
            let w = if txt.is_empty() { 0.0 } else { logical.width as f32 / S };
            Some(Layout { obj: l, to_byte, to_u16, base, drawn_base, w, h: lines as f32 * s.line, glyph, line: s.line })
        }
    }

    pub fn width(&mut self, t: &str, s: &Style) -> f32 {
        self.layout(t, s, 4000.0, false).map_or(0.0, |l| l.w)
    }

    pub fn draw(&mut self, l: &Layout, x: f32, y: f32, c: impl Into<Paint>) {
        // Ligne de base sur un pixel entier : texte net, comme Chromium.
        let (dy, k) = (self.matrix.m32 + l.base, self.scale);
        let y = if self.still() { ((y + dy) * k).round() / k - dy } else { y };
        let opacity = self.source(&c.into());
        unsafe {
            cairo_new_path(self.cr);
            cairo_move_to(self.cr, x as f64, (y + l.base - l.drawn_base) as f64);
            if opacity < 0.999 {
                cairo_push_group(self.cr);
                pango_cairo_show_layout(self.cr, l.obj);
                cairo_pop_group_to_source(self.cr);
                cairo_paint_with_alpha(self.cr, opacity as f64);
            } else {
                pango_cairo_show_layout(self.cr, l.obj);
            }
        }
    }

    /// Couleur des caractères `a..b`, à redonner avant chaque dessin.
    pub fn tint(&self, l: &Layout, a: usize, b: usize, c: Color) {
        unsafe {
            let old = pango_layout_get_attributes(l.obj);
            let list = if old.is_null() { pango_attr_list_new() } else { pango_attr_list_copy(old) };
            let (ba, bb) = (l.byte(a) as usize, l.byte(b) as usize);
            let v = |x: f32| (x.clamp(0.0, 1.0) * 65535.0) as u16;
            let fg = pango_attr_foreground_new(v(c.r), v(c.g), v(c.b));
            (*fg).start_index = ba as u32;
            (*fg).end_index = bb as u32;
            pango_attr_list_change(list, fg);
            let alpha = pango_attr_foreground_alpha_new(v(c.a).max(1));
            (*alpha).start_index = ba as u32;
            (*alpha).end_index = bb as u32;
            pango_attr_list_change(list, alpha);
            pango_layout_set_attributes(l.obj, list);
            pango_attr_list_unref(list);
        }
    }

    /// Une ligne alignée à gauche, coupée par « … » au-delà de `max`. Renvoie sa largeur.
    pub fn text(&mut self, t: &str, s: &Style, x: f32, y: f32, max: f32, c: Color) -> f32 {
        let Some(l) = self.layout(t, s, max.max(1.0), false) else { return 0.0 };
        self.draw(&l, x, y, c);
        l.w
    }

    /// Une ligne centrée dans un rectangle.
    pub fn text_in(&mut self, t: &str, s: &Style, r: &Rect, c: Color) {
        let Some(l) = self.layout(t, s, 4000.0, false) else { return };
        self.draw(&l, r.cx() - l.w / 2.0, r.cy() - l.h / 2.0, c);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fondu_de_groupe_et_bords() {
        let (w, h) = (300, 900);
        let s = Surface::new(w, h).unwrap();
        let mut cv = Canvas::new(1.0).unwrap();
        let all = Rect::new(0.0, 0.0, w as f32, h as f32);
        cv.begin(&s, &Px { left: 0, top: 0, right: w, bottom: h }).unwrap();
        cv.fill(&all, 0.0, Color::hex(0x0000ff));
        cv.group(&all, 0.5);
        cv.fade_mask(&all, &[(0.0, 0.0), (100.0, 1.0)]);
        cv.fill(&all, 0.0, Color::hex(0xff0000));
        cv.pop();
        cv.pop();
        cv.end().unwrap();
        let red = |y: i32| s.pixels()[((y * w + w / 2) * 4 + 2) as usize] as i32;
        assert!(red(0) <= 2 && (red(50) - 64).abs() <= 3, "{} {}", red(0), red(50));
        assert!((101..h).all(|y| (red(y) - 128).abs() <= 1));
    }

    #[test]
    fn positions_du_texte() {
        let mut cv = Canvas::new(1.0).unwrap();
        let l = cv.layout("Bonjour é😀", &crate::gfx::text(14.0, 400), 500.0, false).unwrap();
        assert!(l.w > 40.0);
        assert_eq!(l.hit(-5.0), 0);
        let n = "Bonjour é😀".encode_utf16().count() as u32;
        assert_eq!(l.hit(1000.0), n);
        assert!(l.caret(3) > 0.0 && l.caret(3) < l.caret(5));
    }
}
