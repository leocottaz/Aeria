//! « PC et téléphone » (2.6.0) : la nouvelle appli Android, le partage vers Aeria, « Mon PC », les fichiers en direct et
//! la batterie. Le téléphone à gauche, l'écran du PC à droite : ce que fait l'un se voit sur l'autre.
//! Textes et fichiers inventés ; les délais sont mis en scène.

use super::*;

/// Débuts des cinq scènes et du carton de fin (s).
const T: [f64; 6] = [2.6, 10.6, 17.4, 25.4, 32.2, 38.0];
pub const SECS: f64 = 41.0;

/// Écran du téléphone et écran du PC.
const TEL: Rect = Rect::new(96.0, 44.0, 306.0, 632.0);
const PC: Rect = Rect::new(500.0, 84.0, 690.0, 408.0);
const GREEN: Color = Color::hex(0x4cc38a);
const RED: Color = Color::hex(0xff6b7a);
const GOLD: Color = Color::hex(0xf5b84c);
const ROW: Style = text(18.0, 500);
const SUB: Style = text(15.5, 400);
const HEAD: Style = display(29.0, 700, 36.0);

pub fn draw(cv: &mut Canvas, s: &Scene, t: f64) {
    if t < 0.1 {
        // Les grandes ombres se calculent une fois : dès le début, sous le fond, plutôt qu'en pleine animation.
        devices(cv, s);
        look(cv, s, 1.0);
        doc(cv);
    }
    backdrop(cv, t);
    let scenes: [fn(&mut Canvas, &Scene, f64); 5] = [look, share, orders, files, battery];
    // Les deux appareils restent en place d'une scène à l'autre ; seul leur contenu change.
    let show = at(t, T[0], 0.5) * (1.0 - at(t, T[5] - 0.4, 0.4));
    if show > 0.0 {
        cv.group(&ALL, show);
        devices(cv, s);
        for (i, f) in scenes.into_iter().enumerate() {
            let (t0, t1) = (T[i], T[i + 1]);
            if t < t0 || t >= t1 {
                continue;
            }
            let first = if i == 0 { 1.0 } else { at(t, t0, 0.35) };
            let last = if i == 4 { 1.0 } else { 1.0 - at(t, t1 - 0.35, 0.35) };
            cv.group(&ALL, first * last);
            f(cv, s, t - t0);
            cv.pop();
        }
        cv.pop();
    }
    let title = "PC et téléphone";
    card(cv, at(t, 0.15, 0.5) * (1.0 - at(t, T[0] - 0.4, 0.4)), "phone", title, &["L'appli Android fait peau neuve, et travaille avec ton dock"]);
    card(cv, at(t, T[5] + 0.1, 0.5), "phone", title, &["Mets à jour l'appli Android, avec le même compte que ton PC", "Réglages › Compte, sur le PC, pour tout relier"]);
}

// ------------------------------------------------------------------ scènes

