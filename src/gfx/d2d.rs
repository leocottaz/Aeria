//! Rendu Windows : Direct2D logiciel dans un bitmap en mémoire, texte DirectWrite.
//! Pas de périphérique GPU : c'est lui (et ses pilotes) qui coûte le plus de mémoire dans un dock.

use super::pixels::{Raw, Saved, Surface};
use super::*;
use std::cell::RefCell;
use std::collections::HashMap;
use std::mem::ManuallyDrop;
use std::rc::Rc;
use windows::core::{w, Interface, Result, PCWSTR};
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_A8_UNORM, DXGI_FORMAT_B8G8R8A8_UNORM};
use windows_numerics::{Matrix3x2, Vector2};

const FORMAT: D2D1_PIXEL_FORMAT =
    D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED };
/// Un seul canal, l'opacité : quatre fois moins de mémoire.
const MASK: D2D1_PIXEL_FORMAT =
    D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED };
/// Mémoire gardée pour les ombres déjà calculées (octets).
const TILES_MAX: usize = 2 << 20;

fn v(x: f32, y: f32) -> Vector2 {
    Vector2 { x, y }
}
fn rf(r: &Rect) -> D2D_RECT_F {
    D2D_RECT_F { left: r.x, top: r.y, right: r.right(), bottom: r.bottom() }
}
fn cf(c: Color) -> D2D1_COLOR_F {
    D2D1_COLOR_F { r: c.r, g: c.g, b: c.b, a: c.a }
}

pub struct Layout {
    obj: IDWriteTextLayout,
    /// ligne de base de la première ligne
    pub base: f32,
    pub w: f32,
    pub h: f32,
    /// hauteur des lettres (montante + descendante), centrée dans la ligne
    pub glyph: f32,
    line: f32,
}

impl Layout {
    /// Hauteur d'une ligne.
    pub fn line(&self) -> f32 {
        self.line
    }
    /// Abscisse du curseur avant le caractère UTF-16 `pos`.
    pub fn caret(&self, pos: u32) -> f32 {
        let (mut x, mut y, mut m) = (0.0, 0.0, DWRITE_HIT_TEST_METRICS::default());
        let _ = unsafe { self.obj.HitTestTextPosition(pos, false, &mut x, &mut y, &mut m) };
        x
    }
    /// Position UTF-16 la plus proche de l'abscisse `x`.
    pub fn hit(&self, x: f32) -> u32 {
        let (mut trail, mut inside, mut m) = Default::default();
        let _: Result<()> = unsafe { self.obj.HitTestPoint(x, 1.0, &mut trail, &mut inside, &mut m) };
        m.textPosition + if trail.as_bool() { m.length } else { 0 }
    }

    /// Plusieurs lignes : abscisse du curseur avant `pos`, et haut de sa ligne.
    pub fn spot(&self, pos: usize) -> (f32, f32) {
        let (mut x, mut y, mut m) = (0.0, 0.0, DWRITE_HIT_TEST_METRICS::default());
        let _ = unsafe { self.obj.HitTestTextPosition(pos as u32, false, &mut x, &mut y, &mut m) };
        (x, self.row(&m))
    }
    /// Haut de la ligne : DirectWrite mesure la hauteur des lettres, pas celle de la ligne.
    fn row(&self, m: &DWRITE_HIT_TEST_METRICS) -> f32 {
        ((m.top + m.height / 2.0) / self.line).floor() * self.line
    }
    /// Plusieurs lignes : position la plus proche d'un point.
    pub fn pick(&self, x: f32, y: f32) -> usize {
        let (mut trail, mut inside, mut m) = Default::default();
        let y = y.clamp(1.0, self.h - 1.0);
        let _: Result<()> = unsafe { self.obj.HitTestPoint(x, y, &mut trail, &mut inside, &mut m) };
        let at = m.textPosition as usize;
        // Au bout d'une ligne coupée, la position suivante serait au début de la ligne d'après.
        let next = at + m.length as usize;
        if trail.as_bool() && self.spot(next).1 <= self.row(&m) + 1.0 { next } else { at }
    }
    /// Rectangles couverts par les caractères `a..b`, un ou plusieurs par ligne.
    pub fn boxes(&self, a: usize, b: usize) -> Vec<Rect> {
        let (at, len) = (a as u32, (b - a) as u32);
        let mut n = 0;
        unsafe {
            // Premier appel : le nombre de rectangles seulement.
            let _ = self.obj.HitTestTextRange(at, len, 0.0, 0.0, None, &mut n);
            let mut list = vec![DWRITE_HIT_TEST_METRICS::default(); n as usize];
            if self.obj.HitTestTextRange(at, len, 0.0, 0.0, Some(&mut list), &mut n).is_err() {
                return Vec::new();
            }
            list.iter().map(|m| Rect::new(m.left, self.row(m), m.width, self.line)).collect()
        }
    }
}

const MONO: [PCWSTR; 3] = [w!("Cascadia Code"), w!("Cascadia Mono"), w!("Consolas")];

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct FontKey(u8, u32, u16);

struct Font {
    format: IDWriteTextFormat,
    ellipsis: IDWriteInlineObject,
    height: f32,
    baseline: f32,
}

/// Découpe en cours : zone atteignable (px), et de quoi la refaire (rectangle et repère).
#[derive(Clone, Copy)]
struct Clip {
    area: RECT,
    rect: Rect,
    matrix: Matrix3x2,
}

