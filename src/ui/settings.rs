//! Écran Réglages. Seules les options qui agissent dans cette
//! version sont là ; les pages dont les écrans ne sont pas portés le disent.

use super::*;
use crate::model::ACCENTS;

/// Nom dans le fichier de réglages, titre, icône, portée ou non.
const PAGES: [(&str, &str, &str, bool); 9] = [
    ("aeria", "Aeria", "sparkles", true),
    ("appearance", "Apparence", "palette", true),
    ("behavior", "Comportement", "eye", true),
    ("notifications", "Notifications", "bell", true),
    ("music", "Musique", "music", true),
    ("voice", "Voix", "mic", true),
    ("modes", "Modes", "routine", true),
    ("devices", "Compte", "user", true),
    ("system", "Système", "cpu", true),
];

/// Réglage, libellé, minimum, maximum, pas.
const RANGES: [(&str, &str, f32, f32, f32); 5] = [
    ("width", "Largeur du dock", 560.0, 960.0, 10.0),
    ("panelH", "Hauteur du panneau", 380.0, 760.0, 10.0),
    ("flare", "Bords évasés", 0.0, 32.0, 2.0),
    ("revealDelay", "Temps de remplissage de la barre", 0.0, 2000.0, 50.0),
    ("hideDelay", "Délai avant de se replier", 200.0, 3000.0, 50.0),
];

const LABEL: Style = text(12.0, 400);
const ROW: Style = text(12.5, 400);
pub(super) const HINT: Style = text(11.0, 400);
/// Hauteur d'un champ à curseur, marge comprise.
const RANGE_H: f32 = 57.8;
/// Bas d'une carte : retrait et bord.
pub(super) const FOOT: f32 = 7.8;

/// Rang d'une page, d'après son nom : page rouverte au lancement ; celles qui n'existent pas ici laissent la place à Apparence.
pub(super) fn first_page(id: &str) -> usize {
    PAGES.iter().position(|p| p.0 == id && p.3).unwrap_or(1)
}

fn show(k: &str, v: f32) -> String {
    match k {
        "revealDelay" if v == 0.0 => "instantané".into(),
        "flare" if v == 0.0 => "aucun".into(),
        "revealDelay" | "hideDelay" => format!("{:.2} s", v / 1000.0).replace('.', ","),
        _ => format!("{v} px"),
    }
}

impl Ui {
    pub(super) fn settings(&mut self, cv: &mut Canvas, a: &Rect) {
        let y = self.view_head(cv, a, "Réglages", "Personnalise ton dock", false);
        let narrow = a.w < 580.0;
        let nav = if narrow { 40.0 } else { 136.0 };
        // Panneau bas : les lignes se resserrent pour que la dernière reste visible.
        let step = ((a.bottom() - y - 6.0 + 3.0) / PAGES.len() as f32).clamp(28.0, 37.0);
        for (i, (_, label, icon, _)) in PAGES.into_iter().enumerate() {
            let r = Rect::new(a.x, y + 6.0 + step * i as f32, nav, step - 3.0);
            let (act, on) = (Act::Page(i), self.page == i);
            let (h, p) = (self.hover(&act), self.press(&act));
            let sel = self.on(key("page", i), on, 200.0, Ease::Css);
            self.button(cv, act, &r);
            cv.save();
            cv.scale_at(p, p, r.cx(), r.cy());
            let t = &self.t;
            cv.fill(&r, 10.0, t.accent.fade(0.16).mix(sel, t.hover.fade(h)));
            let c = t.fg.mix(h.max(sel), t.fg2);
            let x = if narrow { r.cx() - 7.5 } else { r.x + 10.0 };
            cv.icon(icon, &Rect::new(x, r.cy() - 7.5, 15.0, 15.0), t.ink().mix(sel, c), 2.0, false);
            if !narrow {
                cv.text(label, &text(12.5, if on { 600 } else { 400 }), r.x + 34.0, r.cy() - 9.06, 100.0, c);
            }
            cv.restore();
        }

        let x = a.x + nav + 10.0;
        let area = Rect::new(x, a.y, a.right() - x, a.h);
        let (id, title, icon, ported) = PAGES[self.page];
        if !ported {
            self.scroll_max = 0.0;
            let body = format!("Les réglages « {title} » arriveront ici avec l'écran qu'ils concernent.");
            self.empty(cv, &area, y, icon, "Pas encore porté", &body);
            return;
        }
        self.scroller(cv, &area, y, |ui, cv, r| match id {
            "aeria" => ui.aeria_page(cv, r),
            "modes" => ui.modes_page(cv, r),
            "voice" => ui.voice_page(cv, r),
            "appearance" => ui.appearance(cv, r),
            "behavior" => ui.behavior(cv, r),
            "notifications" => ui.notifications(cv, r),
            "music" => ui.music_page(cv, r),
            "devices" => ui.devices_page(cv, r),
            _ => ui.system(cv, r),
        });
    }

