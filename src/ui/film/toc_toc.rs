//! « Toc toc » (2.5.0) : toquer chez une amie, lui envoyer un fichier, choisir sa photo.
//! L'image est coupée en deux, un bureau de chaque côté : ce que l'un fait, l'autre le voit aussitôt.
//! Pseudos et fichiers inventés ; les délais sont mis en scène.

use super::*;
use crate::ui::friends::tint;

/// Débuts des trois scènes et du carton de fin (s).
const A: f64 = 2.4;
const B: f64 = 10.0;
const C: f64 = 20.2;
const Z: f64 = 25.8;
pub const SECS: f64 = 28.8;

/// Largeur d'un bureau.
const HALF: f32 = W / 2.0;
const FILE: &str = "Photos du lac.zip";
const NAME: Style = text(23.0, 600);
const SMALL: Style = text(18.0, 400);

pub fn draw(cv: &mut Canvas, s: &Scene, t: f64) {
    backdrop(cv, t);
    let scenes: [(f64, f64, fn(&mut Canvas, &Scene, f64)); 3] = [(A, B, knock), (B, C, send), (C, Z, photo)];
    for (t0, t1, f) in scenes {
        if t < t0 || t >= t1 {
            continue;
        }
        let op = at(t, t0, 0.35) * (1.0 - at(t, t1 - 0.35, 0.35));
        if op < 0.995 {
            cv.group(&ALL, op);
            f(cv, s, t - t0);
            cv.pop();
        } else {
            f(cv, s, t - t0);
        }
    }
    card(cv, at(t, 0.15, 0.5) * (1.0 - at(t, A - 0.4, 0.4)), "users", "Toc toc", &["Tes amis, à portée de dock"]);
    card(cv, at(t, Z + 0.1, 0.5), "users", "Toc toc", &["Choisis ton pseudo dans Réglages › Compte", "Tout est chiffré : le serveur ne lit ni messages, ni photos, ni fichiers"]);
}

// ------------------------------------------------------------------ scènes

/// Il toque, elle répond.
fn knock(cv: &mut Canvas, s: &Scene, t: f64) {
    side(cv, 0, |cv| {
        desk(cv, "Chez toi", "leo", 0.0);
        let say = if t < 2.0 { "" } else { "Toqué, en attente de réponse" };
        friends(cv, s, 1.0 - at(t, 4.7, 0.35), "camille", say, None, t >= 2.0, 0.0);
        ripple(cv, 538.0, 110.0, t - 2.0, s.accent);
        ask(cv, s, "camille", "@camille", "Est là 👍", &[], t, 5.0, 6.9);
        let p = at(t, 0.7, 0.9);
        pointer(cv, lerp(420.0, 536.0, p), lerp(500.0, 112.0, p), click(t, 1.95));
    });
    side(cv, 1, |cv| {
        desk(cv, "Chez Camille", "camille", 0.0);
        report(cv);
        ripple(cv, HALF / 2.0, 30.0, t - 2.25, s.accent);
        ripple(cv, HALF / 2.0, 30.0, t - 2.45, s.accent2);
        ask(cv, s, "leo", "@leo", "Toc toc !", &["👍 OK", "5 min", "Pas dispo"], t, 2.15, 4.75);
        let p = at(t, 3.3, 0.9);
        pointer(cv, lerp(430.0, 526.0, p), lerp(520.0, 46.0, p), click(t, 4.45));
    });
}

