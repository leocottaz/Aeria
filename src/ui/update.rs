//! Mises à jour côté interface : carte « Mises à jour » de la page Système,
//! bannière « Version X disponible » en bas du panneau, carte des nouveautés après une mise à jour.
//! Le travail (GitHub, téléchargement vérifié, installateur) est dans `crate::updater`.

use super::film::{self, Player};
use super::*;
use crate::updater::{self, Release, Step};
use serde_json::Value;

const SMALL: Style = text(11.5, 400);
/// Taille du texte des nouveautés.
const NOTES_SIZE: f32 = 14.0;
const BTN: Style = text(13.0, 400);
const BTN_STRONG: Style = text(13.0, 600);
const TO_FILM: &str = "Voir l'animation";

#[derive(Default)]
pub struct UpdateView {
    latest: Option<Release>,
    /// « Plus tard » : la bannière se tait jusqu'au prochain lancement
    dismissed: bool,
    busy: Option<Step>,
    error: String,
    /// ligne sous « Chercher une nouvelle version »
    status: String,
    /// recherche lancée par le bouton (sinon : silencieuse)
    manual: bool,
    /// il faut les nouveautés depuis cette version (vide : seulement la version actuelle)
    notes_since: Option<String>,
    /// carte des nouveautés : (version, texte Markdown)
    whats_new: Vec<(String, String)>,
    /// défilement de la carte des nouveautés, et son maximum
    wn_scroll: f32,
    wn_max: f32,
    /// film des nouveautés, à la place de leur texte
    pub(super) film: Option<Player>,
}

impl UpdateView {
    pub fn wants_notes(&self) -> bool {
        self.notes_since.is_some()
    }
    pub(super) fn whats_new_empty(&self) -> bool {
        self.whats_new.is_empty() && self.film.is_none()
    }
    /// Le texte des nouveautés est à l'écran (et non leur film).
    fn reading(&self) -> bool {
        !self.whats_new.is_empty() && self.film.as_ref().is_none_or(|f| f.text)
    }
    /// Place du film, tant qu'il joue.
    pub(super) fn film_area(&self) -> Option<Rect> {
        self.film.as_ref()?.live.map(|(_, r)| r.inset(-1.0))
    }
}

/// Clés du stockage partagées avec la version C++ (`store.set` de la page).
const LAST_CHECK: &str = "updateLastCheck";
const NOTIFIED: &str = "updateNotified";
const LAST_SEEN: &str = "lastSeenVersion";

fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

impl Ui {
    fn kv(&self, key: &str) -> Option<Value> {
        self.m.load_key(key)
    }

    /// Au démarrage : faut-il demander la liste des releases (vérification due, ou nouveautés à montrer) ?
    pub fn update_start(&mut self) -> bool {
        self.phone_start();
        if updater::is_dev() {
            return false;
        }
        let v = updater::version();
        let seen = self.kv(LAST_SEEN).and_then(|s| s.as_str().map(String::from)).unwrap_or_default();
        if seen != v {
            // Pas de version enregistrée : installation neuve (rien à montrer), ou mise à jour depuis une version
            // qui ne l'enregistrait pas encore (`welcomed` présent).
            let upgraded = if seen.is_empty() { self.kv("welcomed").is_some_and(|w| w.as_bool().unwrap_or(false)) } else { updater::is_newer(v, &seen) };
            if upgraded && !self.show_news(&seen, v, &updater::embedded()) {
                self.update.notes_since = Some(seen); // rien dans l'exécutable (préversion) : demander à GitHub
            } else if !upgraded {
                self.m.save_key(LAST_SEEN, &v.into());
            }
        }
        self.update.notes_since.is_some() || self.update_due()
    }

    /// Montre ce qui a changé de `seen` à `v` : film ou texte. Faux s'il n'y a rien dans `list`.
    fn show_news(&mut self, seen: &str, v: &str, list: &[Release]) -> bool {
        let groups = updater::whats_new(list, seen, v);
        if groups.is_empty() {
            return false;
        }
        self.m.save_key(LAST_SEEN, &v.into());
        // Animations réduites : le texte d'abord, le film seulement sur demande.
        let text = self.m.settings.reduce;
        self.update.film = film::pick(seen, v).map(|f| Player::new(f, text));
        self.update.whats_new = groups;
        self.update.wn_scroll = 0.0;
        self.cmds.push(Cmd::Open); // le dock est rangé au démarrage : on le déroule pour montrer la carte
        true
    }