    // -------------------------------------------------------------- pages (hauteur dessinée)

    fn appearance(&mut self, cv: &mut Canvas, r: &Rect) -> f32 {
        let c = self.section(cv, Rect::new(r.x, r.y, r.w, 212.8 + FOOT), "Couleurs");
        let mut y = r.y + 42.4;
        cv.text("Thème", &LABEL, c.x, y, c.w, self.t.fg2);
        let themes = vec![("Sombre", Act::Dark(true)), ("Clair", Act::Dark(false))];
        self.seg(cv, &Rect::new(c.x, y + 24.4, c.w, 35.6), !self.t.dark as usize, themes);
        y += 71.0;
        // La pochette décide des couleurs : l'accent choisi ne se voit plus.
        let tinted = self.m.settings.music_tint && self.music.track.is_some();
        let op = self.tr(key("accents", 0), if tinted { 0.4 } else { 1.0 }, 200.0, Ease::Css);
        let g = self.fx(cv, &Rect::new(c.x, y, c.w, 60.0), op, 1.0, 0.0, 0.0);
        let keep = self.hits.len();
        cv.text("Couleur d'accent", &LABEL, c.x, y, c.w, self.t.fg2);
        for i in 0..ACCENTS.len() {
            self.swatch(cv, i, c.x + 33.0 * i as f32, y + 24.4, 1.0 - (1.0 - op) / 1.2);
        }
        if tinted {
            self.hits.truncate(keep);
        }
        self.fx_end(cv, g);
        let on = self.m.settings.music_tint;
        self.switch(cv, "musicTint", "Adapter les couleurs du dock à la musique", "", on, &c, r.y + 172.8);

        let top = r.y + 230.6;
        let c = self.section(cv, Rect::new(r.x, top, r.w, 42.4 + 3.0 * RANGE_H + 40.0 + FOOT), "Forme et animations");
        y = top + 42.4;
        for k in ["width", "panelH", "flare"] {
            self.range(cv, k, c.x, y, c.w);
            y += RANGE_H;
        }
        self.switch(cv, "reduceMotion", "Réduire les animations", "", self.m.settings.reduce, &c, y);
        y + 40.0 + FOOT - r.y
    }