/// Ce que `pop` doit défaire.
enum Pushed {
    Clip(Clip),
    Mix(Clip, Saved),
    Layer(RECT),
}

struct Tile {
    bmp: ID2D1Bitmap,
    /// largeur et hauteur des coins (px), 0 = pas de découpe ; ce qui est entre eux peut être étiré
    corner: (f32, f32),
    margin: f32,
    size: (f32, f32),
    /// la tranche du milieu est vide
    hollow: bool,
    used: u64,
}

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

/// Cible Direct2D logicielle qui écrit dans les pixels de la surface, et son pinceau.
fn target(factory: &ID2D1Factory, raw: Raw, scale: f32) -> Result<(ID2D1RenderTarget, ID2D1SolidColorBrush)> {
    let props = D2D1_RENDER_TARGET_PROPERTIES {
        r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
        pixelFormat: FORMAT,
        dpiX: 96.0 * scale,
        dpiY: 96.0 * scale,
        usage: D2D1_RENDER_TARGET_USAGE_NONE,
        minLevel: D2D1_FEATURE_LEVEL_DEFAULT,
    };
    unsafe {
        let rt = factory.CreateWicBitmapRenderTarget(&raw.bitmap(), &props)?;
        rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
        let brush = rt.CreateSolidColorBrush(&cf(Color::WHITE), None)?;
        Ok((rt, brush))
    }
}

pub struct Canvas {
    factory: ID2D1Factory,
    dwrite: IDWriteFactory6,
    tnum: IDWriteTypography,
    round: ID2D1StrokeStyle,
    rt: ID2D1RenderTarget,
    /// surface où `rt` dessine, et son numéro
    raw: Raw,
    target: usize,
    brush: ID2D1SolidColorBrush,
    scale: f32,
    matrix: Matrix3x2,
    saved: Vec<Matrix3x2>,
    pushed: Vec<Pushed>,
    /// partie de la surface en cours de dessin
    zone: Rect,
    fonts: HashMap<FontKey, Font>,
    layouts: HashMap<(String, u64), Rc<Layout>>,
    icons: HashMap<&'static str, ID2D1PathGeometry>,
    tiles: HashMap<[u32; 7], Tile>,
    /// numéro du dernier dessin d'ombre, pour oublier d'abord les plus anciennes
    turn: u64,
    orb: Option<([Color; 3], ID2D1Bitmap)>,
    /// images déjà données à la cible, par numéro, la dernière utilisée à la fin
    images: RefCell<Vec<(usize, ID2D1Bitmap)>>,
}

