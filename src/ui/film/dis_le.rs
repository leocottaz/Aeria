//! « Dis-le, c'est écrit » (fonction de la 2.4.0, annoncée avec la 2.4.2) : écrire un message, remplacer une sélection, puis changer de fenêtre.
//! Textes inventés ; les délais sont mis en scène.

use super::*;

/// Débuts des trois scènes et du carton de fin (s).
const A: f64 = 2.4;
const B: f64 = 11.0;
const C: f64 = 19.6;
const Z: f64 = 28.0;
pub const SECS: f64 = 30.5;

const SAID: [&str; 3] = [
    "Dis à Paul que j'aurai vingt minutes de retard, ton pro",
    "Plus court et sans fautes",
    "Dis à Paul que c'est d'accord pour jeudi",
];

pub fn draw(cv: &mut Canvas, s: &Scene, t: f64) {
    backdrop(cv, t);
    for (i, (t0, t1)) in [(A, B), (B, C), (C, Z)].into_iter().enumerate() {
        if t < t0 || t >= t1 {
            continue;
        }
        let l = t - t0;
        let op = at(t, t0, 0.35) * (1.0 - at(t, t1 - 0.35, 0.35));
        if op < 0.995 {
            cv.group(&ALL, op);
            scene(cv, i, l);
            cv.pop();
        } else {
            scene(cv, i, l);
        }
        voice(cv, s, i, l);
        pill(cv, s, i, l);
        if i == 2 && l > 5.2 {
            // Elle clique sur « Copier », puis s'efface avec la scène.
            let p = at(l, 5.9, 0.95);
            let gone = at(l, 7.9, 0.3);
            if gone < 1.0 {
                cv.group(&ALL, 1.0 - gone);
                pointer(cv, lerp(860.0, W / 2.0 + 186.0, p), lerp(420.0, 48.0, p), at(l, 6.95, 0.08) * (1.0 - at(l, 7.1, 0.15)));
                cv.pop();
            }
        }
    }
    let title = "Dis-le, c'est écrit";
    card(cv, at(t, 0.15, 0.5) * (1.0 - at(t, A - 0.4, 0.4)), "mic", title, &["Ta voix écrit dans l'appli où tu te trouves"]);
    let how = format!("Maintiens {}, parle, relâche", s.key);
    card(cv, at(t, Z + 0.1, 0.5), "mic", title, &[&how, "À activer dans Réglages › Voix"]);
}

fn mail(cv: &mut Canvas, t: f64, written: Option<(&str, f64)>) {
    let r = window(cv, "file", "Nouveau message");
    let (x, w) = (r.x + 38.0, r.w - 76.0);
    for (i, (k, v)) in [("À", "Paul Martin"), ("Objet", "Notre rendez-vous")].into_iter().enumerate() {
        let y = r.y + 70.0 + 46.0 * i as f32;
        cv.text(k, &text(19.0, 400), x, y, 90.0, INK2);
        cv.text(v, &text(19.0, 600), x + 82.0, y, 600.0, INK);
        cv.fill(&Rect::new(x, y + 36.0, w, 1.5), 0.0, Color::hex(0xededf4));
    }
    let blink = (t * 1.9).fract() < 0.55;
    let y = r.y + 176.0;
    match written {
        Some((s, since)) => body(cv, s, x, y, w, VIOLET.fade(0.24 * (1.0 - at(t, since + 0.6, 1.2))), blink),
        None => body(cv, "", x, y, w, VIOLET.fade(0.0), blink),
    };
}

fn scene(cv: &mut Canvas, i: usize, t: f64) {
    match i {
        0 => mail(cv, t, (t >= 5.4).then_some(("Bonjour Paul,\n\nJe vous prie de m'excuser, j'aurai environ vingt minutes de retard à notre rendez-vous.\n\nÀ tout à l'heure,", 5.4))),
        1 => {
            let r = window(cv, "note", "Compte rendu");
            let (x, w) = (r.x + 38.0, r.w - 76.0);
            cv.text("Réunion de lundi", &display(32.0, 650, 40.0), x, r.y + 82.0, w, INK);
            let y = r.y + 146.0;
            let end = if t < 5.4 {
                let sel = VIOLET.fade(0.28 * at(t, 0.25, 0.3));
                body(cv, "Du coup on a parlé du planning et en faite il faudrai qu'on décale la livraison car il y a encore pas mal de chose a finir avant de pouvoir envoyer.", x, y, w, sel, false)
            } else {
                body(cv, "La livraison doit être décalée : il reste plusieurs points à terminer.", x, y, w, VIOLET.fade(0.24 * (1.0 - at(t, 6.0, 1.2))), true)
            };
            body(cv, "Prochaine réunion : lundi à 10 h.", x, end + 20.0, w, VIOLET.fade(0.0), false);
        }
        _ => {
            let p = at(t, 4.6, 0.35);
            if p < 1.0 {
                mail(cv, t, None);
            }
            if p > 0.0 {
                let group = p < 0.995;
                if group {
                    cv.group(&ALL, p);
                }
                cv.save();
                cv.translate(0.0, 24.0 * (1.0 - p));
                browser(cv);
                cv.restore();
                if group {
                    cv.pop();
                }
            }
        }
    }
}