/// Un fichier lâché sur sa carte part chez elle dès qu'elle l'accepte.
fn send(cv: &mut Canvas, s: &Scene, t: f64) {
    side(cv, 0, |cv| {
        desk(cv, "Chez toi", "leo", 0.0);
        let (from, over, onto) = ((150.0, 540.0), (360.0, 270.0), (131.0, 392.0));
        let (p, q) = (at(t, 0.8, 0.9), at(t, 1.9, 0.8));
        let (x, y) = (lerp(lerp(from.0, over.0, p), onto.0, q), lerp(lerp(from.1, over.1, p), onto.1, q));
        zones(cv, s, at(t, 1.0, 0.35) * (1.0 - at(t, 3.1, 0.3)), at(t, 2.35, 0.25));
        let pct = ((t - 5.7) / 2.0).clamp(0.0, 1.0) as f32;
        if t > 3.3 {
            let word = if t < 5.6 { "en attente" } else { "" };
            friends(cv, s, at(t, 3.3, 0.35) * (1.0 - at(t, 7.9, 0.3)), "camille", "", Some((pct, word)), false, 0.0);
        }
        ask(cv, s, "camille", "@camille", &format!("A reçu {FILE}"), &[], t, 8.1, 9.6);
        let held = at(t, 0.55, 0.15);
        file(cv, x, y, 1.0 - 0.25 * held, 1.0 - at(t, 3.0, 0.2));
        // Elle s'écarte ensuite de la carte qui s'ouvre.
        let away = at(t, 3.2, 0.7);
        pointer(cv, lerp(x + 12.0, 420.0, away), lerp(y + 14.0, 520.0, away), held * (1.0 - at(t, 2.95, 0.12)));
    });
    side(cv, 1, |cv| {
        desk(cv, "Chez Camille", "camille", 0.0);
        report(cv);
        ripple(cv, HALF / 2.0, 30.0, t - 3.4, s.accent);
        ask(cv, s, "leo", "@leo", &format!("{FILE} · 38 Mo"), &["Accepter", "Refuser"], t, 3.3, 5.6);
        ask(cv, s, "leo", "@leo", &format!("Reçu : {FILE}"), &[], t, 8.0, 9.6);
        let (p, away) = (at(t, 4.1, 0.9), at(t, 5.7, 0.8));
        pointer(cv, lerp(lerp(430.0, 526.0, p), 450.0, away), lerp(lerp(520.0, 46.0, p), 500.0, away), click(t, 5.25));
    });
}

/// Une photo choisie ici se voit chez les amis.
fn photo(cv: &mut Canvas, s: &Scene, t: f64) {
    side(cv, 0, |cv| {
        let pic = at(t, 1.7, 0.4);
        desk(cv, "Chez toi", "leo", pic);
        let r = panel(cv, s, 1.0, 250.0, "user", "PROFIL");
        let face = Rect::new(r.x + 36.0, r.y + 84.0, 116.0, 116.0);
        portrait(cv, &face, "leo", pic);
        ripple(cv, face.cx(), face.cy(), t - 1.7, s.accent);
        let x = face.right() + 28.0;
        cv.text("@leo", &display(34.0, 700, 42.0), x, r.y + 96.0, 300.0, s.fg);
        cv.text(if t < 1.75 { "Ajouter une photo" } else { "Changer la photo" }, &text(22.0, 500), x, r.y + 148.0, 300.0, s.accent);
        let p = at(t, 0.4, 0.8);
        pointer(cv, lerp(460.0, x + 110.0, p), lerp(500.0, r.y + 168.0, p), click(t, 1.55));
    });
    side(cv, 1, |cv| {
        desk(cv, "Chez Camille", "camille", 0.0);
        friends(cv, s, 1.0, "leo", "", None, false, at(t, 2.0, 0.4));
        ripple(cv, 102.0, 110.0, t - 2.0, s.accent);
    });
}

// ------------------------------------------------------------------ briques

/// Bouton enfoncé un instant autour de `when`.
fn click(t: f64, when: f64) -> f32 {
    at(t, when - 0.1, 0.1) * (1.0 - at(t, when + 0.05, 0.15))
}

/// Moitié gauche (0) ou droite (1) : un bureau, de 640 × 720.
fn side(cv: &mut Canvas, i: usize, f: impl FnOnce(&mut Canvas)) {
    let r = Rect::new(HALF * i as f32, 0.0, HALF, H);
    cv.clip(&r);
    if i == 1 {
        cv.fill(&r, 0.0, Color::rgba(8, 8, 20, 0.22));
    }
    cv.save();
    cv.translate(r.x, 0.0);
    f(cv);
    cv.restore();
    cv.pop();
    if i == 1 {
        cv.fill(&Rect::new(HALF - 1.5, 0.0, 3.0, H), 0.0, Color::WHITE.fade(0.22));
    }
}