    /// Temps (ms) que le dock doit rester ouvert sans la souris pour que le film se termine.
    pub fn film_left(&self) -> f64 {
        self.update.film.as_ref().filter(|f| !f.text && !f.done()).map_or(0.0, |f| f.left() + 3000.0)
    }

    /// La vérification automatique est-elle due ?
    pub fn update_due(&self) -> bool {
        let last = self.kv(LAST_CHECK).and_then(|v| v.as_i64()).unwrap_or(0);
        self.m.settings.update_check && !updater::is_dev() && now_ms() - last > updater::CHECK_EVERY
    }

    /// Réponse de GitHub (`None` : injoignable).
    pub fn got_releases(&mut self, now: f64, list: Option<Vec<Release>>) {
        self.now = now;
        self.next = now;
        let manual = std::mem::take(&mut self.update.manual);
        let Some(list) = list else {
            // Nouveautés introuvables : on réessaiera au prochain lancement (`lastSeenVersion` inchangé), sans
            // bloquer l'annonce du téléphone qui attend après elles.
            self.update.notes_since = None;
            if manual {
                self.update.status = "Impossible de joindre GitHub. Vérifie ta connexion.".into();
            }
            return;
        };
        self.m.save_key(LAST_CHECK, &now_ms().into());
        let v = updater::version();
        // Nouveautés depuis la version précédente (une seule fois par version).
        if let Some(seen) = self.update.notes_since.take() {
            if !self.show_news(&seen, v, &list) {
                self.m.save_key(LAST_SEEN, &v.into());
            }
        }
        let Some(r) = list.into_iter().next() else {
            if manual {
                self.update.status = "Aucune version publiée pour le moment.".into();
            }
            return;
        };
        if updater::is_newer(&r.tag, v) {
            if manual {
                self.update.dismissed = false;
                self.update.status = format!("La version {} est disponible.", r.version);
            }
            // Une seule notification par version, même si le panneau reste fermé.
            let notified = self.kv(NOTIFIED).and_then(|s| s.as_str().map(String::from)).unwrap_or_default();
            if notified != r.tag && r.tag != self.m.settings.update_skipped {
                self.m.save_key(NOTIFIED, &r.tag.clone().into());
                let text = format!("Mise à jour disponible · Aeria {} est prête (tu as la {v}).", r.version);
                self.notice(text, "sparkles", Tab::Settings, None);
                self.cmds.push(Cmd::Chime);
            }
        } else if manual {
            self.update.status = "Tu as la dernière version.".into();
        }
        self.update.latest = Some(r);
    }

    /// Avancement de l'installation.
    pub fn update_step(&mut self, now: f64, s: Step) {
        self.now = now;
        self.next = now;
        if let Step::Error(e) = &s {
            self.update.error = if e.is_empty() { "La mise à jour a échoué.".into() } else { e.clone() };
            self.update.status = self.update.error.clone();
            self.update.busy = None;
            return;
        }
        self.update.busy = Some(s);
    }

    fn update_pending(&self) -> bool {
        let u = &self.update;
        u.latest.as_ref().is_some_and(|l| !u.dismissed && l.tag != self.m.settings.update_skipped && updater::is_newer(&l.tag, updater::version()))
    }

    /// Coche « versions de développement » changée : la version proposée peut changer, on redemande la liste.
    pub(super) fn update_dev_changed(&mut self) {
        if self.update.busy.is_some() {
            return;
        }
        self.update.latest = None;
        self.update.error.clear();
        self.update.dismissed = false;
        if !updater::is_dev() {
            self.update.status = "Recherche en cours…".into();
            self.update.manual = true;
            self.cmds.push(Cmd::UpdateCheck);
        }
    }

