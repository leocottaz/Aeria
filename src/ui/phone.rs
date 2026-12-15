//! Annonce de l'appli Android : carte en quatre étapes (synchro, rappels, assistant, installation), montrée une
//! fois, la première fois qu'Aeria démarre dans une version qui la connaît (après la carte des nouveautés s'il y en
//! a une). Dernière étape : QR code qui télécharge l'APK de la release (`updater::android_apk_url`). On la rouvre
//! depuis Réglages › Appareils.

use super::*;
use crate::updater;

const STEPS: usize = 4;
/// Clé du stockage : annonce déjà montrée.
const SEEN: &str = "phoneIntroSeen";
/// Délai après le lancement avant de dérouler le dock pour la montrer (ms).
const DELAY: f64 = 6000.0;

#[derive(Default)]
pub struct PhoneIntro {
    /// étape affichée ; `None` : carte fermée
    pub step: Option<usize>,
    /// à montrer dès que possible (pas encore vue)
    due: bool,
    /// sens du dernier changement d'étape (1 : suivante)
    dir: f32,
    /// QR code du lien de téléchargement
    qr: Option<(usize, Vec<bool>)>,
}

/// (titre, texte) de chaque étape.
const TEXTS: [(&str, &str); STEPS] = [
    (
        "Aeria arrive sur ton téléphone",
        "Nouveau : l'appli Android d'Aeria. Tes tâches, rappels, notes et modes te suivent partout, \
         dans les deux sens, et passent chiffrés : le serveur ne peut pas les lire.",
    ),
    (
        "Tes rappels, même loin du PC",
        "Un rappel créé sur le PC sonne aussi sur le téléphone, à l'heure exacte, même en veille. \
         « Fait » ou « Dans 10 min » directement depuis la notification.",
    ),
    (
        "Ton assistant, partout",
        "Un appui long sur le bouton d'alimentation ouvre Aeria par-dessus n'importe quelle appli. \
         Le Claude Code de ton PC répond, ou un modèle installé sur le téléphone, même sans internet.",
    ),
    (
        "Installe-la en 1 minute",
        "1. Scanne ce code avec l'appareil photo du téléphone.\n\
         2. Ouvre le fichier téléchargé et autorise l'installation.\n\
         3. Dans l'appli, connecte-toi avec ton compte Aeria (Réglages › Appareils sur le PC).",
    ),
];

impl Ui {
    /// Au lancement : l'annonce n'a jamais été montrée ?
    pub(super) fn phone_start(&mut self) {
        self.phone.due = self.m.load_key(SEEN).is_none();
    }

    /// Chaque seconde : la montrer une fois la carte des nouveautés passée (ou abandonnée).
    pub(super) fn phone_tick(&mut self, now: f64) {
        if !self.phone.due || now < DELAY || self.update.wants_notes() || !self.update.whats_new_empty() {
            return;
        }
        self.phone.due = false;
        self.m.save_key(SEEN, &true.into());
        self.phone_open(0);
    }

    fn phone_open(&mut self, step: usize) {
        self.phone.step = Some(step);
        self.phone.dir = 1.0;
        self.marks.insert(key("ph-at", 0), self.now);
        if self.state != State::Panel {
            self.cmds.push(Cmd::Open);
        }
    }

    pub(super) fn phone_click(&mut self, a: Act) {
        match a {
            Act::PhoneOpen => self.phone_open(0),
            Act::PhoneStep(i) => {
                let i = i.min(STEPS - 1);
                let old = self.phone.step.unwrap_or(0);
                if i != old {
                    self.phone.dir = if i > old { 1.0 } else { -1.0 };
                    self.phone.step = Some(i);
                    self.marks.insert(key("ph-at", 0), self.now);
                }
            }
            Act::PhoneClose => self.phone.step = None,
            Act::PhonePair => {
                self.phone.step = None;
                self.page = super::settings::first_page("devices");
                self.open_tab(Tab::Settings);
            }
            _ => {}
        }
    }

