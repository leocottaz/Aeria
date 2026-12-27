//! Dessin : types communs à toutes les plateformes (couleurs, rectangles, tracés SVG, courbes CSS).
//! Le rendu lui-même est dans `d2d.rs` (Windows). Un autre système fournit un `Canvas` de même forme.

#[cfg(target_os = "linux")]
mod cairo;
#[cfg(windows)]
mod d2d;
pub mod image;
#[cfg(windows)]
mod pixels;
#[cfg(target_os = "linux")]
pub use cairo::{Canvas, Layout, Surface};
#[cfg(windows)]
pub use d2d::{Canvas, Layout};
pub use image::Image;
#[cfg(windows)]
pub use pixels::Surface;

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Color {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Color {
    pub const WHITE: Color = Color::rgba(255, 255, 255, 1.0);

    pub const fn rgba(r: u8, g: u8, b: u8, a: f32) -> Color {
        Color { r: r as f32 / 255.0, g: g as f32 / 255.0, b: b as f32 / 255.0, a }
    }
    pub const fn hex(v: u32) -> Color {
        Color::rgba((v >> 16) as u8, (v >> 8) as u8, v as u8, 1.0)
    }
    /// `color-mix(in srgb, self p%, transparent)` : même teinte, opacité multipliée.
    pub fn fade(self, p: f32) -> Color {
        Color { a: self.a * p, ..self }
    }
    /// `filter: saturate(p)` du CSS.
    pub fn saturate(self, p: f32) -> Color {
        let l = 0.213 * self.r + 0.715 * self.g + 0.072 * self.b;
        let f = |x: f32| l + (x - l) * p;
        Color { r: f(self.r), g: f(self.g), b: f(self.b), a: self.a }
    }
    /// Couleur vue quand `self` est peinte sur `back`, opaque.
    pub fn over(self, back: Color) -> Color {
        let f = |x: f32, y: f32| y + (x - y) * self.a;
        Color { r: f(self.r, back.r), g: f(self.g, back.g), b: f(self.b, back.b), a: 1.0 }
    }
    /// Contraste WCAG entre deux couleurs opaques, de 1 à 21 (4,5 = texte courant lisible).
    pub fn contrast(self, other: Color) -> f32 {
        let f = |x: f32| if x <= 0.04045 { x / 12.92 } else { ((x + 0.055) / 1.055).powf(2.4) };
        let l = |c: Color| 0.2126 * f(c.r) + 0.7152 * f(c.g) + 0.0722 * f(c.b) + 0.05;
        let (a, b) = (l(self), l(other));
        a.max(b) / a.min(b)
    }
    /// `color-mix(in srgb, self p%, other)`, en alpha prémultiplié comme en CSS.
    pub fn mix(self, p: f32, other: Color) -> Color {
        let q = 1.0 - p;
        let a = self.a * p + other.a * q;
        if a <= 0.0 {
            return Color { a: 0.0, ..self };
        }
        let f = |x: f32, y: f32| (x * self.a * p + y * other.a * q) / a;
        Color { r: f(self.r, other.r), g: f(self.g, other.g), b: f(self.b, other.b), a }
    }
}

/// Rectangle en pixels entiers (zone de surface, écran).
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Px {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Px {
    pub fn w(&self) -> i32 {
        self.right - self.left
    }
    pub fn h(&self) -> i32 {
        self.bottom - self.top
    }
    pub fn contains(&self, x: i32, y: i32, grow: i32) -> bool {
        x >= self.left - grow && x < self.right + grow && y >= self.top - grow && y < self.bottom + grow
    }
}

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect { x, y, w, h }
    }
    pub fn right(&self) -> f32 {
        self.x + self.w
    }
    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }
    pub fn cx(&self) -> f32 {
        self.x + self.w / 2.0
    }
    pub fn cy(&self) -> f32 {
        self.y + self.h / 2.0
    }
    pub fn inset(&self, d: f32) -> Rect {
        Rect::new(self.x + d, self.y + d, (self.w - 2.0 * d).max(0.0), (self.h - 2.0 * d).max(0.0))
    }
    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.right() && y >= self.y && y < self.bottom()
    }
    pub fn centered(cx: f32, cy: f32, w: f32, h: f32) -> Rect {
        Rect::new(cx - w / 2.0, cy - h / 2.0, w, h)
    }
    pub fn intersect(&self, o: &Rect) -> Rect {
        let (x, y) = (self.x.max(o.x), self.y.max(o.y));
        Rect::new(x, y, (self.right().min(o.right()) - x).max(0.0), (self.bottom().min(o.bottom()) - y).max(0.0))
    }
}