    pub(super) fn update_click(&mut self, a: Act) {
        let url = self.update.latest.as_ref().map_or(updater::RELEASES.to_string(), |l| l.url.clone());
        match a {
            Act::UpdCheck => {
                if updater::is_dev() {
                    self.update.status = "Version de développement : pas de vérification.".into();
                    return;
                }
                self.update.status = "Recherche en cours…".into();
                self.update.manual = true;
                self.cmds.push(Cmd::UpdateCheck);
            }
            Act::UpdReleases => self.cmds.push(Cmd::Url(url)),
            Act::UpdInstall => {
                let Some(l) = &self.update.latest else { return };
                if !updater::can_self_update() {
                    return self.cmds.push(Cmd::Url(url));
                }
                let tag = l.tag.clone();
                self.update.error.clear();
                self.update.busy = Some(Step::Downloading(0));
                self.cmds.push(Cmd::Update(tag));
            }
            Act::UpdLater => self.update.dismissed = true,
            Act::UpdSkip => {
                if let Some(l) = &self.update.latest {
                    let tag = l.tag.clone();
                    self.m.set("updateSkipped", tag);
                }
                self.say("Version ignorée");
            }
            Act::WhatsNewClose => {
                self.update.whats_new.clear();
                self.update.film = None;
                self.update.wn_scroll = 0.0;
            }
            Act::FilmOpen => self.film_open(),
            Act::FilmReplay => {
                if let Some(f) = &mut self.update.film {
                    f.replay();
                }
            }
            Act::FilmText => {
                if let Some(f) = &mut self.update.film {
                    f.text = !f.text;
                }
            }
            _ => {}
        }
    }

    /// Captures : une version plus récente, en cours d'installation ou non, et ses nouveautés.
    #[cfg(feature = "shot")]
    pub fn update_demo(&mut self, step: Option<Step>, notes: bool) {
        let items = "La voix et le dock, plus **légers** :\n\n- La voix fonctionne **sans connexion**.\n- Le dock consomme beaucoup moins de mémoire, surtout quand le panneau reste ouvert longtemps.\n\n| Mesure | Avant | Après |\n|:--|--:|--:|\n| Mémoire | 182 Mo | `27 Mo` |\n| Démarrage | 1,4 s | 0,2 s |\n\nDétails sur [GitHub](https://github.com/leocottaz/Aeria/releases).".to_string();
        self.update.latest = Some(Release { tag: "v0.5.0".into(), version: "0.5.0".into(), url: updater::RELEASES.into(), notes: items.clone() });
        self.update.busy = step;
        self.update.status = "La version 0.5.0 est disponible.".into();
        self.update.film = None;
        self.update.whats_new = if notes { vec![("0.5.0".into(), items), ("0.4.2".into(), "- Correctifs du minuteur.".into())] } else { vec![] };
    }

    /// Captures : le film à l'instant donné, puis son texte.
    #[cfg(feature = "shot")]
    pub fn film_demo(&mut self, secs: f64) {
        self.update_demo(None, true);
        self.update.latest = None;
        self.update.film = film::latest().map(|f| Player::new(f, false));
        self.film_seek(secs);
    }

    #[cfg(feature = "shot")]
    pub fn film_seek(&mut self, secs: f64) {
        if let Some(f) = &mut self.update.film {
            f.seek(secs);
        }
    }

    /// Joue le dernier film (bouton « Revoir », ou `AERIA_FILM=1` dans un dock d'essai).
    pub fn film_open(&mut self) {
        let Some(f) = film::latest() else { return };
        self.update.film = Some(Player::new(f, false));
        self.update.whats_new = film::notes(f).into_iter().collect();
        self.update.wn_scroll = 0.0;
        self.next = self.now;
    }

    // -------------------------------------------------------------- carte des Réglages