    fn behavior(&mut self, cv: &mut Canvas, r: &Rect) -> f32 {
        const MODES: [(&str, &str); 2] = [
            ("Masqué", "Garde la souris en haut : une barre se remplit, puis le dock descend."),
            ("Languette", "Un petit bout dépasse ; le dock sort dès que la souris arrive."),
        ];
        let w = (r.w - 31.6 - 10.0) / 2.0;
        let st = text(11.5, 400).line(15.525);
        let texts = MODES.map(|m| cv.layout(m.1, &st, w - 21.6, true));
        let text_h = |i: usize| texts[i].as_ref().map_or(0.0, |l: &Rc<Layout>| l.h);
        let h = 95.5 + text_h(0).max(text_h(1));
        let fill = self.m.settings.mode == 0;
        let rows = 43.4 + h + if fill { 11.0 + RANGE_H } else { 4.0 };

        let c = self.section(cv, Rect::new(r.x, r.y, r.w, rows + 80.0 + FOOT), "Ouverture");
        for (i, (title, _)) in MODES.into_iter().enumerate() {
            let b = Rect::new(c.x + (w + 10.0) * i as f32, r.y + 43.4, w, h);
            self.mode_card(cv, i, &b, title, texts[i].as_deref());
        }
        if fill {
            self.range(cv, "revealDelay", c.x, r.y + 43.4 + h + 11.0, c.w);
        }
        let mut y = r.y + rows;
        let hint = "rappels et musique restent discrets";
        let on = self.m.settings.fullscreen_reveal;
        self.switch(cv, "fullscreenReveal", "Ouvrir avec la souris en plein écran", hint, on, &c, y);
        y += 40.0;
        self.line(cv, &c, y, "Ouvrir / fermer le dock", "");
        let mut x = c.right();
        for k in ["Espace", "Alt", "Ctrl"] {
            let w = cv.width(k, &HINT) + 13.6;
            let b = Rect::new(x - w, y + 11.0, w, 19.6);
            cv.fill(&b, 6.0, self.t.glass_b);
            cv.border(&b, 6.0, 1.0, self.t.stroke);
            cv.text_in(k, &HINT, &b, self.t.fg3);
            x -= w + 3.4;
        }

        let top = y + 40.0 + FOOT + 10.0;
        let c = self.section(cv, Rect::new(r.x, top, r.w, 42.4 + RANGE_H + FOOT), "Repli");
        self.range(cv, "hideDelay", c.x, top + 42.4, c.w);
        top + 42.4 + RANGE_H + FOOT - r.y
    }

    fn music_page(&mut self, cv: &mut Canvas, r: &Rect) -> f32 {
        let c = self.section(cv, Rect::new(r.x, r.y, r.w, 193.4 + FOOT), "Lecteur");
        let y = r.y + 42.4;
        cv.text("Source suivie", &LABEL, c.x, y, c.w, self.t.fg2);
        let all = [Source::Deezer, Source::Spotify, Source::All];
        let on = all.iter().position(|s| *s == self.m.settings.music_source).unwrap_or(0);
        let items = ["Deezer", "Spotify", "Toutes les sources"].into_iter().zip(all.map(Act::Source)).collect();
        self.seg(cv, &Rect::new(c.x, y + 24.4, c.w, 35.6), on, items);
        let (reveal, mini) = (self.m.settings.music_reveal, self.m.settings.mini_lyrics);
        self.switch(cv, "musicReveal", "Montrer le morceau à chaque changement", "", reveal, &c, y + 71.0);
        self.switch(cv, "miniLyrics", "Afficher les paroles quand le dock est rangé", "", mini, &c, y + 111.0);
        193.4 + FOOT
    }