impl Canvas {
    pub fn new(scale: f32) -> Result<Canvas> {
        unsafe {
            let factory: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let dwrite: IDWriteFactory6 = DWriteCreateFactory(DWRITE_FACTORY_TYPE_ISOLATED)?;
            let tnum = dwrite.CreateTypography()?;
            tnum.AddFontFeature(DWRITE_FONT_FEATURE { nameTag: DWRITE_FONT_FEATURE_TAG_TABULAR_FIGURES, parameter: 1 })?;
            let round = factory.CreateStrokeStyle(
                &D2D1_STROKE_STYLE_PROPERTIES {
                    startCap: D2D1_CAP_STYLE_ROUND,
                    endCap: D2D1_CAP_STYLE_ROUND,
                    dashCap: D2D1_CAP_STYLE_ROUND,
                    lineJoin: D2D1_LINE_JOIN_ROUND,
                    miterLimit: 4.0,
                    dashStyle: D2D1_DASH_STYLE_SOLID,
                    dashOffset: 0.0,
                },
                None,
            )?;
            // Sert aux mesures de texte en attendant la vraie surface.
            let blank = Surface::new(1, 1)?;
            let (rt, brush) = target(&factory, blank.raw(), scale)?;
            Ok(Canvas {
                factory,
                dwrite,
                tnum,
                round,
                rt,
                raw: blank.raw(),
                target: 0,
                brush,
                scale,
                matrix: Matrix3x2::identity(),
                saved: Vec::new(),
                pushed: Vec::new(),
                zone: Rect::new(0.0, 0.0, 1.0, 1.0),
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
                // Ombres et pinceaux appartiennent à l'ancienne cible.
                self.tiles.clear();
                self.orb = None;
                self.images.get_mut().clear();
                (self.rt, self.brush) = target(&self.factory, s.raw(), self.scale)?;
                (self.raw, self.target) = (s.raw(), s.id);
            }
            self.rt.BeginDraw();
            let k = self.scale;
            self.zone = Rect::new(r.left as f32 / k, r.top as f32 / k, (r.right - r.left) as f32 / k, (r.bottom - r.top) as f32 / k);
            self.matrix = Matrix3x2::identity();
            self.rt.SetTransform(&self.matrix);
            self.rt.PushAxisAlignedClip(&rf(&self.zone), D2D1_ANTIALIAS_MODE_ALIASED);
            self.rt.Clear(Some(&D2D1_COLOR_F::default()));
        }
        if self.layouts.len() > 160 {
            self.layouts.clear();
        }
        // Un écran en demande environ 1 Mo.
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
        unsafe {
            self.rt.PopAxisAlignedClip();
            self.rt.EndDraw(None, None)
        }
    }

    pub fn scale(&self) -> f32 {
        self.scale
    }

    // -------------------------------------------------------------- repère

    pub fn save(&mut self) {
        self.saved.push(self.matrix);
    }
    pub fn restore(&mut self) {
        if let Some(m) = self.saved.pop() {
            self.matrix = m;
            unsafe { self.rt.SetTransform(&m) };
        }
    }
    fn apply(&mut self, m: Matrix3x2) {
        self.matrix = m * self.matrix;
        unsafe { self.rt.SetTransform(&self.matrix) };
    }
    pub fn translate(&mut self, x: f32, y: f32) {
        self.apply(Matrix3x2::translation(x, y));
    }
    pub fn scale_at(&mut self, sx: f32, sy: f32, cx: f32, cy: f32) {
        self.apply(Matrix3x2::scale_around(sx, sy, v(cx, cy)));
    }
    /// Rotation en degrés, sens horaire.
    pub fn rotate_at(&mut self, deg: f32, cx: f32, cy: f32) {
        let (s, c) = deg.to_radians().sin_cos();
        self.apply(Matrix3x2 { m11: c, m12: s, m21: -s, m22: c, m31: cx - c * cx + s * cy, m32: cy - s * cx - c * cy });
    }
    /// Rectangle local → repère de la vue (sans rotation).
    pub fn to_view(&self, r: &Rect) -> Rect {
        let m = &self.matrix;
        Rect::new(r.x * m.m11 + m.m31, r.y * m.m22 + m.m32, r.w * m.m11, r.h * m.m22)
    }

    // -------------------------------------------------------------- découpes et calques

    pub fn clip(&mut self, r: &Rect) {
        let c = Clip { area: self.reach(r), rect: *r, matrix: self.matrix };
        unsafe { self.rt.PushAxisAlignedClip(&rf(r), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE) };
        self.pushed.push(Pushed::Clip(c));
    }

    /// Pixels de la surface que l'on peut toucher en dessinant dans `r` (sans rotation), découpes en cours comprises.
    fn reach(&self, r: &Rect) -> RECT {
        let (r, k) = (self.to_view(r), self.scale);
        let full = RECT { left: 0, top: 0, right: self.raw.w, bottom: self.raw.h };
        let c = match self.pushed.last() {
            Some(Pushed::Clip(c) | Pushed::Mix(c, _)) => c.area,
            Some(Pushed::Layer(area)) => *area,
            None => full,
        };
        RECT {
            left: ((r.x * k).floor() as i32).max(c.left),
            top: ((r.y * k).floor() as i32).max(c.top),
            right: ((r.right() * k).ceil() as i32).min(c.right),
            bottom: ((r.bottom() * k).ceil() as i32).min(c.bottom),
        }
    }

    /// Met de côté l'image sous `bounds` ; `pop` y mélangera ce qui aura été dessiné, avec l'opacité `at(y local)`.
    /// Un calque Direct2D donnerait le même résultat, mais il occupe la taille du panneau et n'est jamais rendu.
    fn mix(&mut self, bounds: &Rect, at: impl Fn(f32) -> f32) {
        let (c, k) = (Clip { area: self.reach(bounds), rect: *bounds, matrix: self.matrix }, self.scale);
        self.settle(None);
        let saved = unsafe { self.raw.save(c.area, |y| at(((y as f32 + 0.5) / k - c.matrix.m32) / c.matrix.m22)) };
        unsafe { self.rt.PushAxisAlignedClip(&rf(bounds), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE) };
        self.pushed.push(Pushed::Mix(c, saved));
    }

    /// Attend que tout ce qui est dessiné soit dans les pixels. `Flush` ne suffit pas (Direct2D écrit par bandes, plus
    /// tard) : il faut clore le dessin, donc défaire et refaire les découpes en cours.
    /// `back` est mélangé entre les deux : une découpe aux bords fractionnaires garde une copie de l'image prise à son
    /// ouverture, et la remettrait par-dessus un mélange fait après.
    fn settle(&mut self, back: Option<&Saved>) {
        let clips = self.pushed.iter().filter_map(|p| match p {
            Pushed::Clip(c) | Pushed::Mix(c, _) => Some(*c),
            Pushed::Layer(_) => None,
        });
        let clips: Vec<Clip> = clips.collect();
        debug_assert_eq!(clips.len(), self.pushed.len(), "un calque n'est dans l'image qu'une fois fermé");
        unsafe {
            (0..=clips.len()).for_each(|_| self.rt.PopAxisAlignedClip());
            // Une erreur ici se reproduit à la fin de l'image, où elle est traitée.
            let _ = self.rt.EndDraw(None, None);
            if let Some(s) = back {
                self.raw.blend(s);
            }
            self.rt.BeginDraw();
            self.rt.SetTransform(&Matrix3x2::identity());
            self.rt.PushAxisAlignedClip(&rf(&self.zone), D2D1_ANTIALIAS_MODE_ALIASED);
            for c in &clips {
                self.rt.SetTransform(&c.matrix);
                self.rt.PushAxisAlignedClip(&rf(&c.rect), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
            }
            self.rt.SetTransform(&self.matrix);
        }
    }

    /// Opacité de groupe : tout ce qui suit, jusqu'à `pop`, est dessiné puis estompé d'un bloc.
    pub fn group(&mut self, bounds: &Rect, opacity: f32) {
        self.mix(bounds, |_| opacity);
    }
    /// Masque en dégradé vertical (`mask-image: linear-gradient(...)`) ; arrêts = (y local, opacité), de haut en bas.
    pub fn fade_mask(&mut self, bounds: &Rect, stops: &[(f32, f32)]) {
        self.mix(bounds, |y| {
            let i = stops.partition_point(|s| s.0 <= y);
            match (i.checked_sub(1).map(|i| stops[i]), stops.get(i)) {
                (Some(a), Some(b)) => a.1 + (b.1 - a.1) * (y - a.0) / (b.0 - a.0),
                (Some(a), None) => a.1,
                (None, Some(b)) => b.1,
                (None, None) => 1.0,
            }
        });
    }
    /// Découpe selon un tracé. Passe par un calque : à réserver aux petites zones.
    pub fn clip_path(&mut self, bounds: &Rect, segs: &[Seg]) {
        let p = D2D1_LAYER_PARAMETERS {
            contentBounds: rf(bounds),
            geometricMask: ManuallyDrop::new(self.path(segs, 1.0).and_then(|g| g.cast()).ok()),
            maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
            maskTransform: Matrix3x2::identity(),
            opacity: 1.0,
            opacityBrush: ManuallyDrop::new(None),
            layerOptions: D2D1_LAYER_OPTIONS_NONE,
        };
        let area = self.reach(bounds);
        unsafe { self.rt.PushLayer(&p, None::<&ID2D1Layer>) };
        drop(ManuallyDrop::into_inner(p.geometricMask)); // PushLayer garde sa propre référence
        self.pushed.push(Pushed::Layer(area));
    }
    pub fn pop(&mut self) {
        unsafe {
            match self.pushed.pop() {
                Some(Pushed::Clip(_)) => self.rt.PopAxisAlignedClip(),
                Some(Pushed::Layer(_)) => self.rt.PopLayer(),
                Some(Pushed::Mix(_, saved)) => {
                    self.rt.PopAxisAlignedClip();
                    self.settle(Some(&saved));
                }
                None => {}
            }
        }
    }

    // -------------------------------------------------------------- formes

    fn brush(&self, p: &Paint) -> Option<ID2D1Brush> {
        unsafe {
            match p {
                Paint::Solid(c) => {
                    self.brush.SetColor(&cf(*c));
                    self.brush.cast().ok()
                }
                Paint::Linear(r, deg, stops) => {
                    let (a, b) = gradient_line(r, *deg);
                    let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES { startPoint: v(a.0, a.1), endPoint: v(b.0, b.1) };
                    self.rt.CreateLinearGradientBrush(&props, None, &self.stops(stops)?).ok()?.cast().ok()
                }
                Paint::Radial(cx, cy, r, stops) => {
                    return self.brush(&Paint::Ellipse(*cx, *cy, *r, *r, stops.clone()));
                }
                Paint::Ellipse(cx, cy, rx, ry, stops) => {
                    let props = D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
                        center: v(*cx, *cy),
                        gradientOriginOffset: v(0.0, 0.0),
                        radiusX: *rx,
                        radiusY: *ry,
                    };
                    self.rt.CreateRadialGradientBrush(&props, None, &self.stops(stops)?).ok()?.cast().ok()
                }
                Paint::Image(i, r, opacity) => {
                    let props = D2D1_BITMAP_BRUSH_PROPERTIES {
                        extendModeX: D2D1_EXTEND_MODE_CLAMP,
                        extendModeY: D2D1_EXTEND_MODE_CLAMP,
                        interpolationMode: D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                    };
                    let (kx, ky) = (r.w / i.w as f32, r.h / i.h as f32);
                    let place = Matrix3x2 { m11: kx, m12: 0.0, m21: 0.0, m22: ky, m31: r.x, m32: r.y };
                    let look = D2D1_BRUSH_PROPERTIES { opacity: *opacity, transform: place };
                    self.rt.CreateBitmapBrush(&self.picture(i)?, Some(&props), Some(&look)).ok()?.cast().ok()
                }
            }
        }
    }

    /// Image en mémoire Direct2D. Cinq au plus : pochettes du lecteur, logo d'une appli.
    fn picture(&self, i: &Image) -> Option<ID2D1Bitmap> {
        let mut all = self.images.borrow_mut();
        let b = match all.iter().position(|b| b.0 == i.id) {
            Some(at) => all.remove(at).1,
            None => self.bitmap(&i.px, i.w, i.h, FORMAT)?,
        };
        if all.len() >= 5 {
            all.remove(0);
        }
        all.push((i.id, b.clone()));
        Some(b)
    }

    fn stops(&self, list: &[(f32, Color)]) -> Option<ID2D1GradientStopCollection> {
        let s: Vec<_> = list.iter().map(|&(position, c)| D2D1_GRADIENT_STOP { position, color: cf(c) }).collect();
        unsafe { self.rt.CreateGradientStopCollection(&s, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP).ok() }
    }

    /// Ni agrandi ni tourné par une animation.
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

    pub fn fill(&mut self, r: &Rect, radius: f32, p: impl Into<Paint>) {
        let Some(b) = self.brush(&p.into()) else { return };
        let r = &self.snap(r);
        unsafe {
            if radius <= 0.0 {
                self.rt.FillRectangle(&rf(r), &b);
            } else {
                let radius = radius.min(r.w / 2.0).min(r.h / 2.0);
                self.rt.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: rf(r), radiusX: radius, radiusY: radius }, &b);
            }
        }
    }

    /// Filet horizontal d'un px CSS, jamais flou.
    pub fn rule(&mut self, x: f32, y: f32, w: f32, p: impl Into<Paint>) {
        let top = self.snap(&Rect::new(x, y, w, 1.0)).y;
        let h = self.scale.floor().max(1.0) / self.scale;
        self.fill(&Rect::new(x, top, w, h), 0.0, p);
    }

    /// Bordure CSS : `width` px à l'intérieur de la boîte.
    pub fn border(&mut self, r: &Rect, radius: f32, width: f32, p: impl Into<Paint>) {
        let Some(b) = self.brush(&p.into()) else { return };
        let r = &self.snap(r);
        let width = (width * self.scale).floor().max(1.0) / self.scale;
        let q = r.inset(width / 2.0);
        let radius = (radius.min(r.w / 2.0).min(r.h / 2.0) - width / 2.0).max(0.0);
        unsafe {
            let rr = D2D1_ROUNDED_RECT { rect: rf(&q), radiusX: radius, radiusY: radius };
            self.rt.DrawRoundedRectangle(&rr, &b, width, None::<&ID2D1StrokeStyle>);
        }
    }

    fn path(&self, segs: &[Seg], _: f32) -> Result<ID2D1PathGeometry> {
        unsafe {
            let g = self.factory.CreatePathGeometry()?;
            let sink = g.Open()?;
            sink.SetFillMode(D2D1_FILL_MODE_WINDING);
            let mut open = false;
            let mut start = (0.0, 0.0);
            for s in segs {
                if !open && !matches!(s, Seg::Move(..) | Seg::Close) {
                    sink.BeginFigure(v(start.0, start.1), D2D1_FIGURE_BEGIN_FILLED);
                    open = true;
                }
                match *s {
                    Seg::Move(x, y) => {
                        if open {
                            sink.EndFigure(D2D1_FIGURE_END_OPEN);
                        }
                        open = false;
                        start = (x, y);
                    }
                    Seg::Line(x, y) => sink.AddLine(v(x, y)),
                    Seg::Cubic(a, b, c, d, x, y) => {
                        sink.AddBezier(&D2D1_BEZIER_SEGMENT { point1: v(a, b), point2: v(c, d), point3: v(x, y) })
                    }
                    Seg::Arc(rx, ry, rot, large, cw, x, y) => sink.AddArc(&D2D1_ARC_SEGMENT {
                        point: v(x, y),
                        size: D2D_SIZE_F { width: rx, height: ry },
                        rotationAngle: rot,
                        sweepDirection: if cw { D2D1_SWEEP_DIRECTION_CLOCKWISE } else { D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE },
                        arcSize: if large { D2D1_ARC_SIZE_LARGE } else { D2D1_ARC_SIZE_SMALL },
                    }),
                    Seg::Close => {
                        if open {
                            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                        }
                        open = false;
                    }
                }
            }
            if open {
                sink.EndFigure(D2D1_FIGURE_END_OPEN);
            }
            sink.Close()?;
            Ok(g)
        }
    }

    pub fn fill_path(&mut self, segs: &[Seg], p: impl Into<Paint>) {
        if let (Ok(g), Some(b)) = (self.path(segs, 1.0), self.brush(&p.into())) {
            unsafe { self.rt.FillGeometry(&g, &b, None::<&ID2D1Brush>) };
        }
    }

    /// Trait à bouts ronds.
    pub fn stroke_path(&mut self, segs: &[Seg], width: f32, p: impl Into<Paint>) {
        if let (Ok(g), Some(b)) = (self.path(segs, 1.0), self.brush(&p.into())) {
            unsafe { self.rt.DrawGeometry(&g, &b, width, &self.round) };
        }
    }

    /// Arc d'anneau (`conic-gradient` masqué) : part `p` du tour depuis midi, bouts droits.
    pub fn ring(&mut self, cx: f32, cy: f32, radius: f32, width: f32, p: f32, c: Color) {
        let Some(b) = self.brush(&c.into()) else { return };
        let p = p.clamp(0.0, 1.0);
        unsafe {
            if p >= 0.9995 {
                let e = D2D1_ELLIPSE { point: v(cx, cy), radiusX: radius, radiusY: radius };
                self.rt.DrawEllipse(&e, &b, width, None::<&ID2D1StrokeStyle>);
            } else if p > 0.0005 {
                let (s, co) = (p * std::f32::consts::TAU).sin_cos();
                let segs = [
                    Seg::Move(cx, cy - radius),
                    Seg::Arc(radius, radius, 0.0, p > 0.5, true, cx + radius * s, cy - radius * co),
                ];
                if let Ok(g) = self.path(&segs, 1.0) {
                    self.rt.DrawGeometry(&g, &b, width, None::<&ID2D1StrokeStyle>);
                }
            }
        }
    }

    /// Arc d'anneau dont la couleur va de `from` (midi) à `to` (bout) : `conic-gradient(from, to <p>turn)`.
    pub fn sweep(&mut self, cx: f32, cy: f32, radius: f32, width: f32, p: f32, from: Color, to: Color) {
        let p = p.clamp(0.0, 1.0);
        if p < 0.0005 {
            return;
        }
        let n = (p * 60.0).ceil().max(24.0); // assez de morceaux pour que les teintes se fondent
        let point = |t: f32| {
            let (s, c) = (t * std::f32::consts::TAU).sin_cos();
            (cx + radius * s, cy - radius * c)
        };
        for i in 0..n as i32 {
            // Chaque morceau déborde un peu sous le suivant : pas de joint visible.
            let (a, b) = (i as f32 / n * p, ((i as f32 + 1.3) / n * p).min(p));
            let ((x, y), (x2, y2)) = (point(a), point(b));
            let c = to.mix((i as f32 + 0.5) / n, from);
            let segs = [Seg::Move(x, y), Seg::Arc(radius, radius, 0.0, false, true, x2, y2)];
            if let (Ok(g), Some(brush)) = (self.path(&segs, 1.0), self.brush(&c.into())) {
                unsafe { self.rt.DrawGeometry(&g, &brush, width, None::<&ID2D1StrokeStyle>) };
            }
        }
    }

    /// Icône 24 × 24 à l'échelle, trait de `stroke` unités.
    pub fn icon(&mut self, name: &'static str, r: &Rect, c: Color, stroke: f32, filled: bool) {
        let k = r.w / 24.0;
        self.save();
        self.translate(r.x, r.y + (r.h - r.w) / 2.0);
        self.scale_at(k, k, 0.0, 0.0);
        let shapes = crate::icons::get(name);
        if !self.icons.contains_key(name) {
            let all: Vec<Seg> = shapes.iter().flat_map(|(d, _)| parse_path(d)).collect();
            if let Ok(g) = self.path(&all, 1.0) {
                self.icons.insert(name, g);
            }
        }
        if let (Some(g), Some(b)) = (self.icons.get(name).cloned(), self.brush(&c.into())) {
            unsafe {
                if filled || shapes.iter().any(|s| s.1) {
                    if filled || shapes.iter().all(|s| s.1) {
                        self.rt.FillGeometry(&g, &b, None::<&ID2D1Brush>);
                    } else {
                        for (d, _) in shapes.iter().filter(|s| s.1) {
                            if let Ok(part) = self.path(&parse_path(d), 1.0) {
                                self.rt.FillGeometry(&part, &b, None::<&ID2D1Brush>);
                            }
                        }
                    }
                }
                self.rt.DrawGeometry(&g, &b, stroke, &self.round);
            }
        }
        self.restore();
    }

    fn bitmap(&self, px: &[u8], w: usize, h: usize, format: D2D1_PIXEL_FORMAT) -> Option<ID2D1Bitmap> {
        let size = D2D_SIZE_U { width: w as u32, height: h as u32 };
        let props = D2D1_BITMAP_PROPERTIES { pixelFormat: format, dpiX: 96.0, dpiY: 96.0 };
        unsafe { self.rt.CreateBitmap(size, Some(px.as_ptr() as _), (px.len() / h) as u32, &props).ok() }
    }

    /// `box-shadow` d'une boîte arrondie : la première ombre de la liste est au-dessus.
    pub fn shadow(&mut self, r: &Rect, radius: f32, list: &[Shadow]) {
        for s in list.iter().rev().filter(|s| s.color.a > 0.003) {
            if r.w >= 1.0 && r.h >= 1.0 {
                self.one_shadow(r, radius, s);
            }
        }
    }

    /// Calculée une fois par forme (la couleur ne compte pas), puis étirée en neuf tranches.
    fn one_shadow(&mut self, r: &Rect, radius: f32, s: &Shadow) {
        let (r, k) = (&self.snap(r), self.scale);
        let radius = radius.min(r.w / 2.0).min(r.h / 2.0);
        let reach = s.blur * 1.5 + s.spread.abs() + s.dy.abs();
        let corner = ((radius + reach) * k).ceil() + 1.0;
        let full = ((r.w * k).round().max(1.0), (r.h * k).round().max(1.0));
        // Sous cette taille, les coins se touchent : la tuile est calculée à la taille exacte.
        // Elle est quand même dessinée en tranches, pour sauter le milieu de la boîte, toujours vide.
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
            let Some(bmp) = self.bitmap(&t.pixels, t.w, t.h, MASK) else { return };
            let size = (t.w as f32, t.h as f32);
            let hollow = cx > 0.0 && cy > 0.0 && (!(s.inset || s.full) || t.pixels[t.h / 2 * t.w + t.w / 2] == 0);
            self.tiles.insert(key, Tile { bmp, corner: (cx, cy), margin: t.margin as f32, size, hollow, used: 0 });
        }
        unsafe { self.brush.SetColor(&cf(s.color)) };
        self.tiles.get_mut(&key).expect("tuile").used = self.turn;
        let t = &self.tiles[&key];
        let (m, (tw, th)) = (t.margin, t.size);
        // (source, destination) de chaque bande, en px de tuile puis en DIP
        let bands = |c: f32, total: f32, at: f32, len: f32| -> Vec<((f32, f32), (f32, f32))> {
            let (a, b) = (at - m / k, at + len + m / k);
            if c == 0.0 {
                return vec![((0.0, total), (a, b))];
            }
            let e = m + c;
            vec![((0.0, e), (a, a + e / k)), ((e, total - e), (a + e / k, b - e / k)), ((total - e, total), (b - e / k, b))]
        };
        let (xs, ys) = (bands(t.corner.0, tw, r.x, r.w), bands(t.corner.1, th, r.y, r.h));
        unsafe {
            // Sans cela, l'anticrénelage des bords laisse une couture entre les tranches.
            self.rt.SetAntialiasMode(D2D1_ANTIALIAS_MODE_ALIASED);
            for (i, (sy, dy)) in ys.iter().enumerate() {
                for (j, (sx, dx)) in xs.iter().enumerate() {
                    if t.hollow && i == 1 && j == 1 {
                        continue;
                    }
                    let src = D2D_RECT_F { left: sx.0, top: sy.0, right: sx.1, bottom: sy.1 };
                    let dst = D2D_RECT_F { left: dx.0, top: dy.0, right: dx.1, bottom: dy.1 };
                    let content = D2D1_OPACITY_MASK_CONTENT_GRAPHICS;
                    self.rt.FillOpacityMask(&t.bmp, &self.brush, content, Some(&dst), Some(&src));
                }
            }
            self.rt.SetAntialiasMode(D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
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
            self.orb = self.bitmap(&px, n, n, FORMAT).map(|b| (colors, b));
        }
        if let Some((_, b)) = &self.orb {
            unsafe { self.rt.DrawBitmap(b, Some(&rf(r)), 1.0, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, None) };
        }
    }

    // -------------------------------------------------------------- texte

    fn font(&mut self, s: &Style) -> Option<&Font> {
        let key = FontKey(s.family as u8, s.size.to_bits(), s.weight);
        if !self.fonts.contains_key(&key) {
            let f = self.make_font(s).ok()?;
            self.fonts.insert(key, f);
        }
        self.fonts.get(&key)
    }

    fn make_font(&self, s: &Style) -> Result<Font> {
        unsafe {
            // Police variable de Windows 11 (graisse et taille optique) ; sinon Segoe UI classique.
            let set = self.dwrite.GetSystemFontCollection(false, DWRITE_FONT_FAMILY_MODEL_WEIGHT_STRETCH_STYLE)?;
            let names: &[PCWSTR] = match s.family {
                Family::Text => &[w!("Segoe UI Variable Text"), w!("Segoe UI")],
                Family::Display => &[w!("Segoe UI Variable Display"), w!("Segoe UI")],
                Family::Mono => &MONO,
            };
            let name = self.installed(names);
            // Chromium ne prend que les graisses nommées de la police : demi-gras de 401 à 600, gras au-delà.
            let weight = if s.weight <= 400 { 400.0 } else if s.weight <= 600 { 600.0 } else { 700.0 };
            let axes = [DWRITE_FONT_AXIS_VALUE { axisTag: DWRITE_FONT_AXIS_TAG_WEIGHT, value: weight }];
            let format: IDWriteTextFormat =
                self.dwrite.CreateTextFormat(name, &set, &axes, s.size, w!("fr-FR"))?.cast()?;
            let ellipsis = self.dwrite.CreateEllipsisTrimmingSign(&format)?;
            let probe = self.dwrite.CreateTextLayout(&[b'x' as u16], &format, 1000.0, 1000.0)?;
            let (mut m, mut n) = ([DWRITE_LINE_METRICS::default()], 0);
            probe.GetLineMetrics(Some(&mut m), &mut n)?;
            Ok(Font { format, ellipsis, height: m[0].height, baseline: m[0].baseline })
        }
    }

    /// Première de ces polices qui est sur ce PC, sinon la dernière.
    fn installed(&self, names: &[PCWSTR]) -> PCWSTR {
        let has = |n: &&PCWSTR| unsafe {
            let (mut index, mut found) = (0, false.into());
            let set = self.dwrite.GetSystemFontCollection(false, DWRITE_FONT_FAMILY_MODEL_WEIGHT_STRETCH_STYLE);
            set.is_ok_and(|s| s.FindFamilyName(**n, &mut index, &mut found).is_ok()) && found.as_bool()
        };
        *names.iter().find(has).unwrap_or(&names[names.len() - 1])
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
        let out = Rc::new(self.build(&t.encode_utf16().collect::<Vec<_>>(), s, max, wrap)?);
        self.layouts.insert(key, out.clone());
        Some(out)
    }

    /// Paragraphe dont chaque caractère a sa mise en forme (`BOLD`, `ITALIC`…). Non gardé en cache : c'est à
    /// l'appelant de le réutiliser.
    pub fn rich(&mut self, t: &[u16], marks: &[u8], s: &Style, max: f32) -> Option<Layout> {
        let l = self.build(t, s, max, true)?;
        let mut i = 0;
        while i < marks.len() {
            let m = marks[i];
            let end = marks[i..].iter().position(|&x| x != m).map_or(marks.len(), |n| i + n);
            let at = DWRITE_TEXT_RANGE { startPosition: i as u32, length: (end - i) as u32 };
            unsafe {
                if m & BOLD != 0 && s.weight < 600 {
                    // Police variable : c'est l'axe de graisse qui compte, pas `SetFontWeight`.
                    let axes = [DWRITE_FONT_AXIS_VALUE { axisTag: DWRITE_FONT_AXIS_TAG_WEIGHT, value: 700.0 }];
                    if let Ok(l4) = l.obj.cast::<IDWriteTextLayout4>() {
                        let _ = l4.SetFontAxisValues(&axes, at);
                    }
                }
                if m & ITALIC != 0 {
                    let _ = l.obj.SetFontStyle(DWRITE_FONT_STYLE_ITALIC, at);
                }
                if m & CODE != 0 {
                    let _ = l.obj.SetFontFamilyName(self.installed(&MONO), at);
                    let _ = l.obj.SetFontSize(12.0, at);
                    if let Ok(l1) = l.obj.cast::<IDWriteTextLayout1>() {
                        let one = |i: usize| DWRITE_TEXT_RANGE { startPosition: i as u32, length: 1 };
                        let alone = end - i == 1;
                        let _ = l1.SetCharacterSpacing(5.0, if alone { 5.0 } else { 0.0 }, 0.0, one(i));
                        if !alone {
                            let _ = l1.SetCharacterSpacing(0.0, 5.0, 0.0, one(end - 1));
                        }
                    }
                }
                if m & (UNDER | LINK) != 0 {
                    let _ = l.obj.SetUnderline(true, at);
                }
                if m & STRIKE != 0 {
                    let _ = l.obj.SetStrikethrough(true, at);
                }
            }
            i = end;
        }
        let mut m = DWRITE_TEXT_METRICS::default();
        let _ = unsafe { l.obj.GetMetrics(&mut m) };
        Some(Layout { w: m.widthIncludingTrailingWhitespace, h: m.lineCount.max(1) as f32 * s.line, ..l })
    }

    fn build(&mut self, utf16: &[u16], s: &Style, max: f32, wrap: bool) -> Option<Layout> {
        let (dwrite, tnum) = (self.dwrite.clone(), self.tnum.clone());
        let scale = self.scale;
        let f = self.font(s)?;
        let all = DWRITE_TEXT_RANGE { startPosition: 0, length: utf16.len() as u32 };
        let (l, base, glyph) = unsafe {
            let l = dwrite.CreateTextLayout(utf16, &f.format, max, 10000.0).ok()?;
            // Hauteurs de la police arrondies au pixel, comme Chromium.
            let px = |v: f32| (v * scale).round() / scale;
            let up = px(f.baseline);
            let glyph = up + px(f.height - f.baseline);
            let base = (s.line - glyph) / 2.0 + up;
            let _ = l.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, s.line, base);
            if wrap {
                let _ = l.SetWordWrapping(DWRITE_WORD_WRAPPING_EMERGENCY_BREAK);
            } else {
                let _ = l.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
                let trim = DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, ..Default::default() };
                let _ = l.SetTrimming(&trim, &f.ellipsis);
            }
            if s.centered {
                let _ = l.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER);
            }
            if s.tabular {
                let _ = l.SetTypography(&tnum, all);
            }
            if s.strike {
                let _ = l.SetStrikethrough(true, all);
            }
            if s.spacing != 0.0 {
                if let Ok(l1) = l.cast::<IDWriteTextLayout1>() {
                    let _ = l1.SetCharacterSpacing(0.0, s.spacing, 0.0, all);
                }
            }
            for (i, &c) in utf16.iter().enumerate() {
                if text_symbol(c) && utf16.get(i + 1) != Some(&0xFE0F) {
                    let at = DWRITE_TEXT_RANGE { startPosition: i as u32, length: 1 };
                    let _ = l.SetFontFamilyName(w!("Segoe UI Symbol"), at);
                }
            }
            (l, base, glyph)
        };
        let mut m = DWRITE_TEXT_METRICS::default();
        let _ = unsafe { l.GetMetrics(&mut m) };
        Some(Layout { obj: l, base, glyph, line: s.line, w: m.widthIncludingTrailingWhitespace, h: m.lineCount.max(1) as f32 * s.line })
    }

    pub fn width(&mut self, t: &str, s: &Style) -> f32 {
        self.layout(t, s, 4000.0, false).map_or(0.0, |l| l.w)
    }

    pub fn draw(&mut self, l: &Layout, x: f32, y: f32, c: impl Into<Paint>) {
        // Ligne de base sur un pixel entier : texte net, comme Chromium.
        let (dy, k) = (self.matrix.m32 + l.base, self.scale);
        let y = if self.still() { ((y + dy) * k).round() / k - dy } else { y };
        if let Some(b) = self.brush(&c.into()) {
            unsafe { self.rt.DrawTextLayout(v(x, y), &l.obj, &b, D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT) };
        }
    }

    /// Couleur des caractères `a..b`, à redonner avant chaque dessin.
    pub fn tint(&self, l: &Layout, a: usize, b: usize, c: Color) {
        let at = DWRITE_TEXT_RANGE { startPosition: a as u32, length: (b - a) as u32 };
        unsafe {
            if let Ok(b) = self.rt.CreateSolidColorBrush(&cf(c), None) {
                let _ = l.obj.SetDrawingEffect(&b, at);
            }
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

    /// Les fondus relisent les pixels : tout ce qui précède doit déjà y être, sur toute la hauteur.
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
        assert!(red(0) <= 2 && (red(50) - 64).abs() <= 2, "{} {}", red(0), red(50));
        assert!((101..h).all(|y| (red(y) - 128).abs() <= 1));
    }

    /// Texte riche sur plusieurs lignes : placement du curseur et sélection.
    #[test]
    fn texte_sur_plusieurs_lignes() {
        let mut cv = Canvas::new(1.25).unwrap();
        let st = text(14.5, 400).line(23.2);
        let mut lay = |t: &str, max: f32| {
            let t: Vec<u16> = t.encode_utf16().collect();
            cv.rich(&t, &vec![BOLD; t.len()], &st, max).unwrap()
        };
        assert!((lay("", 200.0).h - 23.2).abs() < 0.01);
        let l = lay("ab\n", 200.0); // un retour à la ligne final ouvre une ligne vide
        assert!((l.h - 46.4).abs() < 0.01);
        assert_eq!(l.pick(50.0, 40.0), 3);
        let (x, y) = l.spot(3);
        assert!(x < 0.5 && (y - 23.2).abs() < 0.6, "{x} {y}");

        let l = lay("bonjour tout le monde, voici une phrase", 120.0);
        assert!(l.h > 60.0);
        assert_eq!(l.pick(0.0, 1.0), 0);
        assert!(l.boxes(0, 39).len() >= 3);
        let end = l.pick(1e5, 5.0);
        assert!(l.spot(end).1 < 1.0, "reste sur la première ligne");
    }
}