    /// Carte « Mises à jour » de la page Système, à partir de `top`. Renvoie sa hauteur.
    pub(super) fn update_card(&mut self, cv: &mut Canvas, r: &Rect, top: f32) -> f32 {
        let last = film::latest();
        let h = 35.4 + 160.0 + if last.is_some() { 40.0 } else { 0.0 } + 8.0 + 16.0 + super::settings::FOOT;
        let c = self.section(cv, Rect::new(r.x, top, r.w, h), "Mises à jour");
        let row = text(12.5, 400);
        let mut y = top + 35.4;
        cv.text("Version installée", &row, c.x, y + 20.4 - row.line / 2.0, c.w, self.t.fg);
        let v = if updater::is_dev() { "développement" } else { updater::version() };
        let st = text(12.5, 700);
        let w = cv.width(v, &st);
        cv.text(v, &st, c.right() - w, y + 20.4 - st.line / 2.0, w + 2.0, self.t.fg);
        y += 40.0;
        let on = self.m.settings.update_check;
        self.switch(cv, "updateCheck", "Vérifier automatiquement les mises à jour", "", on, &c, y);
        y += 40.0;
        let dev = self.m.settings.update_dev;
        self.switch(cv, "updateDev", "Accepter les versions de développement", "préversions de test, parfois instables", dev, &c, y);
        y += 40.0;
        cv.rule(c.x, y, c.w, self.t.stroke);
        cv.text("Chercher une nouvelle version", &row, c.x, y + 20.4 - row.line / 2.0, c.w, self.t.fg);
        let mut x = c.right();
        for (label, act) in [("Rechercher", Act::UpdCheck), ("Voir les versions", Act::UpdReleases)] {
            let w = cv.width(label, &BTN) + 22.0;
            x -= w;
            self.ghost_text(cv, act, label, &Rect::new(x, y + 5.4, w, 30.0), false);
            x -= 8.0;
        }
        y += 40.0;
        if let Some(f) = last {
            cv.rule(c.x, y, c.w, self.t.stroke);
            let w = cv.width("Revoir", &BTN) + 22.0;
            let label = format!("Dernière animation : {}", f.title);
            cv.text(&label, &row, c.x, y + 20.4 - row.line / 2.0, c.w - w - 12.0, self.t.fg);
            self.ghost_text(cv, Act::FilmOpen, "Revoir", &Rect::new(c.right() - w, y + 5.4, w, 30.0), false);
            y += 40.0;
        }
        y += 8.0;
        let status = self.update.status.clone();
        cv.text(&status, &super::settings::HINT, c.x, y, c.w, self.t.fg3);
        h
    }

    /// `.ghost` à libellé seul ; `light` : sur la bannière (blanc translucide).
    pub(super) fn ghost_text(&mut self, cv: &mut Canvas, act: Act, label: &str, r: &Rect, light: bool) {
        let (h, p) = (self.hover(&act), self.press(&act));
        self.button(cv, act, r);
        cv.save();
        cv.scale_at(p, p, r.cx(), r.cy());
        let t = &self.t;
        if light {
            cv.fill(r, 10.0, Color::WHITE.fade(lerp(0.1, 0.2, h)));
            cv.border(r, 10.0, 1.0, Color::WHITE.fade(0.28));
            cv.text_in(label, &BTN, r, Color::WHITE);
        } else {
            cv.fill(r, 10.0, t.hover.mix(h, t.glass_b));
            cv.border(r, 10.0, 1.0, t.stroke_hi.mix(h, t.stroke));
            cv.text_in(label, &BTN, r, t.fg.mix(h, t.fg2));
        }
        cv.restore();
    }

    /// `.primary` blanc de la bannière et de la carte des nouveautés.
    pub(super) fn white_button(&mut self, cv: &mut Canvas, act: Act, label: &str, r: &Rect, enabled: bool) {
        let (h, p) = (self.hover(&act), self.press(&act));
        if enabled {
            self.button(cv, act, r);
        }
        cv.save();
        cv.scale_at(p, p, r.cx(), r.cy());
        let a = if enabled { 1.0 } else { 0.6 };
        cv.fill(r, 10.0, bright(Color::WHITE, lerp(1.0, 0.94, h)).fade(a));
        cv.text_in(label, &BTN_STRONG, r, Color::hex(0x1a1a24).fade(a));
        cv.restore();
    }

    // -------------------------------------------------------------- bannière et nouveautés

    /// Fond commun : dégradé d'accent sur le sombre (`.update-banner`, `.whatsnew`).
    pub(super) fn accent_card(&mut self, cv: &mut Canvas, r: &Rect, error: bool) {
        self.tinted_card(cv, r, error, (0.55, 0.40));
    }