/// La nouvelle appli : l'accueil, une tâche terminée d'un geste, puis les notes.
fn look(cv: &mut Canvas, s: &Scene, t: f64) {
    let notes = at(t, 4.9, 0.4);
    let done = at(t, 3.0, 0.45);
    if notes < 1.0 {
        cv.group(&ALL, 1.0 - notes);
        head(cv, s, "Aujourd'hui");
        let mut y = TEL.y + 116.0;
        section(cv, s, "bell", "RAPPELS", y);
        row(cv, s, y + 28.0, "clock", "Appeler le dentiste", "dans 1 h 30", rise(t, 0.5));
        y += 118.0;
        section(cv, s, "todo", "À FAIRE", y);
        task(cv, s, y + 28.0, "Réserver le train", rise(t, 0.65), at(t, 2.2, 0.8), done);
        task(cv, s, y + 92.0, "Arroser les plantes", rise(t, 0.8), 0.0, 0.0);
        y += 176.0;
        row(cv, s, y, "monitor", "Mon PC", "Mode « Travail » en cours", rise(t, 0.95));
        cv.pop();
    }
    if notes > 0.0 {
        cv.group(&ALL, notes);
        head(cv, s, "Notes");
        let tiles = [("Week-end", 0x4a7cf0, 0x3fb8a0, 132.0), ("Pâte à crêpes", 0xe0a04a, 0xd0605a, 164.0), ("Idées cadeaux", 0xe070a8, 0xe8a070, 148.0), ("Jardin", 0x58b878, 0x3f98a8, 116.0)];
        for (i, (name, a, b, h)) in tiles.into_iter().enumerate() {
            let p = rise(t, 5.0 + 0.1 * i as f64);
            let x = TEL.x + 16.0 + 141.0 * (i % 2) as f32;
            let y = TEL.y + 116.0 + if i > 1 { tiles[i - 2].3 + 10.0 } else { 0.0 } + 26.0 * (1.0 - p);
            let r = Rect::new(x, y, 133.0, h);
            cv.fill(&r, 18.0, linear(r, 135.0, Color::hex(a).fade(0.55 * p), Color::hex(b).fade(0.45 * p)));
            cv.text(name, &text(16.0, 650), r.x + 12.0, r.y + 12.0, 116.0, s.fg.fade(p));
            for k in 0..((h - 52.0) / 20.0) as i32 {
                let w = [96.0, 78.0, 104.0, 60.0, 88.0][(k as usize + i) % 5];
                cv.fill(&Rect::new(r.x + 12.0, r.y + 46.0 + 20.0 * k as f32, w, 8.0), 4.0, s.fg.fade(0.22 * p));
            }
        }
        cv.pop();
    }
    bar(cv, s, 4.0 * notes);
    finger(cv, lerp(TEL.x + 90.0, TEL.x + 250.0, at(t, 2.2, 0.8)), TEL.y + 288.0, at(t, 1.8, 0.25) * (1.0 - at(t, 3.05, 0.25)));
    finger(cv, TEL.x + 263.0, TEL.bottom() - 52.0, at(t, 4.4, 0.25) * (1.0 - at(t, 4.9, 0.25)));
    // Le dock du PC suit.
    dock(cv, s, "À FAIRE", "todo", 1.0, 176.0, |cv, r| {
        line(cv, s, r.y + 62.0, "Réserver le train", at(t, 3.5, 0.4), 1.0);
        line(cv, s, r.y + 112.0, "Arroser les plantes", 0.0, 1.0);
    });
    caption(cv, "Un nouveau visage", "Le style du dock, et des gestes pour aller plus vite");
}

/// Un lien partagé depuis une autre appli devient une tâche.
fn share(cv: &mut Canvas, s: &Scene, t: f64) {
    // Une page, dans un navigateur.
    screen(cv, Color::hex(0xfcfcff));
    let x = TEL.x + 22.0;
    cv.fill(&Rect::new(x, TEL.y + 48.0, TEL.w - 44.0, 40.0), 20.0, Color::hex(0xececf3));
    cv.text("recettes.example", &SUB, x + 18.0, TEL.y + 57.5, 220.0, INK2);
    let pic = Rect::new(x, TEL.y + 106.0, TEL.w - 44.0, 132.0);
    cv.fill(&pic, 16.0, linear(pic, 135.0, Color::hex(0xffd08a), Color::hex(0xff8f7a)));
    cv.icon("image", &Rect::centered(pic.cx(), pic.cy(), 44.0, 44.0), Color::WHITE, 1.8, false);
    cv.text("Tarte aux pommes", &display(25.0, 700, 32.0), x, TEL.y + 254.0, 270.0, INK);
    for (k, w) in [250.0, 262.0, 214.0, 246.0, 150.0].into_iter().enumerate() {
        cv.fill(&Rect::new(x, TEL.y + 304.0 + 28.0 * k as f32, w, 11.0), 5.5, Color::hex(0xe4e4ee));
    }
    let up = at(t, 0.8, 0.45) * (1.0 - at(t, 3.5, 0.35));
    if up > 0.0 {
        cv.group(&ALL, up);
        cv.clip(&TEL);
        let r = sheet(cv, s, up, 232.0);
        cv.text("Ajouter à Aeria", &text(21.0, 650), r.x + 18.0, r.y + 30.0, 240.0, s.fg);
        let f = Rect::new(r.x + 16.0, r.y + 72.0, r.w - 32.0, 58.0);
        cv.fill(&f, 14.0, s.fg.fade(0.07));
        cv.text("Tarte aux pommes", &ROW, f.x + 14.0, f.cy() - ROW.line / 2.0, 230.0, s.fg);
        let w = (r.w - 32.0 - 16.0) / 3.0;
        for (i, name) in ["Tâche", "Rappel", "Note"].into_iter().enumerate() {
            let b = Rect::new(r.x + 16.0 + (w + 8.0) * i as f32, r.y + 148.0, w, 50.0);
            if i == 0 {
                cv.fill(&b, 15.0, linear(b, 135.0, s.accent, s.accent2));
            } else {
                cv.fill(&b, 15.0, s.fg.fade(0.10));
            }
            cv.text_in(name, &text(17.0, 600), &b, if i == 0 { Color::WHITE } else { s.fg });
        }
        cv.pop();
        cv.pop();
        finger(cv, r.x + 60.0, r.y + 176.0, at(t, 2.6, 0.3) * (1.0 - at(t, 3.3, 0.25)));
    }
    // Elle arrive sur le PC.
    let new = at(t, 4.0, 0.45);
    beam(cv, s, t, 3.45, 4.1);
    dock(cv, s, "À FAIRE", "todo", 1.0, 176.0 + 50.0 * new, |cv, r| {
        line(cv, s, r.y + 62.0, "Tarte aux pommes", 0.0, at(t, 4.3, 0.35));
        line(cv, s, r.y + 62.0 + 50.0 * new, "Arroser les plantes", 0.0, 1.0);
        line(cv, s, r.y + 112.0 + 50.0 * new, "Acheter du café", 0.0, 1.0);
    });
    caption(cv, "Ajouter à Aeria", "Partage un texte ou un lien : tâche, rappel ou note");
}