/// Remplissage : couleur unie ou dégradé. Les arrêts sont (position 0..1, couleur).
#[derive(Clone)]
pub enum Paint {
    Solid(Color),
    /// `linear-gradient(<angle>deg, …)` dans un rectangle.
    Linear(Rect, f32, Vec<(f32, Color)>),
    /// `radial-gradient(circle <rayon> at cx cy, …)`.
    Radial(f32, f32, f32, Vec<(f32, Color)>),
    /// `radial-gradient(<rx> <ry> at cx cy, …)`.
    Ellipse(f32, f32, f32, f32, Vec<(f32, Color)>),
    /// Image étirée dans un rectangle, avec son opacité.
    Image(Image, Rect, f32),
}

impl From<Color> for Paint {
    fn from(c: Color) -> Paint {
        Paint::Solid(c)
    }
}

pub fn linear(r: Rect, deg: f32, a: Color, b: Color) -> Paint {
    Paint::Linear(r, deg, vec![(0.0, a), (1.0, b)])
}

/// Extrémités de la ligne de dégradé d'un `linear-gradient` CSS (0° = vers le haut, 90° = vers la droite).
pub fn gradient_line(r: &Rect, deg: f32) -> ((f32, f32), (f32, f32)) {
    let (s, c) = deg.to_radians().sin_cos();
    let half = ((r.w * s).abs() + (r.h * c).abs()) / 2.0;
    ((r.cx() - s * half, r.cy() + c * half), (r.cx() + s * half, r.cy() - c * half))
}

/// Une ombre de `box-shadow`.
#[derive(Clone, Copy, PartialEq)]
pub struct Shadow {
    pub inset: bool,
    /// lueur : le dessous de la boîte est peint aussi (`text-shadow`)
    pub full: bool,
    pub dy: f32,
    pub blur: f32,
    pub spread: f32,
    pub color: Color,
}

pub const fn shadow(dy: f32, blur: f32, spread: f32, color: Color) -> Shadow {
    Shadow { inset: false, full: false, dy, blur, spread, color }
}
/// Lueur derrière un texte : pas une boîte percée comme `shadow`, une tache continue.
pub const fn glow(blur: f32, color: Color) -> Shadow {
    Shadow { inset: false, full: true, dy: 0.0, blur, spread: 0.0, color }
}
pub const fn inset(dy: f32, blur: f32, color: Color) -> Shadow {
    Shadow { inset: true, full: false, dy, blur, spread: 0.0, color }
}

/// Mise en forme d'un texte riche (`Canvas::rich`) : un drapeau par caractère UTF-16. Ceux des notes, et :
pub use aeria_core::note::{BOLD, ITALIC, STRIKE, UNDER};
/// code en ligne : police à chasse fixe, un peu d'air de chaque côté
pub const CODE: u8 = 32;
/// lien : souligné ; sa couleur vient de `Canvas::tint`
pub const LINK: u8 = 64;

