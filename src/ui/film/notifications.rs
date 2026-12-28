//! « Notifications du téléphone » (2.7.0) : un code reçu se copie sur le PC, les applis choisies s'y montrent, et ce qui
//! est fermé d'un côté l'est de l'autre. Le téléphone à gauche, l'écran du PC à droite.
//! Messages, applis et codes inventés ; les délais sont mis en scène.

use super::*;

/// Débuts des quatre scènes et du carton de fin (s).
const T: [f64; 5] = [2.6, 12.2, 19.6, 26.6, 32.6];
pub const SECS: f64 = 37.0;

/// Écran du téléphone et écran du PC.
const TEL: Rect = Rect::new(96.0, 44.0, 306.0, 632.0);
const PC: Rect = Rect::new(500.0, 84.0, 690.0, 408.0);
const GREEN: Color = Color::hex(0x4cc38a);
const ORANGE: Color = Color::hex(0xf0954a);
const TEAL: Color = Color::hex(0x35a7a0);
const PINK: Color = Color::hex(0xe0689a);
const ROW: Style = text(18.0, 500);
const SUB: Style = text(15.5, 400);
const HEAD: Style = display(29.0, 700, 36.0);
/// Hauteur d'une notification du téléphone, espace compris.
const STEP: f32 = 98.0;

const SMS: App = App { name: "Messages", color: GREEN };
const PARCEL: App = App { name: "Livraison", color: ORANGE };
const RIDE: App = App { name: "Covoiturage", color: TEAL };
const GAME: App = App { name: "Jeux", color: PINK };

pub fn draw(cv: &mut Canvas, s: &Scene, t: f64) {
    if t < 0.1 {
        // Les grandes ombres se calculent une fois : dès le début, sous le fond, plutôt qu'en pleine animation.
        devices(cv, s);
        doc(cv);
        login(cv, s, 1.0, 1.0);
        clipboard(cv, s, 1.0, 1.0);
    }
    backdrop(cv, t);
    let scenes: [fn(&mut Canvas, &Scene, f64); 4] = [code, apps, both, private];
    // Les deux appareils restent en place d'une scène à l'autre ; seul leur contenu change.
    let show = at(t, T[0], 0.5) * (1.0 - at(t, T[4] - 0.4, 0.4));
    if show > 0.0 {
        cv.group(&ALL, show);
        devices(cv, s);
        for (i, f) in scenes.into_iter().enumerate() {
            let (t0, t1) = (T[i], T[i + 1]);
            if t < t0 || t >= t1 {
                continue;
            }
            let first = if i == 0 { 1.0 } else { at(t, t0, 0.35) };
            let last = if i == 3 { 1.0 } else { 1.0 - at(t, t1 - 0.35, 0.35) };
            cv.group(&ALL, first * last);
            f(cv, s, t - t0);
            cv.pop();
        }
        cv.pop();
    }
    let title = "Notifications du téléphone";
    card(cv, at(t, 0.15, 0.5) * (1.0 - at(t, T[0] - 0.4, 0.4)), "bell", title, &["Elles s'affichent sur ton PC, et les codes se copient d'un clic"]);
    card(cv, at(t, T[4] + 0.1, 0.5), "bell", title, &["Dans l'appli Android : Réglages › Notifications sur le PC", "Pour lire les codes des SMS, Aeria doit être l'assistant du téléphone"]);
}

// ------------------------------------------------------------------ scènes