/// Le téléphone démarre un mode du PC, puis le verrouille.
fn orders(cv: &mut Canvas, s: &Scene, t: f64) {
    screen(cv, s.glass);
    halo(cv, s);
    let r = sheet(cv, s, 1.0, 462.0);
    let on = at(t, 2.3, 0.3);
    let d = Rect::new(r.x + 16.0, r.y + 30.0, 46.0, 46.0);
    disc(cv, s, &d, "monitor", 0.0);
    cv.text("Mon PC", &text(21.0, 650), d.right() + 12.0, d.y - 2.0, 190.0, s.fg);
    cv.text(if on > 0.5 { "Mode « Travail » en cours" } else { "Aucun mode en cours" }, &SUB, d.right() + 12.0, d.y + 25.0, 210.0, s.fg2);
    let mut y = r.y + 94.0;
    for (i, (icon, name)) in [("lock", "Verrouiller"), ("routine", "Travail"), ("routine", "Cinéma"), ("routine", "Révisions")].into_iter().enumerate() {
        if i == 1 {
            section(cv, s, "routine", "MODES", y + 8.0);
            y += 40.0;
        }
        let k = if i == 1 { on } else { 0.0 };
        let b = Rect::new(r.x + 14.0, y, r.w - 28.0, 64.0);
        plate(cv, s, &b, k);
        disc(cv, s, &Rect::new(b.x + 12.0, b.y + 13.0, 38.0, 38.0), icon, k);
        cv.text(name, &ROW, b.x + 62.0, b.cy() - ROW.line / 2.0, 140.0, s.fg);
        let wait = (i == 1 && (1.3..2.3).contains(&t)) || (i == 0 && (4.9..5.6).contains(&t));
        if wait {
            for j in 0..3 {
                let up = ((t * 7.0 - j as f64 * 0.9).sin() as f32).max(0.0) * 5.0;
                cv.fill(&Rect::centered(b.right() - 44.0 + 11.0 * j as f32, b.cy() - up, 6.0, 6.0), 3.0, s.fg2);
            }
        } else if k > 0.5 {
            let st = text(15.5, 600);
            let w = cv.width("Arrêter", &st);
            cv.text("Arrêter", &st, b.right() - 16.0 - w, b.cy() - st.line / 2.0, 90.0, s.accent);
        } else if i > 0 {
            cv.icon("play", &Rect::centered(b.right() - 26.0, b.cy(), 15.0, 15.0), s.fg2, 1.0, true);
        }
        y += 72.0;
    }
    let (lock_y, work_y) = (r.y + 126.0, r.y + 238.0);
    finger(cv, r.cx(), lerp(work_y, lock_y, at(t, 3.6, 0.7)), at(t, 0.8, 0.3) * (1.0 - at(t, 5.1, 0.3)) * (0.55 + 0.45 * (tap(t, 1.2) + tap(t, 4.8)).min(1.0)));
    beam(cv, s, t, 1.4, 2.1);
    beam(cv, s, t, 4.95, 5.6);
    let locked = at(t, 5.6, 0.45);
    if locked < 1.0 {
        doc(cv);
        pill(cv, s, "routine", "Mode « Travail »", "Démarré depuis le téléphone", &[], t, 2.2, 4.6);
    }
    if locked > 0.0 {
        cv.fill(&PC, 14.0, linear(PC, 135.0, Color::hex(0x2c2a55).fade(locked), Color::hex(0x14283e).fade(locked)));
        let y = PC.cy() - 40.0 + 14.0 * (1.0 - locked);
        cv.text_in("09:41", &display(84.0, 700, 100.0), &Rect::new(PC.x, y - 70.0, PC.w, 100.0), Color::WHITE.fade(locked));
        cv.icon("lock", &Rect::centered(PC.cx(), y + 74.0, 34.0, 34.0), Color::WHITE.fade(0.85 * locked), 2.0, false);
    }
    caption(cv, "Mon PC, dans ta poche", "Verrouille-le, démarre ou arrête un mode, où que tu sois");
}