    fn notifications(&mut self, cv: &mut Canvas, r: &Rect) -> f32 {
        let phone = self.m.sync_on();
        let own = 35.4 + 80.0 + FOOT;
        let c = self.section(cv, Rect::new(r.x, r.y, r.w, own), "Aeria");
        self.switch(cv, "sound", "Son des notifications", "", self.m.settings.sound, &c, r.y + 35.4);
        let hint = "rappel ou minuteur terminé ; désactivé : quelques secondes, puis une cloche";
        let stay = self.m.settings.alert_stay;
        self.switch(cv, "alertStay", "Garder l'alerte jusqu'à ta réponse", hint, stay, &c, r.y + 75.4);
        let mut top = r.y + own + 10.0;
        if phone {
            let s = &self.m.settings;
            let (low, notes, codes, full) = (s.phone_low, s.phone_notes, s.phone_codes, s.phone_notes_text);
            let h = 35.4 + 160.0 + FOOT;
            let c = self.section(cv, Rect::new(r.x, top, r.w, h), "Téléphone");
            let y = top + 35.4;
            self.switch(cv, "phoneLow", "Batterie faible", "un mot à 20 %, une alerte à 10 %, quand tu es sur le PC", low, &c, y);
            let hint = "à activer d'abord sur le téléphone : Aeria › Réglages › Notifications sur le PC";
            self.switch(cv, "phoneNotes", "Notifications du téléphone", hint, notes, &c, y + 40.0);
            let hint = "SMS et WhatsApp : « Copier » dans la pastille ; effacé du presse-papiers après 2 min";
            self.switch(cv, "phoneCodes", "Codes reçus", hint, codes, &c, y + 80.0);
            let hint = "désactivé : ni message, ni expéditeur, ni code à l'écran, utile pour le partager";
            self.switch(cv, "phoneNotesText", "Afficher leur contenu", hint, full, &c, y + 120.0);
            top += h + 10.0;
        }

        // État de l'accès aux notifications : une ligne de plus quand Windows a répondu.
        let status = self.notifs.filter(|s| self.m.settings.app_notifs || *s != Status::Allowed).map(mini::status_text);
        let note = if status.is_some() { 20.0 } else { 0.0 };
        let others = 35.4 + 80.0 + note + FOOT;
        let c = self.section(cv, Rect::new(r.x, top, r.w, others), "Autres applis");
        let y = top + 35.4;
        let (on, full) = (self.m.settings.app_notifs, self.m.settings.app_notifs_text);
        let hint = "Discord, mails… s'affichent dans la pastille du dock rangé (Windows : demande l'accès aux notifications)";
        self.switch(cv, "appNotifs", "Notifications des autres applis", hint, on, &c, y);
        let hint = "désactivé : seulement le nom de l'appli, utile pour partager l'écran";
        self.switch(cv, "appNotifsText", "Afficher leur contenu", hint, full, &c, y + 40.0);
        if let Some(s) = status {
            cv.text(s, &HINT, c.x, y + 80.0, c.w, self.t.fg3);
        }
        if !crate::offer::ON {
            return top + others - r.y;
        }
        // Copie : le détail par genre n'apparaît qu'une fois activé.
        let top = top + others + 10.0;
        let s = &self.m.settings;
        let (on, date, link, prose) = (s.clip_offer, s.clip_date, s.clip_link, s.clip_text);
        let (tel, road, sum) = (s.clip_phone, s.clip_address, s.clip_calc);
        let copy = 35.4 + if on { 280.0 } else { 40.0 } + FOOT;
        let c = self.section(cv, Rect::new(r.x, top, r.w, copy), "Quand tu copies");
        let y = top + 35.4;
        let hint = "la pastille reste 5 s ; tout est reconnu sur ce PC, rien ne part sans ton clic";
        self.switch(cv, "clipOffer", "Proposer une action", hint, on, &c, y);
        if on {
            self.switch(cv, "clipDate", "Rendez-vous", "« Réunion mardi à 14h » : créer le rappel", date, &c, y + 40.0);
            let sync = self.m.sync_on();
            let hint = |ok: &'static str, off: &'static str| if sync { ok } else { off };
            let h = hint("envoyer au téléphone", "envoyer au téléphone : active d'abord la synchro (Compte)");
            self.switch(cv, "clipLink", "Liens", h, link, &c, y + 80.0);
            let h = hint("« 06… », « +33… » : appeler ou écrire depuis le téléphone", "appeler depuis le téléphone : active d'abord la synchro (Compte)");
            self.switch(cv, "clipPhone", "Numéros de téléphone", h, tel, &c, y + 120.0);
            self.switch(cv, "clipAddress", "Adresses", "itinéraire dans Google Maps, qui reçoit alors l'adresse", road, &c, y + 160.0);
            self.switch(cv, "clipCalc", "Calculs", "« 1249 x 0,85 » : le résultat, à copier d'un clic", sum, &c, y + 200.0);
            self.switch(cv, "clipText", "Textes", "traduire une autre langue, résumer un long texte, avec Aeria", prose, &c, y + 240.0);
        }
        top + copy - r.y
    }