/// Un code arrive par SMS ; il est copié, puis collé, sans toucher au téléphone.
fn code(cv: &mut Canvas, s: &Scene, t: f64) {
    lock_screen(cv);
    notif(cv, 0.0, &SMS, "Ma banque", "Votre code est 482913", rise(t, 1.0), 0.0);
    login(cv, s, at(t, 7.1, 0.15), at(t, 7.9, 0.35));
    beam(cv, s, t, 1.5, 2.2, false);
    let ask = Pill { icon: "key", title: "482 913", detail: "Code reçu par SMS · Ma banque", buttons: &["Copier", "Fermer"], big: true, app: None, left: Some(1.0 - 0.03 * (t - 2.2).max(0.0) as f32) };
    let w = ask.width(cv);
    if t < 4.9 {
        pill(cv, s, &ask, t, 2.2, 99.0);
    } else {
        // Même pastille : seul son contenu change, et sa largeur suit.
        let done = Pill { icon: "check", title: "Code copié", detail: "Effacé du presse-papiers dans 2 min", buttons: &[], big: false, app: None, left: None };
        let to = done.width(cv);
        pill_at(cv, s, &done, lerp(w, to, at(t, 4.9, 0.3)), 1.0 - at(t, 6.5, 0.3), at(t, 4.85, 0.25));
    }
    let copy = (PC.cx() + (w / 2.0 - 12.0 - (cv.width("Copier", &PILL_BTN) + 24.0) / 2.0) * PILL, PC.y + (PILL_H / 2.0 + 9.0) * PILL);
    cursor(cv, (PC.cx() - 40.0, PC.bottom() - 60.0), copy, t, 3.3, 4.8, 5.6);
    // Ctrl + V.
    let keys = at(t, 6.4, 0.25) * (1.0 - at(t, 7.7, 0.25));
    if keys > 0.0 {
        cv.group(&ALL, keys);
        let down = 4.0 * tap(t, 7.0);
        for (x, w, name) in [(PC.cx() - 33.0, 84.0, "Ctrl"), (PC.cx() + 47.0, 56.0, "V")] {
            let r = Rect::centered(x, PC.bottom() - 42.0 + down, w, 48.0);
            cv.fill(&Rect { y: PC.bottom() - 61.0, h: 48.0, ..r }, 12.0, Color::hex(0x0c0c14));
            cv.fill(&r, 12.0, Color::hex(0x34344a));
            cv.border(&r, 12.0, 1.5, Color::WHITE.fade(0.3));
            cv.text_in(name, &text(20.0, 650), &r, Color::WHITE);
        }
        cv.pop();
    }
    caption(cv, "Tes codes, prêts à copier", "Reçus par SMS ou WhatsApp, sans sortir le téléphone");
}

/// On choisit les applis ; la leur s'affiche quand le téléphone est posé.
fn apps(cv: &mut Canvas, s: &Scene, t: f64) {
    let away = at(t, 2.6, 0.4);
    if away < 1.0 {
        cv.group(&ALL, 1.0 - away);
        screen(cv, s.glass);
        halo(cv, s);
        head(cv, s, "Applis");
        cv.text("À montrer sur le PC", &SUB, TEL.x + 18.0, TEL.y + 84.0, 250.0, s.fg2);
        for (i, (app, on)) in [(&PARCEL, at(t, 1.0, 0.25)), (&RIDE, at(t, 1.9, 0.25)), (&GAME, 0.0), (&SMS, 1.0)].into_iter().enumerate() {
            let r = Rect::new(TEL.x + 14.0, TEL.y + 124.0 + 76.0 * i as f32, TEL.w - 28.0, 66.0);
            plate(cv, s, &r, 0.0);
            app.logo(cv, &Rect::new(r.x + 12.0, r.y + 13.0, 40.0, 40.0));
            cv.text(app.name, &ROW, r.x + 64.0, r.cy() - ROW.line / 2.0, 140.0, s.fg);
            let sw = Rect::new(r.right() - 62.0, r.cy() - 14.0, 48.0, 28.0);
            cv.fill(&sw, 14.0, s.fg.fade(0.16));
            cv.fill(&sw, 14.0, linear(sw, 135.0, s.accent.fade(on), s.accent2.fade(on)));
            cv.fill(&Rect::centered(sw.x + 14.0 + 20.0 * on, sw.cy(), 22.0, 22.0), 11.0, Color::WHITE);
        }
        cv.pop();
    }
    finger(cv, TEL.right() - 52.0, lerp(TEL.y + 157.0, TEL.y + 233.0, at(t, 1.2, 0.5)), at(t, 0.5, 0.3) * (1.0 - at(t, 2.15, 0.25)));
    if away > 0.0 {
        cv.group(&ALL, away);
        lock_screen(cv);
        notif(cv, 0.0, &PARCEL, "Ton colis arrive", "Le livreur est à 3 arrêts", rise(t, 3.3), 0.0);
        cv.pop();
    }
    beam(cv, s, t, 3.8, 4.5, false);
    doc(cv);
    pill(cv, s, &note(&PARCEL, "Ton colis arrive", "Le livreur est à 3 arrêts"), t, 4.5, 99.0);
    caption(cv, "Les applis que tu choisis", "Et seulement quand tu n'utilises pas le téléphone");
}