/// Un fichier va du PC au téléphone sans passer par le serveur.
fn files(cv: &mut Canvas, s: &Scene, t: f64) {
    const NAME: &str = "Vacances.mp4";
    let p = ((t - 1.7) / 2.4).clamp(0.0, 1.0) as f32;
    screen(cv, s.glass);
    halo(cv, s);
    head(cv, s, "Aujourd'hui");
    let n = at(t, 1.5, 0.4);
    row(cv, s, TEL.y + 124.0 + 118.0 * n, "clock", "Appeler le dentiste", "dans 1 h 30", 1.0);
    row(cv, s, TEL.y + 202.0 + 118.0 * n, "monitor", "Mon PC", "Mode « Travail » en cours", 1.0);
    if n > 0.0 {
        let b = Rect::new(TEL.x + 14.0, TEL.y + 124.0 - 24.0 * (1.0 - n), TEL.w - 28.0, 104.0);
        cv.group(&ALL, n);
        plate(cv, s, &b, if p >= 1.0 { 1.0 } else { 0.0 });
        disc(cv, s, &Rect::new(b.x + 12.0, b.y + 14.0, 40.0, 40.0), if p >= 1.0 { "check" } else { "download" }, if p >= 1.0 { 1.0 } else { 0.0 });
        cv.text(NAME, &ROW, b.x + 64.0, b.y + 10.0, 200.0, s.fg);
        let state = if p >= 1.0 { "Reçu dans Téléchargements".to_string() } else { format!("{:.0} % de 640 Mo", p * 100.0) };
        cv.text(&state, &SUB, b.x + 64.0, b.y + 35.0, 210.0, s.fg2);
        progress(cv, s, &Rect::new(b.x + 16.0, b.bottom() - 22.0, b.w - 32.0, 7.0), p);
        cv.pop();
    }
    bar(cv, s, 0.0);
    doc(cv);
    dock(cv, s, "ENVOYER AU TÉLÉPHONE", "phone", at(t, 0.2, 0.4), 150.0, |cv, r| {
        cv.icon(if p >= 1.0 { "check" } else { "file" }, &Rect::new(r.x + 24.0, r.y + 64.0, 28.0, 28.0), if p >= 1.0 { GREEN } else { s.accent }, 2.0, false);
        cv.text(NAME, &text(20.0, 600), r.x + 66.0, r.y + 64.0, 300.0, s.fg);
        progress(cv, s, &Rect::new(r.x + 24.0, r.y + 112.0, r.w - 48.0, 7.0), p);
    });
    // Des morceaux chiffrés filent d'un écran à l'autre.
    if p > 0.0 && p < 1.0 {
        for i in 0..5 {
            let q = ((t * 1.1 + i as f64 / 5.0).fract()) as f32;
            let (x, y) = (lerp(PC.x + 120.0, TEL.right() - 20.0, q), 200.0 - 46.0 * (q * std::f32::consts::PI).sin());
            let c = Rect::centered(x, y, 34.0, 34.0);
            let op = (q * std::f32::consts::PI).sin();
            cv.fill(&c, 11.0, linear(c, 135.0, s.accent.fade(op), s.accent2.fade(op)));
            cv.icon("lock", &Rect::centered(x, y, 17.0, 17.0), Color::WHITE.fade(op), 2.2, false);
        }
    }
    caption(cv, "Tes fichiers, en direct", "Jusqu'à 1 Go, chiffrés, dans les deux sens, sans rester sur le serveur");
}