/// À qui est ce bureau, en bas de l'image. `pic` : voir `portrait`.
fn desk(cv: &mut Canvas, title: &str, who: &str, pic: f32) {
    let st = text(22.0, 600);
    let w = cv.width(title, &st) + 86.0;
    let r = Rect::new((HALF - w) / 2.0, 624.0, w, 54.0);
    cv.fill(&r, 27.0, Color::rgba(14, 14, 24, 0.55));
    portrait(cv, &Rect::new(r.x + 9.0, r.y + 9.0, 36.0, 36.0), who, pic);
    cv.text(title, &st, r.x + 58.0, r.cy() - st.line / 2.0, w, Color::WHITE);
}

/// Visage : l'initiale, puis la photo quand `pic` arrive à 1.
fn portrait(cv: &mut Canvas, r: &Rect, who: &str, pic: f32) {
    let (a, b) = tint(who);
    if pic < 1.0 {
        cv.fill(r, r.w / 2.0, linear(*r, 135.0, a, b));
        let size = r.w * 0.46;
        cv.text_in(&who[..1].to_uppercase(), &display(size, 700, size), r, Color::WHITE);
    }
    if pic <= 0.0 {
        return;
    }
    // Un coucher de soleil sur des montagnes.
    let k = r.w / 100.0;
    let o = |x: f32, y: f32| (r.x + x * k, r.y + y * k);
    cv.fill(r, r.w / 2.0, linear(*r, 180.0, Color::hex(0x5a4fcf).fade(pic), Color::hex(0xffa06a).fade(pic)));
    let (x, y) = o(62.0, 44.0);
    cv.fill(&Rect::centered(x, y, 24.0 * k, 24.0 * k), 12.0 * k, Color::hex(0xffe9b8).fade(pic));
    for (l, c) in [([(3.4, 68.0), (30.0, 38.0), (54.0, 66.0), (96.6, 68.0)], 0x7a4a9c), ([(3.4, 68.0), (44.0, 72.0), (70.0, 52.0), (96.6, 68.0)], 0x3a2a66)] {
        let p: Vec<(f32, f32)> = l.iter().map(|p| o(p.0, p.1)).collect();
        let hill = [Seg::Move(p[0].0, p[0].1), Seg::Line(p[1].0, p[1].1), Seg::Line(p[2].0, p[2].1), Seg::Line(p[3].0, p[3].1), Seg::Arc(50.0 * k, 50.0 * k, 0.0, false, true, p[0].0, p[0].1), Seg::Close];
        cv.fill_path(&hill, Color::hex(c).fade(pic));
    }
}

/// Onde d'un coup, `t` secondes après lui.
fn ripple(cv: &mut Canvas, x: f32, y: f32, t: f64, c: Color) {
    let p = (t / 0.9) as f32;
    if (0.0..1.0).contains(&p) {
        let d = lerp(40.0, 260.0, Ease::Smooth.at(p));
        cv.border(&Rect::centered(x, y, d, d), d / 2.0, 4.0, c.fade(0.75 * (1.0 - p)));
    }
}

/// Dock ouvert, collé en haut de l'image. Renvoie son cadre.
fn panel(cv: &mut Canvas, s: &Scene, show: f32, h: f32, icon: &'static str, title: &str) -> Rect {
    let r = Rect::new(36.0, -30.0 - (h + 20.0) * (1.0 - show), HALF - 72.0, h + 30.0);
    cv.shadow(&r, 30.0, &[shadow(16.0, 46.0, -6.0, Color::rgba(0, 0, 0, 0.45))]);
    cv.fill(&r, 30.0, s.glass);
    let r = Rect::new(r.x, r.y + 30.0, r.w, h);
    cv.icon(icon, &Rect::new(r.x + 36.0, r.y + 28.0, 22.0, 22.0), s.fg2, 2.0, false);
    cv.text(title, &text(17.0, 700).spaced(1.0), r.x + 70.0, r.y + 27.5, 300.0, s.fg2);
    r
}