/// Fermée sur le PC, elle quitte le téléphone ; balayée sur le téléphone, elle quitte le PC.
fn both(cv: &mut Canvas, s: &Scene, t: f64) {
    lock_screen(cv);
    let gone = at(t, 2.5, 0.4);
    notif(cv, 0.0, &RIDE, "Trajet confirmé", "Départ demain à 8 h 15", 1.0, gone);
    let swipe = at(t, 5.0, 0.5);
    notif(cv, STEP * (1.0 - at(t, 2.8, 0.4)), &PARCEL, "Colis livré", "Déposé chez ton voisin", 1.0, swipe);
    doc(cv);
    pill(cv, s, &note(&RIDE, "Trajet confirmé", "Départ demain à 8 h 15"), t, 0.2, 1.8);
    cursor(cv, (PC.cx() + 150.0, PC.bottom() - 70.0), (PC.cx() + 128.0, PC.y + 44.0), t, 0.6, 1.7, 2.2);
    beam(cv, s, t, 1.8, 2.5, true);
    pill(cv, s, &note(&PARCEL, "Colis livré", "Déposé chez ton voisin"), t, 3.2, 6.0);
    let y = TEL.y + 212.0 + 42.0;
    finger(cv, lerp(TEL.x + 80.0, TEL.x + 250.0, swipe), y, at(t, 4.5, 0.3) * (1.0 - at(t, 5.5, 0.25)));
    beam(cv, s, t, 5.4, 6.0, false);
    caption(cv, "Fermée ici, fermée là-bas", "Un clic sur le PC, ou un geste sur le téléphone");
}

/// Chiffré en route, et le code copié s'efface.
fn private(cv: &mut Canvas, s: &Scene, t: f64) {
    lock_screen(cv);
    notif(cv, 0.0, &SMS, "Ma banque", "Votre code est 482913", 1.0, 0.0);
    let left = 1.0 - ((t - 2.0) / 2.0).clamp(0.0, 1.0) as f32;
    clipboard(cv, s, left, 1.0 - at(t, 4.0, 0.3));
    // Des morceaux chiffrés filent d'un écran à l'autre.
    let on = at(t, 0.3, 0.3) * (1.0 - at(t, 2.3, 0.4));
    for i in 0..4 {
        let q = (t * 0.9 + i as f64 / 4.0).fract() as f32;
        let up = (q * std::f32::consts::PI).sin();
        let (x, y, op) = (lerp(TEL.right() - 24.0, PC.x + 118.0, q), 330.0 - 44.0 * up, up * on);
        let c = Rect::centered(x, y, 36.0, 36.0);
        cv.fill(&c, 12.0, linear(c, 135.0, s.accent.fade(op), s.accent2.fade(op)));
        cv.icon("lock", &Rect::centered(x, y, 18.0, 18.0), Color::WHITE.fade(op), 2.2, false);
    }
    caption(cv, "Chiffré de bout en bout", "Rien n'est enregistré, et un code copié s'efface après 2 minutes");
}

// ------------------------------------------------------------------ briques

/// Une appli inventée : son nom, et la couleur de son logo.
struct App {
    name: &'static str,
    color: Color,
}