/// Le dock prévient quand le téléphone va s'éteindre.
fn battery(cv: &mut Canvas, s: &Scene, t: f64) {
    let level = if t < 0.6 { 20.0 } else { lerp(20.0, 10.0, at(t, 1.9, 0.9)) };
    let low = at(t, 2.6, 0.3);
    screen(cv, s.glass);
    halo(cv, s);
    let c = RED.mix(low, GOLD);
    let b = Rect::centered(TEL.cx() - 5.0, TEL.cy() - 40.0, 150.0, 78.0);
    cv.border(&b, 20.0, 5.0, s.fg.fade(0.55));
    cv.fill(&Rect::new(b.right() + 5.0, b.cy() - 14.0, 8.0, 28.0), 4.0, s.fg.fade(0.55));
    let beat = 1.0 - 0.35 * low * (0.5 + 0.5 * (t * 5.0).sin() as f32);
    cv.fill(&Rect::new(b.x + 11.0, b.y + 11.0, (b.w - 22.0) * level / 100.0, b.h - 22.0), 8.0, c.fade(beat));
    cv.text_in(&format!("{level:.0} %"), &display(54.0, 700, 64.0), &Rect::new(TEL.x, b.bottom() + 26.0, TEL.w, 64.0), s.fg);
    doc(cv);
    pill(cv, s, "battery", "Téléphone à 20 %", "Pense à le charger", &[], t, 0.6, 2.1);
    pill(cv, s, "battery", "Téléphone presque vide", "10 % · Pixel 9", &["OK"], t, 2.8, 9.0);
    caption(cv, "Plus jamais à plat", "Un mot dans le dock à 20 %, une alerte avec un son à 10 %");
}

// ------------------------------------------------------------------ briques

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

fn section(cv: &mut Canvas, s: &Scene, icon: &'static str, title: &str, y: f32) {
    cv.icon(icon, &Rect::new(TEL.x + 20.0, y + 1.0, 16.0, 16.0), s.fg2, 2.0, false);
    cv.text(title, &text(14.0, 700).spaced(0.8), TEL.x + 44.0, y - 1.0, 200.0, s.fg2);
}

/// Carte de verre ; `on` : aux couleurs de l'accent.
fn plate(cv: &mut Canvas, s: &Scene, r: &Rect, on: f32) {
    cv.fill(r, 18.0, s.fg.fade(0.07));
    if on > 0.0 {
        cv.fill(r, 18.0, s.accent.fade(0.20 * on));
    }
    cv.border(r, 18.0, 1.2, if on > 0.5 { s.accent.fade(0.6) } else { s.fg.fade(0.12) });
}

/// Icône dans un rond teinté ; `on` : rond plein.
fn disc(cv: &mut Canvas, s: &Scene, r: &Rect, icon: &'static str, on: f32) {
    cv.fill(r, r.w / 2.0, s.accent.fade(lerp(0.18, 1.0, on)));
    let k = r.w * 0.5;
    cv.icon(icon, &Rect::centered(r.cx(), r.cy(), k, k), if on > 0.5 { Color::WHITE } else { s.accent }, 2.0, false);
}

fn row(cv: &mut Canvas, s: &Scene, y: f32, icon: &'static str, title: &str, sub: &str, p: f32) {
    let r = Rect::new(TEL.x + 14.0, y + 22.0 * (1.0 - p), TEL.w - 28.0, 68.0);
    cv.group(&ALL, p);
    plate(cv, s, &r, 0.0);
    disc(cv, s, &Rect::new(r.x + 12.0, r.y + 14.0, 40.0, 40.0), icon, 0.0);
    cv.text(title, &ROW, r.x + 64.0, r.y + 10.0, 210.0, s.fg);
    cv.text(sub, &SUB, r.x + 64.0, r.y + 34.0, 210.0, s.fg2);
    cv.pop();
}