    /// Comme `accent_card`, avec la part d'accent (haut, bas) dans le fond sombre.
    fn tinted_card(&mut self, cv: &mut Canvas, r: &Rect, error: bool, (top, bottom): (f32, f32)) {
        let (a, base) = (self.t.accent, Color::hex(0x1a1a24));
        cv.shadow(r, 20.0, &[shadow(14.0, 34.0, -10.0, self.t.shadow), shadow(0.0, 26.0, -8.0, a)]);
        let fill = if error { linear(*r, 180.0, Color::hex(0x6b2a35), Color::hex(0x4d1f28)) } else { linear(*r, 180.0, a.mix(top, base), a.mix(bottom, base)) };
        cv.fill(r, 20.0, fill);
        cv.border(r, 20.0, 1.0, self.t.stroke_hi);
    }

    /// Molette sur la carte des nouveautés : elle défile (renvoie `true`).
    pub(super) fn update_wheel(&mut self, dy: f32) -> bool {
        if self.state != State::Panel || !self.update.reading() {
            return false;
        }
        self.update.wn_scroll = (self.update.wn_scroll - dy * 60.0).clamp(0.0, self.update.wn_max);
        true
    }

    pub(super) fn update_overlays(&mut self, cv: &mut Canvas) {
        let panel = self.state == State::Panel;
        let pending = self.update_pending();
        let busy = self.update.busy.clone();
        let show = panel && (pending || busy.is_some());
        let op = self.on(key("upd-op", 0), show, 300.0, Ease::Css);
        let tf = self.on(key("upd-tf", 0), show, 500.0, Ease::Spring);
        if op > 0.003 {
            let full = self.full_w();
            let w = 540f32.min(full - 48.0);
            let h = if busy.is_some() { 45.6 + 10.0 } else { 45.6 };
            let y = INSET + BAR_H + self.m.settings.panel_h - 62.0;
            let r = Rect::new((full - w) / 2.0, y, w, h);
            let g = self.fx(cv, &r, op, lerp(0.94, 1.0, tf), 0.0, lerp(16.0, 0.0, tf));
            let error = !self.update.error.is_empty();
            self.accent_card(cv, &r, error);
            self.hit(cv, Act::Shield, &r, Cursor::Arrow);
            let latest = self.update.latest.clone();
            let title = latest.as_ref().map_or("Mise à jour".to_string(), |l| {
                let kind = if updater::is_prerelease(&l.tag) { "Préversion" } else { "Version" };
                format!("{kind} {} disponible", l.version)
            });
            let sub = if error {
                self.update.error.clone()
            } else {
                match &busy {
                    Some(Step::Downloading(p)) if *p > 0 => format!("Téléchargement… {p} %"),
                    Some(Step::Downloading(_)) => "Téléchargement…".into(),
                    Some(Step::Verifying) => "Vérification du fichier…".into(),
                    Some(Step::Installing) => "Installation…".into(),
                    Some(Step::Restarting) => "Redémarrage de l’application…".into(),
                    _ => format!("Tu as la {}.", updater::version()),
                }
            };
            let install = if !updater::can_self_update() { "Télécharger" } else if error { "Réessayer" } else { "Mettre à jour" };
            // Boutons à droite
            let mut x = r.right() - 1.0 - 8.0;
            let iw = cv.width(install, &BTN_STRONG) + 28.0;
            x -= iw;
            let by = r.y + 1.0 + 7.0;
            self.white_button(cv, Act::UpdInstall, install, &Rect::new(x, by, iw, 30.0), busy.is_none());
            if busy.is_none() {
                for (label, act) in [("Plus tard", Act::UpdLater), ("Ignorer", Act::UpdSkip)] {
                    let w = cv.width(label, &BTN) + 22.0;
                    x -= 6.0 + w;
                    self.ghost_text(cv, act, label, &Rect::new(x, by, w, 30.0), true);
                }
            }
            // Texte : titre, puis précision coupée
            let tx = r.x + 1.0 + 15.0;
            let ts = text(13.0, 650);
            let tw = cv.width(&title, &ts);
            let mid = by + 15.0;
            cv.text(&title, &ts, tx, mid - ts.line / 2.0, tw + 2.0, Color::WHITE);
            let room = x - 12.0 - (tx + tw + 8.0);
            if room > 10.0 {
                cv.text(&sub, &SMALL, tx + tw + 8.0, mid - SMALL.line / 2.0 + 0.8, room, Color::WHITE.fade(0.78));
            }
            if let Some(s) = &busy {
                let pct = match s {
                    Step::Downloading(p) => *p as f32,
                    _ => 100.0,
                };
                let bar = Rect::new(tx, r.bottom() - 1.0 - 7.0 - 4.0, r.w - 2.0 - 15.0 - 8.0, 4.0);
                cv.fill(&bar, 2.0, Color::WHITE.fade(0.22));
                let fw = self.tr(key("upd-fill", 0), bar.w * pct / 100.0, 300.0, Ease::Smooth);
                if fw > 0.5 {
                    cv.fill(&Rect { w: fw, ..bar }, 2.0, Color::WHITE);
                }
            }
            self.fx_end(cv, g);
        }

        // Nouveautés : film ou texte
        if let Some(f) = &mut self.update.film {
            f.live = None;
        }
        let reading = self.update.reading();
        let show = panel && !self.update.whats_new_empty();
        let op = self.on(key("wn-op", 0), show, 300.0, Ease::Css);
        let tf = self.on(key("wn-tf", 0), show, 500.0, Ease::Spring);
        if op <= 0.003 || self.update.whats_new_empty() {
            return;
        }
        self.music.live = None; // le mini-lecteur, redessiné seul, passerait par-dessus la carte
        if !reading {
            return self.film_view(cv, op, tf);
        }
        let groups = self.update.whats_new.clone();
        let full = self.full_w();
        let w = 520f32.min(full - 48.0);
        let inner = w - 2.0 - 36.0;
        let many = groups.len() > 1;
        let title = if many { "Nouveautés depuis ta version précédente".to_string() } else { format!("Nouveautés de la version {}", groups[0].0) };
        // Un seul texte Markdown : chaque version sous son titre s'il y en a plusieurs.
        let src = if many { groups.iter().map(|(v, n)| format!("### Version {v}\n\n{n}")).collect::<Vec<_>>().join("\n\n") } else { groups[0].1.clone() };
        let list_h = self.md_height(cv, &src, inner, NOTES_SIZE);
        let max_h = self.m.settings.panel_h - 48.0;
        let h = (1.0 + 16.0 + 20.0 + 10.0 + list_h + 10.0 + 30.0 + 12.0 + 1.0).min(max_h);
        let r = Rect::new((full - w) / 2.0, INSET + BAR_H + 24.0, w, h);
        let g = self.fx(cv, &r, op, lerp(0.94, 1.0, tf), 0.0, lerp(16.0, 0.0, tf));
        // Texte long : fond plus sombre et moins saturé que la bannière, pour bien le lire sur n'importe quel accent.
        self.tinted_card(cv, &r, false, (0.32, 0.22));
        self.hit(cv, Act::Shield, &r, Cursor::Arrow);
        let x = r.x + 1.0 + 18.0;
        cv.text(&title, &text(15.0, 650).line(20.0), x, r.y + 1.0 + 16.0, inner, Color::WHITE);
        let top = r.y + 1.0 + 16.0 + 20.0 + 10.0;
        let view = Rect::new(r.x, top, r.w, (r.bottom() - 1.0 - 12.0 - 30.0 - 10.0 - top).max(0.0));
        self.update.wn_max = (list_h - view.h).max(0.0);
        self.update.wn_scroll = self.update.wn_scroll.min(self.update.wn_max);
        let off = self.tr(key("wn-scroll", 0), self.update.wn_scroll, 140.0, Ease::Smooth);
        cv.clip(&view);
        self.hit_clip = Some(cv.to_view(&view));
        // Le texte est blanc sur l'accent : puces, traits et tableaux aussi, le temps de le dessiner.
        let t = &mut self.t;
        let saved = (t.accent, t.fg, t.fg2, t.stroke, t.dark);
        (t.accent, t.fg, t.fg2, t.stroke, t.dark) = (Color::WHITE, Color::WHITE, Color::WHITE.fade(0.85), Color::WHITE.fade(0.24), true);
        self.md(cv, x, top - off, inner, &src, NOTES_SIZE, Color::WHITE, false);
        let t = &mut self.t;
        (t.accent, t.fg, t.fg2, t.stroke, t.dark) = saved;
        self.hit_clip = None;
        cv.pop();
        if self.update.wn_max > 0.5 {
            let len = (view.h * view.h / list_h).max(24.0);
            let y = view.y + (view.h - len) * (off / self.update.wn_max).clamp(0.0, 1.0);
            cv.fill(&Rect::new(r.right() - 8.0, y + 2.0, 3.0, len - 4.0), 1.5, Color::WHITE.fade(0.35));
        }
        let bw = cv.width("Compris", &BTN_STRONG) + 28.0;
        let b = Rect::new(r.right() - 1.0 - 18.0 - bw, r.bottom() - 1.0 - 12.0 - 30.0, bw, 30.0);
        self.white_button(cv, Act::WhatsNewClose, "Compris", &b, true);
        if self.update.film.is_some() {
            let w = cv.width(TO_FILM, &BTN) + 22.0;
            self.ghost_text(cv, Act::FilmText, TO_FILM, &Rect::new(x, b.y, w, 30.0), true);
        }
        self.fx_end(cv, g);
    }