impl App {
    fn logo(&self, cv: &mut Canvas, r: &Rect) {
        cv.fill(r, r.w * 0.28, self.color);
        cv.text_in(&self.name[..1], &display(r.h * 0.55, 700, r.h * 0.7), r, Color::WHITE);
    }
}

/// La carte d'une notification, dans la pastille.
fn note<'a>(app: &'a App, title: &'a str, detail: &'a str) -> Pill<'a> {
    Pill { icon: "bell", title, detail, buttons: &[], big: false, app: Some((&app.name[..1], app.color)), left: None }
}

/// Le téléphone, posé et verrouillé.
fn lock_screen(cv: &mut Canvas) {
    cv.fill(&TEL, 40.0, linear(TEL, 160.0, Color::hex(0x2c2a55), Color::hex(0x14283e)));
    cv.icon("lock", &Rect::centered(TEL.cx(), TEL.y + 54.0, 20.0, 20.0), Color::WHITE.fade(0.8), 2.2, false);
    cv.text_in("09:41", &display(70.0, 700, 84.0), &Rect::new(TEL.x, TEL.y + 78.0, TEL.w, 84.0), Color::WHITE);
    cv.fill(&Rect::centered(TEL.cx(), TEL.bottom() - 16.0, 104.0, 5.0), 2.5, Color::WHITE.fade(0.6));
}

/// Notification sur l'écran verrouillé, `down` plus bas que la première ; `p` : son arrivée, `gone` : balayée.
fn notif(cv: &mut Canvas, down: f32, app: &App, title: &str, sub: &str, p: f32, gone: f32) {
    let op = p * (1.0 - gone);
    if op <= 0.0 {
        return;
    }
    let r = Rect::new(TEL.x + 14.0 + 220.0 * gone, TEL.y + 212.0 + down - 26.0 * (1.0 - p), TEL.w - 28.0, STEP - 12.0);
    cv.clip(&TEL);
    cv.group(&ALL, op);
    cv.fill(&r, 20.0, Color::hex(0xf4f4fa).fade(0.94));
    app.logo(cv, &Rect::new(r.x + 13.0, r.cy() - 21.0, 42.0, 42.0));
    cv.text(app.name, &text(13.5, 500), r.x + 68.0, r.y + 8.0, 190.0, INK2);
    cv.text(title, &text(17.5, 650), r.x + 68.0, r.y + 26.0, 196.0, INK);
    cv.text(sub, &text(15.0, 400), r.x + 68.0, r.y + 51.0, 200.0, INK);
    cv.pop();
    cv.pop();
}

/// Un site qui demande le code ; `filled` : collé, `ok` : accepté.
fn login(cv: &mut Canvas, s: &Scene, filled: f32, ok: f32) {
    let r = Rect::new(PC.x + 90.0, PC.y + 100.0, PC.w - 180.0, 220.0);
    cv.shadow(&r, 16.0, &[shadow(12.0, 36.0, -6.0, Color::rgba(0, 0, 0, 0.4))]);
    cv.fill(&r, 16.0, Color::hex(0xfcfcff));
    cv.text_in("Entre le code reçu par SMS", &display(25.0, 650, 32.0), &Rect::new(r.x, r.y + 24.0, r.w, 32.0), INK);
    for (i, c) in ["4", "8", "2", "9", "1", "3"].into_iter().enumerate() {
        let b = Rect::centered(r.cx() + 66.0 * (i as f32 - 2.5), r.y + 108.0, 54.0, 66.0);
        cv.fill(&b, 12.0, Color::hex(0xf0f0f6));
        cv.border(&b, 12.0, 2.0, if ok > 0.5 { GREEN } else if i == 0 || filled > 0.5 { s.accent } else { Color::hex(0xd8d8e4) });
        if filled > 0.0 {
            cv.text_in(c, &display(32.0, 700, 40.0), &b, INK.fade(filled));
        }
    }
    if ok > 0.0 {
        let st = text(20.0, 650);
        let w = cv.width("Connecté", &st);
        let x = r.cx() - (w + 32.0) / 2.0;
        cv.icon("check", &Rect::new(x, r.y + 165.0, 24.0, 24.0), GREEN.fade(ok), 3.0, false);
        cv.text("Connecté", &st, x + 32.0, r.y + 177.0 - st.line / 2.0, 160.0, INK.fade(ok));
    }
}