fn browser(cv: &mut Canvas) {
    let r = window(cv, "globe", "Navigateur");
    let x = r.x + 38.0;
    cv.fill(&Rect::new(x, r.y + 74.0, r.w - 76.0, 42.0), 21.0, Color::hex(0xeeeef5));
    cv.text("exemple.fr/recettes", &text(18.0, 400), x + 22.0, r.y + 82.0, 500.0, INK2);
    cv.text("Tarte aux pommes", &display(34.0, 650, 42.0), x, r.y + 134.0, 700.0, INK);
    let pic = Rect::new(x, r.y + 194.0, 310.0, 222.0);
    cv.fill(&pic, 14.0, linear(pic, 135.0, Color::hex(0xffd9a0), Color::hex(0xff9c7a)));
    cv.icon("image", &Rect::centered(pic.cx(), pic.cy(), 50.0, 50.0), Color::WHITE, 1.6, false);
    for (k, w) in [470.0, 430.0, 490.0, 350.0, 460.0, 390.0].into_iter().enumerate() {
        cv.fill(&Rect::new(x + 340.0, r.y + 204.0 + 35.0 * k as f32, w, 13.0), 6.5, Color::hex(0xe4e4ee));
    }
}

/// Touche maintenue et phrase dite, en bas de l'image.
fn voice(cv: &mut Canvas, s: &Scene, i: usize, t: f64) {
    let show = at(t, 0.35, 0.3) * (1.0 - at(t, 4.1, 0.35));
    if show <= 0.0 {
        return;
    }
    let held = at(t, 0.9, 0.12) * (1.0 - at(t, 3.6, 0.12));
    let words: Vec<&str> = SAID[i].split(' ').collect();
    let n = (((t - 1.25) / 2.1).clamp(0.0, 1.0) * words.len() as f64).ceil() as usize;
    let (st, ks) = (text(26.0, 500), text(21.0, 600));
    let full = cv.width(&format!("« {} »", SAID[i]), &st);
    let open = at(t, 1.1, 0.35);
    let kw = cv.width(s.key, &ks) + 48.0;
    let x = W / 2.0 - (kw + open * (20.0 + full + 56.0)) / 2.0;
    let y = 604.0;
    let group = show < 0.995;
    if group {
        cv.group(&Rect::new(0.0, 560.0, W, 160.0), show);
    }
    cv.fill(&Rect::new(x, y + 6.0, kw, 66.0), 15.0, Color::hex(0x9c9cb4));
    let k = Rect::new(x, y + 6.0 * held, kw, 63.0);
    cv.fill(&k, 15.0, Color::hex(0xf6f6fb).mix(1.0 - held, Color::hex(0xd9d3ff)));
    if held > 0.0 {
        cv.border(&k.inset(-3.0), 18.0, 3.0, VIOLET.fade(held));
    }
    cv.text_in(s.key, &ks, &k, INK);
    if open > 0.02 {
        let b = Rect::new(x + kw + 20.0, y + 3.0, open * (full + 56.0), 66.0);
        cv.fill(&b, 33.0, Color::rgba(14, 14, 24, 0.62));
        cv.clip(&b);
        if n > 0 {
            let said = format!("« {}{}", words[..n].join(" "), if n == words.len() { " »" } else { "" });
            cv.text(&said, &st, b.x + 28.0, b.cy() - st.line / 2.0, full + 40.0, Color::WHITE);
        }
        cv.pop();
    }
    if group {
        cv.pop();
    }
}

/// La pastille : écoute, transcription, rédaction, résultat.
fn pill(cv: &mut Canvas, s: &Scene, i: usize, t: f64) {
    let steps: &[f64] = if i == 2 { &[1.0, 3.6, 4.2, 5.4, 7.05] } else { &[1.0, 3.6, 4.2, 5.4] };
    let Some(n) = steps.iter().rposition(|&x| t >= x) else { return };
    let said = format!("« {} »", SAID[i]);
    let release = format!("Relâche {} pour envoyer", s.key);
    let show = |n: usize| -> Pill {
        let level = (0.62 + 0.38 * (t * 7.0).sin() * (t * 3.1).cos()) as f32;
        let (icon, title, detail, buttons): (_, _, &str, &'static [&'static str]) = match n {
            0 => ("mic", "J'écoute…", &release, &[]),
            1 => ("mic", "Je transcris…", "Un instant", &["Arrêter"]),
            2 => ("pen", "J'écris…", &said, &["Arrêter"]),
            3 if i == 2 => ("pen", "Tu as changé de fenêtre", "Texte prêt, rien n'a été collé", &["Copier"]),
            3 if i == 1 => ("check", "Sélection remplacée", "Ctrl+Z marche aussi", &["Annuler", "Refaire"]),
            3 => ("check", "Texte écrit", "Ctrl+Z marche aussi", &["Annuler", "Refaire"]),
            _ => ("check", "Copié", "Colle-le où tu veux", &[]),
        };
        let left = (n == 3).then(|| 1.0 - ((t - 5.4) / if i == 2 { 20.0 } else { 8.0 }) as f32);
        Pill { icon, title, detail, buttons, level: (n == 0).then_some(level), left }
    };
    let since = ((t - steps[n]) / 0.45).clamp(0.0, 1.0) as f32;
    let (now, fresh) = (show(n), Ease::Smooth.at(since));
    let w = now.width(cv);
    let from = if n > 0 { show(n - 1).width(cv) } else { w };
    let down = Ease::Smooth.at(((t - steps[0]) / 0.5).clamp(0.0, 1.0) as f32) * (1.0 - at(t, 8.1, 0.3));
    now.draw(cv, s, lerp(from, w, fresh), down, fresh, t);
}