    fn system(&mut self, cv: &mut Canvas, r: &Rect) -> f32 {
        let general = 35.4 + 80.0 + FOOT;
        let c = self.section(cv, Rect::new(r.x, r.y, r.w, general), "Général");
        let y = r.y + 35.4;
        self.switch(cv, "autostart", "Lancer au démarrage de l'ordinateur", "", self.autostart, &c, y);
        self.line(cv, &c, y + 40.0, "Quitter Aeria", "");
        let st = text(13.0, 400);
        let w = cv.width("Quitter", &st) + 44.6;
        let b = Rect::new(c.right() - w, y + 45.4, w, 30.0);
        let (h, p) = (self.hover(&Act::Quit), self.press(&Act::Quit));
        self.button(cv, Act::Quit, &b);
        cv.save();
        cv.scale_at(p, p, b.cx(), b.cy());
        let t = &self.t;
        cv.fill(&b, 10.0, t.hover.mix(h, t.glass_b));
        cv.border(&b, 10.0, 1.0, Color::rgba(255, 90, 110, 0.5).mix(h, t.stroke));
        let red = Color::hex(0xff7b8a).mix(h, t.fg2);
        cv.icon("power", &Rect::new(b.x + 11.8, b.cy() - 7.5, 15.0, 15.0), red, 2.0, false);
        cv.text("Quitter", &st, b.x + 32.8, b.cy() - st.line / 2.0, 80.0, red);
        cv.restore();

        let top = r.y + general + 10.0;
        top + self.update_card(cv, r, top) - r.y
    }

    // -------------------------------------------------------------- éléments

    /// `.card` et son titre. Renvoie la zone de contenu, entre les retraits de côté.
    pub(super) fn section(&mut self, cv: &mut Canvas, r: Rect, title: &str) -> Rect {
        self.glass(cv, &r, 16.0, key("card", title), None, None);
        cv.text(title, &display(13.5, 650, 19.6), r.x + 15.8, r.y + 13.8, r.w - 31.6, self.t.fg);
        Rect::new(r.x + 15.8, r.y, r.w - 31.6, r.h)
    }