/// Le presse-papiers du PC : le code et son temps restant, puis plus rien.
fn clipboard(cv: &mut Canvas, s: &Scene, left: f32, full: f32) {
    let r = Rect::centered(PC.cx(), PC.cy(), 400.0, 220.0);
    cv.shadow(&r, 24.0, &[shadow(12.0, 36.0, -6.0, Color::rgba(0, 0, 0, 0.45))]);
    cv.fill(&r, 24.0, s.glass);
    cv.icon("copy", &Rect::new(r.x + 26.0, r.y + 24.0, 20.0, 20.0), s.fg2, 2.0, false);
    cv.text("PRESSE-PAPIERS", &text(15.0, 700).spaced(0.9), r.x + 56.0, r.y + 23.0, 300.0, s.fg2);
    let mid = Rect::new(r.x, r.y + 70.0, r.w, 66.0);
    cv.text_in("482 913", &display(52.0, 700, 62.0), &mid, s.fg.fade(full));
    cv.text_in("Vide", &display(36.0, 650, 46.0), &mid, s.fg2.fade(1.0 - full));
    let secs = (left * 120.0).ceil() as i32;
    let state = if full > 0.5 { format!("Effacé dans {}:{:02}", secs / 60, secs % 60) } else { "Le code a été effacé".into() };
    cv.text_in(&state, &text(17.0, 500), &Rect::new(r.x, r.y + 142.0, r.w, 26.0), s.fg2);
    progress(cv, s, &Rect::new(r.x + 28.0, r.bottom() - 32.0, r.w - 56.0, 7.0), left);
}

/// La souris du PC va de `a` à `b`, clique à `click`, puis disparaît à `to` (s).
fn cursor(cv: &mut Canvas, a: (f32, f32), b: (f32, f32), t: f64, from: f64, click: f64, to: f64) {
    let show = at(t, from, 0.2) * (1.0 - at(t, to, 0.25));
    if show <= 0.0 {
        return;
    }
    let go = at(t, from + 0.1, click - from - 0.35);
    let (x, y) = (lerp(a.0, b.0, go), lerp(a.1, b.1, go));
    let ring = ((t - click) / 0.4) as f32;
    if (0.0..1.0).contains(&ring) {
        let d = 20.0 + 46.0 * ring;
        cv.border(&Rect::centered(x, y, d, d), d / 2.0, 3.0, Color::WHITE.fade(0.8 * (1.0 - ring)));
    }
    let k = 1.7 * (1.0 - 0.14 * tap(t, click));
    let arrow = |g: f32| {
        [(0.0, 0.0), (0.0, 17.0), (4.0, 13.4), (6.8, 19.6), (9.8, 18.2), (7.1, 12.3), (12.4, 12.0)].map(|(px, py): (f32, f32)| {
            let (dx, dy) = (px - 4.6, py - 10.0);
            let far = (dx * dx + dy * dy).sqrt().max(0.1);
            (x + k * (px + g * dx / far), y + k * (py + g * dy / far))
        })
    };
    for (g, c) in [(1.6, Color::hex(0x14141c)), (0.0, Color::WHITE)] {
        let pts = arrow(g);
        let mut path = vec![Seg::Move(pts[0].0, pts[0].1)];
        path.extend(pts[1..].iter().map(|p| Seg::Line(p.0, p.1)));
        path.push(Seg::Close);
        cv.fill_path(&path, c.fade(show));
    }
}