    /// Captures : l'annonce à l'étape donnée.
    #[cfg(feature = "shot")]
    pub fn phone_demo(&mut self, step: usize) {
        self.phone.step = Some(step);
        self.phone.dir = 1.0;
    }

    pub(super) fn phone_overlay(&mut self, cv: &mut Canvas) {
        let step = self.phone.step;
        let show = self.state == State::Panel && step.is_some();
        let op = self.on(key("ph-op", 0), show, 300.0, Ease::Css);
        let tf = self.on(key("ph-tf", 0), show, 500.0, Ease::Spring);
        let Some(step) = step else { return };
        if op <= 0.003 {
            return;
        }
        let full = self.full_w();
        let w = 620f32.min(full - 48.0);
        let h = 300f32.min(self.m.settings.panel_h - 40.0);
        let r = Rect::new((full - w) / 2.0, INSET + BAR_H + 20.0, w, h);
        let g = self.fx(cv, &r, op, lerp(0.94, 1.0, tf), 0.0, lerp(16.0, 0.0, tf));
        self.accent_card(cv, &r, false);
        self.hit(cv, Act::Shield, &r, Cursor::Arrow);

        // Passage d'une étape à l'autre : le contenu glisse un peu dans le sens du changement.
        let p = self.anim(self.mark(key("ph-at", 0)), 0.0, 420.0);
        let e = Ease::Spring.at(p);
        let (fade, dx) = (p.min(1.0), lerp(22.0 * self.phone.dir, 0.0, e));

        let pad = 22.0;
        let art = Rect::new(r.x + pad, r.y + pad, 150.0, h - 2.0 * pad);
        let g2 = self.fx(cv, &art, fade, 1.0, dx * 0.5, 0.0);
        if step == STEPS - 1 {
            self.phone_qr(cv, &art);
        } else {
            self.phone_mock(cv, &art, step);
        }
        self.fx_end(cv, g2);

        let x = art.right() + 26.0;
        let tw = r.right() - pad - x;
        // Points d'étape, cliquables.
        let mut dxp = x;
        for i in 0..STEPS {
            let on = self.on(key("ph-dot", i), i == step, 300.0, Ease::Smooth);
            let dw = lerp(7.0, 22.0, on);
            let d = Rect::new(dxp, r.y + pad + 2.0, dw, 7.0);
            cv.fill(&d, 3.5, Color::WHITE.fade(lerp(0.35, 1.0, on)));
            self.button(cv, Act::PhoneStep(i), &d.inset(-5.0));
            dxp += dw + 6.0;
        }
        let (title, body) = TEXTS[step];
        let g3 = self.fx(cv, &Rect::new(x, r.y, tw, h), fade, 1.0, dx, 0.0);
        let ts = text(18.0, 700).line(24.0);
        cv.text(title, &ts, x, r.y + pad + 22.0, tw, Color::WHITE);
        if let Some(l) = cv.layout(body, &text(13.0, 400).line(19.5), tw, true) {
            cv.draw(&l, x, r.y + pad + 22.0 + 24.0 + 10.0, Color::WHITE.fade(0.88));
        }
        self.fx_end(cv, g3);

        // Boutons : « Plus tard » à gauche ; précédent et suivant (ou « Jumeler ») à droite.
        let by = r.bottom() - pad - 30.0 + 4.0;
        let last = step == STEPS - 1;
        let later = if last { "Fermer" } else { "Plus tard" };
        let lw = cv.width(later, &text(13.0, 400)) + 22.0;
        self.ghost_text(cv, Act::PhoneClose, later, &Rect::new(x, by, lw, 30.0), true);
        let (next, act) = if last { ("Connecter mon téléphone", Act::PhonePair) } else { ("Suivant", Act::PhoneStep(step + 1)) };
        let nw = cv.width(next, &text(13.0, 600)) + 28.0;
        let mut bx = r.right() - pad - nw;
        self.white_button(cv, act, next, &Rect::new(bx, by, nw, 30.0), true);
        if step > 0 {
            let pw = cv.width("Précédent", &text(13.0, 400)) + 22.0;
            bx -= 8.0 + pw;
            self.ghost_text(cv, Act::PhoneStep(step - 1), "Précédent", &Rect::new(bx, by, pw, 30.0), true);
        }
        self.fx_end(cv, g);
    }