/// Case ronde, cochée à `on`.
fn check(cv: &mut Canvas, s: &Scene, x: f32, y: f32, on: f32) {
    let r = Rect::centered(x, y, 25.0, 25.0);
    cv.border(&r, 12.5, 2.2, s.fg.fade(0.45 * (1.0 - on)));
    if on > 0.0 {
        cv.fill(&r, 12.5, s.accent.fade(on));
        cv.icon("check", &Rect::centered(x, y, 15.0, 15.0), Color::WHITE.fade(on), 3.0, false);
    }
}

/// Tâche du téléphone, poussée vers la droite de `slide`, puis terminée.
fn task(cv: &mut Canvas, s: &Scene, y: f32, name: &str, p: f32, slide: f32, done: f32) {
    let r = Rect::new(TEL.x + 14.0, y + 22.0 * (1.0 - p), TEL.w - 28.0, 56.0);
    cv.group(&ALL, p * (1.0 - 0.45 * done));
    let dx = 96.0 * slide * (1.0 - done);
    if dx > 0.5 {
        cv.fill(&r, 18.0, GREEN.fade(0.30));
        cv.icon("check", &Rect::centered(r.x + 32.0, r.cy(), 24.0, 24.0), GREEN, 2.6, false);
    }
    let b = Rect { x: r.x + dx, w: r.w - dx, ..r };
    if dx > 0.5 {
        cv.fill(&b, 18.0, s.glass);
    }
    plate(cv, s, &b, 0.0);
    check(cv, s, b.x + 30.0, b.cy(), done);
    // Le nom se coupe au bord de la carte.
    cv.clip(&b);
    cv.text(name, &ROW, b.x + 56.0, b.cy() - ROW.line / 2.0, 210.0, s.fg);
    if done > 0.0 {
        let w = cv.width(name, &ROW) * done;
        cv.fill(&Rect::new(b.x + 56.0, b.cy(), w, 2.0), 1.0, s.fg);
    }
    cv.pop();
    cv.pop();
}

/// Barre d'onglets flottante ; `tab` : rang de l'onglet choisi (l'orbe est au milieu).
fn bar(cv: &mut Canvas, s: &Scene, tab: f32) {
    let r = Rect::new(TEL.x + 12.0, TEL.bottom() - 84.0, TEL.w - 24.0, 64.0);
    cv.shadow(&r, 32.0, &[shadow(8.0, 24.0, -4.0, Color::rgba(0, 0, 0, 0.35))]);
    cv.fill(&r, 32.0, s.glass);
    cv.fill(&r, 32.0, s.fg.fade(0.05));
    cv.border(&r, 32.0, 1.2, s.fg.fade(0.14));
    let w = r.w / 5.0;
    cv.fill(&Rect::centered(r.x + w * (tab + 0.5), r.cy(), 50.0, 50.0), 25.0, s.accent.fade(0.24));
    for (i, n) in ["sun", "todo", "", "bell", "note"].into_iter().enumerate() {
        let (x, y) = (r.x + w * (i as f32 + 0.5), r.cy());
        if n.is_empty() {
            let o = Rect::centered(x, y, 38.0, 38.0);
            cv.shadow(&o, 19.0, &[glow(20.0, VIOLET.fade(0.7))]);
            cv.fill(&o, 19.0, linear(o, 200.0, Color::hex(0xff9ae0), BLUE));
            cv.fill(&o, 19.0, Paint::Radial(x - 7.0, y - 9.0, 17.0, vec![(0.0, Color::WHITE.fade(0.8)), (1.0, Color::WHITE.fade(0.0))]));
        } else {
            let on = (tab - i as f32).abs() < 0.5;
            cv.icon(n, &Rect::centered(x, y, 23.0, 23.0), if on { s.accent } else { s.fg2 }, 2.0, false);
        }
    }
}