/// La pastille, sur l'écran du PC, de `from` à `to` (s).
fn pill(cv: &mut Canvas, s: &Scene, p: &Pill, t: f64, from: f64, to: f64) {
    let w = p.width(cv);
    pill_at(cv, s, p, w, rise(t, from) * (1.0 - at(t, to, 0.3)), rise(t, from));
}

fn pill_at(cv: &mut Canvas, s: &Scene, p: &Pill, w: f32, show: f32, fresh: f32) {
    if show <= 0.0 {
        return;
    }
    cv.clip(&PC);
    cv.save();
    cv.translate(PC.cx() - W / 2.0, PC.y);
    p.draw(cv, s, w, show, fresh);
    cv.restore();
    cv.pop();
}

/// Étincelle du téléphone au PC, ou l'inverse (`back`).
fn beam(cv: &mut Canvas, s: &Scene, t: f64, from: f64, to: f64, back: bool) {
    let p = ((t - from) / (to - from)) as f32;
    if !(0.0..1.0).contains(&p) {
        return;
    }
    for i in 0..6 {
        let q = (Ease::InOut.at(p) - 0.05 * i as f32).max(0.0);
        let (a, b) = (TEL.right() - 6.0, PC.x + 30.0);
        let x = if back { lerp(b, a, q) } else { lerp(a, b, q) };
        let y = 300.0 - 40.0 * (q * std::f32::consts::PI).sin();
        let d = 18.0 - 2.4 * i as f32;
        cv.fill(&Rect::centered(x, y, d, d), d / 2.0, s.accent2.mix(0.5, Color::WHITE).fade(0.9 - 0.14 * i as f32));
    }
}

/// Appui bref autour de `when`.
fn tap(t: f64, when: f64) -> f32 {
    at(t, when - 0.12, 0.12) * (1.0 - at(t, when + 0.08, 0.2))
}

/// Arrivée d'un élément de liste.
fn rise(t: f64, from: f64) -> f32 {
    Ease::Smooth.at(((t - from) / 0.5).clamp(0.0, 1.0) as f32)
}

/// Le téléphone et l'écran du PC, vides.
fn devices(cv: &mut Canvas, s: &Scene) {
    let body = Rect::new(TEL.x - 10.0, TEL.y - 10.0, TEL.w + 20.0, TEL.h + 20.0);
    cv.shadow(&body, 50.0, &[shadow(20.0, 56.0, -6.0, Color::rgba(0, 0, 0, 0.55))]);
    cv.fill(&body, 50.0, Color::hex(0x0c0c14));
    cv.border(&body, 50.0, 1.5, Color::WHITE.fade(0.28));
    screen(cv, s.glass);
    halo(cv, s);
    let body = Rect::new(PC.x - 10.0, PC.y - 10.0, PC.w + 20.0, PC.h + 20.0);
    cv.fill(&Rect::new(PC.cx() - 52.0, body.bottom() - 2.0, 104.0, 34.0), 0.0, Color::hex(0x1c1c2a));
    cv.fill(&Rect::new(PC.cx() - 110.0, body.bottom() + 28.0, 220.0, 12.0), 6.0, Color::hex(0x2a2a3c));
    cv.shadow(&body, 22.0, &[shadow(20.0, 56.0, -6.0, Color::rgba(0, 0, 0, 0.5))]);
    cv.fill(&body, 22.0, Color::hex(0x0c0c14));
    cv.border(&body, 22.0, 1.5, Color::WHITE.fade(0.22));
    cv.fill(&PC, 14.0, linear(PC, 135.0, Color::hex(0x5b55b8), Color::hex(0x2f7fa6)));
}

/// Fond de l'écran du téléphone.
fn screen(cv: &mut Canvas, c: Color) {
    cv.fill(&TEL, 40.0, c);
}