    /// `.toggle-row` : trait au-dessus (sauf sous le titre de la carte), libellé, précision en petit.
    fn line(&mut self, cv: &mut Canvas, c: &Rect, y: f32, label: &str, hint: &str) {
        if y > c.y + 36.0 {
            cv.rule(c.x, y, c.w, self.t.stroke);
        }
        let mid = y + 20.4;
        let w = cv.width(label, &ROW);
        let room = c.w - 50.0;
        // La précision suit le libellé ; trop longue, elle continue dessous.
        let mut first = hint.len();
        while first > 0 && w + 3.4 + cv.width(hint[..first].trim_end(), &HINT) > room {
            first = hint[..first].trim_end().rfind(' ').map_or(0, |i| i + 1);
        }
        let (a, b) = hint.split_at(first);
        let top = if b.is_empty() { mid - ROW.line / 2.0 } else { mid - 17.0 };
        cv.text(label, &ROW, c.x, top, c.w, self.t.fg);
        cv.text(a.trim_end(), &HINT, c.x + w + 3.4, top + 1.6, room, self.t.fg3);
        cv.text(b, &HINT, c.x, top + ROW.line, room, self.t.fg3);
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn switch(&mut self, cv: &mut Canvas, k: &'static str, label: &str, hint: &str, on: bool, c: &Rect, y: f32) {
        let act = Act::Switch(k);
        self.button(cv, act.clone(), &Rect::new(c.x, y, c.w, 40.0));
        self.line(cv, c, y, label, hint);
        self.toggle(cv, &act, &Rect::new(c.right() - 40.0, y + 8.4, 40.0, 24.0), on);
    }

    /// Libellé, valeur et curseur d'un réglage numérique.
    fn range(&mut self, cv: &mut Canvas, k: &'static str, x: f32, y: f32, w: f32) {
        let Some(&(_, label, lo, hi, _)) = RANGES.iter().find(|r| r.0 == k) else { return };
        let held = self.slide.filter(|s| s.0 == k).map(|s| s.2);
        let s = &self.m.settings;
        let v = held.unwrap_or(match k {
            "width" => s.width,
            "panelH" => s.panel_h,
            "flare" => s.flare,
            "revealDelay" => s.reveal_delay as f32,
            _ => s.hide_delay as f32,
        });
        cv.text(label, &LABEL, x, y, w, self.t.fg2);
        let (out, st) = (show(k, v), text(12.0, 600).tabular());
        let ow = cv.width(&out, &st);
        cv.text(&out, &st, x + w - ow, y, ow + 2.0, self.t.fg);

        let r = Rect::new(x, y + 24.4, w, 18.0);
        let act = Act::Slider(k);
        self.button(cv, act.clone(), &r);
        let on = held.is_some() || self.is_hover(&act);
        let halo = self.on(key("halo", k), on, 250.0, Ease::Css);
        let size = self.tr(key("thumb", k), if held.is_some() { 1.25 } else { 1.0 }, 350.0, Ease::Spring);
        let p = ((v - lo) / (hi - lo)).clamp(0.0, 1.0);
        let t = &self.t;
        let track = Rect::new(x, y + 30.9, w, 5.0);
        cv.fill(&track, 3.0, t.press);
        if p > 0.0 {
            let full = Rect { w: w * p, ..track };
            cv.clip(&full); // la piste reste droite au bout de la partie remplie
            cv.fill(&track, 3.0, linear(full, 90.0, t.accent, t.accent2));
            cv.pop();
        }
        let knob = Rect::centered(x + 9.0 + (w - 18.0) * p, r.cy(), 18.0 * size, 18.0 * size);
        let ring = 5.0 * halo;
        cv.fill(&knob.inset(-ring), knob.w / 2.0 + ring, t.accent.fade(0.25 * halo));
        cv.shadow(&knob, knob.w / 2.0, &[shadow(2.0, 8.0, 0.0, Color::rgba(0, 0, 0, 0.35))]);
        cv.fill(&knob, knob.w / 2.0, Color::WHITE);
    }

    /// Pastille d'une couleur d'accent.
    fn swatch(&mut self, cv: &mut Canvas, i: usize, x: f32, y: f32, vivid: f32) {
        let (name, a, b) = ACCENTS[i];
        let (a, b, act) = (Color::hex(a).saturate(vivid), Color::hex(b).saturate(vivid), Act::Accent(i));
        let r = Rect::new(x, y, 24.0, 24.0);
        let over = if self.is_hover(&act) { 1.15 } else { 1.0 };
        let k = self.tr(key("swatch", i), over, 350.0, Ease::Spring) * self.press(&act);
        let on = self.on(key("swatch-on", i), self.m.settings.accent_name == name, 250.0, Ease::Css);
        self.button(cv, act, &r);
        cv.save();
        cv.scale_at(k, k, r.cx(), r.cy());
        if on > 0.003 {
            cv.shadow(&r, 12.0, &[shadow(4.0, 14.0, -2.0, a.fade(on))]);
            cv.ring(r.cx(), r.cy(), 15.0, 2.0, 1.0, a.fade(on));
            cv.ring(r.cx(), r.cy(), 13.0, 2.0, 1.0, self.t.glass_a.fade(on));
        }
        cv.shadow(&r, 12.0, &[shadow(4.0, 10.0, -4.0, a.fade(1.0 - on))]);
        cv.fill(&r, 12.0, linear(r, 135.0, a, b));
        cv.shadow(&r, 12.0, &[inset(1.0, 0.0, Color::WHITE.fade(0.4 * (1.0 - on)))]);
        cv.restore();
    }

    /// Façon d'ouvrir le dock : vignette animée, nom, explication.
    fn mode_card(&mut self, cv: &mut Canvas, i: usize, r: &Rect, title: &str, body: Option<&Layout>) {
        let act = Act::Mode(i as i32);
        let (h, p) = (self.hover(&act), self.press(&act));
        let on = self.on(key("mode", i), self.m.settings.mode == i as i32, 250.0, Ease::Css);
        self.button(cv, act, r);
        let phase = if self.m.settings.reduce { 0.8 } else { self.cycle(2400.0) };
        let t = &self.t;
        let a = t.accent;
        cv.save();
        cv.scale_at(p, p, r.cx(), r.cy());
        if on > 0.003 {
            cv.shadow(r, 14.0, &[shadow(10.0, 24.0, -14.0, a.fade(on))]);
            cv.border(&r.inset(-3.0), 17.0, 3.2, a.fade(0.18 * on));
        }
        cv.fill(r, 14.0, a.fade(0.14).mix(on, t.hover.mix(h, t.glass_b)));
        cv.border(r, 14.0, 1.0, a.fade(0.75).mix(on, t.stroke_hi.mix(h, t.stroke)));

        // La plus courte des deux est centrée dans la hauteur commune.
        let text_h = body.map_or(0.0, |l| l.h);
        let y = r.y + (r.h - 95.5 - text_h) / 2.0;
        let m = Rect::new(r.x + 10.8, y + 10.8, r.w - 21.6, 44.0);
        cv.fill(&m, 9.0, t.field);
        cv.fill(&m, 9.0, linear(m, 160.0, Color::rgba(120, 110, 200, 0.25), Color::rgba(60, 160, 200, 0.15)));
        cv.clip(&m);
        if i == 0 {
            let w = lerp(0.0, 0.5, Ease::Smooth.at((phase / 0.55).min(1.0)));
            let (up, down) = ((phase - 0.55) / 0.15, (phase - 0.9) / 0.1);
            let out = Ease::Smooth.at(down.clamp(0.0, 1.0));
            let bar = 4.0 + 10.0 * (Ease::Smooth.at(up.clamp(0.0, 1.0)) - out);
            let b = Rect::new(m.x + m.w * 0.25, m.y - 8.0, m.w * w, bar + 8.0);
            cv.shadow(&b, 5.0, &[shadow(0.0, 8.0, 0.0, a.fade(1.0 - out))]);
            cv.fill(&b, 5.0, linear(b, 90.0, a.fade(1.0 - out), t.accent2.fade(1.0 - out)));
        } else {
            let k = Ease::Spring.at(((phase - 0.4) / 0.15).clamp(0.0, 1.0));
            let k = k - Ease::Spring.at(((phase - 0.85) / 0.15).clamp(0.0, 1.0));
            let b = Rect::new(0.0, 0.0, lerp(36.0, m.w * 0.6, k), (4.0 + 10.0 * k).max(1.0) + 8.0);
            let white = Color::WHITE.fade(lerp(0.55, 0.3, k.clamp(0.0, 1.0)));
            cv.fill(&Rect::new(m.cx() - b.w / 2.0, m.y - 8.0, b.w, b.h), 5.0, white);
        }
        cv.pop();
        let x = r.x + 10.8;
        cv.text(title, &text(13.0, 700), x, y + 63.8, m.w, t.fg);
        if let Some(l) = body {
            cv.draw(l, x, y + 84.7, t.fg2);
        }
        cv.restore();
    }

    // -------------------------------------------------------------- actions

    pub(super) fn change_setting(&mut self, a: Act) {
        match a {
            Act::Page(i) => {
                self.open_mode(None); // revenir sur Modes montre la liste
                (self.page, self.scroll) = (i, 0.0);
                self.m.set("settingsPage", PAGES[i].0);
            }
            Act::Dark(on) => self.m.set("theme", if on { "dark" } else { "light" }),
            Act::Accent(i) => self.m.set("accent", ACCENTS[i].0),
            Act::Mode(m) => self.m.set("mode", m),
            Act::Source(s) => {
                self.m.set("musicSource", s.id());
                self.cmds.push(Cmd::Media(Do::Follow(s)));
            }
            Act::Switch("autostart") => {
                crate::platform::set_autostart(!self.autostart);
                self.autostart = crate::platform::autostart();
            }
            Act::Switch(k) => {
                let s = &self.m.settings;
                let on = match k {
                    "reduceMotion" => s.reduce,
                    "fullscreenReveal" => s.fullscreen_reveal,
                    "musicReveal" => s.music_reveal,
                    "musicTint" => s.music_tint,
                    "miniLyrics" => s.mini_lyrics,
                    "alertStay" => s.alert_stay,
                    "phoneLow" => s.phone_low,
                    "phoneNotes" => s.phone_notes,
                    "phoneCodes" => s.phone_codes,
                    "phoneNotesText" => s.phone_notes_text,
                    "appNotifs" => s.app_notifs,
                    "appNotifsText" => s.app_notifs_text,
                    "clipOffer" => s.clip_offer,
                    "clipDate" => s.clip_date,
                    "clipLink" => s.clip_link,
                    "clipText" => s.clip_text,
                    "clipPhone" => s.clip_phone,
                    "clipAddress" => s.clip_address,
                    "clipCalc" => s.clip_calc,
                    "friendKnock" => s.friend_knock,
                    "freeFallback" => s.free_fallback,
                    "webSearch" => s.web_search,
                    "screenAccess" => s.screen_access,
                    "voiceWake" => s.voice_wake,
                    "voiceWrite" => s.voice_write,
                    "updateCheck" => s.update_check,
                    "updateDev" => s.update_dev,
                    "phoneChat" => s.phone_chat,
                    "phoneOrders" => s.phone_orders,
                    _ => s.sound,
                };
                self.m.set(k, !on);
                if k == "appNotifs" {
                    self.notifs = None;
                    self.cmds.push(Cmd::Notifs(!on));
                }
                if k == "updateDev" {
                    self.update_dev_changed();
                }
            }
            _ => return,
        }
        self.t = Theme::new(&self.m.settings);
        self.retint(false);
    }

    /// Curseur tenu : la valeur affichée suit la souris, calée sur le pas.
    pub(super) fn slide_to(&mut self, x: f32) {
        let Some((k, rail, v)) = &mut self.slide else { return };
        if *k == "seek" {
            *v = ((x - rail.x) / rail.w).clamp(0.0, 1.0);
            return;
        }
        if *k == "stepvol" {
            *v = (((x - rail.x - 9.0) / (rail.w - 18.0)).clamp(0.0, 1.0) * 20.0).round() * 5.0;
            return;
        }
        let Some(&(_, _, lo, hi, step)) = RANGES.iter().find(|r| r.0 == *k) else { return };
        let p = ((x - rail.x - 9.0) / (rail.w - 18.0)).clamp(0.0, 1.0);
        *v = lo + ((hi - lo) * p / step).round() * step;
    }

    /// Relâché : la valeur s'applique d'un coup, la fenêtre n'a pas à suivre chaque pas.
    pub(super) fn slide_end(&mut self) {
        let Some((k, _, v)) = self.slide.take() else { return };
        if k == "stepvol" {
            return self.step_volume(v);
        }
        if k == "seek" {
            let dur = self.music.track.as_ref().map_or(0, |t| t.dur);
            return self.music_do(Do::Seek((v as f64 * dur as f64) as i64));
        }
        self.m.set(k, v as i64);
        if matches!(k, "width" | "panelH") {
            self.cmds.push(Cmd::Resize);
        }
    }
}