    /// Dernière étape : QR code du téléchargement.
    fn phone_qr(&mut self, cv: &mut Canvas, art: &Rect) {
        if self.phone.qr.is_none() {
            self.phone.qr = super::devices::qr_cells(&updater::android_apk_url());
        }
        let side = art.w;
        let q = Rect::new(art.x, art.y + ((art.h - side - 24.0) / 2.0).max(0.0), side, side);
        cv.shadow(&q, 16.0, &[shadow(10.0, 24.0, -10.0, Color::rgba(0, 0, 0, 0.45))]);
        if let Some((n, cells)) = &self.phone.qr {
            super::devices::draw_qr(cv, &q, *n, cells);
        }
        let s = text(11.0, 500);
        let label = "Android 11 ou plus";
        let lw = cv.width(label, &s);
        cv.text(label, &s, q.cx() - lw / 2.0, q.bottom() + 9.0, lw + 2.0, Color::WHITE.fade(0.8));
    }

    /// Téléphone dessiné : une scène par étape.
    fn phone_mock(&mut self, cv: &mut Canvas, art: &Rect, step: usize) {
        let ph = art.h.min(262.0);
        let pw = (ph * 0.52).min(art.w);
        let body = Rect::new(art.x + (art.w - pw) / 2.0, art.y + (art.h - ph) / 2.0, pw, ph);
        cv.shadow(&body, 24.0, &[shadow(14.0, 30.0, -10.0, Color::rgba(0, 0, 0, 0.55))]);
        cv.fill(&body, 24.0, Color::hex(0x0b0b10));
        cv.border(&body, 24.0, 1.0, Color::WHITE.fade(0.22));
        let s = body.inset(5.0);
        let (a, a2) = (self.t.accent, self.t.accent2);
        cv.fill(&s, 19.0, linear(s, 180.0, a.mix(0.22, Color::hex(0x1c1c26)), Color::hex(0x101016)));
        cv.fill(&Rect::new(s.cx() - 17.0, s.y + 6.0, 34.0, 9.0), 4.5, Color::hex(0x000000));
        cv.save();
        cv.clip(&s);
        let x = s.x + 11.0;
        let w = s.w - 22.0;
        let white = Color::WHITE;
        match step {
            0 => {
                cv.text("Tâches", &text(14.0, 700), x, s.y + 24.0, w, white);
                cv.text("Synchronisé", &text(8.0, 500), x + 10.0, s.y + 44.0, w, white.fade(0.6));
                cv.fill(&Rect::new(x, s.y + 47.5, 5.0, 5.0), 2.5, Color::hex(0x34c77b));
                let rows = [("Acheter du pain", true), ("Appeler le garage", false), ("Réviser l'exposé", false), ("Arroser les plantes", false)];
                for (i, (label, done)) in rows.into_iter().enumerate() {
                    let y = s.y + 64.0 + i as f32 * 27.0;
                    let row = Rect::new(x - 3.0, y, w + 6.0, 23.0);
                    cv.fill(&row, 8.0, white.fade(0.07));
                    let c = Rect::new(row.x + 7.0, row.cy() - 5.5, 11.0, 11.0);
                    if done {
                        cv.fill(&c, 5.5, linear(c, 135.0, a, a2));
                    } else {
                        cv.border(&c, 5.5, 1.2, white.fade(0.5));
                    }
                    cv.text(label, &text(8.5, 500), c.right() + 6.0, row.cy() - 6.0, row.right() - c.right() - 10.0, white.fade(if done { 0.45 } else { 0.92 }));
                }
                // Barre d'onglets
                let ty = s.bottom() - 22.0;
                for i in 0..5 {
                    let cx = s.x + s.w * (i as f32 + 0.5) / 5.0;
                    cv.fill(&Rect::centered(cx, ty, 9.0, 9.0), 3.0, if i == 0 { a } else { white.fade(0.3) });
                }
            }
            1 => {
                let big = text(30.0, 300);
                let tw = cv.width("18:00", &big);
                cv.text("18:00", &big, s.cx() - tw / 2.0, s.y + 30.0, tw + 2.0, white);
                let n = Rect::new(s.x + 6.0, s.y + 96.0, s.w - 12.0, 74.0);
                cv.fill(&n, 12.0, white.fade(0.14));
                cv.border(&n, 12.0, 1.0, white.fade(0.18));
                let o = Rect::new(n.x + 8.0, n.y + 8.0, 12.0, 12.0);
                cv.fill(&o, 6.0, linear(o, 135.0, a, a2));
                cv.text("Aeria · Rappel", &text(7.5, 500), o.right() + 5.0, o.y + 1.0, n.w - 30.0, white.fade(0.65));
                cv.text("Appeler Camille", &text(10.0, 650), n.x + 8.0, n.y + 26.0, n.w - 16.0, white);
                let bs = text(7.5, 600);
                let mut bx = n.x + 8.0;
                for label in ["Fait", "Dans 10 min"] {
                    let bw = cv.width(label, &bs) + 14.0;
                    let b = Rect::new(bx, n.bottom() - 24.0, bw, 16.0);
                    cv.fill(&b, 8.0, white.fade(0.16));
                    cv.text_in(label, &bs, &b, white);
                    bx += bw + 5.0;
                }
            }
            _ => {
                // Une appli quelconque derrière, assombrie.
                for i in 0..7 {
                    let y = s.y + 26.0 + i as f32 * 15.0;
                    let lw = w * [0.9, 0.6, 0.8, 0.7, 0.95, 0.5, 0.75][i];
                    cv.fill(&Rect::new(x, y, lw, 7.0), 3.5, white.fade(0.1));
                }
                let p = Rect::new(s.x + 4.0, s.bottom() - 132.0, s.w - 8.0, 128.0);
                cv.shadow(&p, 16.0, &[shadow(-4.0, 18.0, -6.0, Color::rgba(0, 0, 0, 0.5))]);
                cv.fill(&p, 16.0, Color::hex(0x1d1d28).fade(0.96));
                cv.border(&p, 16.0, 1.0, white.fade(0.16));
                let orb = Rect::centered(p.cx(), p.y + 16.0, 18.0, 18.0);
                cv.shadow(&orb, 9.0, &[shadow(0.0, 12.0, 0.0, a)]);
                cv.fill(&orb, 9.0, linear(orb, 135.0, a, a2));
                let bubble = |ui: &mut Ui, cv: &mut Canvas, t: &str, y: f32, mine: bool| -> f32 {
                    let st = text(7.5, 500).line(10.5);
                    let Some(l) = cv.layout(t, &st, p.w - 40.0, true) else { return 0.0 };
                    let (bw, bh) = (l.w + 14.0, l.h + 10.0);
                    let bx = if mine { p.right() - 8.0 - bw } else { p.x + 8.0 };
                    let b = Rect::new(bx, y, bw, bh);
                    if mine {
                        cv.fill(&b, 9.0, linear(b, 135.0, ui.t.accent, ui.t.accent2));
                    } else {
                        cv.fill(&b, 9.0, Color::WHITE.fade(0.12));
                    }
                    cv.draw(&l, b.x + 7.0, b.y + 5.0, Color::WHITE);
                    bh
                };
                let y = p.y + 32.0;
                let h1 = bubble(self, cv, "Rappelle-moi d'appeler Camille à 18\u{a0}h", y, true);
                bubble(self, cv, "C'est noté ✓ Rappel à 18\u{a0}h.", y + h1 + 6.0, false);
            }
        }
        cv.pop();
        cv.restore();
    }
}