/// Les halos d'Aeria.
fn halo(cv: &mut Canvas, s: &Scene) {
    for (x, y, r, c) in [(TEL.x + 40.0, TEL.y + 30.0, 280.0, s.accent.fade(0.28)), (TEL.right(), TEL.y + 60.0, 240.0, BLUE.fade(0.20)), (TEL.cx(), TEL.bottom(), 260.0, Color::hex(0xff7ad9).fade(0.12))] {
        cv.fill(&TEL, 40.0, Paint::Radial(x, y, r, vec![(0.0, c), (1.0, c.fade(0.0))]));
    }
}

/// Titre d'un écran de l'appli.
fn head(cv: &mut Canvas, s: &Scene, title: &str) {
    cv.text(title, &HEAD, TEL.x + 18.0, TEL.y + 44.0, 220.0, s.fg);
    let r = Rect::new(TEL.right() - 58.0, TEL.y + 43.0, 40.0, 40.0);
    cv.fill(&r, 20.0, s.fg.fade(0.09));
    cv.icon("sliders", &Rect::centered(r.cx(), r.cy(), 19.0, 19.0), s.fg2, 2.0, false);
}

/// Carte de verre ; `on` : aux couleurs de l'accent.
fn plate(cv: &mut Canvas, s: &Scene, r: &Rect, on: f32) {
    cv.fill(r, 18.0, s.fg.fade(0.07));
    if on > 0.0 {
        cv.fill(r, 18.0, s.accent.fade(0.20 * on));
    }
    cv.border(r, 18.0, 1.2, if on > 0.5 { s.accent.fade(0.6) } else { s.fg.fade(0.12) });
}

/// Doigt posé sur l'écran.
fn finger(cv: &mut Canvas, x: f32, y: f32, p: f32) {
    if p > 0.0 {
        let d = lerp(64.0, 46.0, p);
        let r = Rect::centered(x, y, d, d);
        // Visible aussi sur un écran clair.
        cv.shadow(&r, d / 2.0, &[shadow(2.0, 12.0, 0.0, Color::rgba(0, 0, 0, 0.45 * p))]);
        cv.fill(&r, d / 2.0, Color::hex(0xc8c8dc).fade(0.45 * p));
        cv.border(&r, d / 2.0, 2.0, Color::WHITE.fade(0.8 * p));
    }
}

/// Ce qu'on est en train de faire sur le PC.
fn doc(cv: &mut Canvas) {
    let r = Rect::new(PC.x + 90.0, PC.y + 88.0, PC.w - 180.0, PC.h - 124.0);
    cv.shadow(&r, 14.0, &[shadow(12.0, 36.0, -6.0, Color::rgba(0, 0, 0, 0.4))]);
    cv.fill(&r, 14.0, Color::hex(0xfcfcff));
    cv.text("Compte rendu", &display(26.0, 650, 34.0), r.x + 30.0, r.y + 26.0, 400.0, INK);
    for (k, w) in [440.0, 402.0, 428.0, 270.0, 0.0, 416.0].into_iter().enumerate() {
        cv.fill(&Rect::new(r.x + 30.0, r.y + 80.0 + 30.0 * k as f32, w, 11.0), 5.5, Color::hex(0xe4e4ee));
    }
}

fn progress(cv: &mut Canvas, s: &Scene, r: &Rect, p: f32) {
    cv.fill(r, r.h / 2.0, s.fg.fade(0.14));
    if p > 0.0 {
        cv.fill(&Rect { w: (r.w * p).max(r.h), ..*r }, r.h / 2.0, linear(*r, 90.0, s.accent, s.accent2));
    }
}

/// Ce que montre la scène, sous l'écran du PC.
fn caption(cv: &mut Canvas, title: &str, sub: &str) {
    cv.text_in(title, &display(38.0, 700, 46.0).spaced(-0.6), &Rect::new(PC.x - 30.0, 558.0, PC.w + 60.0, 48.0), Color::WHITE);
    cv.text_in(sub, &text(22.0, 400), &Rect::new(PC.x - 60.0, 610.0, PC.w + 120.0, 34.0), Color::WHITE.fade(0.82));
}