    /// Fond de la carte du film, repeint sous l'image quand elle est redessinée seule.
    pub(super) fn film_card(&mut self, cv: &mut Canvas, r: &Rect) {
        self.tinted_card(cv, r, false, (0.32, 0.22));
    }

    /// Carte du film : l'image, puis les boutons.
    fn film_view(&mut self, cv: &mut Canvas, op: f32, tf: f32) {
        let full = self.full_w();
        let panel_h = self.m.settings.panel_h;
        let gap = if panel_h < 420.0 { 10.0 } else { 20.0 };
        let (pad, foot) = (13.0, 10.0 + 30.0 + 13.0);
        let head = 20.0 + 10.0; // titre
        // La plus grande image 16:9 qui tient dans le panneau.
        let w = (self.m.settings.width - 24.0 - 2.0 * pad).min((panel_h - 2.0 * gap - pad - head - foot) * 16.0 / 9.0).min(900.0).floor();
        let h = (w * 9.0 / 16.0).round();
        let r = Rect::new((full - w) / 2.0 - pad, INSET + BAR_H + (panel_h - h - pad - head - foot) / 2.0, w + 2.0 * pad, h + pad + head + foot);
        let view = Rect::new(r.x + pad, r.y + pad + head, w, h);
        let g = self.fx(cv, &r, op, lerp(0.94, 1.0, tf), 0.0, lerp(16.0, 0.0, tf));
        self.film_card(cv, &r);
        self.hit(cv, Act::Shield, &r, Cursor::Arrow);
        if let Some(f) = &self.update.film {
            let title = format!("Nouveauté de la version {}", f.version());
            cv.icon("sparkles", &Rect::new(view.x + 1.0, r.y + pad + 1.5, 17.0, 17.0), Color::WHITE, 2.0, false);
            cv.text(&title, &text(15.0, 650).line(20.0), view.x + 26.0, r.y + pad, w - 26.0, Color::WHITE);
        }
        self.film_frame(cv, &view);
        let y = view.bottom() + 10.0;
        let detail = !self.update.whats_new.is_empty();
        let mut x = view.x;
        for (label, act) in [("Lire le détail", Act::FilmText), ("Revoir", Act::FilmReplay)] {
            if act == Act::FilmText && !detail {
                continue;
            }
            let w = cv.width(label, &BTN) + 22.0;
            self.ghost_text(cv, act, label, &Rect::new(x, y, w, 30.0), true);
            x += w + 8.0;
        }
        let bw = cv.width("Compris", &BTN_STRONG) + 28.0;
        self.white_button(cv, Act::WhatsNewClose, "Compris", &Rect::new(view.right() - bw, y, bw, 30.0), true);
        self.fx_end(cv, g);
        // Entre deux dessins complets, seule l'image avance ; pas tant que la carte arrive ou qu'autre chose la couvre.
        let covered = self.toast.is_some() || self.popup.is_some() || self.dropping || self.update_pending() || self.update.busy.is_some();
        let settled = op >= 0.995 && (tf - 1.0).abs() < 0.001;
        let Some(f) = &mut self.update.film else { return };
        if f.done() {
            return;
        }
        if settled && !covered {
            f.live = Some((r, view));
            self.orb_next = self.orb_next.min(self.now + 33.0);
        } else {
            self.soon(33.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Au premier lancement d'une nouvelle version, le film et les notes sont là tout de suite, sans GitHub.
    #[test]
    fn nouveautes_sans_attendre() {
        let dir = std::env::temp_dir().join(format!("aeria-lancement-{}", std::process::id()));
        let mut ui = Ui::new(crate::model::Model::load(crate::store::Store::at(dir.clone())));
        let list = updater::embedded();
        assert!(ui.show_news("2.4.2", "2.6.0", &list));
        assert!(ui.update.film.is_some() && !ui.update.reading() && ui.film_left() > 30_000.0);
        assert_eq!(ui.update.whats_new.iter().map(|g| g.0.as_str()).collect::<Vec<_>>(), ["2.6.0", "2.5.0"]);
        assert!(ui.cmds.contains(&Cmd::Open) && ui.kv(LAST_SEEN) == Some("2.6.0".into()));
        ui.click(Act::WhatsNewClose);
        assert!(!ui.show_news("2.6.0", "2.6.0", &list) && ui.film_left() == 0.0);
        // Préversion : pas de film.
        assert!(!ui.show_news("2.5.0", "2.6.0-dev1", &list) && ui.update.film.is_none());
        // Animations réduites : le texte d'abord.
        ui.m.set("reduceMotion", true);
        assert!(ui.show_news("2.5.0", "2.6.0", &list) && ui.update.reading() && ui.film_left() == 0.0);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn carte_film_puis_texte() {
        let dir = std::env::temp_dir().join(format!("aeria-nouveautes-{}", std::process::id()));
        let mut ui = Ui::new(crate::model::Model::load(crate::store::Store::at(dir.clone())));
        ui.set_state(State::Panel, 0.0);
        ui.update.whats_new = vec![("2.4.0".into(), "- x".into())];
        assert!(ui.update.reading());
        ui.click(Act::FilmOpen);
        assert!(!ui.update.reading() && !ui.update_wheel(-1.0)); // la molette ne sert qu'au texte
        ui.click(Act::FilmText);
        assert!(ui.update.reading() && ui.update_wheel(-1.0));
        ui.click(Act::FilmReplay);
        assert!(!ui.update.reading());
        ui.click(Act::WhatsNewClose);
        assert!(ui.update.whats_new_empty() && !ui.update.reading());
        // Revu depuis les réglages : son texte vient avec, et l'annonce du téléphone attend.
        ui.click(Act::FilmOpen);
        assert!(ui.update.whats_new[0].0 == film::latest().unwrap().version && !ui.update.whats_new_empty() && !ui.update.reading());

        // Seul le film est redessiné entre deux images ; plus rien ne tourne une fois fini.
        ui.m.set("reduceMotion", true); // cartes posées tout de suite
        let (w, h) = (1100, 700);
        let s = Surface::new(w, h).unwrap();
        let mut cv = Canvas::new(1.0).unwrap();
        let all = Px { left: 0, top: 0, right: w, bottom: h };
        cv.begin(&s, &all).unwrap();
        ui.draw(&mut cv, 0.0, 0.0, 10_000.0);
        assert!(ui.live_areas()[2].is_some() && ui.orb_next <= 10_033.0);
        ui.draw_live(&mut cv, 2, 0.0, 0.0, 10_033.0);
        assert!(ui.orb_next > 10_033.0 && ui.next > 10_033.0);
        ui.update.film.as_mut().unwrap().seek(1000.0);
        ui.draw_live(&mut cv, 2, 0.0, 0.0, 10_066.0);
        assert_eq!(ui.next, 10_066.0);
        ui.draw(&mut cv, 0.0, 0.0, 10_066.0);
        cv.end().unwrap();
        assert!(ui.live_areas()[2].is_none() && ui.orb_next == f64::INFINITY);
        let _ = std::fs::remove_dir_all(dir);
    }
}