/// Carte Amis. Du premier (`first`, avec sa photo quand `pic` arrive à 1) : ce qu'il y a à en dire, et un envoi vers lui
/// (part faite, ou un mot).
#[allow(clippy::too_many_arguments)]
fn friends(cv: &mut Canvas, s: &Scene, show: f32, first: &str, say: &str, out: Option<(f32, &str)>, knocked: bool, pic: f32) {
    if show <= 0.0 {
        return;
    }
    let extra = if out.is_some() { 56.0 } else { 0.0 };
    let r = panel(cv, s, show, 330.0 + extra, "users", "AMIS");
    let mut y = r.y + 72.0;
    for (i, who) in [first, "noe_44", "ines"].into_iter().enumerate() {
        let (say, pic) = if i == 0 { (say, pic) } else { ("", 0.0) };
        let f = Rect::new(r.x + 36.0, y + 12.0, 52.0, 52.0);
        portrait(cv, &f, who, pic);
        let x = f.right() + 20.0;
        if say.is_empty() {
            cv.text(who, &NAME, x, f.cy() - NAME.line / 2.0, 300.0, s.fg);
        } else {
            cv.text(who, &NAME, x, f.y - 4.0, 300.0, s.fg);
            cv.text(say, &SMALL, x, f.y + 27.0, 400.0, s.fg2);
        }
        let b = Rect::centered(r.right() - 66.0, f.cy(), 54.0, 54.0);
        cv.fill(&b, 27.0, s.fg.fade(0.08));
        let done = i == 0 && knocked;
        cv.icon(if done { "check" } else { "bell" }, &Rect::centered(b.cx(), b.cy(), 25.0, 25.0), if done { s.accent } else { s.fg }, 2.0, false);
        y += 80.0;
        if let Some((p, word)) = out.filter(|_| i == 0) {
            cv.icon("upload", &Rect::new(x, y + 5.0, 20.0, 20.0), s.accent, 2.0, false);
            cv.text(FILE, &SMALL, x + 32.0, y + 3.0, 300.0, s.fg);
            let state = if word.is_empty() { format!("{:.0} %", p * 100.0) } else { word.to_string() };
            let w = cv.width(&state, &SMALL);
            cv.text(&state, &SMALL, r.right() - 39.0 - w, y + 3.0, 200.0, s.fg2);
            let bar = Rect::new(x + 32.0, y + 36.0, r.right() - 39.0 - x - 32.0, 6.0);
            cv.fill(&bar, 3.0, s.fg.fade(0.14));
            if p > 0.0 {
                cv.fill(&Rect { w: (bar.w * p).max(6.0), ..bar }, 3.0, linear(bar, 90.0, s.accent, s.accent2));
            }
            y += extra;
        }
    }
}

/// Dock pendant un glisser : les cartes habituelles, puis les amis. `lit` : Camille est visée.
fn zones(cv: &mut Canvas, s: &Scene, show: f32, lit: f32) {
    if show <= 0.0 {
        return;
    }
    let r = Rect::new(24.0, -30.0 - 480.0 * (1.0 - show), HALF - 48.0, 490.0);
    cv.shadow(&r, 30.0, &[shadow(16.0, 46.0, -6.0, Color::rgba(0, 0, 0, 0.45))]);
    cv.fill(&r, 30.0, s.glass);
    let w = (r.w - 36.0 - 20.0) / 3.0;
    let cards = [("inbox", "Garder", "camille"), ("phone", "Téléphone", "noe_44"), ("sparkles", "Demander", "ines")];
    for (i, (icon, label, who)) in cards.into_iter().enumerate() {
        let z = Rect::new(r.x + 18.0 + (w + 10.0) * i as f32, r.y + 54.0, w, 290.0);
        cv.fill(&z, 24.0, s.accent.fade(0.06));
        cv.border(&z, 24.0, 1.5, s.fg.fade(0.16));
        cv.icon(icon, &Rect::centered(z.cx(), z.cy() - 26.0, 46.0, 46.0), s.accent, 1.8, false);
        cv.text_in(label, &text(23.0, 650), &Rect::new(z.x, z.cy() + 14.0, z.w, 34.0), s.fg);
        let on = if i == 0 { lit } else { 0.0 };
        let z = Rect::new(z.x, r.y + 358.0, w, 104.0);
        cv.fill(&z, 24.0, s.accent.fade(lerp(0.06, 0.30, on)));
        cv.border(&z, 24.0, lerp(1.5, 3.0, on), s.accent.mix(on, s.fg.fade(0.16)));
        let tw = cv.width(who, &NAME);
        let f = Rect::new(z.cx() - (tw + 52.0) / 2.0, z.cy() - 21.0, 42.0, 42.0);
        portrait(cv, &f, who, 0.0);
        cv.text(who, &NAME, f.right() + 10.0, z.cy() - NAME.line / 2.0, 200.0, s.fg);
    }
}