/// Symbole que le web affiche en noir et blanc (« ⏱ ») et non en émoji de couleur (« ⏰ »).
fn text_symbol(c: u16) -> bool {
    // Caractères « Emoji_Presentation » de ces plages : eux restent en couleur.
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

#[derive(Clone, Copy, PartialEq)]
pub enum Family {
    Text,
    Display,
    /// chasse fixe
    Mono,
}

/// Style de texte. `line` = hauteur de ligne en px ; `spacing` = `letter-spacing`.
#[derive(Clone, Copy, PartialEq)]
pub struct Style {
    pub family: Family,
    pub size: f32,
    pub weight: u16,
    pub line: f32,
    pub spacing: f32,
    pub tabular: bool,
    pub strike: bool,
    /// lignes centrées dans la largeur demandée à `Canvas::layout`
    pub centered: bool,
}

pub const fn text(size: f32, weight: u16) -> Style {
    Style { family: Family::Text, size, weight, line: size * 1.45, spacing: 0.0, tabular: false, strike: false, centered: false }
}
pub const fn mono(size: f32, line: f32) -> Style {
    Style { family: Family::Mono, line, ..text(size, 400) }
}
pub const fn display(size: f32, weight: u16, line: f32) -> Style {
    Style { family: Family::Display, size, weight, line, spacing: 0.0, tabular: false, strike: false, centered: false }
}

impl Style {
    pub const fn spaced(mut self, v: f32) -> Style {
        self.spacing = v;
        self
    }
    pub const fn tabular(mut self) -> Style {
        self.tabular = true;
        self
    }
    pub const fn strike(mut self, on: bool) -> Style {
        self.strike = on;
        self
    }
    pub const fn centered(mut self) -> Style {
        self.centered = true;
        self
    }
    pub const fn line(mut self, px: f32) -> Style {
        self.line = px;
        self
    }
}

// ------------------------------------------------------------------ tracés SVG

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Seg {
    Move(f32, f32),
    Line(f32, f32),
    Cubic(f32, f32, f32, f32, f32, f32),
    /// rayons, rotation, grand arc, sens horaire, arrivée
    Arc(f32, f32, f32, bool, bool, f32, f32),
    Close,
}

/// Lit l'attribut `d` d'un `<path>` (commandes M L H V C S A Z, absolues et relatives).
pub fn parse_path(d: &str) -> Vec<Seg> {
    let b = d.as_bytes();
    let mut i = 0;
    let mut out = Vec::new();
    let (mut x, mut y, mut sx, mut sy) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
    let mut ctrl: Option<(f32, f32)> = None; // dernier point de contrôle (commande S)
    let mut cmd = b'M';

    fn skip(b: &[u8], i: &mut usize) {
        while *i < b.len() && (b[*i].is_ascii_whitespace() || b[*i] == b',') {
            *i += 1;
        }
    }
    fn num(d: &str, i: &mut usize) -> Option<f32> {
        let b = d.as_bytes();
        skip(b, i);
        let st = *i;
        if *i < b.len() && (b[*i] == b'-' || b[*i] == b'+') {
            *i += 1;
        }
        let mut dot = false;
        while *i < b.len() && (b[*i].is_ascii_digit() || (b[*i] == b'.' && !dot)) {
            dot |= b[*i] == b'.';
            *i += 1;
        }
        d[st..*i].parse().ok()
    }
    fn flag(b: &[u8], i: &mut usize) -> Option<bool> {
        skip(b, i);
        let v = *b.get(*i)?;
        *i += 1;
        Some(v == b'1')
    }

    loop {
        skip(b, &mut i);
        if i >= b.len() {
            return out;
        }
        if b[i].is_ascii_alphabetic() {
            cmd = b[i];
            i += 1;
        }
        let rel = cmd.is_ascii_lowercase();
        let (ox, oy) = if rel { (x, y) } else { (0.0, 0.0) };
        let mut next_ctrl = None;
        let ok = (|| -> Option<()> {
            match cmd.to_ascii_uppercase() {
                b'M' => {
                    (x, y) = (ox + num(d, &mut i)?, oy + num(d, &mut i)?);
                    (sx, sy) = (x, y);
                    out.push(Seg::Move(x, y));
                    cmd = if rel { b'l' } else { b'L' };
                }
                b'L' => {
                    (x, y) = (ox + num(d, &mut i)?, oy + num(d, &mut i)?);
                    out.push(Seg::Line(x, y));
                }
                b'H' => {
                    x = ox + num(d, &mut i)?;
                    out.push(Seg::Line(x, y));
                }
                b'V' => {
                    y = oy + num(d, &mut i)?;
                    out.push(Seg::Line(x, y));
                }
                c @ (b'C' | b'S') => {
                    let (x1, y1) = if c == b'C' {
                        (ox + num(d, &mut i)?, oy + num(d, &mut i)?)
                    } else {
                        ctrl.map_or((x, y), |(cx, cy)| (2.0 * x - cx, 2.0 * y - cy))
                    };
                    let (x2, y2) = (ox + num(d, &mut i)?, oy + num(d, &mut i)?);
                    (x, y) = (ox + num(d, &mut i)?, oy + num(d, &mut i)?);
                    out.push(Seg::Cubic(x1, y1, x2, y2, x, y));
                    next_ctrl = Some((x2, y2));
                }
                b'A' => {
                    let (rx, ry, rot) = (num(d, &mut i)?, num(d, &mut i)?, num(d, &mut i)?);
                    let (large, sweep) = (flag(b, &mut i)?, flag(b, &mut i)?);
                    (x, y) = (ox + num(d, &mut i)?, oy + num(d, &mut i)?);
                    out.push(Seg::Arc(rx, ry, rot, large, sweep, x, y));
                }
                b'Z' => {
                    out.push(Seg::Close);
                    (x, y) = (sx, sy);
                }
                _ => return None,
            }
            Some(())
        })();
        if ok.is_none() {
            return out; // tracé mal formé : on garde ce qui a été lu
        }
        ctrl = next_ctrl;
    }
}

// ------------------------------------------------------------------ courbes

#[derive(Clone, Copy, PartialEq)]
pub enum Ease {
    Linear,
    Css,
    InOut,
    Smooth,
    Spring,
    /// remplissage de la barre de progression
    Strip,
}

impl Ease {
    pub fn at(self, t: f32) -> f32 {
        let t = t.clamp(0.0, 1.0);
        let (x1, y1, x2, y2) = match self {
            Ease::Linear => return t,
            Ease::Css => (0.25, 0.1, 0.25, 1.0),
            Ease::InOut => (0.42, 0.0, 0.58, 1.0),
            Ease::Smooth => (0.22, 1.0, 0.36, 1.0),
            Ease::Spring => (0.34, 1.56, 0.64, 1.0),
            Ease::Strip => (0.4, 0.0, 0.6, 1.0),
        };
        if t == 0.0 || t == 1.0 {
            return t;
        }
        // cubic-bezier : on cherche le paramètre u tel que x(u) = t (x est croissante).
        let f = |a: f32, b: f32, u: f32| {
            let v = 1.0 - u;
            3.0 * v * v * u * a + 3.0 * v * u * u * b + u * u * u
        };
        let (mut lo, mut hi) = (0.0f32, 1.0f32);
        for _ in 0..22 {
            let mid = (lo + hi) / 2.0;
            if f(x1, x2, mid) < t {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        f(y1, y2, (lo + hi) / 2.0)
    }
}

pub fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

// ------------------------------------------------------------------ ombres

/// Ombres d'une boîte arrondie, calculées une fois puis étirées (neuf tranches).
/// `pixels` : BGRA prémultiplié, `w` × `h` ; la boîte y occupe `margin` px de retrait.
pub struct ShadowTile {
    pub pixels: Vec<u8>,
    pub w: usize,
    pub h: usize,
    pub margin: usize,
}

/// Couverture (0..1) d'un rectangle arrondi au centre du pixel (x, y).
fn cover(x: f32, y: f32, rx: f32, ry: f32, rw: f32, rh: f32, r: f32) -> f32 {
    if rw <= 0.0 || rh <= 0.0 {
        return 0.0;
    }
    let r = r.min(rw / 2.0).min(rh / 2.0).max(0.0);
    let dx = (x - (rx + rw / 2.0)).abs() - (rw / 2.0 - r);
    let dy = (y - (ry + rh / 2.0)).abs() - (rh / 2.0 - r);
    let dist = (dx.max(0.0).powi(2) + dy.max(0.0).powi(2)).sqrt() + dx.max(dy).min(0.0) - r;
    (0.5 - dist).clamp(0.0, 1.0)
}

/// Flou gaussien séparable, bords prolongés. Chaque ligne (puis colonne) est recopiée avec ses bords dans un tampon
/// contigu : le produit avec le noyau se fait sur des tranches, sans bornage, et le compilateur le vectorise
/// (l'ouverture du panneau calcule une quinzaine d'ombres de 30 px de flou d'un coup).
pub(crate) fn blur(buf: &mut [f32], w: usize, h: usize, sigma: f32) {
    if sigma < 0.1 || w == 0 || h == 0 {
        return;
    }
    let n = (sigma * 3.0).ceil() as usize;
    let mut k: Vec<f32> = (0..=2 * n).map(|i| {
        let d = i as f32 - n as f32;
        (-(d * d) / (2.0 * sigma * sigma)).exp()
    }).collect();
    let sum: f32 = k.iter().sum();
    k.iter_mut().for_each(|v| *v /= sum);
    let mut pad = vec![0.0f32; w.max(h) + 2 * n];
    let mut out = vec![0.0f32; w.max(h)];
    let run = |pad: &mut [f32], len: usize, out: &mut [f32]| {
        let (first, last) = (pad[n], pad[n + len - 1]);
        pad[..n].fill(first);
        pad[n + len..n + len + n].fill(last);
        for (i, o) in out[..len].iter_mut().enumerate() {
            *o = pad[i..i + 2 * n + 1].iter().zip(&k).map(|(a, b)| a * b).sum();
        }
    };
    for y in 0..h {
        let row = &mut buf[y * w..(y + 1) * w];
        pad[n..n + w].copy_from_slice(row);
        run(&mut pad, w, &mut out);
        row.copy_from_slice(&out[..w]);
    }
    for x in 0..w {
        for y in 0..h {
            pad[n + y] = buf[y * w + x];
        }
        run(&mut pad, h, &mut out);
        for y in 0..h {
            buf[y * w + x] = out[y];
        }
    }
}

/// Boîte de `bw` × `bh` px et de rayon `r` px ; ombre déjà convertie en px. Seule l'opacité est gardée (un octet par px).
///
/// Les tuiles déjà calculées sont gardées même quand le moteur de dessin est rendu (dock caché) : sans cela,
/// chaque ouverture du panneau recalculait une quinzaine d'ombres et figeait son animation. Plafond : 4 Mo.
pub fn shadow_tile(bw: usize, bh: usize, r: f32, s: &Shadow) -> std::rc::Rc<ShadowTile> {
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::rc::Rc;
    const MAX_BYTES: usize = 4 << 20;
    thread_local! {
        static TILES: RefCell<(HashMap<[u32; 9], Rc<ShadowTile>>, usize)> = RefCell::new((HashMap::new(), 0));
    }
    let key = [bw as u32, bh as u32, r.to_bits(), s.dy.to_bits(), s.blur.to_bits(), s.spread.to_bits(),
        s.inset as u32, s.full as u32, 0];
    if let Some(t) = TILES.with(|c| c.borrow().0.get(&key).cloned()) {
        return t;
    }
    let t = Rc::new(make_shadow_tile(bw, bh, r, s));
    TILES.with(|c| {
        let mut c = c.borrow_mut();
        if c.1 + t.pixels.len() > MAX_BYTES {
            *c = (HashMap::new(), 0);
        }
        c.1 += t.pixels.len();
        c.0.insert(key, t.clone());
    });
    t
}

fn make_shadow_tile(bw: usize, bh: usize, r: f32, s: &Shadow) -> ShadowTile {
    let margin = if s.inset { 0 } else { (s.blur * 1.5 + s.spread.max(0.0) + s.dy.abs()).ceil() as usize + 1 };
    let (w, h) = (bw + 2 * margin, bh + 2 * margin);
    let (m, fw, fh) = (margin as f32, bw as f32, bh as f32);
    let at = |i: usize| ((i % w) as f32 + 0.5, (i / w) as f32 + 0.5);
    let g = if s.inset { -s.spread } else { s.spread };
    let mut a: Vec<f32> = (0..w * h)
        .map(|i| {
            let (x, y) = at(i);
            let c = cover(x, y, m - g, m - g + s.dy, fw + 2.0 * g, fh + 2.0 * g, if r > 0.0 { r + g } else { 0.0 });
            if s.inset { 1.0 - c } else { c }
        })
        .collect();
    blur(&mut a, w, h, s.blur / 2.0);
    let pixels = a.iter().enumerate().map(|(i, v)| {
        let (x, y) = at(i);
        let inside = cover(x, y, m, m, fw, fh, r);
        // Comme en CSS : une ombre portée n'est jamais dessinée sous la boîte, une ombre interne jamais dehors.
        let keep = if s.full { 1.0 } else if s.inset { inside } else { 1.0 - inside };
        (v * keep * 255.0 + 0.5) as u8
    });
    ShadowTile { pixels: pixels.collect(), w, h, margin }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lit_les_traces_svg() {
        use Seg::*;
        assert_eq!(parse_path("M5 12h14"), [Move(5., 12.), Line(19., 12.)]);
        // Coordonnées implicites et signes collés.
        assert_eq!(parse_path("M20 6 9 17l-5-5"), [Move(20., 6.), Line(9., 17.), Line(4., 12.)]);
        assert_eq!(parse_path("M0 0a.5.5 0 0 1 0-.96z"), [Move(0., 0.), Arc(0.5, 0.5, 0., false, true, 0., -0.96), Close]);
    }

    #[test]
    fn toutes_les_icones_se_lisent() {
        for n in ["bell", "sun", "sparkles", "note", "sliders", "pin", "check", "clock", "timer", "todo", "star", "mic"] {
            let shapes = crate::icons::get(n);
            assert!(!shapes.is_empty(), "{n}");
            for (d, _) in shapes {
                assert!(parse_path(d).len() >= 2, "{n} : {d}");
            }
        }
    }

    #[test]
    fn courbes_css() {
        for e in [Ease::Css, Ease::InOut, Ease::Smooth, Ease::Spring] {
            assert_eq!((e.at(0.0), e.at(1.0)), (0.0, 1.0));
        }
        assert!((Ease::InOut.at(0.5) - 0.5).abs() < 1e-3);
        assert!(Ease::Spring.at(0.6) > 1.0, "le ressort dépasse");
    }

    #[test]
    fn ombre_hors_de_la_boite() {
        let t = shadow_tile(20, 20, 4.0, &shadow(0.0, 6.0, 0.0, Color::WHITE));
        let at = |x: usize, y: usize| t.pixels[y * t.w + x];
        assert_eq!(at(t.w / 2, t.h / 2), 0);
        assert!(at(t.w / 2, t.margin - 1) > 60);
    }

    #[test]
    fn flou_identique_a_la_reference() {
        // Ancienne version, point par point avec bornage : le nouveau flou doit donner la même image.
        fn reference(buf: &mut [f32], w: usize, h: usize, sigma: f32) {
            let n = (sigma * 3.0).ceil() as i32;
            let mut k: Vec<f32> = (-n..=n).map(|i| (-(i * i) as f32 / (2.0 * sigma * sigma)).exp()).collect();
            let sum: f32 = k.iter().sum();
            k.iter_mut().for_each(|v| *v /= sum);
            let mut line = vec![0.0; w.max(h)];
            let mut pass = |count: usize, len: usize, at: &dyn Fn(usize, usize) -> usize| {
                for l in 0..count {
                    for (i, v) in line[..len].iter_mut().enumerate() {
                        *v = (-n..=n).map(|d| buf[at(l, (i as i32 + d).clamp(0, len as i32 - 1) as usize)] * k[(d + n) as usize]).sum();
                    }
                    for (i, v) in line[..len].iter().enumerate() {
                        buf[at(l, i)] = *v;
                    }
                }
            };
            pass(h, w, &|l, i| l * w + i);
            pass(w, h, &|l, i| i * w + l);
        }
        for (w, h, sigma) in [(37, 23, 4.0), (5, 60, 9.5), (90, 70, 22.5), (1, 1, 3.0)] {
            let src: Vec<f32> = (0..w * h).map(|i| ((i * 7919) % 101) as f32 / 100.0).collect();
            let (mut a, mut b) = (src.clone(), src);
            blur(&mut a, w, h, sigma);
            reference(&mut b, w, h, sigma);
            let worst = a.iter().zip(&b).map(|(x, y)| (x - y).abs()).fold(0.0, f32::max);
            assert!(worst < 1e-4, "{w}x{h} σ {sigma} : écart {worst}");
        }
    }

    #[test]
    fn melange_avec_transparent() {
        let c = Color::hex(0x8b7cff).mix(0.2, Color::hex(0xffffff).fade(0.0));
        assert!((c.a - 0.2).abs() < 1e-5 && (c.r - 139.0 / 255.0).abs() < 1e-4);
    }
}