/// Feuille du bas, haute de `h`, sur un écran assombri. Renvoie son cadre.
fn sheet(cv: &mut Canvas, s: &Scene, show: f32, h: f32) -> Rect {
    cv.fill(&TEL, 40.0, Color::rgba(0, 0, 0, 0.42));
    let r = Rect::new(TEL.x + 9.0, TEL.bottom() - 9.0 - h + 90.0 * (1.0 - show), TEL.w - 18.0, h);
    cv.fill(&r, 32.0, s.glass);
    cv.fill(&r, 32.0, s.accent.fade(0.07));
    cv.border(&r, 32.0, 1.2, s.fg.fade(0.16));
    cv.fill(&Rect::centered(r.cx(), r.y + 13.0, 40.0, 4.5), 2.25, s.fg.fade(0.35));
    r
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

/// Dock ouvert en haut de l'écran du PC, haut de `h`.
fn dock(cv: &mut Canvas, s: &Scene, title: &str, icon: &'static str, show: f32, h: f32, f: impl FnOnce(&mut Canvas, &Rect)) {
    if show <= 0.0 {
        return;
    }
    cv.clip(&PC);
    let r = Rect::new(PC.cx() - 210.0, PC.y - (h + 20.0) * (1.0 - show), 420.0, h);
    cv.shadow(&r, 24.0, &[shadow(12.0, 36.0, -6.0, Color::rgba(0, 0, 0, 0.45))]);
    cv.fill(&Rect { y: r.y - 30.0, h: r.h + 30.0, ..r }, 24.0, s.glass);
    cv.icon(icon, &Rect::new(r.x + 24.0, r.y + 24.0, 18.0, 18.0), s.fg2, 2.0, false);
    cv.text(title, &text(15.0, 700).spaced(0.9), r.x + 52.0, r.y + 22.5, 300.0, s.fg2);
    f(cv, &r);
    cv.pop();
}

/// Tâche dans le dock.
fn line(cv: &mut Canvas, s: &Scene, y: f32, name: &str, done: f32, p: f32) {
    if p <= 0.0 {
        return;
    }
    let x = PC.cx() - 210.0;
    let st = text(20.0, 500);
    if p > 0.5 {
        check(cv, s, x + 38.0, y + 17.0, done);
    }
    cv.text(name, &st, x + 64.0, y + 17.0 - st.line / 2.0, 320.0, s.fg.fade(p * (1.0 - 0.5 * done)));
    if done > 0.0 {
        let w = cv.width(name, &st) * done;
        cv.fill(&Rect::new(x + 64.0, y + 17.0, w, 2.0), 1.0, s.fg.fade(0.5));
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

/// La pastille, sur l'écran du PC, de `from` à `to` (s).
#[allow(clippy::too_many_arguments)]
fn pill(cv: &mut Canvas, s: &Scene, icon: &'static str, title: &str, detail: &str, buttons: &[&'static str], t: f64, from: f64, to: f64) {
    let show = rise(t, from) * (1.0 - at(t, to, 0.3));
    if show <= 0.0 {
        return;
    }
    let p = Pill { icon, title, detail, buttons };
    let w = p.width(cv);
    cv.clip(&PC);
    cv.save();
    cv.translate(PC.cx() - W / 2.0, PC.y);
    p.draw(cv, s, w, show, rise(t, from));
    cv.restore();
    cv.pop();
}

fn progress(cv: &mut Canvas, s: &Scene, r: &Rect, p: f32) {
    cv.fill(r, r.h / 2.0, s.fg.fade(0.14));
    if p > 0.0 {
        cv.fill(&Rect { w: (r.w * p).max(r.h), ..*r }, r.h / 2.0, linear(*r, 90.0, s.accent, s.accent2));
    }
}

/// Étincelle entre les deux appareils.
fn beam(cv: &mut Canvas, s: &Scene, t: f64, from: f64, to: f64) {
    let p = ((t - from) / (to - from)) as f32;
    if !(0.0..1.0).contains(&p) {
        return;
    }
    for i in 0..6 {
        let q = (Ease::InOut.at(p) - 0.05 * i as f32).max(0.0);
        let (x, y) = (lerp(TEL.right() - 6.0, PC.x + 30.0, q), 300.0 - 40.0 * (q * std::f32::consts::PI).sin());
        let d = 18.0 - 2.4 * i as f32;
        cv.fill(&Rect::centered(x, y, d, d), d / 2.0, s.accent2.mix(0.5, Color::WHITE).fade(0.9 - 0.14 * i as f32));
    }
}

/// Ce que montre la scène, sous l'écran du PC.
fn caption(cv: &mut Canvas, title: &str, sub: &str) {
    cv.text_in(title, &display(38.0, 700, 46.0).spaced(-0.6), &Rect::new(PC.x - 30.0, 558.0, PC.w + 60.0, 48.0), Color::WHITE);
    cv.text_in(sub, &text(22.0, 400), &Rect::new(PC.x - 60.0, 610.0, PC.w + 120.0, 34.0), Color::WHITE.fade(0.82));
}