/// Fichier posé sur le bureau, ou tenu par la souris.
fn file(cv: &mut Canvas, x: f32, y: f32, k: f32, op: f32) {
    if op <= 0.0 {
        return;
    }
    cv.group(&ALL, op);
    cv.save();
    cv.translate(x, y);
    cv.scale_at(k, k, 0.0, 0.0);
    let r = Rect::centered(0.0, -20.0, 96.0, 112.0);
    cv.shadow(&r, 16.0, &[shadow(8.0, 26.0, -4.0, Color::rgba(0, 0, 0, 0.4))]);
    cv.fill(&r, 16.0, Color::hex(0xfcfcff));
    cv.icon("image", &Rect::centered(0.0, -20.0, 48.0, 48.0), VIOLET, 1.8, false);
    let w = cv.width(FILE, &SMALL) + 24.0;
    let l = Rect::centered(0.0, 60.0, w, 32.0);
    cv.fill(&l, 16.0, Color::rgba(14, 14, 24, 0.62));
    cv.text_in(FILE, &SMALL, &l, Color::WHITE);
    cv.restore();
    cv.pop();
}

/// Ce que Camille est en train de faire.
fn report(cv: &mut Canvas) {
    let r = Rect::new(44.0, 124.0, HALF - 88.0, 440.0);
    cv.shadow(&r, 18.0, &[shadow(18.0, 50.0, -6.0, Color::rgba(0, 0, 0, 0.45))]);
    cv.fill(&r, 18.0, Color::hex(0xfcfcff));
    let x = r.x + 34.0;
    cv.text("Les lacs de montagne", &display(34.0, 650, 42.0), x, r.y + 34.0, 480.0, INK);
    for (k, w) in [480.0, 440.0, 470.0, 300.0, 0.0, 455.0, 484.0, 250.0].into_iter().enumerate() {
        cv.fill(&Rect::new(x, r.y + 108.0 + 38.0 * k as f32, w, 14.0), 7.0, Color::hex(0xe4e4ee));
    }
}

/// La pastille, de `from` à `to` (s), avec le visage de l'ami.
#[allow(clippy::too_many_arguments)]
fn ask(cv: &mut Canvas, s: &Scene, who: &str, title: &str, detail: &str, buttons: &[&'static str], t: f64, from: f64, to: f64) {
    let ease = |a: f64, d: f64| Ease::Smooth.at(((t - a) / d).clamp(0.0, 1.0) as f32);
    let show = ease(from, 0.5) * (1.0 - at(t, to, 0.3));
    let p = Pill { icon: "users", title, detail, buttons, level: None, left: None };
    let w = p.width(cv);
    cv.save();
    cv.translate((HALF - W) / 2.0, 0.0); // `Pill` se place au milieu d'une image entière
    p.draw(cv, s, w, show, ease(from, 0.45), t);
    cv.restore();
    if show > 0.0 {
        let y = PILL_H / 2.0 * PILL - (PILL_H + 8.0) * PILL * (1.0 - show);
        portrait(cv, &Rect::centered(HALF / 2.0 + (29.0 - w / 2.0) * PILL, y, 34.0 * PILL, 34.0 * PILL), who, 0.0);
    }
}
